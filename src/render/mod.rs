//! エフェクトを画面に描くスレッド。app が [`play`] で始める。
//!
//! モニターごとに最前面のウィンドウを1枚作り、DirectComposition のスワップチェーンに Direct2D と
//! DirectWrite で描く。ウィンドウはクリックを素通しし、フォーカスを奪わない。描画の資源は始めるとき
//! に作り、終わったら解放する。Win32 と COM の呼び出しは platform を通す。
//!
//! ウィンドウも描画もこのスレッドだけで扱い、UI スレッドの返事を待たない。UI スレッドがこちらの
//! 終わりを待っても固まらないようにするため。やり取りは、止める合図と、結果の出来事だけにする。

#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::UI::WindowsAndMessaging::{
    MA_NOACTIVATE, WDA_EXCLUDEFROMCAPTURE, WINDOW_EX_STYLE, WM_DPICHANGED, WM_MOUSEACTIVATE,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::effects::{Animation, Color, Design, MAX_DURATION_MS, Order, RectF, Shape};
use crate::event::{EffectsEvent, Event, EventSender};
use crate::platform::{
    self, Canvas, CompositionSurface, GraphicsDevice, Pacing, Window, WindowClass, WindowId,
    WindowSpec,
};
use crate::types::{MonitorInfo, Rect};

/// コマの間隔の下限。ふだんは画面の書き換えを待つので、これより長い。待たずに戻る環境で空回りして、
/// CPU を使い切るのを防ぐ。
const MIN_FRAME: Duration = Duration::from_millis(8);

/// どの画面にも出ていない(表示が切れているなど)間の、コマの間隔。
const HIDDEN_FRAME: Duration = Duration::from_millis(32);

/// これより長いコマを「遅い」と数える。ちょうど 20ms ごとに書き換わる画面(50Hz)を遅いと
/// 数えないよう、少し余裕を持たせる。
const SLOW_FRAME: Duration = Duration::from_millis(21);

/// [`Playing`] を捨てるときに、スレッドの終わりを待つ時間の上限。ふつうは1コマと片付けの分で済む。
const JOIN_LIMIT: Duration = Duration::from_secs(2);

/// 図形の座標と大きさの上限(ピクセル)。どのモニターよりずっと大きい。
const MAX_COORDINATE: f32 = 100_000.0;

/// エフェクト1回分の注文(全モニター分)。
#[derive(Clone, Debug, PartialEq)]
pub struct Show {
    /// 番号。結果の出来事に付く。
    pub id: u64,
    pub design: Design,
    /// 監視していた範囲(画面座標)。
    pub region: Option<Rect>,
    /// エフェクトを出すモニター。
    pub monitors: Vec<MonitorInfo>,
    /// このウィンドウ(バナー)の後ろに出す。前に出すと、文言が暗くなったり色が付いたりするため。
    pub behind: Option<WindowId>,
    /// 画面共有や画面の取り込みに写さないか。
    pub hide_from_capture: bool,
    /// 乱数の種。
    pub seed: u64,
}

/// 進行中のエフェクト。捨てると、描画を止めてスレッドの終わりを待つ([`JOIN_LIMIT`] まで)。
#[derive(Debug)]
pub struct Playing {
    stop: Arc<AtomicBool>,
    /// 捨てるときに待つので、それまでは必ずある。
    thread: Option<JoinHandle<()>>,
}

impl Playing {
    /// 止める。すぐに消し、[`crate::event::EffectsEvent::Finished`] が届く。待たずに戻る。
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.stop();
        let Some(thread) = self.thread.take() else {
            return;
        };
        // 描画のドライバーが戻ってこないときに、アプリごと固まらないようにする。あきらめたスレッドは、
        // 戻ってくれば自分で片付けて終わる。戻らなくても、アプリの終了と一緒に消える。
        let limit = Instant::now() + JOIN_LIMIT;
        while !thread.is_finished() {
            if Instant::now() >= limit {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let _ = thread.join();
    }
}

/// エフェクトを始める。スレッドを1本作り、終わったら [`EffectsEvent::Finished`] を送る。
///
/// 1枚も出せなければ、`Unavailable` のあとに `Finished` を送る。app は、かわりにバナーで通知する。
pub fn play(show: Show, events: EventSender) -> std::io::Result<Playing> {
    let id = show.id;
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    let started = Instant::now();
    let thread = thread::Builder::new()
        .name("effects".into())
        .spawn(move || {
            let shown = perform(&show, started, &stopped);
            if !shown && !stopped.load(Ordering::Relaxed) {
                events.send(Event::Effects(EffectsEvent::Unavailable { id }));
            }
            events.send(Event::Effects(EffectsEvent::Finished { id }));
        })?;
    Ok(Playing {
        stop,
        thread: Some(thread),
    })
}

/// エフェクトのスレッドの仕事。終わるか、止められるまで戻らない。1枚も出せなければ偽。
///
/// 戻るときには、ウィンドウも描画の資源も残っていない。
fn perform(show: &Show, started: Instant, stop: &AtomicBool) -> bool {
    // エフェクトの計算とは別に、実際の時間でも打ち切る。
    let limit = Duration::from_millis(u64::from(MAX_DURATION_MS));
    let Ok(device) = GraphicsDevice::create() else {
        return false;
    };
    let mut waiting = opening_order(&show.monitors).into_iter();
    let mut overlays: Vec<Overlay> = Vec::new();
    let mut shapes = Vec::new();
    let mut load = Load::default();
    let mut shown = false;
    let mut previous = Instant::now();
    while !stop.load(Ordering::Relaxed) && started.elapsed() < limit {
        platform::pump_pending();
        // 条件を満たしてから見えるまでを短くするため、主モニターから1枚ずつ、動かしながら増やす。
        if let Some((index, monitor)) = waiting.next() {
            overlays.extend(Overlay::open(&device, show, index, monitor, &mut shapes));
            shown |= !overlays.is_empty();
            load = Load::default();
        }
        if overlays.is_empty() {
            if waiting.len() == 0 {
                break;
            }
            continue;
        }
        // 描けなくなったら(デバイスの消失など)、作り直さずに終わる。
        let Ok(visible) = draw_frame(&mut overlays, &mut shapes) else {
            break;
        };
        overlays.retain(|overlay| !overlay.animation.is_finished());

        let shortest = if visible { MIN_FRAME } else { HIDDEN_FRAME };
        thread::sleep(shortest.saturating_sub(previous.elapsed()));
        let now = Instant::now();
        if visible && load.is_heavy(now - previous) {
            for overlay in &mut overlays {
                overlay.animation.halve_particles();
            }
        }
        previous = now;
    }
    // 1枚ずつ片付けると、消える時期がずれる。先に全部を隠す。
    for overlay in &overlays {
        overlay.window.0.hide();
    }
    shown
}

/// オーバーレイを作る順番。主モニターを先にする。番号は [`Show::monitors`] での位置。
fn opening_order(monitors: &[MonitorInfo]) -> Vec<(usize, &MonitorInfo)> {
    let mut order: Vec<_> = monitors.iter().enumerate().collect();
    order.sort_by_key(|(_, monitor)| !monitor.primary);
    order
}

/// 全部のオーバーレイを1コマ進める。どれか1枚でも画面に出ていれば真。
fn draw_frame(overlays: &mut [Overlay], shapes: &mut Vec<Shape>) -> platform::Result<bool> {
    for overlay in overlays.iter_mut() {
        overlay.draw(shapes)?;
    }
    // 画面の書き換えを待つのは先頭の1枚だけ。ほかを待たせないよう、最後に出す。
    let mut visible = false;
    for (i, overlay) in overlays.iter().enumerate().rev() {
        let pacing = if i == 0 {
            Pacing::WaitForScreen
        } else {
            Pacing::NoWait
        };
        visible |= overlay.surface.present(pacing)?;
    }
    Ok(visible)
}

/// モニター1台分のオーバーレイ。捨てると、ウィンドウを消してから描画の資源を手放す。
struct Overlay {
    window: OverlayWindow,
    surface: CompositionSurface,
    animation: Animation,
    clock: Instant,
    /// `animation` を進めた時間(ミリ秒)。
    advanced_ms: u32,
}

impl Overlay {
    /// ウィンドウを作り、最初のコマを描いてから表示する。どこかで失敗したら、片付けて `None`。
    fn open(
        device: &GraphicsDevice,
        show: &Show,
        index: usize,
        monitor: &MonitorInfo,
        shapes: &mut Vec<Shape>,
    ) -> Option<Self> {
        let width = u32::try_from(monitor.rect.w).ok()?;
        let height = u32::try_from(monitor.rect.h).ok()?;
        let window = OverlayWindow::create(monitor.rect)?;
        if show.hide_from_capture {
            // 画面共有の相手に見せず、監視の取り込みにも写さない。Windows 10 2004 より前(対象外)
            // では中身のない四角として写るが、エフェクトは出す。
            let _ = window.0.set_display_affinity(WDA_EXCLUDEFROMCAPTURE);
        }
        let surface = CompositionSurface::create(device, window.0, width, height).ok()?;
        let mut overlay = Self {
            window,
            surface,
            animation: Animation::new(&order_for(show, index, monitor)),
            clock: Instant::now(),
            advanced_ms: 0,
        };
        overlay.draw(shapes).ok()?;
        overlay.surface.present(Pacing::NoWait).ok()?;
        overlay.window.0.show_no_activate();
        if let Some(banner) = show.behind {
            platform::place_behind(overlay.window.0, banner);
        }
        Some(overlay)
    }

    /// 今の時刻まで進めて、裏に描く。
    fn draw(&mut self, shapes: &mut Vec<Shape>) -> platform::Result<()> {
        let now = u32::try_from(self.clock.elapsed().as_millis()).unwrap_or(u32::MAX);
        self.animation.advance(now - self.advanced_ms);
        self.advanced_ms = now;
        self.animation.draw(shapes);
        self.surface.draw(|canvas| paint(canvas, shapes))
    }
}

/// オーバーレイのウィンドウ。捨てると消す。
struct OverlayWindow(Window);

impl OverlayWindow {
    /// `rect` をちょうど覆うウィンドウを、隠したまま作る。
    fn create(rect: Rect) -> Option<Self> {
        static CLASS: OnceLock<Option<WindowClass>> = OnceLock::new();
        let class = CLASS.get_or_init(|| WindowClass::register("Monitoaster.Overlay").ok());
        let spec = WindowSpec {
            ex_style: overlay_ex_style(),
            style: WS_POPUP,
            x: rect.x,
            y: rect.y,
            width: rect.w,
            height: rect.h,
            ..Default::default()
        };
        let window = platform::create_window((*class)?, &spec, |_, message| match message.id() {
            // 万一クリックが届いても、前面にならない。
            WM_MOUSEACTIVATE => Some(MA_NOACTIVATE as isize),
            // モニターをちょうど覆っているので、拡大率に合わせて大きさを変えない。
            WM_DPICHANGED => Some(0),
            _ => None,
        })
        .ok()?;
        platform::exempt_from_full_screen(window);
        // LAYERED のウィンドウは、不透明度を決めるまで表示されないと公式の説明にある。決めなくても
        // 表示される Windows もあるが、説明どおりにしておく。
        let _ = window.set_layered_alpha(u8::MAX);
        Some(Self(window))
    }
}

impl Drop for OverlayWindow {
    fn drop(&mut self) {
        platform::end_full_screen_exemption(self.0);
        let _ = self.0.destroy();
    }
}

/// オーバーレイの拡張スタイル。
///
/// クリックは、LAYERED と TRANSPARENT の両方がそろって初めて、ほかのアプリのウィンドウにも届く。
/// 中身は DirectComposition が描くので、ウィンドウの面は持たない(NOREDIRECTIONBITMAP)。
fn overlay_ex_style() -> WINDOW_EX_STYLE {
    WS_EX_NOREDIRECTIONBITMAP
        | WS_EX_TRANSPARENT
        | WS_EX_LAYERED
        | WS_EX_TOPMOST
        | WS_EX_NOACTIVATE
        | WS_EX_TOOLWINDOW
}

/// モニター1台分の注文。座標はモニターの左上を原点にし、乱数の種はモニターごとに変える。
fn order_for(show: &Show, index: usize, monitor: &MonitorInfo) -> Order {
    let screen = monitor.rect;
    // 別のモニターにはみ出した分も、そのまま渡す。切り取ると、境目に範囲の縁があるように見える。
    let region = show.region.filter(|r| r.intersect(&screen).is_some());
    Order {
        design: show.design.clone(),
        width: screen.w as f32,
        height: screen.h as f32,
        region: region.map(|r| RectF {
            x: r.x.saturating_sub(screen.x) as f32,
            y: r.y.saturating_sub(screen.y) as f32,
            w: r.w as f32,
            h: r.h as f32,
        }),
        seed: show.seed.wrapping_add(index as u64),
    }
}

/// 描画が間に合っているかを見る。遅い状態が続いたら、粒子を半分にする。
#[derive(Debug, Default)]
struct Load {
    /// 数え始めてからのコマ数。
    frames: u32,
    /// そのうち、遅かったコマ数。
    slow: u32,
    total: Duration,
    halvings: u32,
    /// 前に半分にしたときの、[`Self::WINDOW`] コマにかかった時間。
    before: Option<Duration>,
}

impl Load {
    /// 数えない最初のコマ数。準備の直後や、半分にした直後は乱れるため。
    const WARM_UP: u32 = 8;

    /// 続けて見るコマ数。
    const WINDOW: u32 = 16;

    /// 半分にする回数の上限。
    const MAX_HALVINGS: u32 = 2;

    /// コマの間隔を1つ加える。粒子を半分にするべきなら真。
    ///
    /// 一時的な引っかかりで減らさないよう、[`Self::WINDOW`] コマの過半数が遅いときだけにする。
    /// 半分にしても速くならなければ、遅いのは粒子のせいではない(書き換えの遅い画面など)ので、
    /// それ以上は減らさない。
    fn is_heavy(&mut self, interval: Duration) -> bool {
        self.frames += 1;
        if self.frames <= Self::WARM_UP {
            return false;
        }
        self.total += interval;
        self.slow += u32::from(interval > SLOW_FRAME);
        if self.frames < Self::WARM_UP + Self::WINDOW {
            return false;
        }
        let total = self.total;
        let heavy = self.slow * 2 > Self::WINDOW
            && self.halvings < Self::MAX_HALVINGS
            && self.before.is_none_or(|before| total < before * 9 / 10);
        *self = if heavy {
            Self {
                halvings: self.halvings + 1,
                before: Some(total),
                ..Self::default()
            }
        } else {
            Self {
                frames: Self::WARM_UP,
                slow: 0,
                total: Duration::ZERO,
                ..*self
            }
        };
        heavy
    }
}

/// 図形を並び順に重ねて描く。図形のないところは透明。
fn paint(canvas: &Canvas<'_>, shapes: &[Shape]) {
    canvas.clear(D2D1_COLOR_F::default());
    for shape in shapes {
        if let Some(color) = ink_of(shape) {
            paint_shape(canvas, shape, color);
        }
    }
}

/// `color` は [`ink_of`] が返した色。
fn paint_shape(canvas: &Canvas<'_>, shape: &Shape, color: D2D1_COLOR_F) {
    match *shape {
        Shape::Quad {
            x, y, w, h, angle, ..
        } => canvas.fill_rotated_rect(x, y, w, h, angle, color),
        Shape::Circle { x, y, r, .. } => canvas.fill_ellipse(x, y, r, r, color),
        Shape::Ellipse {
            x,
            y,
            rx,
            ry,
            angle,
            ..
        } => canvas.fill_rotated_ellipse(x, y, rx, ry, angle, color),
        Shape::Glow { x, y, r, .. } => canvas.fill_glow(x, y, r, color),
        Shape::Line {
            x1,
            y1,
            x2,
            y2,
            width,
            ..
        } => canvas.draw_line((x1, y1), (x2, y2), width, color),
        Shape::HalfDisc { x, y, r, angle, .. } => canvas.fill_half_disc(x, y, r, angle, color),
        Shape::Fill { .. } => canvas.fill(color),
        Shape::FillExcept { hole, feather, .. } => {
            canvas.fill_except(to_d2d(hole), feather, color);
        }
        Shape::Text {
            rect,
            size,
            ref text,
            vertical,
            angle,
            ..
        } => canvas.draw_text(text, vertical, to_d2d(rect), size, angle, color),
    }
}

/// 図形を描いてよければ、その色。位置と角度は [`ink`] の `places` に、長さは `sizes` に分けて確かめる。
fn ink_of(shape: &Shape) -> Option<D2D1_COLOR_F> {
    match *shape {
        Shape::Quad {
            x,
            y,
            w,
            h,
            angle,
            color,
        } => ink(color, &[x, y, angle], &[w, h]),
        Shape::Circle { x, y, r, color } | Shape::Glow { x, y, r, color } => {
            ink(color, &[x, y], &[r])
        }
        Shape::Ellipse {
            x,
            y,
            rx,
            ry,
            angle,
            color,
        } => ink(color, &[x, y, angle], &[rx, ry]),
        Shape::Line {
            x1,
            y1,
            x2,
            y2,
            width,
            color,
        } => ink(color, &[x1, y1, x2, y2], &[width]),
        Shape::HalfDisc {
            x,
            y,
            r,
            angle,
            color,
        } => ink(color, &[x, y, angle], &[r]),
        Shape::Fill { color } => ink(color, &[], &[]),
        // 大きさのない穴や、ぼかしのない縁でも、その外は塗る。
        Shape::FillExcept {
            hole: RectF { x, y, w, h },
            feather,
            color,
        } => ink(color, &[x, y, w, h, feather], &[]),
        Shape::Text {
            rect: RectF { x, y, w, h },
            size,
            angle,
            color,
            ..
        } => ink(color, &[x, y, angle], &[w, h, size]),
    }
}

/// 値を確かめ、描いてよければ、Direct2D に渡す色を返す。`places` は負でも 0 でもよい値、`sizes` は正の値だけ。
///
/// 値がおかしい(NaN、桁外れに大きい)図形を渡すと、そのコマの全部が描けなくなることがあるので、
/// ここで除く。大きさがないものと、見えないものも除く。
fn ink(color: Color, places: &[f32], sizes: &[f32]) -> Option<D2D1_COLOR_F> {
    let Color { r, g, b, a } = color;
    // NaN との比較は偽になる。
    let usable = |v: &f32| v.abs() <= MAX_COORDINATE;
    let drawable = places.iter().chain(sizes).all(usable)
        && sizes.iter().all(|&v| v > 0.0)
        && ![r, g, b].iter().any(|v| v.is_nan())
        && a > 0.0;
    drawable.then(|| D2D1_COLOR_F {
        r: r.clamp(0.0, 1.0),
        g: g.clamp(0.0, 1.0),
        b: b.clamp(0.0, 1.0),
        a: a.min(1.0),
    })
}

fn to_d2d(rect: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.x,
        top: rect.y,
        right: rect.x + rect.w,
        bottom: rect.y + rect.h,
    }
}

#[cfg(test)]
mod tests;

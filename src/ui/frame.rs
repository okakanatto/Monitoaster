//! 監視する範囲を囲む枠。色で状態を示す。app が、状態が変わるたびに出し直す。
//!
//! 枠は範囲の**外側**に出し、監視する画素に重ねない。クリックは素通しし、フォーカスを奪わない。
//! 枠の部品([`Border`])と、文字を載せる札([`Badge`])は、範囲の選択(picker)も使う。

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;

use windows::Win32::UI::WindowsAndMessaging::{
    WDA_EXCLUDEFROMCAPTURE, WM_DPICHANGED, WM_ERASEBKGND, WM_PAINT, WM_TIMER, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::platform::{
    self, Align, BASE_DPI, Dc, Font, FontWeight, Result, Window, WindowSpec, scale_for_dpi,
};
use crate::types::{MonitorInfo, Point, Rect, Rgb};

/// 枠の外側の線。内側の色の線と明るさが大きく違うので、どんな背景でもどちらかは見える。
const DARK: Rgb = Rgb::new(0x20, 0x20, 0x20);

/// 枠の太さ(96 DPI 基準)。
const BRIGHT_WIDTH: i32 = 2;
const DARK_WIDTH: i32 = 1;

/// 札の地(背景)、縁、文字の色。縁は、暗い画面の上でも札の形が分かるように付ける。
const BADGE_COLOR: Rgb = Rgb::new(0x24, 0x26, 0x2b);
const BADGE_EDGE: Rgb = Rgb::new(0x62, 0x66, 0x70);
const BADGE_TEXT: Rgb = Rgb::new(0xff, 0xff, 0xff);

/// 札の中の余白(横、縦)と角の半径(96 DPI 基準)。
const BADGE_PADDING: (i32, i32) = (10, 5);
const BADGE_RADIUS: i32 = 4;

/// 透明にする色。札の地と文字を混ぜてもできない色にする(文字の縁の滑らかさのため)。
pub(super) const TRANSPARENT: Rgb = Rgb::new(0xff, 0x00, 0xff);

/// 自分で隠れるためのタイマー。
const HIDE_TIMER: usize = 1;

/// 枠の色が表す状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameTone {
    /// 監視中。
    Watching,
    /// 一時停止中。
    Paused,
    /// 通知した。
    Notified,
}

impl FrameTone {
    fn color(self) -> Rgb {
        match self {
            Self::Watching => Rgb::new(0x2b, 0xc4, 0x6a),
            Self::Paused => Rgb::new(0xff, 0x95, 0x2b),
            Self::Notified => Rgb::new(0xff, 0xc4, 0x1f),
        }
    }
}

/// 表示中の枠。捨てると消える。
#[derive(Debug)]
pub struct RegionFrame {
    _border: Border,
}

impl RegionFrame {
    /// `region` を囲む枠を出す。`ms` があれば、そのミリ秒が過ぎたら自分で隠れる。
    pub fn show(
        region: Rect,
        tone: FrameTone,
        ms: Option<u32>,
        monitors: &[MonitorInfo],
        hide_from_capture: bool,
    ) -> Result<Self> {
        let dpi = MonitorInfo::at(monitors, region.center()).map_or(BASE_DPI, |m| m.dpi);
        let (bright, color) = (scale_for_dpi(BRIGHT_WIDTH, dpi), tone.color());
        let width = bright + scale_for_dpi(DARK_WIDTH, dpi);
        let in_capture = if hide_from_capture {
            InCapture::Hidden
        } else {
            InCapture::Shown
        };
        let border = Border::new(region, width, in_capture, |edge| {
            // 範囲から明るい線の外側の縁までを塗る。範囲そのものは、ウィンドウの外なので塗られない。
            let inner = region.inflate(bright).offset(-edge.x, -edge.y);
            move |dc: &Dc, client| {
                dc.fill(client, DARK);
                dc.fill(inner, color);
            }
        })?;
        if let Some(ms) = ms {
            for window in border.windows() {
                window.set_timer(HIDE_TIMER, ms)?;
            }
        }
        border.show();
        Ok(Self { _border: border })
    }
}

/// 画面の取り込み(監視、画面共有、録画)に写すか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InCapture {
    Shown,
    Hidden,
}

/// 作ったウィンドウ。捨てると破棄する。
#[derive(Debug)]
pub(super) struct Owned(pub(super) Window);

impl Drop for Owned {
    fn drop(&mut self) {
        let _ = self.0.destroy();
    }
}

/// クリックを素通しし、フォーカスを奪わない、最前面のウィンドウを隠したまま作る。
///
/// 出す前に、透明の扱い([`Window::set_layered_alpha`] など)を決めること。
/// [`HIDE_TIMER`] の時刻になったら自分で隠れる。
pub(super) fn click_through(
    rect: Rect,
    in_capture: InCapture,
    mut paint: impl FnMut(Window) + 'static,
) -> Result<Owned> {
    let window = platform::create_window(
        platform::popup_class()?,
        &WindowSpec {
            ex_style: WS_EX_TRANSPARENT
                | WS_EX_LAYERED
                | WS_EX_NOACTIVATE
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW,
            style: WS_POPUP,
            x: rect.x,
            y: rect.y,
            width: rect.w,
            height: rect.h,
            ..Default::default()
        },
        move |window, message| match message.id() {
            WM_PAINT => {
                paint(window);
                Some(0)
            }
            // 地も paint で塗る。
            WM_ERASEBKGND => Some(1),
            WM_TIMER => {
                let _ = window.kill_timer(HIDE_TIMER);
                window.hide();
                Some(0)
            }
            // 大きさは出す場所の DPI で決めてある。OS の提案では変えない。
            WM_DPICHANGED => Some(0),
            _ => None,
        },
    )?;
    let window = Owned(window);
    if in_capture == InCapture::Hidden {
        // 監視が自分の出したものに反応せず、画面共有の相手にも見えないようにする。古い Windows では
        // 中身のない四角として写るが、使うのに困らない。
        let _ = window.0.set_display_affinity(WDA_EXCLUDEFROMCAPTURE);
    }
    Ok(window)
}

/// 矩形の外側を囲む枠。辺ごとに1枚、合わせて4枚の細いウィンドウで作る。
///
/// 囲まれた画素に決して重ならず、画面いっぱいの矩形でも描画用のメモリを取らない。
#[derive(Debug)]
pub(super) struct Border {
    edges: [Owned; 4],
    width: i32,
}

impl Border {
    /// `rect` を囲む枠を、隠したまま作る。`draw` は辺の矩形(画面座標)から、その辺の描き方を作る。
    pub(super) fn new<D>(
        rect: Rect,
        width: i32,
        in_capture: InCapture,
        draw: impl Fn(Rect) -> D,
    ) -> Result<Self>
    where
        D: FnMut(&Dc, Rect) + 'static,
    {
        let edge = |rect| -> Result<Owned> {
            let mut draw = draw(rect);
            let window = click_through(rect, in_capture, move |window| {
                platform::paint(window, |dc, client| draw(dc, client));
            })?;
            window.0.set_layered_alpha(u8::MAX)?;
            Ok(window)
        };
        let [top, bottom, left, right] = edges(rect, width);
        Ok(Self {
            edges: [edge(top)?, edge(bottom)?, edge(left)?, edge(right)?],
            width,
        })
    }

    /// 囲む矩形を変える。
    pub(super) fn place(&self, rect: Rect) {
        for (window, rect) in self.windows().zip(edges(rect, self.width)) {
            // 動かせなければ、前の所に残るだけ。
            let _ = window.move_to(rect);
            window.update_now();
        }
    }

    pub(super) fn show(&self) {
        self.windows().for_each(Window::show_no_activate);
    }

    pub(super) fn hide(&self) {
        self.windows().for_each(Window::hide);
    }

    pub(super) fn windows(&self) -> impl Iterator<Item = Window> {
        self.edges.iter().map(|w| w.0)
    }
}

/// `rect` の外側を囲む4つの辺(上、下、左、右)。角は上と下に含める。
fn edges(rect: Rect, width: i32) -> [Rect; 4] {
    let outer = rect.inflate(width);
    [
        Rect::new(outer.x, outer.y, outer.w, width),
        Rect::new(outer.x, rect.bottom(), outer.w, width),
        Rect::new(outer.x, rect.y, width, rect.h),
        Rect::new(rect.right(), rect.y, width, rect.h),
    ]
}

/// 文字を載せる札。角の丸い濃い地に、白い文字で書く。改行で行を分ける。
#[derive(Debug)]
pub(super) struct Badge {
    window: Owned,
    content: Rc<RefCell<BadgeContent>>,
}

/// 札の中身。ウィンドウの処理が描くときに読む。
#[derive(Debug)]
struct BadgeContent {
    text: String,
    dpi: u32,
    /// 文字の大きさ(システムのメッセージフォントに対する %)。
    percent: i32,
    font: Font,
}

impl BadgeContent {
    /// 角の外側は [`TRANSPARENT`] で塗る。ウィンドウが、その色の所を透明にする。
    fn paint(&self, dc: &Dc, client: Rect) {
        let px = |n| scale_for_dpi(n, self.dpi);
        let (radius, line) = (px(BADGE_RADIUS), px(1));
        dc.fill(client, TRANSPARENT);
        dc.fill_rounded(client, radius, BADGE_EDGE);
        dc.fill_rounded(client.inflate(-line), radius - line, BADGE_COLOR);
        let inner = client.inflate(-px(BADGE_PADDING.1));
        let count = i32::try_from(self.text.lines().count()).unwrap_or(1).max(1);
        for (i, text) in (0..).zip(self.text.lines()) {
            let (top, bottom) = (inner.h * i / count, inner.h * (i + 1) / count);
            let row = Rect::new(client.x, inner.y + top, client.w, bottom - top);
            dc.text(text, row, &self.font, BADGE_TEXT, Align::Center);
        }
    }
}

impl Badge {
    /// 隠したまま作る。文字の大きさは、システムのメッセージフォントの `percent` %。画面の取り込みには
    /// 写さない。
    pub(super) fn new(text: &str, percent: i32, dpi: u32) -> Result<Self> {
        let content = Rc::new(RefCell::new(BadgeContent {
            text: text.to_owned(),
            dpi,
            percent,
            font: Font::scaled(dpi, percent * 100, FontWeight::Normal)?,
        }));
        let shared = Rc::clone(&content);
        let window = click_through(Rect::default(), InCapture::Hidden, move |window| {
            platform::paint(window, |dc, client| shared.borrow().paint(dc, client));
        })?;
        window.0.set_layered_color_key(TRANSPARENT)?;
        Ok(Self { window, content })
    }

    /// 文字と、大きさを合わせる DPI を変える。[`Self::place`] で画面に出る。
    pub(super) fn set(&self, text: &str, dpi: u32) -> Result<()> {
        let mut content = self.content.borrow_mut();
        if content.dpi != dpi {
            content.font = Font::scaled(dpi, content.percent * 100, FontWeight::Normal)?;
            content.dpi = dpi;
        } else if content.text == text {
            return Ok(());
        }
        text.clone_into(&mut content.text);
        self.window.0.invalidate();
        Ok(())
    }

    /// 札の幅と高さ。
    pub(super) fn size(&self) -> (i32, i32) {
        let content = self.content.borrow();
        let (w, h) = content
            .text
            .lines()
            .map(|line| content.font.measure(line))
            .fold((0, 0), |(w, h), line| (w.max(line.0), h + line.1));
        let pad = |n: i32| scale_for_dpi(n, content.dpi).saturating_mul(2);
        (
            w.saturating_add(pad(BADGE_PADDING.0)),
            h.saturating_add(pad(BADGE_PADDING.1)),
        )
    }

    /// `at` を左上にして出す。
    pub(super) fn place(&self, at: Point) -> Result<()> {
        let (w, h) = self.size();
        let rect = Rect::new(at.x, at.y, w, h);
        let window = self.window.0;
        // 範囲の選択では、案内のように動かない札でも、マウスが動くたびに呼ばれる。
        if window.window_rect()? != rect {
            window.move_to(rect)?;
        }
        window.show_no_activate();
        window.update_now();
        Ok(())
    }

    pub(super) fn hide(&self) {
        self.window.0.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn monitor(rect: Rect, dpi: u32) -> MonitorInfo {
        MonitorInfo {
            rect,
            work: rect,
            primary: rect.x == 0,
            dpi,
        }
    }

    const LEFT: MonitorInfo = monitor(Rect::new(0, 0, 1920, 1080), 96);

    /// 4つの辺は、互いにも範囲にも重ならず、すき間なく囲む。
    #[test]
    fn edges_surround_without_touching_the_region() {
        for region in [
            Rect::new(100, 200, 220, 48),
            Rect::new(-50, 0, 1, 1),
            Rect::new(0, 0, 3840, 2160),
        ] {
            let edges = edges(region, 3);
            let mut area = i64::from(region.w) * i64::from(region.h);
            for (i, edge) in edges.iter().enumerate() {
                assert_eq!(edge.intersect(&region), None, "{region:?}");
                for other in &edges[i + 1..] {
                    assert_eq!(edge.intersect(other), None, "{region:?}");
                }
                area += i64::from(edge.w) * i64::from(edge.h);
            }
            let outer = region.inflate(3);
            assert_eq!(area, i64::from(outer.w) * i64::from(outer.h));
        }
    }

    /// 枠は前面のウィンドウを変えずに出て、時間が過ぎたら隠れる。
    #[test]
    fn frame_hides_itself_without_taking_focus() {
        let region = Rect::new(300, 400, 220, 48);
        let frame = RegionFrame::show(region, FrameTone::Watching, Some(50), &[LEFT], true)
            .expect("範囲の枠");
        let windows: Vec<Window> = frame._border.windows().collect();
        assert_eq!(windows.len(), 4);
        for window in &windows {
            assert!(window.is_visible());
            let rect = window.window_rect().expect("矩形");
            assert_eq!(rect.intersect(&region), None);
            assert_ne!(platform::foreground_window(), Some(window.id()));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(platform::pump_pending());
        assert!(windows.iter().all(|w| !w.is_visible()));
        drop(frame);
        assert!(windows.iter().all(|w| w.window_rect().is_err()));
    }

    /// 出して消してを繰り返しても、OS の資源が増えない。
    #[test]
    fn frame_does_not_leak() {
        platform::assert_no_leak(|| {
            let region = Rect::new(300, 400, 220, 48);
            let frame = RegionFrame::show(region, FrameTone::Watching, Some(50), &[LEFT], true);
            assert!(platform::pump_pending());
            drop(frame.expect("範囲の枠"));
        });
    }
}

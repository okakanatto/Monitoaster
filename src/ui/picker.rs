//! 範囲を選ぶ画面。全モニターを薄暗くし、選んでいる矩形だけ元の明るさで見せる。
//!
//! app が開き、結果を [`PickEvent`] で受け取る。操作から矩形を決める計算は [`crate::pick`] にある。
//! 重ねるウィンドウは、下から順に次のとおり。どれも監視の取り込みには写さない。
//!
//! 1. 黒 35% の覆い。選んでいる矩形をウィンドウの形から抜く。
//! 2. 今の範囲の点線、選んでいる矩形の枠、寸法と案内の札、キーボードで動かす位置の目印。
//!    動くものはどれも小さいので、4K を並べた広い画面でもドラッグに遅れない。
//! 3. ほとんど透明(1/255)で全モニターを覆う、入力用のウィンドウ。抜いた矩形の中でも、下のアプリに
//!    クリックを渡さずに受け取る。フォーカスを持つのはこれだけ。

#![forbid(unsafe_code)]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_PROCESSKEY, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SC_KEYMENU, SW_SHOW, WA_INACTIVE, WDA_EXCLUDEFROMCAPTURE, WM_ACTIVATE, WM_CAPTURECHANGED,
    WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SYSCOMMAND, WM_TIMER, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use super::frame::{Badge, Border, InCapture, Owned, TRANSPARENT, click_through};
use crate::event::{Event, EventSender, PickEvent};
use crate::pick::{PickInput, PickResult, Picker, label_position};
use crate::platform::{
    self, Dc, Error, Message, Result, TargetWindow, Window, WindowSpec, scale_for_dpi,
};
use crate::text::{self, label};
use crate::types::{MonitorInfo, Point, Rect, Rgb};

const BLACK: Rgb = Rgb::new(0, 0, 0);
const WHITE: Rgb = Rgb::new(0xff, 0xff, 0xff);

/// 覆いの不透明度(35%)。
const DIM_ALPHA: u8 = 89;

/// 今の範囲を示す点線の不透明度。選んでいる矩形の枠より目立たないようにする。
const CURRENT_ALPHA: u8 = 150;

/// 点線の、線1つの長さ(96 DPI 基準。以下の長さも同じ)。
const DASH: i32 = 5;

/// カーソルと寸法の札の間。
const SIZE_GAP: i32 = 14;

/// 案内の文字の大きさ(システムのメッセージフォントに対する %)。
const GUIDE_PERCENT: i32 = 125;

/// 案内の、モニターの端からの距離。
const GUIDE_MARGIN: i32 = 36;

/// カーソルや選んでいる矩形がこれより近づいたら、案内をよける。
const GUIDE_CLEARANCE: i32 = 48;

/// キーボードで動かす位置の目印。中心から腕の先までと、中心から腕の始まりまで。
const MARK_ARM: i32 = 13;
const MARK_GAP: i32 = 3;

/// 開いてからこの間は、フォーカスを失っても取り消さず、一度だけ取り直す。
///
/// 直前まで前面にあったウィンドウやメニューの片付けと入れ違いになって、開いたとたんに閉じるのを防ぐ。
const SETTLE: Duration = Duration::from_millis(300);
const SETTLE_TIMER: usize = 1;

/// Space のスキャンコード。日本語入力がオンだと Space が変換のキー(VK_PROCESSKEY)として届くので、
/// キーの位置で見分ける。
const SPACE_SCAN_CODE: isize = 0x39;

/// 上部中央に出す、操作の案内。
static GUIDE: LazyLock<String> = LazyLock::new(|| label::PICK_GUIDE.join("\n"));

/// 範囲を選ぶ画面。捨てると消える。
///
/// 決まったら [`crate::event::PickEvent::Picked`]、取り消したら `Cancelled` を1回だけ送る
/// (自分では閉じない。app が捨てる)。
#[derive(Debug)]
pub struct RegionPicker {
    /// 入力用のウィンドウ。ほかのウィンドウは、このメッセージ処理([`Overlay`])が持つ。
    _input: Owned,
    /// [`Overlay::finished`] と共有する。
    finished: Rc<Cell<bool>>,
}

impl Drop for RegionPicker {
    fn drop(&mut self) {
        // ウィンドウを破棄するとフォーカスを失う。それを取り消しとして送らないようにする。
        self.finished.set(true);
    }
}

impl RegionPicker {
    /// これ以降、何も送らないようにする。
    pub fn mute(&self) {
        self.finished.set(true);
    }

    /// 選択を始める。
    ///
    /// `current` は今の範囲(点線で薄く示す)。前面に出てキーボードも受け取る(選択前に前面だった
    /// ウィンドウへ戻すのは app の仕事)。
    pub fn open(
        monitors: &[MonitorInfo],
        current: Option<Rect>,
        events: EventSender,
    ) -> Result<Self> {
        let bounds = monitors
            .iter()
            .fold(Rect::default(), |all, m| all.union(&m.rect));
        let mut overlay = Overlay::new(monitors, bounds, current, events)?;
        // 下のものから出す。出すときに、重なり順がいちばん上に変わることがあるため。
        overlay.dim.0.show_no_activate();
        if let Some(current) = &overlay.current {
            current.show();
        }
        overlay.refresh();
        let finished = Rc::clone(&overlay.finished);
        let input = Owned(platform::create_window(
            platform::popup_class()?,
            &WindowSpec {
                ex_style: WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                style: WS_POPUP,
                // 画面を読み上げるソフトのために、案内をウィンドウの名前にもする。
                title: &GUIDE,
                x: bounds.x,
                y: bounds.y,
                width: bounds.w,
                height: bounds.h,
                parent: None,
            },
            move |window, message| overlay.on_message(window, &message),
        )?);
        // 失敗しても、取り込みに写るだけ。
        let _ = input.0.set_display_affinity(WDA_EXCLUDEFROMCAPTURE);
        // 0 にすると、クリックも素通ししてしまう。
        input.0.set_layered_alpha(1)?;
        input.0.show(SW_SHOW);
        // 前面を取れなくても、ウィンドウは最前面にあるので、マウスでは選べる。
        input.0.set_foreground();
        input.0.set_focus();
        input.0.set_timer(SETTLE_TIMER, SETTLE.as_millis() as u32)?;
        Ok(Self {
            _input: input,
            finished,
        })
    }
}

/// 重ねて見せるものと、選択の進行。入力用のウィンドウの処理が持つ。
struct Overlay {
    monitors: Vec<MonitorInfo>,
    bounds: Rect,
    picker: Picker,
    /// クリックで選べるウィンドウ。[`Picker`] に渡した矩形と同じ並び。
    windows: Vec<TargetWindow>,
    events: EventSender,
    dim: Owned,
    current: Option<Border>,
    outline: Border,
    /// 覆いから抜いてある矩形。
    shown: Option<Rect>,
    size: Badge,
    guide: Badge,
    mark: Owned,
    /// 位置をキーボードで動かしている。マウスカーソルの代わりに目印を出す。
    by_keyboard: bool,
    /// 右ボタンを、この画面で押した。
    right_down: bool,
    opened: Instant,
    /// 結果を送ったか、捨てられた。もう何もしない。
    finished: Rc<Cell<bool>>,
}

impl Overlay {
    /// 部品を隠したまま作る。作った順に上に重なる。
    fn new(
        monitors: &[MonitorInfo],
        bounds: Rect,
        current: Option<Rect>,
        events: EventSender,
    ) -> Result<Self> {
        let cursor = platform::cursor_pos();
        let dpi = MonitorInfo::at(monitors, cursor)
            .ok_or(Error::from_hresult(E_INVALIDARG))?
            .dpi;

        let dim = click_through(bounds, InCapture::Hidden, |window| {
            platform::paint_solid(window, BLACK);
        })?;
        dim.0.set_layered_alpha(DIM_ALPHA)?;
        let current = current.map(|rect| current_border(rect, dpi)).transpose()?;
        let line = scale_for_dpi(1, dpi);
        let outline = Border::new(Rect::default(), line, InCapture::Hidden, |_| {
            |dc: &Dc, client| dc.fill(client, WHITE)
        })?;
        let size = Badge::new("", 100, dpi)?;
        let guide = Badge::new(&GUIDE, GUIDE_PERCENT, dpi)?;
        let mark = mark_window(dpi)?;

        let screens = monitors.iter().map(|m| m.rect).collect();
        let mut picker = Picker::new(screens, cursor);
        let (windows, choices) = platform::app_windows().into_iter().unzip();
        picker.set_windows(choices);
        Ok(Self {
            monitors: monitors.to_vec(),
            bounds,
            picker,
            windows,
            events,
            dim,
            current,
            outline,
            shown: None,
            size,
            guide,
            mark,
            by_keyboard: false,
            right_down: false,
            opened: Instant::now(),
            finished: Rc::default(),
        })
    }

    fn on_message(&mut self, window: Window, message: &Message) -> Option<isize> {
        let at = message.mouse_pos();
        // クライアント座標から画面座標へ。枠がないので、ずれはウィンドウの位置だけ。
        let point = Point {
            x: at.x.saturating_add(self.bounds.x),
            y: at.y.saturating_add(self.bounds.y),
        };
        match message.id() {
            WM_PAINT => platform::paint_solid(window, BLACK),
            WM_ERASEBKGND => return Some(1),
            WM_MOUSEMOVE => self.input(PickInput::Move(point)),
            WM_LBUTTONDOWN => self.on_left_down(window, point),
            WM_LBUTTONUP => {
                self.input(PickInput::Up(point));
                platform::release_mouse();
            }
            // 押したときに閉じると、離したことだけが下のウィンドウに届いて、メニューが開いてしまう。
            WM_RBUTTONDOWN => self.right_down = true,
            WM_RBUTTONUP if self.right_down => self.input(PickInput::RightClick),
            WM_RBUTTONUP => {}
            WM_CAPTURECHANGED => self.input(PickInput::CaptureLost),
            WM_KEYDOWN => {
                if let Some(input) = key_input(message) {
                    self.input(input);
                }
            }
            WM_SETCURSOR => {
                self.show_cursor();
                return Some(1);
            }
            // ホットキーの Alt を離しただけで、メニューを操作する状態に入らないように。
            WM_SYSCOMMAND if message.wparam() & 0xfff0 == SC_KEYMENU as usize => {}
            // Alt+F4。画面の構成が変わると覆いの大きさが合わなくなるので、それも取り消す。
            WM_CLOSE | WM_DISPLAYCHANGE => self.finish(PickEvent::Cancelled),
            WM_ACTIVATE => {
                let inactive = message.wparam() & 0xffff == WA_INACTIVE as usize;
                if inactive && self.opened.elapsed() >= SETTLE {
                    self.finish(PickEvent::Cancelled);
                }
                return None;
            }
            WM_TIMER => on_settled(window),
            // 複数のモニターにまたがるので、大きさを DPI に合わせない。
            WM_DPICHANGED => {}
            _ => return None,
        }
        Some(0)
    }

    /// 左ボタンを押した。開いた直後なら、開くボタンをダブルクリックした2回目かもしれない。
    fn on_left_down(&mut self, window: Window, point: Point) {
        window.capture_mouse();
        let double_click = Duration::from_millis(platform::double_click_ms().into());
        self.input(if self.opened.elapsed() < double_click {
            PickInput::SecondDown(point)
        } else {
            PickInput::Down(point)
        });
    }

    /// 入力を [`Picker`] に渡す。決まるか取り消したら app に送り、途中なら画面に映す。
    fn input(&mut self, input: PickInput) {
        if self.finished.get() {
            return;
        }
        let before = self.picker.cursor();
        match self.picker.input(input) {
            PickResult::Picked { region, window } => {
                let window = window.and_then(|index| self.windows.get(index)).copied();
                return self.finish(PickEvent::Picked { region, window });
            }
            PickResult::Cancelled => return self.finish(PickEvent::Cancelled),
            PickResult::Continue => {}
        }
        // 位置が変わらない入力では、カーソルと目印を切り替えない。ドラッグ中の矢印は効かず、
        // WM_MOUSEMOVE はマウスが動いていなくても届く。
        let moved = self.picker.cursor() != before;
        let by_keyboard = match input {
            PickInput::Down(_) | PickInput::SecondDown(_) => false,
            PickInput::Arrow { .. } if moved => true,
            _ if moved => false,
            _ => self.by_keyboard,
        };
        if self.by_keyboard != by_keyboard {
            self.by_keyboard = by_keyboard;
            self.show_cursor();
        }
        self.refresh();
    }

    fn finish(&mut self, event: PickEvent) {
        if !self.finished.replace(true) {
            self.events.send(Event::Pick(event));
        }
    }

    /// 十字カーソルを出す。キーボードで動かしている間は消し、目印だけにする。
    fn show_cursor(&self) {
        if self.by_keyboard {
            platform::hide_cursor();
        } else {
            platform::set_cross_cursor();
        }
    }

    /// 重ねて見せるものを、選択の様子に合わせる。
    ///
    /// 出せないものがあっても選択は続けられるので、失敗は無視する。WM_PAINT を待たずに描き直すのは、
    /// マウスを速く動かしている間は WM_MOUSEMOVE が続き、描く番が回ってこないため。
    fn refresh(&mut self) {
        let cursor = self.picker.cursor();
        let selection = self.picker.selection();
        if selection != self.shown {
            self.show_selection(selection);
        }
        let Some(monitor) = MonitorInfo::at(&self.monitors, cursor).copied() else {
            return;
        };
        self.show_size(selection, cursor, &monitor);
        let _ = self.guide.set(&GUIDE, monitor.dpi);
        let at = guide_position(self.guide.size(), cursor, selection, &monitor);
        let _ = self.guide.place(at);
        self.show_mark(cursor);
    }

    /// 選んでいる矩形を、覆いから抜いて枠で囲む。
    fn show_selection(&mut self, selection: Option<Rect>) {
        let hole = selection.map(|r| r.offset(-self.bounds.x, -self.bounds.y));
        self.dim.0.set_hole((self.bounds.w, self.bounds.h), hole);
        self.dim.0.update_now();
        match selection {
            Some(rect) => {
                self.outline.place(rect);
                if self.shown.is_none() {
                    self.outline.show();
                }
            }
            None => self.outline.hide(),
        }
        self.shown = selection;
    }

    /// 選んでいる矩形の寸法を、カーソルのそばに出す。
    fn show_size(&self, selection: Option<Rect>, cursor: Point, monitor: &MonitorInfo) {
        let Some(rect) = selection else {
            self.size.hide();
            return;
        };
        let label = text::size_label(rect.w, rect.h);
        let _ = self.size.set(&label, monitor.dpi);
        let (w, h) = self.size.size();
        let gap = scale_for_dpi(SIZE_GAP, monitor.dpi);
        let at = label_position(cursor, w, h, gap, monitor.rect);
        let _ = self.size.place(at);
    }

    /// 位置をキーボードで動かしている間だけ、目印を出す。
    fn show_mark(&self, cursor: Point) {
        let mark = self.mark.0;
        if self.by_keyboard {
            let size = mark.client_rect().unwrap_or_default();
            let _ = mark.move_to(size.offset(cursor.x - size.w / 2, cursor.y - size.h / 2));
            mark.show_no_activate();
        } else {
            mark.hide();
        }
    }
}

/// 開いてから [`SETTLE`] が過ぎた。前面を取れていなければ、もう一度だけ取る。
fn on_settled(window: Window) {
    let _ = window.kill_timer(SETTLE_TIMER);
    if platform::foreground_window() != Some(window.id()) {
        window.set_foreground();
    }
}

/// 今の範囲を示す、薄い点線の枠。
fn current_border(rect: Rect, dpi: u32) -> Result<Border> {
    let (line, dash) = (scale_for_dpi(1, dpi), scale_for_dpi(DASH, dpi));
    let border = Border::new(rect, line, InCapture::Hidden, |_| {
        move |dc: &Dc, client| draw_dashes(dc, client, dash)
    })?;
    for window in border.windows() {
        window.set_layered_alpha(CURRENT_ALPHA)?;
    }
    Ok(border)
}

/// キーボードで動かす位置の目印を出すウィンドウ。
fn mark_window(dpi: u32) -> Result<Owned> {
    let [line, arm, gap] = [1, MARK_ARM, MARK_GAP].map(|n| scale_for_dpi(n, dpi));
    let area = Rect::new(0, 0, arm * 2 + 1, arm * 2 + 1);
    let mark = click_through(area, InCapture::Hidden, move |window| {
        platform::paint(window, |dc, client| draw_mark(dc, client, gap, line));
    })?;
    mark.0.set_layered_color_key(TRANSPARENT)?;
    Ok(mark)
}

/// 押されたキーを、選択の操作に直す。使わないキーなら `None`。
fn key_input(message: &Message) -> Option<PickInput> {
    let arrow = |dx, dy| PickInput::Arrow {
        dx,
        dy,
        fast: platform::is_shift_down(),
    };
    let key = u16::try_from(message.wparam()).ok()?;
    let scan_code = (message.lparam() >> 16) & 0xff;
    Some(match VIRTUAL_KEY(key) {
        VK_LEFT => arrow(-1, 0),
        VK_RIGHT => arrow(1, 0),
        VK_UP => arrow(0, -1),
        VK_DOWN => arrow(0, 1),
        VK_SPACE => PickInput::Space,
        VK_PROCESSKEY if scan_code == SPACE_SCAN_CODE => PickInput::Space,
        VK_RETURN => PickInput::Enter,
        VK_ESCAPE => PickInput::Escape,
        _ => return None,
    })
}

/// 案内の位置。モニターの上部中央。カーソルか選んでいる矩形が近ければ、下部中央に移す。
///
/// 下にも矩形がかかっているときは、カーソルから離れている方にする。
fn guide_position(
    (w, h): (i32, i32),
    cursor: Point,
    selection: Option<Rect>,
    monitor: &MonitorInfo,
) -> Point {
    let area = monitor.work;
    let margin = scale_for_dpi(GUIDE_MARGIN, monitor.dpi);
    let x = area.x + (area.w - w) / 2;
    let top = Rect::new(x, area.y + margin, w, h);
    let bottom = Rect::new(x, area.bottom() - margin - h, w, h);
    let zone = |r: &Rect| r.inflate(scale_for_dpi(GUIDE_CLEARANCE, monitor.dpi));
    let near_cursor = |r: &Rect| zone(r).contains(cursor);
    let near =
        |r: &Rect| near_cursor(r) || selection.is_some_and(|s| zone(r).intersect(&s).is_some());
    let place = if !near(&top) || (near(&bottom) && !near_cursor(&top)) {
        top
    } else {
        bottom
    };
    Point {
        x: place.x,
        y: place.y,
    }
}

/// 点線。白と黒を交互に塗り、どんな背景でも見えるようにする。
fn draw_dashes(dc: &Dc, client: Rect, dash: i32) {
    dc.fill(client, WHITE);
    let dash = dash.max(1);
    let horizontal = client.w >= client.h;
    let length = client.w.max(client.h);
    let mut at = dash;
    while at < length {
        dc.fill(
            if horizontal {
                Rect::new(at, 0, dash, client.h)
            } else {
                Rect::new(0, at, client.w, dash)
            },
            BLACK,
        );
        at += dash * 2;
    }
}

/// 位置の目印。中心の画素の上下左右に、黒い縁の付いた白い腕を出す。中心は隠さない。
///
/// `gap` は中心から腕の始まりまで、`line` は縁の太さ。
fn draw_mark(dc: &Dc, client: Rect, gap: i32, line: i32) {
    dc.fill(client, TRANSPARENT);
    let center = client.w / 2;
    // 中心の画素に対して対称になるよう、太さは奇数にする。
    let half = line / 2;
    for (inset, half, color) in [(0, half + line, BLACK), (line, half, WHITE)] {
        let length = center - gap + 1 - inset * 2;
        let thick = half * 2 + 1;
        for start in [inset, center + gap + inset] {
            dc.fill(Rect::new(start, center - half, length, thick), color);
            dc.fill(Rect::new(center - half, start, thick, length), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EventReceiver, event_channel};

    const MONITOR: MonitorInfo = MonitorInfo {
        rect: Rect::new(0, 0, 1920, 1080),
        work: Rect::new(0, 0, 1920, 1040),
        primary: true,
        dpi: 96,
    };

    /// 案内は上部中央。カーソルか選んでいる矩形が近づいたら下へ、どちらにもかかるなら
    /// カーソルから離れている方へ移す。
    #[test]
    fn guide_gets_out_of_the_way() {
        let size = (400, 30);
        let at = |x, y, selection| {
            let p = guide_position(size, Point { x, y }, selection, &MONITOR);
            assert_eq!(p.x, 760);
            p.y
        };
        let (top, bottom) = (GUIDE_MARGIN, 1040 - GUIDE_MARGIN - 30);
        assert_eq!(at(960, 600, None), top);
        assert_eq!(at(960, 60, None), bottom);
        assert_eq!(at(300, 60, None), top);
        assert_eq!(at(960, 600, Some(Rect::new(800, 50, 161, 551))), bottom);
        let tall = Some(Rect::new(800, 0, 200, 1080));
        assert_eq!(at(999, 1079, tall), top);
        assert_eq!(at(999, 0, tall), bottom);
        assert_eq!(at(999, 500, tall), top);
    }

    fn channel() -> (Owned, EventSender, EventReceiver) {
        let class = platform::popup_class().expect("クラス");
        let window = platform::create_window(class, &WindowSpec::default(), |_, _| None);
        let window = Owned(window.expect("送り先"));
        let (sender, receiver) = event_channel(window.0.into());
        (window, sender, receiver)
    }

    fn open(events: EventSender) -> Option<RegionPicker> {
        // 仮想マシンでは、画面がないこともある。
        let monitors = platform::monitors();
        if monitors.is_empty() {
            return None;
        }
        let current = Some(Rect::new(300, 400, 220, 48));
        Some(RegionPicker::open(&monitors, current, events).expect("範囲の選択"))
    }

    /// 取り消しは1回だけ送る。捨てると、重ねたウィンドウもすべて消える。
    #[test]
    fn cancel_is_reported_once() {
        let (_target, sender, receiver) = channel();
        let Some(picker) = open(sender) else {
            return;
        };
        let window = picker._input.0;
        assert!(platform::pump_pending());
        assert!(window.is_visible());
        let post = |id| platform::PostTarget::from(window).post(id);
        // 押していない右ボタンを離しても、取り消さない。
        for id in [WM_RBUTTONUP, WM_RBUTTONDOWN] {
            post(id);
        }
        assert!(platform::pump_pending());
        assert!(receiver.next().is_none());
        for id in [WM_RBUTTONUP, WM_CLOSE, WM_DISPLAYCHANGE] {
            post(id);
        }
        assert!(platform::pump_pending());
        assert!(matches!(
            receiver.next(),
            Some(Event::Pick(PickEvent::Cancelled))
        ));
        assert!(receiver.next().is_none());
        // Alt+F4 でも、自分では閉じない(app が捨てる)。
        assert!(window.is_visible());
        drop(picker);
        assert!(window.window_rect().is_err());
    }

    /// 捨てるときにフォーカスを失っても、取り消しは送らない。
    #[test]
    fn dropping_is_not_a_cancel() {
        let (_target, sender, receiver) = channel();
        let Some(picker) = open(sender) else {
            return;
        };
        std::thread::sleep(SETTLE);
        assert!(platform::pump_pending());
        // ほかのアプリが前に出て取り消しになっていたら、その分は除く。
        while receiver.next().is_some() {}
        drop(picker);
        assert!(receiver.next().is_none());
    }

    /// 開いた直後のクリックは、開くボタンをダブルクリックした2回目かもしれないので、何も選ばない。
    /// そのあとのクリックでは、クリックしたウィンドウを送る。
    #[test]
    fn click_right_after_opening_is_ignored() {
        let class = platform::WindowClass::register("Monitoaster.Test.Picker");
        let monitors = platform::monitors();
        let corner = monitors
            .iter()
            .fold(Rect::default(), |all, m| all.union(&m.rect));
        let spec = WindowSpec {
            style: WS_POPUP,
            x: corner.x,
            y: corner.y,
            width: 300,
            height: 200,
            ..Default::default()
        };
        let under = platform::create_window(class.expect("登録"), &spec, |_, _| None);
        let under = Owned(under.expect("作成"));
        platform::play_other_app(under.0);
        under.0.show_no_activate();
        let (_target, sender, receiver) = channel();
        let Some(picker) = open(sender) else {
            return;
        };
        let input = picker._input.0;
        // 画面の左上の角をクリックする。
        let click = || {
            platform::send_for_test(input, WM_LBUTTONDOWN, 0);
            platform::send_for_test(input, WM_LBUTTONUP, 0);
        };
        click();
        assert!(receiver.next().is_none());
        std::thread::sleep(Duration::from_millis(platform::double_click_ms().into()));
        click();
        let Some(Event::Pick(PickEvent::Picked { region, window })) = receiver.next() else {
            panic!("選べない");
        };
        assert_eq!(region, under.0.window_rect().expect("矩形"));
        assert!(window.is_some());
    }

    /// モニターがなければ、開かずにエラーを返す。
    #[test]
    fn no_monitor_is_an_error() {
        let (_target, sender, _receiver) = channel();
        assert!(RegionPicker::open(&[], None, sender).is_err());
    }

    /// 開いて閉じてを繰り返しても、OS の資源が増えない。
    #[test]
    fn picker_does_not_leak() {
        let (_target, sender, _receiver) = channel();
        platform::assert_no_leak(|| {
            let picker = open(sender.clone());
            assert!(platform::pump_pending());
            drop(picker);
        });
    }
}

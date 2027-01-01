//! 通知のバナー。画面の上に、起きたことと時刻、次の操作のボタンを出す。通知のたびに app が作る。
//!
//! クリックは受け取るが、作業を妨げないよう、フォーカスは奪わない。エフェクトの描画の初期化に失敗する
//! 環境でも出せるよう、GDI で描く。
//!
//! [`BannerState`] がウィンドウの処理、[`Fit`] がモニターに合わせた寸法、[`Motion`] が出てから消えるまでの
//! 進み方。長さは 96 DPI での値で、見た目で決めた。

#![forbid(unsafe_code)]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::{
    MA_NOACTIVATE, WDA_EXCLUDEFROMCAPTURE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_TIMER,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use super::frame::Owned;
use super::parts::controls::{self, Button, Weight};
use super::parts::glyph::{Glyph, draw_tone_mark};
use super::parts::theme::{Style, mix};
use crate::event::{BannerEvent, Event, EventSender};
use crate::face::{Primary, Tone};
use crate::platform::{self, Align, Dc, Look, Message, Result, Window, WindowId, WindowSpec};
use crate::text::label;
use crate::types::{MonitorInfo, Point, Rect};

/// 作業領域の上端からの距離。
const TOP: i32 = 36;

/// 上から滑り込む距離。上にある別のモニターにはみ出さないよう、[`TOP`] より短くする。
const SLIDE: i32 = 28;

/// 高さ。
const HEIGHT: i32 = 134;

/// 左の帯の幅。
const BAR: i32 = 6;

/// 通知の印(星)の場所と大きさ。
const STAR: Rect = Rect::new(22, 17, 30, 30);

/// 文字の左端と、右の余白。1行目と2行目の、上端と高さの組。
const TEXT_X: i32 = 64;
const PAD_RIGHT: i32 = 20;
const TITLE_ROW: (i32, i32) = (16, 30);
const DETAIL_ROW: (i32, i32) = (46, 22);

/// 文字が短くても、これより細くしない。
const MIN_WIDTH: i32 = 400;

/// モニターの幅に対する、幅の上限(%)。
const MAX_WIDTH_PERCENT: i32 = 60;

/// ボタンの上端と高さ、左のボタンと「閉じる」の幅、間、右の余白。
const BUTTON_Y: i32 = 82;
const BUTTON_H: i32 = 36;
const PRIMARY_W: i32 = 160;
const CLOSE_W: i32 = 96;
const BUTTON_GAP: i32 = 8;
const BUTTON_RIGHT: i32 = 16;

/// カーソルが載っているときに、地に混ぜる文字の色の割合(%)。
const HOT_PERCENT: i32 = 3;

/// 滑り込む動きと、消える動きにかける時間。
const SLIDE_MS: u64 = 150;

/// 消え始めるまでの時間。何から数えるかは [`Stay`] で変わる。
const SHOW_MS: u64 = 7_000;

/// カーソルが離れてから消えるまでの、短くてもこれだけは残す時間。
const LINGER_MS: u64 = 2_000;

/// 利用者が操作したかを見る間隔。
const INPUT_CHECK_MS: u64 = 500;

/// 動いている間の、コマの間隔。SetTimer の下限。
const FRAME_MS: u64 = 10;

/// 動きと自動消去のタイマー。
const TIMER_ID: usize = 1;

/// いつまで残すか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stay {
    /// 出してから7秒で消える(「通知をテスト」)。
    Briefly,
    /// 利用者がキーボードかマウスを操作してから、7秒で消える。席を外していても、戻るまで残る。
    UntilSeen,
    /// 閉じるまで残る(30秒ごとに繰り返して通知するとき)。
    UntilClosed,
}

/// バナーの中身。
#[derive(Clone, Debug, PartialEq)]
pub struct BannerContent {
    /// 1行目(起きたこと)。
    pub title: String,
    /// 2行目(時刻など)。
    pub detail: String,
    /// 左のボタン。なければ「閉じる」だけ。
    pub primary: Option<Primary>,
    /// いつまで残すか。
    pub stay: Stay,
    /// 画面共有や録画に写さないか。
    pub hide_from_capture: bool,
}

/// 表示中のバナー。捨てると消える。
///
/// 押されると [`crate::event::Event::Banner`] を1回だけ送る(自分では閉じない。app が捨てる)。
/// 時間が過ぎたときは、自分で隠れて [`BannerEvent::Gone`] を送る。
#[derive(Debug)]
pub struct Banner {
    window: Owned,
    presence: Rc<Presence>,
}

/// 利用者が画面の前にいるか。app が書き、ウィンドウの処理が読む。
#[derive(Debug, Default)]
struct Presence {
    away: Cell<bool>,
    /// 前に見てから、離席したことがある。消えるまでの時間を数え始めていても、次の操作を待ち直す。
    went_away: Cell<bool>,
}

impl Banner {
    /// `monitor` の上部中央に、滑り込ませて出す。
    pub fn show(
        monitor: &MonitorInfo,
        content: BannerContent,
        events: EventSender,
    ) -> Result<Self> {
        let fit = Fit::new(monitor, &content)?;
        let rect = fit.layout.window;
        let hide_from_capture = content.hide_from_capture;
        // 画面を読み上げるソフトのために、文言をウィンドウの名前にもする。
        let title = content.title.clone();
        let presence = Rc::<Presence>::default();
        let mut state = BannerState {
            presence: Rc::clone(&presence),
            start: Instant::now(),
            motion: Motion::new(content.stay),
            last_input: platform::last_input(),
            fit,
            content,
            events,
            hot: None,
            pressed: None,
            sent: false,
        };
        let window = platform::create_window(
            platform::popup_class()?,
            &WindowSpec {
                ex_style: WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                style: WS_POPUP,
                title: &title,
                x: rect.x,
                y: rect.y,
                width: rect.w,
                height: rect.h,
                parent: None,
            },
            move |window, message| state.on_message(window, &message),
        )?;
        let window = Owned(window);
        if hide_from_capture {
            // 古い Windows では、中身のない四角として写る。使うのに困らない。
            let _ = window.0.set_display_affinity(WDA_EXCLUDEFROMCAPTURE);
        }
        platform::round_corners(window.0);
        window.0.set_layered_alpha(0)?;
        // 最初のコマから先は、ウィンドウの処理が進める。
        window.0.set_timer(TIMER_ID, FRAME_MS as u32)?;
        window.0.show_no_activate();
        Ok(Self { window, presence })
    }

    /// 離席した(画面のロックなど)か、戻ったかを伝える。離席中の操作(暗証番号の入力など)では、
    /// バナーを見たことにしない。
    pub fn set_away(&self, away: bool) {
        self.presence.away.set(away);
        if away {
            self.presence.went_away.set(true);
            if self.window.0.is_visible() {
                // 次のタイマーは、消え始める時刻まで届かないことがある。待たずに見直させる。
                let _ = self.window.0.set_timer(TIMER_ID, FRAME_MS as u32);
            }
        }
    }

    /// エフェクトをバナーの後ろに出すための ID。もう隠れていれば `None`(隠れたバナーの後ろに出すと、
    /// あとから前に出たほかのウィンドウの下に入ってしまう)。
    pub fn id(&self) -> Option<WindowId> {
        self.window.0.is_visible().then(|| self.window.0.id())
    }
}

/// ウィンドウの処理が持つ状態。
struct BannerState {
    presence: Rc<Presence>,
    start: Instant,
    motion: Motion,
    /// 最後に見た、利用者の操作の時刻。
    last_input: Option<u32>,
    fit: Fit,
    content: BannerContent,
    events: EventSender,
    /// カーソルの下の所と、左ボタンを押した所。
    hot: Option<Spot>,
    pressed: Option<Spot>,
    /// 押されたことを、もう送った。
    sent: bool,
}

/// 押せる所。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    /// ボタンでない所。メインウィンドウを開く。
    Body,
    Primary,
    Close,
}

impl BannerState {
    fn on_message(&mut self, window: Window, message: &Message) -> Option<isize> {
        match message.id() {
            WM_PAINT => {
                platform::paint(window, |dc, client| self.draw(dc, client));
                Some(0)
            }
            WM_ERASEBKGND => Some(1),
            WM_TIMER => {
                self.advance(window);
                Some(0)
            }
            WM_MOUSEACTIVATE => Some(MA_NOACTIVATE as isize),
            WM_SETCURSOR => {
                platform::set_hand_cursor();
                Some(1)
            }
            WM_MOUSEMOVE => {
                if !self.motion.hovered {
                    platform::notify_mouse_leave(window);
                }
                self.point_at(window, Some(self.spot(message.mouse_pos())));
                Some(0)
            }
            WM_MOUSELEAVE => {
                self.pressed = None;
                self.point_at(window, None);
                Some(0)
            }
            WM_LBUTTONDOWN => {
                self.pressed = Some(self.spot(message.mouse_pos()));
                window.invalidate();
                Some(0)
            }
            // 押したときに閉じると、離したことだけが下のウィンドウに届いてしまう。
            WM_LBUTTONUP => {
                let spot = self.spot(message.mouse_pos());
                if self.pressed.take() == Some(spot) {
                    self.report(spot);
                }
                window.invalidate();
                Some(0)
            }
            WM_DISPLAYCHANGE => {
                self.follow_display(window);
                Some(0)
            }
            // 大きさは出すモニターの DPI で決めてある。OS の提案では変えない。
            WM_DPICHANGED => Some(0),
            _ => None,
        }
    }

    fn spot(&self, at: Point) -> Spot {
        let layout = &self.fit.layout;
        if layout.close.contains(at) {
            Spot::Close
        } else if layout.primary.contains(at) && self.content.primary.is_some() {
            Spot::Primary
        } else {
            Spot::Body
        }
    }

    fn report(&mut self, spot: Spot) {
        if self.sent {
            return;
        }
        self.sent = true;
        let event = match (spot, self.content.primary) {
            (Spot::Primary, Some(primary)) => BannerEvent::Primary(primary),
            (Spot::Close | Spot::Primary, _) => BannerEvent::Close,
            (Spot::Body, _) => BannerEvent::Open,
        };
        self.events.send(Event::Banner(event));
    }

    fn now(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// カーソルの下の所が変わったときの処理。`None` なら、外に出た。
    fn point_at(&mut self, window: Window, spot: Option<Spot>) {
        if self.hot == spot {
            return;
        }
        self.hot = spot;
        window.invalidate();
        if self.motion.hovered != spot.is_some() {
            self.motion.set_hovered(self.now(), spot.is_some());
            self.advance(window);
        }
    }

    /// 今の時刻の位置と濃さにし、次に動く時刻を予約する。
    fn advance(&mut self, window: Window) {
        let now = self.now();
        let input = platform::last_input();
        if self.presence.went_away.replace(false) || self.presence.away.get() {
            self.last_input = input;
            self.motion.wait_again(now);
        }
        if self.last_input != input && now >= SLIDE_MS {
            self.last_input = input;
            self.motion.seen(now);
        }
        let visible = self.motion.visibility(now);
        let hidden = self.fit.slide as f32 * (1.0 - visible);
        // 失敗しても(ディスプレイの切り替え中など)、次のコマで追い付く。
        let _ = window.move_to(self.fit.layout.window.offset(0, -hidden.round() as i32));
        let _ = window.set_layered_alpha((visible * 255.0).round() as u8);
        match self.motion.next_change(now) {
            Next::After(ms) => {
                let _ = window.set_timer(TIMER_ID, u32::try_from(ms).unwrap_or(u32::MAX));
            }
            Next::Never => {
                let _ = window.kill_timer(TIMER_ID);
            }
            Next::Gone => {
                let _ = window.kill_timer(TIMER_ID);
                window.hide();
                self.events.send(Event::Banner(BannerEvent::Gone));
            }
        }
    }

    /// 出したまま画面の構成が変わったとき(モニターの電源、リモートデスクトップの再接続など)に、
    /// 画面の外に取り残されないよう置き直す。
    fn follow_display(&mut self, window: Window) {
        let monitors = platform::monitors();
        let monitor = MonitorInfo::at(&monitors, self.fit.layout.window.center());
        if let Some(fit) = monitor.and_then(|m| Fit::new(m, &self.content).ok()) {
            self.fit = fit;
            window.invalidate();
            self.advance(window);
        }
    }

    fn draw(&self, dc: &mut Dc, client: Rect) {
        let (style, layout) = (&self.fit.style, &self.fit.layout);
        let theme = &style.theme;
        let hot = self.hot == Some(Spot::Body) && !theme.plain;
        let back = mix(theme.card, theme.text, if hot { HOT_PERCENT } else { 0 });
        dc.fill(client, back);
        // 白い画面の上でも輪郭が分かるように。
        dc.frame(client, style.px(1).max(1), theme.edge);
        dc.fill(layout.bar, theme.gold);
        let star = layout.star;
        let middle = (
            star.x as f32 + star.w as f32 / 2.0,
            star.y as f32 + star.h as f32 / 2.0,
        );
        dc.shapes(|p| draw_tone_mark(p, Tone::Notified, middle, star.w as f32, theme));
        let (title, detail) = (&self.content.title, &self.content.detail);
        dc.text(title, layout.title, &style.title, theme.text, Align::Left);
        dc.text(detail, layout.detail, &style.base, theme.muted, Align::Left);

        let look = |spot| Look {
            enabled: true,
            hot: self.hot == Some(spot),
            pressed: self.pressed == Some(spot) && self.hot == Some(spot),
            focus: false,
        };
        if let Some(primary) = self.content.primary {
            let button = Button {
                glyph: Some(Glyph::of_primary(primary)),
                text: primary.text(),
                weight: Weight::Outline,
                alarm: false,
            };
            let look = look(Spot::Primary);
            controls::button(dc, layout.primary, style, &button, back, look);
        }
        let button = Button {
            glyph: None,
            text: label::CLOSE,
            weight: Weight::Filled,
            alarm: false,
        };
        controls::button(dc, layout.close, style, &button, back, look(Spot::Close));
    }
}

/// モニターに合わせた、文字の大きさと置き方。
struct Fit {
    style: Style,
    layout: Layout,
    /// 滑り込む距離。
    slide: i32,
}

impl Fit {
    fn new(monitor: &MonitorInfo, content: &BannerContent) -> Result<Self> {
        let style = Style::new(monitor.dpi, (MIN_WIDTH, HEIGHT), monitor.work)?;
        let widest = style
            .title
            .measure(&content.title)
            .0
            .max(style.base.measure(&content.detail).0);
        Ok(Self {
            layout: Layout::new(monitor, &style, widest),
            slide: style.px(SLIDE),
            style,
        })
    }
}

/// 置き方。ウィンドウは画面座標、中身はクライアント座標。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    window: Rect,
    bar: Rect,
    star: Rect,
    title: Rect,
    detail: Rect,
    primary: Rect,
    close: Rect,
}

impl Layout {
    /// `widest` は、長い方の文の幅。
    fn new(monitor: &MonitorInfo, style: &Style, widest: i32) -> Self {
        let px = |n| style.px(n);
        let (left, right) = (px(TEXT_X), px(PAD_RIGHT));
        let max = monitor.rect.w / 100 * MAX_WIDTH_PERCENT;
        let width = widest
            .saturating_add(left + right)
            .min(max)
            .max(px(MIN_WIDTH));
        // 上限を超えた文字は、幅に収まるところまで描いて「…」にする([`Dc::text`])。
        let text = |(y, h)| Rect::new(left, px(y), width - left - right, px(h));
        let button = |right: i32, w| Rect::new(right - px(w), px(BUTTON_Y), px(w), px(BUTTON_H));
        let close = button(width - px(BUTTON_RIGHT), CLOSE_W);
        let work = monitor.work;
        Self {
            window: Rect::new(
                work.x + (work.w - width) / 2,
                work.y + px(TOP),
                width,
                px(HEIGHT),
            ),
            bar: Rect::new(0, 0, px(BAR), px(HEIGHT)),
            star: style.rect(STAR),
            title: text(TITLE_ROW),
            detail: text(DETAIL_ROW),
            primary: button(close.x - px(BUTTON_GAP), PRIMARY_W),
            close,
        }
    }
}

/// 出てから消えるまでの進み方。時刻は、出し始めてからのミリ秒。
#[derive(Clone, Copy, Debug)]
struct Motion {
    countdown: Countdown,
    /// [`Stay::UntilSeen`] のバナー。離席したら、次の操作を待ち直す。
    until_seen: bool,
    /// カーソルが載っている。
    hovered: bool,
}

/// 消えるまでの数え方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Countdown {
    /// 利用者の操作を待っている。操作したら数え始める。
    AwaitInput,
    /// この時刻に消え始める。過ぎていれば、消えるところ。
    LeaveAt(u64),
    /// カーソルが載っているので止めている。離れたら、残りの `rest` ミリ秒から続ける。
    Held { rest: u64 },
    /// 閉じるまで消えない。
    Never,
}

/// 次にいつ動かすか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// このミリ秒後。
    After(u64),
    /// カーソルの出入りがあるまで動かない。
    Never,
    /// 消え終わった。
    Gone,
}

impl Motion {
    fn new(stay: Stay) -> Self {
        Self {
            countdown: match stay {
                Stay::Briefly => Countdown::LeaveAt(SHOW_MS),
                Stay::UntilSeen => Countdown::AwaitInput,
                Stay::UntilClosed => Countdown::Never,
            },
            until_seen: stay == Stay::UntilSeen,
            hovered: false,
        }
    }

    /// もう消え始めているか。ここからは、操作してもカーソルを載せても、そのまま消す。
    fn is_leaving(&self, now: u64) -> bool {
        matches!(self.countdown, Countdown::LeaveAt(at) if at <= now)
    }

    /// 利用者が操作した。画面の前にいるので、ここから7秒で消す。
    fn seen(&mut self, now: u64) {
        if self.countdown == Countdown::AwaitInput {
            self.countdown = if self.hovered {
                Countdown::Held { rest: SHOW_MS }
            } else {
                Countdown::LeaveAt(now.saturating_add(SHOW_MS))
            };
        }
    }

    /// 利用者が離席した。次の操作を初めから待つ。
    fn wait_again(&mut self, now: u64) {
        if self.until_seen && !self.is_leaving(now) {
            self.countdown = Countdown::AwaitInput;
        }
    }

    /// カーソルが載ったか、離れた。載っている間は、消えるまでの時間を止める。
    fn set_hovered(&mut self, now: u64, hovered: bool) {
        self.hovered = hovered;
        self.countdown = match self.countdown {
            Countdown::LeaveAt(at) if hovered && now < at => Countdown::Held { rest: at - now },
            Countdown::Held { rest } if !hovered => {
                Countdown::LeaveAt(now.saturating_add(rest.max(LINGER_MS)))
            }
            other => other,
        };
    }

    /// どれだけ見えているか。0 で隠れ、1 で出きっている。
    fn visibility(&self, now: u64) -> f32 {
        let progress = |from: u64| (now.saturating_sub(from) as f32 / SLIDE_MS as f32).min(1.0);
        // 出るときは減速し、消えるときは加速する。
        let entered = 1.0 - (1.0 - progress(0)).powi(3);
        let left = match self.countdown {
            Countdown::LeaveAt(at) => progress(at).powi(2),
            _ => 0.0,
        };
        entered * (1.0 - left)
    }

    fn next_change(&self, now: u64) -> Next {
        if now < SLIDE_MS {
            return Next::After(FRAME_MS);
        }
        match self.countdown {
            Countdown::AwaitInput => Next::After(INPUT_CHECK_MS),
            Countdown::Held { .. } | Countdown::Never => Next::Never,
            Countdown::LeaveAt(at) if now < at => Next::After(at - now),
            Countdown::LeaveAt(at) if now - at < SLIDE_MS => Next::After(FRAME_MS),
            Countdown::LeaveAt(_) => Next::Gone,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::event::{EventReceiver, event_channel};

    fn monitor(width: i32, dpi: u32) -> MonitorInfo {
        MonitorInfo {
            rect: Rect::new(-width, 0, width, 1080),
            work: Rect::new(-width, 40, width, 1040),
            primary: false,
            dpi,
        }
    }

    /// 0.15秒で出きり、7秒で消え始める。閉じるまで残すものは、消えない。
    #[test]
    fn slides_in_then_leaves_after_seven_seconds() {
        let motion = Motion::new(Stay::Briefly);
        assert_eq!(motion.visibility(0), 0.0);
        assert!(motion.visibility(75) > 0.5);
        assert_eq!(motion.visibility(150), 1.0);
        assert_eq!(motion.next_change(149), Next::After(FRAME_MS));
        assert_eq!(motion.next_change(150), Next::After(6_850));
        assert_eq!(motion.visibility(7_000), 1.0);
        assert_eq!(motion.next_change(7_000), Next::After(FRAME_MS));
        assert!(motion.visibility(7_075) < 1.0);
        assert_eq!(motion.visibility(7_150), 0.0);
        assert_eq!(motion.next_change(7_150), Next::Gone);

        let mut kept = Motion::new(Stay::UntilClosed);
        kept.seen(1_000);
        assert_eq!(kept.next_change(150), Next::Never);
        assert_eq!(kept.visibility(u64::MAX), 1.0);
    }

    /// 席を外している間は残り、操作してから7秒で消える。続けて操作しても延びない。
    #[test]
    fn waits_for_the_user_before_leaving() {
        let mut motion = Motion::new(Stay::UntilSeen);
        assert_eq!(motion.next_change(3_600_000), Next::After(INPUT_CHECK_MS));
        assert_eq!(motion.visibility(3_600_000), 1.0);
        motion.seen(3_600_000);
        motion.seen(3_601_000);
        assert_eq!(motion.next_change(3_600_000), Next::After(SHOW_MS));
        assert_eq!(motion.next_change(3_607_150), Next::Gone);

        // カーソルを載せて操作したのなら、離れてから数える。
        let mut motion = Motion::new(Stay::UntilSeen);
        motion.set_hovered(5_000, true);
        motion.seen(5_000);
        assert_eq!(motion.next_change(60_000), Next::Never);
        motion.set_hovered(60_000, false);
        assert_eq!(motion.next_change(60_000), Next::After(SHOW_MS));
    }

    /// 離席している間の操作は数えず、戻ってからの最初の操作から7秒を数え直す。
    #[test]
    fn leaving_the_desk_restarts_the_wait() {
        let mut motion = Motion::new(Stay::UntilSeen);
        motion.seen(1_000);
        motion.wait_again(5_000);
        assert_eq!(motion.next_change(60_000), Next::After(INPUT_CHECK_MS));
        motion.seen(90_000);
        assert_eq!(motion.next_change(90_000), Next::After(SHOW_MS));
        // もう消え始めていたら、そのまま消える。
        motion.wait_again(97_050);
        assert_eq!(motion.next_change(97_200), Next::Gone);
        // 操作を待たないものには関係ない。
        let mut test = Motion::new(Stay::Briefly);
        test.wait_again(1_000);
        assert_eq!(test.next_change(1_000), Next::After(6_000));
    }

    /// カーソルを載せている間は消えず、離れたら残り時間から続ける。残りが短ければ少し延ばす。
    #[test]
    fn hovering_stops_the_countdown() {
        let mut motion = Motion::new(Stay::Briefly);
        motion.set_hovered(1_000, true);
        assert_eq!(motion.next_change(60_000), Next::Never);
        motion.set_hovered(60_000, false);
        assert_eq!(motion.next_change(60_000), Next::After(6_000));

        motion.set_hovered(65_900, true);
        motion.set_hovered(70_000, false);
        assert_eq!(motion.next_change(70_000), Next::After(LINGER_MS));

        // 消え始めたら、載せても止まらない。
        motion.set_hovered(72_010, true);
        assert_eq!(motion.next_change(72_200), Next::Gone);

        // 閉じるまで残すものは、離れても消えない。
        let mut kept = Motion::new(Stay::UntilClosed);
        kept.set_hovered(1_000, true);
        kept.set_hovered(2_000, false);
        assert_eq!(kept.next_change(2_000), Next::Never);
    }

    /// 作業領域の上部中央に、上から 36px(DPI に合わせる)空けて置く。中身は重ならず、幅の中に収まる。
    /// 幅は、長い文でもモニターの幅の 60% まで。
    #[test]
    fn layout_is_centered_at_the_top_of_the_work_area() {
        for dpi in [96, 120, 144, 192] {
            let m = monitor(1920, dpi);
            let style = Style::new(dpi, (MIN_WIDTH, HEIGHT), m.work).expect("フォント");
            for widest in [10, style.px(420), 50_000] {
                let l = Layout::new(&m, &style, widest);
                assert_eq!(l.window.y, 40 + style.px(36));
                let off = l.window.center().x - m.work.center().x;
                assert!(off.abs() <= 1, "{dpi} {off}");
                let limit = (1920 * 60 / 100).max(style.px(MIN_WIDTH));
                assert!(l.window.w <= limit, "{dpi} {}", l.window.w);
                assert!(l.title.w >= widest.min(l.window.w - style.px(84)));
                let parts = [l.bar, l.star, l.title, l.detail, l.primary, l.close];
                let client = Rect::new(0, 0, l.window.w, l.window.h);
                for (i, part) in parts.iter().enumerate() {
                    assert!(part.is_on_screen(&[client]), "{dpi} {part:?}");
                    for other in &parts[..i] {
                        assert_eq!(part.intersect(other), None, "{dpi}");
                    }
                }
            }
        }
    }

    /// 出来事の送り先。
    fn channel() -> (Owned, EventSender, EventReceiver) {
        let class = platform::popup_class().expect("クラス");
        let window = platform::create_window(class, &WindowSpec::default(), |_, _| None);
        let window = Owned(window.expect("送り先"));
        let (sender, receiver) = event_channel(window.0.into());
        (window, sender, receiver)
    }

    fn show(events: EventSender) -> Banner {
        let content = BannerContent {
            title: "画面が変化しました".into(),
            detail: "14:32:10 (監視時間 12分34秒)".into(),
            primary: Some(Primary::Again),
            stay: Stay::UntilClosed,
            hide_from_capture: true,
        };
        let monitor = MonitorInfo {
            rect: Rect::new(0, 0, 1024, 768),
            work: Rect::new(0, 0, 1024, 768),
            primary: true,
            dpi: 96,
        };
        Banner::show(&monitor, content, events).expect("バナー")
    }

    /// フォーカスを奪わずに出て、クリックを1回だけ送る。
    #[test]
    fn click_is_reported_once_and_focus_is_kept() {
        let (_target, sender, receiver) = channel();
        let banner = show(sender);
        let window = banner.window.0;
        assert!(window.is_visible());
        assert_ne!(platform::foreground_window(), Some(window.id()));

        let post = |id| platform::PostTarget::from(window).post(id);
        // 押していないのに離したことだけが届いても、クリックにしない。
        post(WM_LBUTTONUP);
        assert!(platform::pump_pending());
        assert!(receiver.next().is_none());
        for id in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDOWN, WM_LBUTTONUP] {
            post(id);
        }
        assert!(platform::pump_pending());
        assert!(matches!(
            receiver.next(),
            Some(Event::Banner(BannerEvent::Open))
        ));
        assert!(receiver.next().is_none());
        assert_ne!(platform::foreground_window(), Some(window.id()));
        drop(banner);
        assert!(window.window_rect().is_err());
    }

    /// 離席したことは、次のタイマーを待たずに反映する。消えるまでの時間を数えている間や、閉じるまで残すときは、次の
    /// タイマーがずっと先か、ない。
    #[test]
    fn leaving_the_desk_is_noticed_at_once() {
        let (_target, sender, _receiver) = channel();
        let banner = show(sender);
        let run = |for_ms| {
            let end = Instant::now() + Duration::from_millis(for_ms);
            while Instant::now() < end {
                platform::pump_pending();
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // 出きったので、タイマーは止まっている。
        run(SLIDE_MS + 300);
        banner.set_away(true);
        assert!(banner.presence.went_away.get());
        run(300);
        assert!(!banner.presence.went_away.get());
    }

    /// 出して消してを繰り返しても、OS の資源が増えない。
    #[test]
    fn banner_does_not_leak() {
        let (_target, sender, _receiver) = channel();
        platform::assert_no_leak(|| {
            let banner = show(sender.clone());
            assert!(platform::pump_pending());
            drop(banner);
        });
    }
}

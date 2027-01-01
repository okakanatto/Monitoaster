//! watch の単体試験。

#![forbid(unsafe_code)]

use super::*;
use crate::detect::Params;
use crate::event::{EventReceiver, event_channel};
use crate::graph::BarKind;
use crate::health::Trouble;
use crate::platform::{
    Window, WindowClass, WindowSpec, create_window, paint_solid, place_behind, play_other_app,
    pump_pending,
};
use crate::types::{Rgb, Trigger};
use windows::Win32::UI::WindowsAndMessaging::{
    SW_RESTORE, SW_SHOWMINNOACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_PAINT, WS_CHILD,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

/// 確認の時刻は一定の間隔で進み、遅れたときにまとめて取り返さない。
#[test]
fn next_time_keeps_pace_without_bursts() {
    assert_eq!(next_time(1_000, 500, 1_003), 1_500);
    assert_eq!(next_time(1_000, 500, 1_500), 2_000);
    assert_eq!(next_time(1_000, 500, 9_000), 9_500);
    assert_eq!(next_time(u64::MAX, 500, 0), u64::MAX);
}

/// 時間のかかる確認は、その20倍の間隔を空ける。上限は1秒。
#[test]
fn slow_checks_are_spread_out() {
    assert_eq!(rest_for(Duration::from_micros(900)), 18);
    assert_eq!(rest_for(Duration::from_millis(30)), 600);
    assert_eq!(rest_for(Duration::from_millis(51)), 1_000);
    assert_eq!(rest_for(Duration::MAX), 1_000);
}

/// 隠れている所は、絵の座標では、少しでもかかる画素まで含める。
#[test]
fn rects_are_scaled_outward() {
    let rect = Rect::new(3, 4, 6, 5);
    assert_eq!(in_image(&rect, 1), rect);
    assert_eq!(in_image(&rect, 2), Rect::new(1, 2, 4, 3));
}

/// 監視するウィンドウの色。
const PLAIN: Rgb = Rgb::new(0xff, 0xff, 0xff);

/// 中身が変わったことにするための、違う色。
const OTHER: Rgb = Rgb::new(0x00, 0x78, 0xd7);

/// 本物のウィンドウを、本物のワーカーで監視する試験の道具。
struct Scene {
    watcher: Watcher,
    /// 今の監視の番号。監視していなければ `None`。
    generation: Option<u64>,
    /// 監視している範囲。ウィンドウを追って動いたら、app と同じく、報告に合わせて書き替える。
    region: Rect,
    events: EventReceiver,
    class: WindowClass,
    started: Instant,
    /// 届いた出来事のすべて。落ちたときに、何が起きていたかを見せる。
    log: Vec<String>,
}

impl Scene {
    fn new(name: &str) -> Self {
        let class = WindowClass::register(&format!("Monitoaster.Test.{name}")).expect("登録");
        let hub = create_window(class, &WindowSpec::default(), |_, _| None).expect("宛先");
        let (sender, events) = event_channel(hub.into());
        Self {
            watcher: Watcher::spawn(sender).expect("スレッド"),
            generation: None,
            region: Rect::default(),
            events,
            class,
            started: Instant::now(),
            log: Vec::new(),
        }
    }

    /// 監視を始める。
    fn begin(
        &mut self,
        target: Target,
        renewal: Option<Renewal>,
        picked: Option<TargetWindow>,
    ) -> u64 {
        self.region = target.region;
        let generation = self.watcher.begin(target, 0, renewal, picked);
        self.generation = Some(generation);
        generation
    }

    /// 監視を終える。
    fn end(&mut self) {
        self.watcher.end();
        self.generation = None;
    }

    /// 前の監視から遅れて届いたものか。app と同じく、捨てる。
    fn is_late(&self, event: &WatchEvent) -> bool {
        match event {
            WatchEvent::Report { generation, .. } => Some(*generation) != self.generation,
            WatchEvent::Sample(s) => s.generation.is_some() && s.generation != self.generation,
        }
    }

    /// `color` で塗ったウィンドウを出す。`parent` があれば、その子ウィンドウにする。なければ、試験と関係のない
    /// ウィンドウに隠れないように、常に手前に出す。
    fn open(&self, color: Rgb, rect: Rect, parent: Option<Window>) -> Window {
        let (ex_style, style) = match parent {
            Some(_) => (WINDOW_EX_STYLE::default(), WS_CHILD | WS_VISIBLE),
            None => (WS_EX_TOOLWINDOW | WS_EX_TOPMOST, WS_POPUP),
        };
        self.create(color, rect, parent, (ex_style, style))
    }

    /// ツールウィンドウではない、`color` で塗ったふつうのアプリのウィンドウを出す。
    fn open_app(&self, color: Rgb, rect: Rect) -> Window {
        self.create(color, rect, None, (WS_EX_TOPMOST, WS_POPUP))
    }

    fn create(
        &self,
        color: Rgb,
        rect: Rect,
        parent: Option<Window>,
        (ex_style, style): (WINDOW_EX_STYLE, WINDOW_STYLE),
    ) -> Window {
        let spec = WindowSpec {
            ex_style,
            style,
            x: rect.x,
            y: rect.y,
            width: rect.w,
            height: rect.h,
            parent,
            ..Default::default()
        };
        let window = create_window(self.class, &spec, move |window, message| {
            (message.id() == WM_PAINT).then(|| {
                paint_solid(window, color);
                0
            })
        })
        .expect("作成");
        play_other_app(window);
        window.show_no_activate();
        window.update_now();
        wait_until_shown(window, color);
        window
    }

    /// 条件に合う出来事が来るまで待つ。`for_ms` たっても来なければ `None`。問題が解消したら、app の代わりに
    /// 判定を続けさせる。
    fn wait(
        &mut self,
        for_ms: u64,
        mut wanted: impl FnMut(&WatchEvent) -> bool,
    ) -> Option<WatchEvent> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(for_ms) {
            pump_pending();
            while let Some(event) = self.events.next() {
                let Event::Watch(event) = event else {
                    continue;
                };
                if self.is_late(&event) {
                    continue;
                }
                let at = self.started.elapsed().as_millis();
                self.log.push(format!("{at} ミリ秒: {event:?}"));
                if is_recovery(&event) {
                    self.watcher.proceed();
                }
                if let Some(region) = new_region(&event) {
                    self.region = region;
                }
                if wanted(&event) {
                    return Some(event);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// 条件に合う出来事が来るのを待つ。来なければ落とす。
    #[track_caller]
    fn expect_event(&mut self, for_ms: u64, wanted: impl FnMut(&WatchEvent) -> bool) -> WatchEvent {
        let now = self.started.elapsed().as_millis();
        let event = self.wait(for_ms, wanted);
        event.unwrap_or_else(|| panic!("{now} ミリ秒から待っても来ない: {:#?}", self.log))
    }

    /// 何も来ないことを確かめる。
    #[track_caller]
    fn expect_silence(&mut self, for_ms: u64) {
        let event = self.wait(for_ms, |_| true);
        assert!(event.is_none(), "来ないはずのもの: {:#?}", self.log);
    }

    fn sample(&mut self, for_ms: u64) -> Option<Sample> {
        match self.wait(for_ms, |e| matches!(e, WatchEvent::Sample(_)))? {
            WatchEvent::Sample(sample) => Some(*sample),
            _ => None,
        }
    }
}

/// `color` で塗ったウィンドウが、画面に映るまで待つ。すぐに監視を始めると、まだ映っていない画面が基準になり、
/// 映ったことが変化になる。
fn wait_until_shown(window: Window, color: Rgb) {
    let Rect { x, y, w, h } = window.window_rect().expect("位置");
    let mut screen = ScreenCapture::new(w, h).expect("取り込み先");
    for _ in 0..600 {
        // 描き直しを頼まれていれば、応える。
        pump_pending();
        let pixels = screen.capture(x, y).expect("取り込み");
        let is_shown = |pixel: &[u8; 4]| pixel[..3] == [color.b, color.g, color.r];
        if pixels.as_chunks().0.iter().all(is_shown) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("3秒たっても映らない");
}

fn change(region: Rect) -> Target {
    Target {
        region,
        params: Params {
            trigger: Trigger::Change,
            tolerance: 24,
            area_ratio: 0.03,
            full_pixels: 10_000,
            hold_ms: 400,
            color: [0; 3],
            tint: None,
        },
        fixed: false,
    }
}

/// 監視していないときの絵は、見せ始めたとき、範囲が変わったとき、頼んだときに1回ずつ。繰り返さない。
#[test]
fn idle_picture_is_taken_once() {
    let mut s = Scene::new("Idle");
    let region = Rect::new(1_210, 50, 100, 60);
    s.watcher.retarget(Some(change(region)));
    assert!(s.sample(600).is_none(), "見せていなければ取り込まない");
    s.watcher.set_preview(true);
    let first = s.sample(3_000).expect("見せ始めたとき");
    assert_eq!((first.generation, first.value), (None, 0.0));
    assert!(first.graph.is_empty() && first.marks.is_empty());
    let image = first.image.expect("絵");
    assert_eq!((image.width, image.height), (100, 60));
    assert!(s.sample(900).is_none(), "繰り返さない");
    s.watcher.refresh();
    assert!(s.sample(3_000).is_some(), "頼んだとき");
    // 判定の設定だけなら、絵は変わらない。
    let mut target = change(region);
    target.params.hold_ms = 1;
    s.watcher.retarget(Some(target));
    assert!(s.sample(600).is_none());
    s.watcher.retarget(Some(change(region.offset(5, 0))));
    assert!(s.sample(3_000).is_some(), "範囲が変わったとき");
    let fixed = Target {
        fixed: true,
        ..change(region.offset(5, 0))
    };
    s.watcher.retarget(Some(fixed));
    assert!(s.sample(3_000).is_some(), "追い方が変わったとき");
}

/// 監視先を最小化している間は、そこに見えている別のものを、監視先の絵として見せない。
#[test]
fn idle_picture_waits_for_the_window() {
    let mut s = Scene::new("IdleMinimized");
    let window = s.open(PLAIN, Rect::new(1_200, 650, 300, 150), None);
    let region = Rect::new(1_220, 690, 200, 80);
    s.watcher.set_preview(true);
    s.watcher.retarget(Some(change(region)));
    s.begin(change(region), None, None);
    s.end();
    while s.sample(900).is_some() {}
    window.show(SW_SHOWMINNOACTIVE);
    s.watcher.refresh();
    assert!(s.sample(900).is_none(), "最小化している間");
    window.show(SW_RESTORE);
    s.watcher.refresh();
    assert!(s.sample(3_000).is_some(), "元に戻したあと");
}

/// 決まった報告か。
fn is(wanted: Report) -> impl Fn(&WatchEvent) -> bool {
    move |event| matches!(event, WatchEvent::Report { report, .. } if *report == wanted)
}

/// 範囲が動いていてもいなくても、問題が解けた報告か。
fn is_recovery(event: &WatchEvent) -> bool {
    let WatchEvent::Report { report, .. } = event else {
        return false;
    };
    matches!(report, Report::Recovered { .. })
}

/// ウィンドウを追って範囲が動いた報告なら、動いた先。
fn new_region(event: &WatchEvent) -> Option<Rect> {
    match event {
        WatchEvent::Report { report, .. } => match report {
            Report::Strayed(region) => Some(*region),
            Report::Recovered { moved_to } => *moved_to,
            _ => None,
        },
        WatchEvent::Sample(_) => None,
    }
}

/// 一部が隠れたまま変化を検知し、そのコマの絵、印、棒が届く。検知したあとは、新しい絵を送らない。
#[test]
fn change_is_detected_beside_a_cover() {
    let mut s = Scene::new("Fire");
    let target = s.open(PLAIN, Rect::new(1_200, 200, 400, 200), None);
    let region = Rect::new(1_210, 210, 380, 180);
    s.watcher.retarget(Some(change(region)));
    let generation = s.begin(change(region), None, None);
    // 見せていないので、結果は届かない。
    s.expect_silence(500);
    // 右の端を、別のウィンドウが隠す。変化とは数えず、止まりもしない。
    s.open(OTHER, Rect::new(1_540, 190, 100, 220), None);
    s.expect_silence(1_200);
    // 左側の中身が変わる。
    s.open(OTHER, Rect::new(30, 40, 60, 50), Some(target));
    let WatchEvent::Sample(fired) = s.expect_event(5_000, |_| true) else {
        panic!("検知より先に、そのコマの絵が届く");
    };
    assert!(fired.generation == Some(generation) && fired.hit);
    assert!(fired.image.is_some() && !fired.hidden.is_empty());
    // 印は変わった所だけを囲み、隠れた所にはない。
    let [mark] = fired.marks[..] else {
        panic!("印は1つ: {:?}", fired.marks);
    };
    let changed = Rect::new(20, 30, 60, 50);
    assert!(mark.intersect(&changed) == Some(changed) && mark.right() < 100);
    assert_eq!(fired.graph.last().map(|bar| bar.kind), Some(BarKind::Fired));
    let next = s.expect_event(1_000, |_| true);
    assert!(is(Report::Fired)(&next));
    assert!(matches!(next, WatchEvent::Report { generation: g, .. } if g == generation));
    // 検知したときの絵を残す。
    s.watcher.set_preview(true);
    s.end();
    assert!(s.sample(900).is_none());
    s.watcher.refresh();
    let idle = s.sample(3_000).expect("頼んだ絵");
    assert!(idle.generation.is_none());
}

/// 隠れすぎたら休み、見えたら続ける。休んでいる間も、絵のない結果が届き続ける。閉じたら伝える。
#[test]
fn cover_and_close_are_reported() {
    let mut s = Scene::new("Cover");
    let place = Rect::new(1_200, 450, 300, 150);
    let target = s.open(PLAIN, place, None);
    s.watcher.set_preview(true);
    let region = Rect::new(1_210, 460, 200, 100);
    s.begin(change(region), None, None);
    let watched = |e: &WatchEvent| matches!(e, WatchEvent::Sample(s) if s.image.is_some());
    s.expect_event(3_000, watched);
    let cover = s.open(PLAIN, place, None);
    s.expect_event(3_000, is(Report::Trouble(Trouble::Covered)));
    for _ in 0..3 {
        let sample = s.sample(3_000).expect("結果");
        assert!(sample.image.is_none() && !sample.hit);
        assert_eq!(
            sample.graph.last().map(|bar| bar.kind),
            Some(BarKind::Paused)
        );
    }
    cover.hide();
    s.expect_event(5_000, watched);

    target.destroy().expect("操作");
    s.expect_event(3_000, is(Report::Closed));
    assert!(s.sample(1_200).is_none());
}

/// クリックして選ばれたウィンドウは、中心に別のウィンドウが重なっていても、取り違えずに監視する。
/// 監視を終えて、同じ範囲でもう一度始めたときも同じ。最小化されていれば戻るのを待ち、動いていれば付いて行く。
#[test]
fn picked_window_is_watched_even_behind_another() {
    let mut s = Scene::new("Picked");
    let behind = s.open(PLAIN, Rect::new(1_200, 620, 400, 160), None);
    let region = Rect::new(1_200, 620, 400, 160);
    let picked = TargetWindow::at(region).expect("選べる");
    let front = s.open(OTHER, Rect::new(1_260, 600, 400, 300), None);
    let trouble = |wanted| is(Report::Trouble(wanted));
    for picked in [Some(picked), None, None] {
        s.begin(change(region), None, picked);
        s.expect_event(3_000, trouble(Trouble::Covered));
        s.end();
    }
    behind.show(SW_SHOWMINNOACTIVE);
    s.begin(change(region), None, None);
    s.expect_event(3_000, trouble(Trouble::Minimized));
    // 元に戻すと前に出るので、もう一度後ろに置く。
    behind.show(SW_RESTORE);
    place_behind(behind, front.id());
    s.expect_event(3_000, trouble(Trouble::Covered));
    // 重なっていたほうが閉じても、監視は終わらない。
    front.destroy().expect("操作");
    s.expect_event(3_000, is_recovery);
    s.end();
    // 監視していない間に動いていたら、その先の同じ所を監視する。
    behind
        .move_to(Rect::new(1_200, 660, 400, 160))
        .expect("操作");
    s.begin(change(region), None, None);
    let there = region.offset(0, 40);
    s.expect_event(3_000, is_recovery);
    assert_eq!(s.region, there);
    s.end();
    // 非表示になっていて、そこに何もなければ、また出てくるのを待つ。
    behind.hide();
    s.begin(change(there), None, None);
    s.expect_event(3_000, trouble(Trouble::Minimized));
    behind.show_no_activate();
    s.expect_event(3_000, is_recovery);
    s.expect_silence(1_500);
    s.end();
    // 別のアプリのウィンドウがあれば、それを監視する。
    behind.hide();
    let other = s.open_app(OTHER, there);
    s.begin(change(there), None, None);
    s.expect_silence(800);
    other.destroy().expect("操作");
    s.expect_event(3_000, is(Report::Closed));
}

/// 「画面の同じ位置を監視する」をオフに戻したら、オンの間に動いていたウィンドウではなく、そこに今見えている
/// ものを追う。監視を終えてから戻したときも同じ。
#[test]
fn following_again_takes_what_is_there_now() {
    let mut s = Scene::new("Again");
    let region = Rect::new(700, 620, 200, 60);
    let fixed = Target {
        fixed: true,
        ..change(region)
    };
    for ends_first in [false, true] {
        let first = s.open(PLAIN, region, None);
        let picked = TargetWindow::at(region).expect("選べる");
        s.begin(change(region), None, Some(picked));
        s.expect_silence(500);
        s.watcher.retarget(Some(fixed.clone()));
        s.expect_silence(500);
        // 置き換わったことは、変化として通知される。続きは、見終わってから始め直す。
        first.move_to(region.offset(0, 200)).expect("操作");
        let second = s.open(OTHER, region, None);
        s.expect_event(3_000, is(Report::Fired));
        s.begin(fixed.clone(), Some(Renewal::Again), None);
        s.expect_silence(500);
        if ends_first {
            s.end();
            s.begin(change(region), None, None);
        } else {
            s.watcher.retarget(Some(change(region)));
        }
        s.expect_silence(800);
        first.destroy().expect("操作");
        s.expect_silence(800);
        let there = region.offset(30, 10);
        second.move_to(there).expect("操作");
        s.expect_event(3_000, is_recovery);
        assert_eq!(s.region, there);
        s.end();
        second.destroy().expect("操作");
    }
}

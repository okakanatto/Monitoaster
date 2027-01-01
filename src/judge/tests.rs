//! judge の単体試験。

#![forbid(unsafe_code)]

mod shuffle;

use super::*;
use crate::types::Point;

const REGION: Rect = Rect::new(100, 100, 10, 10);
const SCREEN: Rect = Rect::new(0, 0, 1920, 1080);
const WINDOW: Snapshot = Snapshot {
    exists: true,
    front: false,
    popup: false,
    minimized: false,
    cloaked: false,
    rect: Rect::new(50, 50, 400, 300),
    visible: Rect::new(50, 50, 400, 300),
    title: 31,
    dpi: 96,
    monitor_dpi: 96,
};
/// 範囲の左の3列を隠す。
const PART: Rect = Rect::new(90, 90, 13, 100);
/// 範囲の左の6列を隠す。
const MOST: Rect = Rect::new(90, 90, 16, 100);

/// [`REGION`] を監視する指定。指定する色は、明るさ 200 の灰色。中身の明るさを 200 にすると、どの条件でも、変化したか、
/// 指定した色が現れたことになる。
fn target(trigger: Trigger) -> Target {
    Target {
        region: REGION,
        params: Params {
            trigger,
            tolerance: 24,
            area_ratio: 0.03,
            full_pixels: 10_000,
            hold_ms: 1_000,
            color: [200, 200, 200],
            tint: None,
        },
        fixed: false,
    }
}

const TRIGGERS: [Trigger; 4] = [
    Trigger::Change,
    Trigger::Still,
    Trigger::ColorIn,
    Trigger::ColorOut,
];

/// 全体を選んでも軽く試せる、小さなウィンドウ。
const SMALL: Snapshot = Snapshot {
    rect: Rect::new(50, 50, 160, 140),
    visible: Rect::new(50, 50, 160, 140),
    ..WINDOW
};

/// `region` を監視する指定。
fn watching(trigger: Trigger, region: Rect) -> Target {
    Target {
        region,
        ..target(trigger)
    }
}

/// 先に動きか色を見ないと、検知しない条件か。
fn needs_a_cue(trigger: Trigger) -> bool {
    matches!(trigger, Trigger::Still | Trigger::ColorOut)
}

/// 問題が解けた。範囲は動いていない。
const RECOVERED: Report = Report::Recovered { moved_to: None };

/// ウィンドウと画面をまねて、[`Judge`] を回す。
struct Bench {
    judge: Judge,
    now: u64,
    window: Snapshot,
    covers: Vec<Rect>,
    /// 隠しているウィンドウの明るさ。
    cover_shade: u8,
    /// ウィンドウの中身の明るさ。
    shade: u8,
    /// ウィンドウの後ろの明るさ。
    backdrop: u8,
    /// ウィンドウの一部だけの明るさ。
    line: Option<(Rect, u8)>,
    /// タイトルバー(31画素)の、前面でないときと前面のときの明るさ。`None` なら、帯も中身と同じ。
    title: Option<[u8; 2]>,
    /// 中身に、ウィンドウの左上から数えた格子の模様を付けるか。範囲がずれると、変化になる。
    is_checked: bool,
    /// 取り込めるか。
    readable: bool,
    /// 画面の同じ位置を監視している。
    fixed: bool,
}

impl Bench {
    fn new(trigger: Trigger) -> Self {
        Self::with(target(trigger))
    }

    fn with(target: Target) -> Self {
        Self::on(WINDOW, target)
    }

    /// `window` の様子のウィンドウを監視する。
    fn on(window: Snapshot, target: Target) -> Self {
        let tracker = Tracker::new(&window, target.region);
        Self {
            judge: Judge::new(target, Some(tracker), vec![SCREEN]),
            now: 0,
            window,
            covers: Vec::new(),
            cover_shade: 255,
            shade: 0,
            backdrop: 0,
            line: None,
            title: None,
            is_checked: false,
            readable: true,
            fixed: false,
        }
    }

    /// 枠のないウィンドウの、位置と大きさを変える。
    fn place(&mut self, rect: Rect) {
        (self.window.rect, self.window.visible) = (rect, rect);
    }

    fn sight(&self) -> Sight {
        if self.fixed {
            return Sight::default();
        }
        Sight {
            window: Some(self.window),
            covers: self.covers.clone(),
        }
    }

    fn restart(&mut self, target: Target, renewal: Renewal) {
        assert!(self.judge.continues_as(&target));
        self.judge.restart(target, renewal, vec![SCREEN]);
    }

    /// 範囲に写るもの。
    fn picture(&self) -> Vec<u8> {
        let region = self.judge.region();
        let window = self.window.visible;
        let height = match self.window.title {
            0 => scaled(31, self.window.monitor_dpi),
            height => height,
        };
        let band = Rect::new(window.x, window.y, window.w, height);
        let check = |at: Point| {
            let cell = (at.x - window.x) / 3 + (at.y - window.y) / 3;
            if self.is_checked && cell % 2 == 1 {
                60
            } else {
                0
            }
        };
        let title = self.title.map(|t| t[usize::from(self.window.front)]);
        let shade = |at: Point| {
            if self.covers.iter().any(|cover| cover.contains(at)) {
                self.cover_shade
            } else if !window.contains(at) {
                self.backdrop
            } else if let Some((_, shade)) = self.line.filter(|(part, _)| part.contains(at)) {
                shade
            } else {
                let shade = title.filter(|_| band.contains(at)).unwrap_or(self.shade);
                shade.abs_diff(check(at))
            }
        };
        let rows = region.y..region.bottom();
        rows.flat_map(|y| (region.x..region.right()).map(move |x| Point { x, y }))
            .flat_map(|at| [shade(at); 4])
            .collect()
    }

    /// 確認を1回行い、app に伝えることを返す。
    fn tick(&mut self) -> Vec<Report> {
        let mut reports = Vec::new();
        let step = self.judge.check(self.now, self.sight(), &mut reports);
        match step {
            Step::Judge if self.readable => {
                assert!(self.judge.accepts_frame(&self.sight()));
                let pixels = self.picture();
                let region = self.judge.region();
                let frame = Frame {
                    width: region.w.unsigned_abs(),
                    height: region.h.unsigned_abs(),
                    bgra: &pixels,
                };
                self.judge.feed(self.now, &frame, None, &mut reports);
            }
            Step::Judge => self.judge.capture_failed(&mut reports),
            Step::Retry if self.readable => self.judge.capture_recovered(&mut reports),
            Step::Retry | Step::Rest => {}
        }
        self.now += u64::from(self.judge.interval_ms());
        reports
    }

    /// 何かを伝えてくるまで、確認を40回まで繰り返す。なければ空を返す。
    fn until_report(&mut self) -> Vec<Report> {
        for _ in 0..40 {
            let reports = self.tick();
            if !reports.is_empty() {
                return reports;
            }
        }
        Vec::new()
    }

    /// 次に伝えてくるのが、問題が解けたことなのを確かめ、app の代わりに判定を続けさせる。
    fn recovers(&mut self, moved_to: Option<Rect>) {
        assert_eq!(self.until_report(), [Report::Recovered { moved_to }]);
        self.judge.proceed();
    }
}

fn trouble(t: Trouble) -> Vec<Report> {
    vec![Report::Trouble(t)]
}

/// 見た目が変わり、`hold_ms` だけ続いたら、1回だけ検知を伝える。遅れは、確認の間隔の分だけ。
#[test]
fn change_fires_once_after_hold() {
    let mut b = Bench::new(Trigger::Change);
    assert_eq!(b.tick(), []);
    assert_eq!(b.tick(), []);
    b.shade = 200;
    let changed = b.now;
    assert_eq!(b.until_report(), [Report::Fired]);
    assert!(b.now - changed <= 1_000 + u64::from(RESTING_INTERVAL_MS));
    assert!(b.judge.is_over());
    assert_eq!(b.until_report(), []);
}

/// 検知を伝えたのに、app の指示と行き違って捨てられても、続けたあとにもう一度伝える。
#[test]
fn ignored_detection_fires_again_after_proceeding() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
    b.judge.suspend();
    assert!(b.judge.is_over());
    assert_eq!(b.tick(), []);
    b.judge.proceed();
    assert_eq!(b.until_report(), [Report::Fired]);
}

// ---- 隠れている所 ----

/// 隠れた所が半分までなら、見えている所で続ける。Still と ColorOut は、少しでも隠れたら休む。
#[test]
fn partly_covered_region_is_still_judged() {
    for (trigger, cover, rests) in [
        (Trigger::Change, PART, false),
        (Trigger::ColorIn, PART, false),
        (Trigger::Still, PART, true),
        (Trigger::ColorOut, PART, true),
        (Trigger::Change, Rect::new(0, 0, 105, 1_000), false), // ちょうど半分
        (Trigger::Change, MOST, true),
        (Trigger::ColorIn, MOST, true),
        // 範囲の外にあるものは、関係がない。
        (Trigger::Still, Rect::new(0, 0, 100, 1_000), false),
    ] {
        let mut b = Bench::new(trigger);
        b.tick();
        b.covers = vec![cover];
        let expected = if rests {
            trouble(Trouble::Covered)
        } else {
            vec![]
        };
        assert_eq!(b.until_report(), expected, "{trigger:?} {cover:?}");
        assert_eq!(b.judge.is_paused(), rests);
    }
}

/// 隠しているウィンドウが写っても変化と数えず、見えている所の変化には気付く。
#[test]
fn change_is_found_beside_the_cover() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.covers = vec![PART];
    assert_eq!(b.until_report(), []);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 隠れていた所が見えても、変わっていなければ何も起きない。隠れている間に変わっていれば気付く。
/// 初めから隠れていた所は、見えたときのものを基準にする。
#[test]
fn uncovering_alone_is_not_a_change() {
    for starts_covered in [false, true] {
        let mut b = Bench::new(Trigger::Change);
        if starts_covered {
            b.covers = vec![PART];
        }
        b.tick();
        b.covers = vec![PART];
        assert_eq!(b.until_report(), []);
        b.covers.clear();
        assert_eq!(b.until_report(), []);
        b.shade = 200;
        assert_eq!(
            b.until_report(),
            [Report::Fired],
            "初めから隠れている {starts_covered}"
        );
    }
}

/// 隠しているウィンドウが範囲の上を動き続けても、誤って検知しない。
#[test]
fn dragging_a_window_across_is_not_a_change() {
    let mut target = target(Trigger::Change);
    target.params.hold_ms = 0;
    let mut b = Bench::with(target);
    b.tick();
    for x in 80..120 {
        b.covers = vec![Rect::new(x, 90, 4, 40)];
        assert_eq!(b.tick(), []);
    }
    b.covers.clear();
    assert_eq!(b.until_report(), []);
}

/// 隠れすぎて休んだら、見えるようになって0.5秒後に、同じ基準で続ける。
#[test]
fn covered_rests_and_recovers() {
    for trigger in [Trigger::Change, Trigger::Still] {
        let mut b = Bench::new(trigger);
        b.tick();
        b.covers = vec![MOST];
        b.shade = 200;
        assert_eq!(b.tick(), trouble(Trouble::Covered));
        assert_eq!(b.until_report(), []);
        b.covers.clear();
        b.shade = 0;
        let cleared = b.now;
        assert_eq!(b.until_report(), [RECOVERED]);
        assert!((500..=1_200).contains(&(b.now - cleared)));
        // `proceed` されるまでは判定しない。
        assert_eq!(b.until_report(), []);
        b.judge.proceed();
        assert_eq!(b.until_report(), []);
        assert_eq!(b.judge.progress().waiting, trigger == Trigger::Still);
        b.shade = 200;
        assert_eq!(b.until_report(), [Report::Fired]);
    }
}

/// 自動で始め直すとき、重なっている別のウィンドウを、監視するウィンドウと取り違えない。見えるようになってから
/// 基準を取る。
#[test]
fn restart_keeps_the_window_and_waits_for_uncovering() {
    for renewal in [Renewal::Resumed, Renewal::Again] {
        let mut b = Bench::new(Trigger::Change);
        b.tick();
        b.covers = vec![MOST];
        b.shade = 200;
        assert_eq!(b.until_report(), trouble(Trouble::Covered));
        b.judge.suspend_and_drop_images();
        b.restart(target(Trigger::Change), renewal);
        assert_eq!(b.until_report(), trouble(Trouble::Covered));
        assert_eq!(b.until_report(), []);
        b.covers.clear();
        b.shade = 0;
        b.recovers(None);
        assert_eq!(b.until_report(), []);
        b.shade = 200;
        assert_eq!(b.until_report(), [Report::Fired]);
    }
}

// ---- ウィンドウの動き ----

/// 平行移動には範囲を追従させ、基準を保つ。
#[test]
fn follow_moves_region_and_keeps_base() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.window.rect = b.window.rect.offset(30, -20);
    b.window.visible = b.window.rect;
    b.shade = 200;
    assert_eq!(b.tick(), trouble(Trouble::Moved));
    let moved = REGION.offset(30, -20);
    b.shade = 0;
    b.recovers(Some(moved));
    assert_eq!(b.judge.region(), moved);
    assert_eq!(b.until_report(), []);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 大きさが変わったら、止まったあと、左上からの位置を保って置き直し、そのときの見た目を基準にする。
/// Still では、動きを見たことは保つ。止まるのを待つ間に大きさを変えても、検知する。
#[test]
fn resize_restarts_from_the_new_look() {
    for trigger in [Trigger::Change, Trigger::Still] {
        let mut b = Bench::new(trigger);
        b.tick();
        b.shade = 200;
        b.tick();
        assert!(!b.judge.progress().waiting);
        b.window.rect = Rect::new(20, 50, 700, 500);
        b.window.visible = b.window.rect;
        assert_eq!(b.until_report(), trouble(Trouble::Resized));
        b.recovers(Some(REGION.offset(-30, 0)));
        if trigger == Trigger::Change {
            // 変わったあとの見た目(200)が基準になる。
            assert_eq!(b.until_report(), []);
            b.shade = 0;
        }
        assert_eq!(b.until_report(), [Report::Fired]);
    }
}

/// 大きさを変えたあとで感度を下げたら、その感度でも動いたと言えるときだけ、止まるのを待つ。
#[test]
fn lowered_sensitivity_applies_to_motion_before_a_resize() {
    for (area_ratio, fires) in [(0.05, true), (0.2, false)] {
        let mut b = Bench::new(Trigger::Still);
        b.tick();
        b.line = Some((Rect::new(100, 100, 10, 1), 200));
        b.tick();
        b.place(Rect::new(50, 50, 500, 400));
        assert_eq!(b.until_report(), trouble(Trouble::Resized));
        b.recovers(None);
        let mut next = target(Trigger::Still);
        next.params.area_ratio = area_ratio;
        b.judge.retarget(next);
        let expected = if fires { vec![Report::Fired] } else { vec![] };
        assert_eq!(b.until_report(), expected, "しきい値 {area_ratio}");
        assert_eq!(b.judge.progress().waiting, !fires);
    }
}

/// 小さくなって範囲がウィンドウの外に出たら、収まる大きさに戻るまで待つ。
#[test]
fn region_outside_the_window_waits() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.window.rect = Rect::new(50, 50, 55, 300);
    b.window.visible = b.window.rect;
    b.shade = 200;
    assert_eq!(b.until_report(), trouble(Trouble::Resized));
    assert_eq!(b.until_report(), trouble(Trouble::OutOfWindow));
    assert_eq!(b.until_report(), []);
    // 外に出たまま動いても、待ち続ける。範囲の位置は伝える。
    b.window.rect = b.window.rect.offset(10, 0);
    b.window.visible = b.window.rect;
    assert_eq!(b.until_report(), trouble(Trouble::Moved));
    let there = REGION.offset(10, 0);
    assert_eq!(
        b.until_report(),
        [
            Report::Strayed(there),
            Report::Trouble(Trouble::OutOfWindow)
        ]
    );
    // 最小化して戻しても同じ。
    b.window.minimized = true;
    assert_eq!(b.until_report(), trouble(Trouble::Minimized));
    b.window.minimized = false;
    assert_eq!(b.until_report(), trouble(Trouble::OutOfWindow));
    b.window.rect.w = 200;
    b.window.visible = b.window.rect;
    assert_eq!(b.until_report(), trouble(Trouble::Resized));
    b.recovers(None);
    assert_eq!(b.judge.region(), there);
    assert_eq!(b.until_report(), []);
    b.shade = 0;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 初めからウィンドウの端にかかっていた範囲は、はみ出したままでも続ける。
#[test]
fn region_on_the_edge_is_allowed_from_the_start() {
    let mut start = WINDOW;
    start.visible = Rect::new(50, 50, 58, 300); // 範囲の右の2列が外
    let mut b = Bench::on(start, target(Trigger::Change));
    b.tick();
    b.window.rect.h = 290;
    b.window.visible = Rect::new(50, 50, 58, 290);
    assert_eq!(b.until_report(), trouble(Trouble::Resized));
    b.recovers(None);
    b.window.rect.h = 30;
    b.window.visible = Rect::new(50, 50, 58, 30);
    assert_eq!(b.until_report(), trouble(Trouble::Resized));
    assert_eq!(b.until_report(), trouble(Trouble::OutOfWindow));
}

/// 追った先で範囲が画面の外にはみ出したら、判定しない(写るものが決まらず、誤って検知する)。画面の中に
/// 戻れば続ける。
#[test]
fn region_that_strays_off_screen_waits() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.window.rect.x = 1_865;
    b.window.visible = b.window.rect;
    assert_eq!(b.until_report(), trouble(Trouble::Moved));
    // 範囲は、画面の中にあったときのままにしておく。止めても、そこから始められる。
    assert_eq!(b.until_report(), trouble(Trouble::OffScreen));
    assert_eq!(b.judge.reported_region(), REGION);
    b.shade = 200;
    assert_eq!(b.until_report(), []);
    b.shade = 0;
    b.window.rect.x = 150;
    b.window.visible = b.window.rect;
    assert_eq!(b.until_report(), trouble(Trouble::Moved));
    b.recovers(Some(REGION.offset(100, 0)));
    assert_eq!(b.until_report(), []);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 画面の外に出て休んでいる間に、追うのをやめたら(「画面の同じ位置を監視する」)、画面の中にあったときの位置で
/// 続ける。
#[test]
fn fixing_the_place_off_screen_returns_to_the_screen() {
    for trigger in [
        Trigger::Change,
        Trigger::Still,
        Trigger::ColorIn,
        Trigger::ColorOut,
    ] {
        let mut b = Bench::new(trigger);
        b.tick();
        b.window.rect.x = 1_865;
        b.window.visible = b.window.rect;
        b.until_report();
        assert_eq!(b.until_report(), trouble(Trouble::OffScreen));
        b.judge.switch_tracker(None);
        b.recovers(None);
        assert_eq!(b.judge.reported_region(), REGION, "{trigger:?}");
    }
}

/// 画面が広がって範囲が見えるようになれば、ウィンドウが動かなくても続ける。
#[test]
fn region_returns_when_the_screen_does() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.judge.set_screens(vec![Rect::new(0, 0, 105, 1_080)]);
    assert_eq!(b.until_report(), trouble(Trouble::OffScreen));
    b.judge.set_screens(vec![SCREEN]);
    b.recovers(None);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// ウィンドウが閉じたら1回だけ伝える。休んでいても、基準を捨てたあとでも、検知したあとでも伝える。
#[test]
fn closing_is_reported_once_in_any_state() {
    type Setup = fn(&mut Bench);
    let setups: [Setup; 5] = [
        |_| {},
        |b| b.judge.suspend(),
        |b| b.judge.suspend_and_drop_images(),
        |b| {
            b.window.minimized = true;
            b.tick();
        },
        |b| {
            b.shade = 200;
            assert_eq!(b.until_report(), [Report::Fired]);
        },
    ];
    for (i, setup) in setups.iter().enumerate() {
        let mut b = Bench::new(Trigger::Change);
        b.tick();
        setup(&mut b);
        b.window.exists = false;
        assert_eq!(b.tick(), [Report::Closed], "{i}");
        b.judge.proceed();
        assert_eq!(b.until_report(), []);
    }
}

/// 閉じたことを伝えたら、追い方を「画面の同じ位置」に替えても、もう判定しない。
#[test]
fn nothing_is_judged_after_closing() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.window.exists = false;
    assert_eq!(b.tick(), [Report::Closed]);
    b.judge.switch_tracker(None);
    b.fixed = true;
    b.until_report();
    b.shade = 200;
    assert_eq!(b.until_report(), []);
    assert!(b.judge.is_over());
}

/// 動いて止まり、範囲を置き直した直後に閉じても、休みなく確認し続けることはない。
#[test]
fn closing_right_after_a_move_does_not_spin() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.place(WINDOW.rect.offset(40, 0));
    while b.judge.interval_ms() != 0 {
        b.tick();
    }
    b.window.exists = false;
    assert_eq!(b.tick(), [Report::Closed]);
    assert_eq!(b.judge.interval_ms(), RESTING_INTERVAL_MS);
}

/// 最小化の間の変化では検知せず、戻って `proceed` されたら、同じ基準で続ける。
#[test]
fn minimize_halts_until_told_to_proceed_and_keeps_base() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.window.minimized = true;
    b.shade = 200;
    assert_eq!(b.tick(), trouble(Trouble::Minimized));
    assert_eq!(b.until_report(), []);
    b.window.minimized = false;
    assert_eq!(b.until_report(), [RECOVERED]);
    // app が `proceed` するまでは判定しない。
    assert_eq!(b.until_report(), []);
    b.judge.proceed();
    // 最小化の間に終わっていたら、戻してすぐ気付く。
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 休んでいる間に問題が起きたら、`proceed` だけでは続けず、解けてからの `proceed` で続ける。
#[test]
fn proceeding_during_trouble_does_not_resume() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.judge.suspend();
    b.window.minimized = true;
    assert_eq!(b.tick(), trouble(Trouble::Minimized));
    b.judge.proceed();
    b.window.minimized = false;
    b.shade = 200;
    assert_eq!(b.until_report(), [RECOVERED]);
    assert_eq!(b.tick(), []);
    b.judge.proceed();
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// Still は、中断の前に動きを見ていれば、戻ったあとの静止で検知する。
#[test]
fn still_keeps_primed_across_interruption() {
    let mut b = Bench::new(Trigger::Still);
    b.tick();
    b.shade = 200;
    b.tick();
    b.window.minimized = true;
    b.tick();
    b.window.minimized = false;
    b.shade = 0; // 中断の間に変わっていても、動きとは数えない。
    b.recovers(None);
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// ウィンドウ全体を選んだあとで大きさを変えたら、止まったままにならず、今の全体を監視する。
#[test]
fn whole_window_is_watched_after_any_resize() {
    for to in [
        Rect::new(50, 50, 150, 140),    // 10画素だけ縮める
        Rect::new(0, 0, 80, 200),       // 画面の端に寄せて半分にする
        Rect::new(0, 0, 240, 180),      // 広げる
        Rect::new(-8, -8, 240, 180),    // 最大化で、見えない枠が画面の外に出る
        Rect::new(1_686, 50, 240, 180), // 画面の外に少しだけ出る
    ] {
        let mut b = Bench::on(SMALL, watching(Trigger::Change, SMALL.visible));
        b.tick();
        b.place(to);
        assert_eq!(b.until_report(), trouble(Trouble::Resized));
        b.shade = 200;
        b.recovers(Some(to.intersect(&SCREEN).expect("画面の中")));
        assert_eq!(b.until_report(), [], "変わったあとの絵が基準");
        b.shade = 0;
        assert_eq!(b.until_report(), [Report::Fired], "{to:?}");
    }
}

/// 拡大率の違うモニターへ移しても、選んだ所を追う。
#[test]
fn region_follows_to_a_monitor_with_another_dpi() {
    let mut window = WINDOW;
    window.rect = Rect::new(0, 0, 1_200, 900);
    window.visible = window.rect;
    (window.dpi, window.monitor_dpi) = (144, 144);
    let text = Rect::new(600, 450, 60, 30);
    let mut b = Bench::on(window, watching(Trigger::Change, text));
    b.tick();
    b.place(Rect::new(1_000, 0, 800, 600));
    (b.window.dpi, b.window.monitor_dpi) = (96, 96);
    assert_eq!(b.until_report(), trouble(Trouble::Resized));
    b.recovers(Some(Rect::new(1_398, 298, 44, 24)));
    assert_eq!(b.until_report(), []);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

// ---- 出来事ではない、見た目の変化 ----

/// 監視先のウィンドウをクリックしたり、ほかへ移ったりしてタイトルバーの色が変わっただけでは、どの条件でも
/// 検知しない。中身で起きたことには、切り替えと同時でも気付く。
#[test]
fn switching_windows_is_not_an_event() {
    // 切り替えた先のタイトルバーの色(200)は、色の条件で指定した色と同じ。
    // タイトルバーは、枠のないウィンドウが自分で描くこともある(色の条件では、そこの色も数える)。
    let titles = [(false, [90, 200]), (true, [200, 90])];
    for (height, (front, title)) in [31, 0].into_iter().flat_map(|h| titles.map(|t| (h, t))) {
        let is_standard = height > 0;
        let counts_title = |t| matches!(t, Trigger::ColorIn | Trigger::ColorOut);
        for trigger in TRIGGERS
            .into_iter()
            .filter(|&t| is_standard || !counts_title(t))
        {
            let window = Snapshot {
                front,
                title: height,
                ..SMALL
            };
            let mut b = Bench::on(window, watching(trigger, SMALL.visible));
            b.title = Some(title);
            b.tick();
            for _ in 0..3 {
                b.window.front = !b.window.front;
                assert_eq!(b.until_report(), [], "{trigger:?} 初めに前面 {front}");
            }
            assert_eq!(b.judge.progress().waiting, needs_a_cue(trigger));
            b.shade = 200;
            if trigger == Trigger::ColorOut {
                assert_eq!(b.until_report(), []);
                b.shade = 0;
            }
            b.window.front = !b.window.front;
            assert_eq!(
                b.until_report(),
                [Report::Fired],
                "{trigger:?} 初めに前面 {front}"
            );
        }
    }
}

/// 前面かどうかで見た目が変わるとみなす縁は4画素。色の条件で数えない縁は2画素。その内側で起きたことには気付く。
#[test]
fn only_the_thin_edge_is_left_out() {
    for (trigger, edge) in [(Trigger::Change, 4), (Trigger::ColorIn, 2)] {
        for (x, expected) in [(edge - 1, vec![]), (edge, vec![Report::Fired])] {
            let mut target = watching(trigger, SMALL.visible);
            target.params.area_ratio = 0.005;
            let mut b = Bench::on(SMALL, target);
            b.tick();
            // 切り替えと同時に、縦の線が1本出る。
            b.window.front = true;
            b.line = Some((Rect::new(SMALL.visible.x + x, 90, 1, 90), 200));
            assert_eq!(b.until_report(), expected, "{trigger:?} 左から {x}");
        }
    }
}

/// ウィンドウを囲んだときに、32画素までのはみ出しは、ずれとみなす。そこに写るものは数えない。
#[test]
fn a_small_overhang_is_left_out() {
    for (overhang, expected) in [(32, vec![]), (33, vec![Report::Fired])] {
        let window = SMALL.visible;
        let region = Rect {
            w: window.w + overhang,
            ..window
        };
        let mut b = Bench::on(SMALL, watching(Trigger::Change, region));
        b.tick();
        b.backdrop = 200;
        assert_eq!(b.until_report(), expected, "はみ出し {overhang}");
    }
}

/// タイトルバーの中だけを選んであっても同じ。帯で起きたことには気付く。
#[test]
fn switching_windows_is_not_an_event_even_in_the_title() {
    let tab = Rect::new(70, 55, 100, 20);
    for (front, title) in [(false, [90, 200]), (true, [200, 90])] {
        for trigger in TRIGGERS {
            let window = Snapshot { front, ..SMALL };
            let mut b = Bench::on(window, watching(trigger, tab));
            b.title = Some(title);
            b.tick();
            for _ in 0..4 {
                b.window.front = !b.window.front;
                assert_eq!(b.until_report(), [], "{trigger:?} 初めに前面 {front}");
            }
            b.title = Some([200, 200]);
            if trigger == Trigger::ColorOut {
                assert_eq!(b.until_report(), []);
                b.title = Some(title);
            }
            // 色の続いた時間を数えている途中で切り替わっても、気付く。
            if matches!(trigger, Trigger::ColorIn | Trigger::ColorOut) {
                assert_eq!((b.tick(), b.tick()), (vec![], vec![]));
                b.title = Some([b.title.expect("ある")[usize::from(front)]; 2]);
                b.window.front = !front;
            }
            assert_eq!(
                b.until_report(),
                [Report::Fired],
                "{trigger:?} 初めに前面 {front}"
            );
        }
    }
}

/// タイトルバーの変化を数えている途中か、変化と同時に、前面かどうかが変わっても、その変化を見失わない。初めて前面に
/// なったときは、元の見た目に戻ったときに気付く。
#[test]
fn changes_in_the_title_survive_switching() {
    let tab = Rect::new(70, 55, 100, 20);
    for region in [tab, SMALL.visible] {
        let start = || {
            let mut b = Bench::on(SMALL, watching(Trigger::Change, region));
            b.title = Some([90, 200]);
            b.tick();
            b
        };
        for ticks in [0, 2] {
            let change = |b: &mut Bench| {
                b.title = Some([40, 150]);
                (0..ticks).for_each(|_| assert_eq!(b.tick(), []));
                b.window.front = true;
            };
            let mut b = start();
            change(&mut b);
            assert_eq!(b.until_report(), []);
            b.window.front = false;
            assert_eq!(
                b.until_report(),
                [Report::Fired],
                "範囲 {region:?} 切り替える前の確認 {ticks} 回"
            );
            // 前面も一度見ていれば、すぐ気付く。
            let mut b = start();
            for front in [true, false] {
                b.window.front = front;
                assert_eq!(b.until_report(), []);
            }
            change(&mut b);
            assert_eq!(
                b.until_report(),
                [Report::Fired],
                "範囲 {region:?} 切り替える前の確認 {ticks} 回"
            );
        }
    }
}

/// タイトルバーが一瞬だけ変わって元に戻ったのなら、その途中で初めて前面になっても、大きさまで変わっても、
/// 最小化しても、そのあとで前面かどうかが変わっても、検知しない。
#[test]
fn a_blink_in_the_title_is_not_an_event_when_switching() {
    let blink = Some((Rect::new(60, 55, 60, 20), 255));
    type Step = fn(&mut Bench);
    let resize: Step = |b| b.place(Rect::new(50, 50, 240, 180));
    let minimize: Step = |b| b.window.minimized = true;
    let nothing: Step = |_| {};
    for meanwhile in [nothing, resize, minimize] {
        for ticks in 1..3 {
            let mut b = Bench::on(SMALL, watching(Trigger::Change, SMALL.visible));
            b.title = Some([90, 200]);
            b.tick();
            b.line = blink;
            (0..ticks).for_each(|_| assert_eq!(b.tick(), []));
            b.line = None;
            meanwhile(&mut b);
            b.window.front = true;
            if !b.until_report().is_empty() {
                b.window.minimized = false;
                assert!(matches!(b.until_report()[..], [Report::Recovered { .. }]));
                b.judge.proceed();
            }
            for front in [true, false, true] {
                b.window.front = front;
                assert_eq!(b.until_report(), [], "変わっていた間の確認 {ticks} 回");
            }
        }
    }
}

/// 監視先の出した小窓が前面にある間、タイトルバーは、前面の色のままのアプリと、そうでないアプリがある。どちらでも、
/// 小窓を開いて閉じ、ほかのアプリへ移っただけでは検知しない。帯で起きたことには、閉じたあとで気付く。
#[test]
fn a_popup_of_the_window_is_not_an_event() {
    for region in [SMALL.visible, Rect::new(70, 55, 100, 20)] {
        for (starts_open, stays_lit) in [(false, false), (false, true), (true, false), (true, true)]
        {
            let mut b = Bench::on(SMALL, watching(Trigger::Change, region));
            let colors = [90, 200];
            let show = |b: &mut Bench, front: bool, popup: bool| {
                (b.window.front, b.window.popup) = (front, popup);
                let lit = front || (popup && stays_lit);
                b.title = Some([colors[usize::from(lit)]; 2]);
            };
            show(&mut b, !starts_open, starts_open);
            b.tick();
            for (front, popup) in [
                (false, true),
                (true, false),
                (false, true),
                (false, false),
                (true, false),
            ] {
                show(&mut b, front, popup);
                assert_eq!(
                    b.until_report(),
                    [],
                    "範囲 {region:?} 初めから小窓 {starts_open} 前面の色のまま {stays_lit}"
                );
            }
            show(&mut b, false, true);
            b.tick();
            b.title = Some([40; 2]);
            assert_eq!(b.until_report(), []);
            (b.window.front, b.window.popup) = (true, false);
            assert_eq!(b.until_report(), [Report::Fired]);
        }
    }
}

/// 色の条件で数えないのは、タイトルバーの高さだけ。そのすぐ下の行や、帯のないウィンドウの上端の色には気付く。
#[test]
fn colors_just_below_the_title_count() {
    for (title, top) in [(31, 81), (0, 50)] {
        let window = Snapshot { title, ..SMALL };
        let region = Rect::new(50, top, 160, 109);
        let mut b = Bench::on(window, watching(Trigger::ColorIn, region));
        b.tick();
        // 範囲の上端の16画素だけが、指定した色になる。
        b.line = Some((Rect::new(50, top, 160, 16), 200));
        assert_eq!(
            b.until_report(),
            [Report::Fired],
            "タイトルバーの高さ {title}"
        );
    }
}

/// 縮めてタイトルバーがほとんどになり、それまで数えていなかった帯を数え始めても、前からある帯の色を、現れたとみなさ
/// ない。
#[test]
fn shrinking_to_the_title_does_not_reveal_its_color() {
    let mut b = Bench::on(SMALL, watching(Trigger::ColorIn, SMALL.visible));
    b.title = Some([200; 2]);
    assert_eq!(b.until_report(), []);
    b.place(Rect::new(50, 50, 160, 60));
    assert_eq!(b.until_report(), trouble(Trouble::Resized));
    b.recovers(Some(Rect::new(50, 50, 160, 60)));
    assert_eq!(b.until_report(), []);
}

/// 上端の帯の中だけが動いているときに前面かどうかが変わっても、止まったとはみなさない。
#[test]
fn motion_in_the_title_is_not_mistaken_for_stillness() {
    let mut target = watching(Trigger::Still, Rect::new(60, 70, 100, 40));
    target.params.hold_ms = 0;
    let mut b = Bench::on(SMALL, target);
    for i in 0..20u8 {
        b.title = Some([if i % 2 == 0 { 0 } else { 200 }; 2]);
        b.window.front = i >= 10;
        assert_eq!(b.tick(), [], "{i}");
    }
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 画面の左右にはみ出した分を切り取ると、大きさが同じでも、ウィンドウの中の違う所になる。比べずに始め直す。
#[test]
fn the_same_size_cut_from_the_other_side_is_a_new_scene() {
    let mut b = Bench::on(SMALL, watching(Trigger::Change, SMALL.visible));
    b.tick();
    for (x, cut) in [
        (-5, Rect::new(0, 50, 155, 140)),
        (1_765, Rect::new(1_765, 50, 155, 140)),
    ] {
        b.place(SMALL.visible.offset(x - 50, 0));
        assert_eq!(b.until_report(), trouble(Trouble::Moved));
        // 中身の模様が5画素ずれて写ったのと同じ。
        b.shade = b.shade.wrapping_add(100);
        b.recovers(Some(cut));
        assert_eq!(b.until_report(), []);
    }
}

/// 監視していない間にウィンドウが動いていたら、動いた先の同じ所を監視し、そのことを伝える。
#[test]
fn starts_where_the_window_is_now() {
    let mut tracker = Tracker::new(&WINDOW, REGION);
    let mut window = WINDOW;
    window.rect = window.rect.offset(300, 40);
    window.visible = window.rect;
    tracker.catch_up(&window);
    let mut b = Bench::on(window, target(Trigger::Change));
    b.judge = Judge::new(target(Trigger::Change), Some(tracker), vec![SCREEN]);
    let there = REGION.offset(300, 40);
    assert_eq!(b.judge.region(), there);
    let moved_to = Some(there);
    assert_eq!(b.until_report(), [Report::Recovered { moved_to }]);
    assert_eq!(b.until_report(), []);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 動かして止めたときに前面かどうかも変わっていたら(タイトルバーを掴んで動かすなど)、止まってから覚え直す。
/// 最小化から戻したときも同じ。
#[test]
fn switching_is_noticed_after_a_pause() {
    let mut b = Bench::on(SMALL, watching(Trigger::Change, SMALL.visible));
    b.title = Some([90, 200]);
    b.tick();
    b.window.front = true;
    let there = SMALL.visible.offset(40, 30);
    b.place(there);
    assert_eq!(b.until_report(), trouble(Trouble::Moved));
    b.recovers(Some(there));
    assert_eq!(b.until_report(), []);
    b.window.minimized = true;
    b.window.front = false;
    assert_eq!(b.until_report(), trouble(Trouble::Minimized));
    b.window.minimized = false;
    b.recovers(None);
    assert_eq!(b.until_report(), []);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// ウィンドウを少し大きめに囲んであったら、外に写るものが変わっても、動かして別の背景になっても、どの条件でも
/// 検知しない。中身の変化には気付く。
#[test]
fn things_behind_a_loosely_framed_window_do_not_count() {
    for trigger in TRIGGERS {
        let around = SMALL.visible.inflate(12);
        let mut b = Bench::on(SMALL, watching(trigger, around));
        b.backdrop = 50;
        b.tick();
        b.backdrop = 200;
        assert_eq!(b.until_report(), [], "{trigger:?}");
        b.backdrop = 50;
        assert_eq!(b.until_report(), [], "{trigger:?}");
        b.place(SMALL.visible.offset(60, 0));
        b.backdrop = 200;
        assert_eq!(b.until_report(), trouble(Trouble::Moved));
        b.recovers(Some(around.offset(60, 0)));
        assert_eq!(b.until_report(), [], "{trigger:?}");
        // 外は、隠れているとは伝えない。
        assert_eq!(b.judge.hidden(), []);
        b.shade = 200;
        if trigger == Trigger::ColorOut {
            assert_eq!(b.until_report(), []);
            b.shade = 0;
        }
        assert_eq!(b.until_report(), [Report::Fired], "{trigger:?}");
    }
}

/// 隣のものまでわざと含めた範囲なら、外も見る。動かしたときだけ、外の新しい背景を覚え直す。
#[test]
fn neighbours_inside_the_region_still_count() {
    let Rect { x, y, w, h } = SMALL.visible;
    let wide = Rect::new(x, y, w + 100, h);
    for content_too in [false, true] {
        let mut b = Bench::on(SMALL, watching(Trigger::Change, wide));
        b.backdrop = 50;
        b.tick();
        b.place(SMALL.visible.offset(0, 60));
        b.backdrop = 200;
        assert_eq!(b.until_report(), trouble(Trouble::Moved));
        b.recovers(Some(wide.offset(0, 60)));
        assert_eq!(b.until_report(), []);
        if content_too {
            b.shade = 200;
        } else {
            b.backdrop = 100;
        }
        assert_eq!(
            b.until_report(),
            [Report::Fired],
            "中身も変わる {content_too}"
        );
    }
}

// ---- 始め直し ----

/// 「監視を続ける」で戻ったとき、出たままの指定色では検知しない。
#[test]
fn again_ignores_a_color_that_never_left() {
    let mut b = Bench::new(Trigger::ColorIn);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
    b.restart(target(Trigger::ColorIn), Renewal::Again);
    assert_eq!(b.until_report(), []);
    b.shade = 0;
    assert_eq!(b.until_report(), []);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 一部が隠れたままでも、見えている所で色が消えてまた現れたら、次の出来事として検知する。エフェクトの間に
/// 消えていた場合も同じ。隠れただけの色は、消えたことにしない。
#[test]
fn again_works_beside_a_cover() {
    for gone_at_once in [false, true] {
        let mut b = Bench::new(Trigger::ColorIn);
        b.covers = vec![PART];
        b.shade = 200;
        assert_eq!(b.until_report(), [Report::Fired]);
        if gone_at_once {
            b.shade = 0;
        }
        b.restart(target(Trigger::ColorIn), Renewal::Again);
        assert_eq!(b.until_report(), []);
        b.covers = vec![MOST.offset(-1, 0)];
        b.shade = 0;
        assert_eq!(b.until_report(), []);
        b.covers = vec![PART];
        if !gone_at_once {
            b.shade = 200;
            assert_eq!(b.until_report(), [], "隠れていただけかもしれない");
            b.shade = 0;
            assert_eq!(b.until_report(), []);
        }
        b.shade = 200;
        assert_eq!(
            b.until_report(),
            [Report::Fired],
            "エフェクトの間に消えた {gone_at_once}"
        );
    }
}

/// 取り込めない間(UAC の画面など)の前後を比べて、動きとみなしたり、続いていたとみなしたりしない。
#[test]
fn interruption_is_not_motion() {
    let mut b = Bench::new(Trigger::Still);
    b.tick();
    b.judge.check_skipped();
    b.shade = 200;
    assert_eq!(b.until_report(), []);
    assert!(b.judge.progress().waiting);
}

/// 画面のロックなどで、画像を捨てて判定をやめても、ウィンドウの様子は伝え続ける。戻ったあとは、動きを
/// 見たことを引き継いで作り直せる。
#[test]
fn a_judge_without_images_still_watches_the_window() {
    let mut b = Bench::new(Trigger::Still);
    b.tick();
    b.shade = 200;
    b.tick();
    b.judge.suspend_and_drop_images();
    assert!(b.judge.is_paused());
    b.window.minimized = true;
    assert_eq!(b.tick(), trouble(Trouble::Minimized));
    b.window.minimized = false;
    assert_eq!(b.until_report(), [RECOVERED]);
    b.shade = 0;
    assert_eq!(b.until_report(), []);

    b.restart(target(Trigger::Still), Renewal::Resumed);
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 画面をロックしている間に前面のウィンドウが替わり、タイトルバーの色が変わっても、色が現れたり消えたりしたとは
/// みなさない。
#[test]
fn a_switch_while_locked_is_not_an_event() {
    for trigger in [Trigger::ColorIn, Trigger::ColorOut] {
        // タイトルバーが、範囲の半分より多いときと、少ないとき。
        for region in [Rect::new(70, 55, 100, 20), Rect::new(70, 55, 100, 80)] {
            for front in [false, true] {
                let mut b = Bench::on(Snapshot { front, ..SMALL }, watching(trigger, region));
                b.title = Some(if front { [200, 90] } else { [90, 200] });
                assert_eq!(b.until_report(), []);
                b.judge.suspend_and_drop_images();
                b.window.front = !front;
                b.restart(watching(trigger, region), Renewal::Resumed);
                assert_eq!(b.until_report(), [], "{trigger:?} {region:?} {front}");
            }
        }
    }
}

/// 画面のロックから戻ってすぐ、次の確認より前に「画面の同じ位置を監視する」に替えても、数えていなかったタイトルバーの
/// 色を、現れたとみなさない。
#[test]
fn switching_right_after_a_lock_ignores_colors_already_there() {
    let all = watching(Trigger::ColorIn, SMALL.visible);
    let mut b = Bench::on(SMALL, all.clone());
    b.title = Some([200; 2]);
    assert_eq!(b.until_report(), []);
    b.judge.suspend_and_drop_images();
    b.restart(all, Renewal::Resumed);
    b.judge.switch_tracker(None);
    b.fixed = true;
    assert_eq!(b.until_report(), []);
}

/// 範囲が動いたと伝えたのが、始め直しと行き違っても、動いた先で続け、もう一度伝える。範囲を選び直した
/// のなら、続きではない。
#[test]
fn restart_keeps_the_moved_region() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.judge.suspend_and_drop_images();
    b.window.rect = b.window.rect.offset(30, 0);
    b.window.visible = b.window.rect;
    let moved = REGION.offset(30, 0);
    assert_eq!(b.until_report(), trouble(Trouble::Moved));
    let moved_to = Some(moved);
    assert_eq!(b.until_report(), [Report::Recovered { moved_to }]);
    b.restart(target(Trigger::Change), Renewal::Resumed);
    assert_eq!(b.until_report(), [Report::Recovered { moved_to }]);
    // 問題が起きたわけではないので、`proceed` を待たない。
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);

    let mut other = target(Trigger::Change);
    other.region = REGION.offset(1, 1);
    assert!(!b.judge.continues_as(&other));
    other.region = moved;
    assert!(b.judge.continues_as(&other));
    other.fixed = true;
    assert!(!b.judge.continues_as(&other));
}

/// 大きさが変わって止まったあと、まだ絵を見ないうちに画面をロックしても、動きを見たことを引き継ぐ。
#[test]
fn restart_after_a_resize_keeps_motion_seen() {
    let mut b = Bench::on(SMALL, watching(Trigger::Still, SMALL.visible));
    b.tick();
    b.shade = 200;
    b.tick();
    let wider = Rect::new(50, 50, 240, 180);
    b.place(wider);
    assert_eq!(b.until_report(), trouble(Trouble::Resized));
    let moved_to = Some(wider);
    assert_eq!(b.until_report(), [Report::Recovered { moved_to }]);
    b.judge.suspend_and_drop_images();
    b.restart(watching(Trigger::Still, wider), Renewal::Resumed);
    assert_eq!(b.until_report(), [Report::Fired]);
}

// ---- 休み方 ----

/// エフェクトの間などは `suspend` で判定を休み、続けるときに続いた時間を数え直す。
#[test]
fn suspending_restarts_the_clock() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.shade = 200;
    b.tick();
    b.tick();
    assert_eq!(b.judge.progress().held_ms, 100);
    b.judge.suspend();
    assert_eq!(b.until_report(), []);
    b.judge.proceed();
    assert_eq!(b.tick(), []);
    assert_eq!(b.judge.progress().held_ms, 0);
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 取り込みが続けて3回失敗したら伝え、1秒ごとに試し続け、取り込めたら同じ基準で続ける。
#[test]
fn unreadable_screen_is_retried() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.readable = false;
    b.tick();
    b.tick();
    b.readable = true;
    assert_eq!(b.tick(), []);
    // 続けてでなければ、数え直す。
    b.readable = false;
    assert_eq!((b.tick(), b.tick()), (vec![], vec![]));
    assert_eq!(b.tick(), trouble(Trouble::Unreadable));
    assert_eq!(b.judge.interval_ms(), RETRY_INTERVAL_MS);
    assert_eq!(b.until_report(), []);
    // その間に最小化されたら、伝える理由が変わる。
    b.window.minimized = true;
    assert_eq!(b.until_report(), trouble(Trouble::Minimized));
    b.window.minimized = false;
    assert_eq!(b.until_report(), trouble(Trouble::Unreadable));
    b.readable = true;
    b.recovers(None);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 取り込んでいる間に様子が変わったコマは使わない。
#[test]
fn frames_taken_during_a_change_are_rejected() {
    let now = Sight {
        window: Some(WINDOW),
        covers: vec![PART],
    };
    let other = |change: fn(&mut Snapshot)| {
        let mut window = WINDOW;
        change(&mut window);
        Sight {
            window: Some(window),
            ..now.clone()
        }
    };
    let uncovered = Sight {
        covers: vec![],
        ..now.clone()
    };
    let slid = Sight {
        covers: vec![PART.offset(1, 0)],
        ..now.clone()
    };
    for (after, same) in [
        (now.clone(), true),
        (other(|w| w.rect.x += 1), false),
        (other(|w| w.exists = false), false),
        (other(|w| w.minimized = true), false),
        (other(|w| w.front = true), false),
        (uncovered, false),
        (slid, false),
    ] {
        let mut judge = Bench::new(Trigger::Change).judge;
        let step = judge.check(0, now.clone(), &mut Vec::new());
        assert_eq!(step, Step::Judge);
        assert_eq!(judge.accepts_frame(&after), same, "{after:?}");
    }
}

/// 隠しているものが動いたか、前面かどうかが変わって捨てたコマがあっても、続いた時間は途切れない。
#[test]
fn dropped_frames_do_not_restart_the_clock() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.shade = 200;
    b.tick();
    let held = b.judge.progress().held_ms;
    let mut moved = b.sight();
    moved.covers = vec![PART];
    moved.window = Some(Snapshot {
        front: true,
        ..WINDOW
    });
    for _ in 0..5 {
        b.judge.check(b.now, b.sight(), &mut Vec::new());
        assert!(!b.judge.accepts_frame(&moved));
        b.now += 100;
    }
    b.tick();
    assert_eq!(b.judge.progress().held_ms, held + 600);
}

// ---- 画面の同じ位置 ----

/// 「画面の同じ位置を監視する」なら、ウィンドウを見ない。自分のバナーなどに隠れたときだけ休む。
#[test]
fn without_window_only_pixels_matter() {
    let mut target = target(Trigger::Change);
    target.fixed = true;
    let mut judge = Judge::new(target, None, vec![SCREEN]);
    let mut reports = Vec::new();
    let look = |covers: &[Rect]| Sight {
        window: None,
        covers: covers.to_vec(),
    };
    assert_eq!(judge.check(0, look(&[]), &mut reports), Step::Judge);
    assert!(judge.accepts_frame(&look(&[])));
    assert_eq!(judge.check(300, look(&[PART]), &mut reports), Step::Judge);
    assert_eq!(judge.hidden(), [Rect::new(0, 0, 3, 10)]);
    assert_eq!(reports, []);
    assert_eq!(judge.check(600, look(&[MOST]), &mut reports), Step::Rest);
    assert_eq!(reports, trouble(Trouble::Covered));
}

/// 途中で追い方を変えたら、そこから新しい追い方で続ける。
#[test]
fn following_can_be_switched_while_watching() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    b.window.minimized = true;
    assert_eq!(b.until_report(), trouble(Trouble::Minimized));
    b.judge.switch_tracker(None);
    b.recovers(None);
    assert_eq!(b.until_report(), []);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 隠れているときに「画面の同じ位置を監視する」に替えると、隠していたものが見えるものになる。それだけでは検知
/// しない。追うほうに戻すときも、隠していたものに指定色があるときも同じ。
#[test]
fn switching_to_a_fixed_place_is_not_an_event() {
    for trigger in TRIGGERS {
        for (cover, cover_shade) in [(PART, 255), (MOST, 255), (PART, 200), (MOST, 200)] {
            let mut b = Bench::new(trigger);
            b.cover_shade = cover_shade;
            b.shade = if trigger == Trigger::ColorOut { 200 } else { 0 };
            b.tick();
            b.covers = vec![cover];
            b.until_report();
            let tracker = b.judge.tracker();
            b.judge.switch_tracker(None);
            // 追わないので、隠しているものには数えない。
            b.fixed = true;
            b.until_report();
            b.judge.proceed();
            assert_eq!(b.until_report(), [], "{trigger:?} {cover:?}");
            b.judge.switch_tracker(tracker);
            b.fixed = false;
            for covers in [vec![cover], vec![]] {
                b.covers = covers;
                b.until_report();
                b.judge.proceed();
                assert_eq!(b.until_report(), [], "{trigger:?} {cover:?}");
            }
        }
    }
}

/// 何も隠れていなければ、「画面の同じ位置を監視する」に替えても、続きから判定する。
#[test]
fn switching_to_a_fixed_place_keeps_what_was_seen() {
    for trigger in TRIGGERS {
        let mut b = Bench::new(trigger);
        b.tick();
        b.shade = 200;
        assert_eq!((b.tick(), b.tick()), (vec![], vec![]));
        b.judge.switch_tracker(None);
        b.fixed = true;
        if trigger == Trigger::ColorOut {
            b.shade = 0;
        }
        assert_eq!(b.until_report(), [Report::Fired], "{trigger:?}");
    }
}

/// 色を数えている途中で最小化され、その間に「画面の同じ位置を監視する」に替えたら、そこに前からある色は、現れた
/// とみなさない。
#[test]
fn switching_while_minimized_ignores_colors_already_there() {
    let mut b = Bench::new(Trigger::ColorIn);
    b.tick();
    b.shade = 200;
    b.tick();
    b.window.minimized = true;
    assert_eq!(b.until_report(), trouble(Trouble::Minimized));
    b.judge.switch_tracker(None);
    b.fixed = true;
    assert_eq!(b.until_report(), [RECOVERED]);
    b.judge.proceed();
    assert_eq!(b.until_report(), []);
}

/// 追い始めたウィンドウがもう動いていたら、範囲をそこに置き直し、そのことを伝える。
#[test]
fn following_starts_where_the_window_is() {
    let mut b = Bench::new(Trigger::Change);
    let mut tracker = b.judge.tracker().expect("ある");
    b.judge.switch_tracker(None);
    b.window.rect = WINDOW.rect.offset(600, 300);
    b.window.visible = b.window.rect;
    tracker.catch_up(&b.window);
    b.judge.switch_tracker(Some(tracker));
    let there = REGION.offset(600, 300);
    assert_eq!(
        b.until_report(),
        [Report::Recovered {
            moved_to: Some(there)
        }]
    );
    assert_eq!(b.until_report(), []);
    b.shade = 200;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 動いたあとに「画面の同じ位置を監視する」をやめ、次の確認までに大きさが変わっても、止まったら検知する。
#[test]
fn resizing_while_switching_back_keeps_motion_seen() {
    let mut b = Bench::new(Trigger::Still);
    let mut tracker = b.judge.tracker().expect("ある");
    b.judge.switch_tracker(None);
    b.fixed = true;
    b.tick();
    b.shade = 200;
    b.tick();
    assert!(!b.judge.progress().waiting);
    tracker.catch_up(&b.window);
    b.judge.switch_tracker(Some(tracker));
    b.fixed = false;
    b.place(Rect::new(50, 50, 500, 400));
    assert_eq!(b.until_report(), trouble(Trouble::Resized));
    b.recovers(None);
    assert_eq!(b.until_report(), [Report::Fired]);
}

// ---- 設定と間隔 ----

/// しきい値などは監視中でもすぐ効く。範囲は、渡されたものではなく、ウィンドウを追っている今のものを使う。
#[test]
fn retarget_applies_at_once() {
    let mut b = Bench::new(Trigger::Change);
    b.tick();
    let mut next = target(Trigger::Change);
    next.params.hold_ms = 0;
    next.region = REGION.offset(1, 0);
    b.judge.retarget(next);
    assert_eq!(b.judge.region(), REGION);
    b.shade = 200;
    assert_eq!(b.tick(), [Report::Fired]);
}

/// 休んでいる間に条件を変えても、問題を忘れない。解けたことを伝え、`proceed` されるまで判定しない。
/// 基準は新しい条件で取り直す。
#[test]
fn changing_the_trigger_keeps_resting() {
    let mut b = Bench::new(Trigger::Still);
    b.tick();
    b.window.minimized = true;
    assert_eq!(b.until_report(), trouble(Trouble::Minimized));
    b.judge.retarget(target(Trigger::Change));
    b.shade = 200;
    b.window.minimized = false;
    assert_eq!(b.until_report(), [RECOVERED]);
    assert_eq!(b.until_report(), []);
    b.judge.proceed();
    assert_eq!(b.until_report(), []);
    b.shade = 0;
    assert_eq!(b.until_report(), [Report::Fired]);
}

/// 条件を満たしている間だけ、短い間隔で確かめる。Still と、`hold_ms` が長いときは縮めない。
#[test]
fn checks_faster_only_while_counting() {
    for (trigger, hold_ms, counting) in [
        (Trigger::Change, 1_000, COUNTING_INTERVAL_MS),
        (Trigger::Change, 3_000, COUNTING_INTERVAL_MS),
        (Trigger::Change, 3_001, INTERVAL_MS),
        (Trigger::ColorIn, 1_000, COUNTING_INTERVAL_MS),
        (Trigger::Still, 1_000, INTERVAL_MS),
    ] {
        let mut target = target(trigger);
        target.params.hold_ms = hold_ms;
        let mut b = Bench::with(target);
        b.tick();
        assert_eq!(b.judge.interval_ms(), INTERVAL_MS);
        b.shade = 200;
        b.tick();
        b.tick();
        assert!(b.judge.detector.is_counting());
        assert_eq!(b.judge.interval_ms(), counting, "{trigger:?} {hold_ms}");
        b.judge.suspend();
        b.tick();
        assert_eq!(b.judge.interval_ms(), RESTING_INTERVAL_MS);
    }
}

/// 大きな画像は整数の歩幅で間引き、元にある色だけが残る。小さな画像はそのまま。
#[test]
fn shrink_picks_original_pixels() {
    let pixels: Vec<u8> = (0..5 * 3 * 4).map(|v| v as u8).collect();
    let frame = Frame {
        width: 5,
        height: 3,
        bgra: &pixels,
    };
    assert_eq!(shrink_step(5, 3, (5, 3)), 1);
    assert_eq!(shrink(&frame, 1), (5, 3, pixels.clone()));
    assert_eq!(shrink_step(5, 3, (3, 3)), 2);
    let (w, h, small) = shrink(&frame, 2);
    assert_eq!((w, h), (3, 2));
    let at = |x: usize, y: usize| &pixels[(y * 5 + x) * 4..][..4];
    let expected = [at(0, 0), at(2, 0), at(4, 0), at(0, 2), at(2, 2), at(4, 2)].concat();
    assert_eq!(small, expected);
    assert_eq!(shrink_step(5, 3, (0, 0)), 5);
}

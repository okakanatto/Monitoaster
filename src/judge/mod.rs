//! 監視1回分の進行。ウィンドウの様子(health)と画像の判定(detect)を組み合わせ、いつ判定し、いつ休むかを決める。
//!
//! 監視ワーカー(watch)が、一定の間隔で [`Judge`] を呼ぶ。起きたことは [`Report`] で返し、ワーカーが app(アプリ全体の
//! 状態を持つモジュール)に伝える。画面には触れず、OS に依存しないので、Linux でも単体テストできる。

#![forbid(unsafe_code)]

use crate::detect::{Detector, Frame, MotionSeen, Params, Progress, Reading, area, visible_parts};
use crate::health::{Health, Lingering, OWN_TITLE, Snapshot, Tracker, Trouble};
use crate::marks::Marker;
use crate::types::{Rect, Trigger};

/// 取り込みの失敗がこの回数続いたら、画面を取り込めないと app に伝える。
const MAX_FAILURES: u32 = 3;

/// ふだん確認する間隔(ミリ秒)。
///
/// 切りのよい 300 にしない。0.6秒や、その半分で1周する回る印を、いつも同じ2つの形で見ることになり、点滅するカーソルと
/// 見分けられない。
pub(crate) const INTERVAL_MS: u32 = 290;

/// 条件を満たしている間の間隔(ミリ秒)。通知が遅れないよう、短くする。
const COUNTING_INTERVAL_MS: u32 = 100;

/// 通知するまでの時間がこれ(ミリ秒)より長ければ、条件を満たしている間も間隔を縮めない。通知の遅れは目立たず、
/// 縮めると、短い間隔で長く回し続けることになるため。
const LONG_HOLD_MS: u32 = 3_000;

/// 判定を休んでいる間の間隔(ミリ秒)。
const RESTING_INTERVAL_MS: u32 = 500;

/// 動いて止まるのを待つなど、時間を見て判断を待っている間の間隔(ミリ秒)。
const UNSETTLED_INTERVAL_MS: u32 = 200;

/// 取り込めないとき、試し直す間隔(ミリ秒)。
const RETRY_INTERVAL_MS: u32 = 1_000;

/// ウィンドウの四辺のうち、前面かどうかで見た目が変わる縁の幅(拡大率100%のとき)。隣のウィンドウの影も届く。
const EDGE_BAND: i32 = 4;

/// 色の条件で数えない、四辺の縁の幅(拡大率100%のとき)。前面のウィンドウの縁に付く色の線の分だけ。
const COLORED_EDGE: i32 = 2;

/// 範囲がウィンドウからはみ出していても、これ(拡大率100%のとき)までなら、ウィンドウを囲んだときのずれとみなし、
/// 外に写るものを数えない。
const OVERHANG: i32 = 32;

/// 追った先で範囲が画面の外に出ても、これ(拡大率100%のとき)までなら、切り取って続ける。最大化したウィンドウの
/// 見えない枠の分。
const OFF_SCREEN_SLACK: i32 = 8;

/// 監視するものの指定。
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// 範囲(画面座標)。
    pub region: Rect,
    /// 判定の設定。
    pub params: Params,
    /// 画面の同じ位置を監視する。ウィンドウを追わず、その位置に見えているものを監視する。
    pub fixed: bool,
}

/// 確認のときに見た様子。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sight {
    /// 監視するウィンドウの様子。追わないなら `None`。
    pub window: Option<Snapshot>,
    /// 範囲を隠しているものの矩形(画面座標)。
    pub covers: Vec<Rect>,
}

/// 確認のあと、監視ワーカーがすること。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// 取り込んで判定する。
    Judge,
    /// 画面を取り込めるかだけを試す。取り込めたら [`Judge::capture_recovered`] を呼ぶ。
    Retry,
    /// 判定を休む。
    Rest,
}

/// 監視中に起きたことのうち、app に伝えること。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    /// 検知した。もう判定しない。
    Fired,
    /// 監視しているウィンドウが閉じた。もう判定しない。
    Closed,
    /// 問題が起きた、または理由が変わった。[`Judge::proceed`] まで判定しない。
    Trouble(Trouble),
    /// ウィンドウを追って範囲が動いたが、そこではまだ監視できない。続けて `Trouble` を伝える。
    Strayed(Rect),
    /// 問題が解けた。[`Judge::proceed`] を待つ。
    Recovered {
        /// 範囲が動いていれば、今の範囲。同じ位置なら `None`。
        moved_to: Option<Rect>,
    },
}

/// 監視を自動で始め直すときの、判定の引き継ぎ方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renewal {
    /// 画面のロックやスリープから戻った。動き(指定色)を見たことを引き継ぐ。
    Resumed,
    /// 検知のあと、「監視を続ける」の設定で戻った。次の出来事を初めから見る。
    Again,
}

/// 検知したか、app に言われて、判定を休んでいるか。問題が起きて止めているか([`Halt`])とは別に決まる。
/// [`Judge::proceed`] で [`Self::No`] に戻る。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standby {
    /// 休んでいない。
    No,
    /// app に言われて休んでいる([`Judge::suspend`])。
    Suspended,
    /// 検知したことを app に伝えた。休むよう言われても、このまま。
    Fired,
}

/// 問題が起きて、判定を止めているか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Halt {
    /// 止めていない。
    No,
    /// この問題があり、app に伝えてある。
    Trouble(Trouble),
    /// 問題は解けたか、画像を捨てて休んだ([`Judge::suspend_and_drop_images`])。app が続けるよう言うのを待っている
    /// ([`Judge::proceed`])。
    WaitingForApp,
}

/// 次に渡すコマの扱い。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NextFrame {
    /// 前のコマの続き。
    Continues,
    /// 前のコマとの間に、判定を休んだ確認があった。直前のコマと続いた時間を忘れてから判定する。
    AfterGap,
    /// ウィンドウの大きさが変わり、基準が使えなくなった。新しい基準にする。
    NewScene,
}

/// 前面にあるのが、監視するウィンドウか、その出した小窓か。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Focus {
    /// [`Snapshot::front`]。
    front: bool,
    /// [`Snapshot::popup`]。
    popup: bool,
}

/// 監視1回分の進行。監視ワーカーが、確認のたびに次の順で呼ぶ。
///
/// 1. [`Judge::check`] に、ウィンドウの様子と、範囲を隠しているものを渡す。答え([`Step`])に従う。
/// 2. [`Step::Judge`] なら取り込む。失敗したら [`Judge::capture_failed`] を呼ぶ。
/// 3. [`Judge::accepts_frame`] で、取り込んでいる間に様子が変わっていないかを確かめる。
/// 4. [`Judge::feed`] に画像を渡して判定する。
///
/// 問題が起きたら [`Report::Trouble`]、解けたら [`Report::Recovered`] を伝え、[`Judge::proceed`] が呼ばれるまで
/// 判定しない。解けるまで待つだけで、あきらめない。
///
/// いつも成り立つこと:
/// - 画像を判定器に渡すのは、`standby` と `halt` がどちらも `No` のときだけ。
/// - `halt` が `Trouble` なら、その問題を app に伝えてある。解けたときに、1回だけ [`Report::Recovered`] を伝える。
/// - 問題が残っている間は、`proceed` が呼ばれても判定しない。解けたあとで、もう一度呼ばれるのを待つ。
/// - 判定を休んだ確認があれば、次のコマを前のコマの続きとみなさない(`next_frame` が `Continues` でなくなる)。
/// - `hidden`、`ignored`、`unsettled` の矩形は、範囲の左上が原点。ほかの矩形は画面座標。
#[derive(Debug)]
pub struct Judge {
    /// 範囲は、ウィンドウを追って動く。
    target: Target,
    /// app に伝えてある範囲。
    reported: Rect,
    /// その1つ前に伝えた範囲。app からの指示と行き違っても、同じ監視の続きだと分かるように持つ。
    reported_before: Rect,
    detector: Detector,
    tracker: Option<Tracker>,
    /// ウィンドウの左上から見た、範囲の左上。
    inset: (i32, i32),
    /// モニターの範囲。空なら確かめない。
    screens: Vec<Rect>,

    /// 直近の [`Self::check`] で見た様子。
    seen: Sight,
    /// 直近に問題のないウィンドウを見たときに、何が前面だったか。まだ見ていなければ `None`。
    focus: Option<Focus>,
    /// 範囲を隠しているもの。
    covers: Lingering,
    /// 隠れているものとして扱う所。
    hidden: Vec<Rect>,
    /// ずっと数えない所。
    ignored: Vec<Rect>,
    /// 見た目が変わったばかりで、まだ数えない所。
    unsettled: Lingering,
    /// 色の条件で、タイトルバーと縁の帯を、数えない所に入れているか。
    ignores_bands: bool,

    standby: Standby,
    halt: Halt,
    next_frame: NextFrame,
    /// 範囲をずらしたばかりで、そこの様子をまだ見ていない。
    relocated: bool,
    /// 取り込みの失敗が続いた回数。[`MAX_FAILURES`] 以上なら、画面を取り込めないとみなす。
    failures: u32,
    /// 監視するウィンドウが閉じて、そのことを app に伝えた。
    closed: bool,
}

impl Judge {
    /// 監視を始める。`tracker` は監視するウィンドウと、その中での範囲の位置。なければ、画面の場所だけを監視する。
    ///
    /// `screens` はモニターの範囲。画面の外では、写るものが決まらないので判定しない。
    ///
    /// `target` の範囲を選んだあとにウィンドウが動いていたら、`tracker` の持つ今の範囲を監視し、そのことを最初の
    /// 確認で伝える。
    pub fn new(target: Target, tracker: Option<Tracker>, screens: Vec<Rect>) -> Self {
        let region = target.region;
        let mut judge = Self {
            target,
            reported: region,
            reported_before: region,
            detector: Detector::new(),
            tracker,
            inset: (0, 0),
            screens,
            seen: Sight::default(),
            focus: None,
            covers: Lingering::default(),
            hidden: Vec::new(),
            ignored: Vec::new(),
            unsettled: Lingering::default(),
            ignores_bands: false,
            standby: Standby::No,
            halt: Halt::No,
            next_frame: NextFrame::Continues,
            relocated: false,
            failures: 0,
            closed: false,
        };
        judge.place_region();
        judge
    }

    /// 追っているウィンドウの、直近に止まっていた所に合わせて、範囲を置く。追わないなら、今の範囲のまま。
    fn place_region(&mut self) {
        self.inset = (0, 0);
        if let Some(tracker) = &self.tracker {
            let window = tracker.anchor();
            let region = trim_to_screens(&tracker.region(), window, &self.screens);
            self.target.region = region;
            self.inset = (
                region.x.saturating_sub(window.visible.x),
                region.y.saturating_sub(window.visible.y),
            );
        }
    }

    /// 今の範囲(ウィンドウを追って動く)。
    pub fn region(&self) -> Rect {
        self.target.region
    }

    /// 監視するものの指定。範囲は今のもの。
    pub fn target(&self) -> &Target {
        &self.target
    }

    /// 隠れているものとして扱う所(範囲の左上が原点)。見えていても数えない所(タイトルバーなど)は含まない。
    pub fn hidden(&self) -> &[Rect] {
        &self.hidden
    }

    /// 監視するウィンドウと、その中での範囲の位置。同じ範囲で始め直すときに使う。画像は含まない。
    pub fn tracker(&self) -> Option<Tracker> {
        self.tracker
    }

    /// app に伝えてある範囲。
    pub fn reported_region(&self) -> Rect {
        self.reported
    }

    /// 検知したか閉じたかで、監視が終わったか。
    pub fn is_over(&self) -> bool {
        self.standby == Standby::Fired || self.closed
    }

    /// 検知までの進み具合。休んだあとは、次のコマを渡すまで、続いた時間を 0 とする。
    pub fn progress(&self) -> Progress {
        let progress = self.detector.progress(&self.target.params);
        if self.next_frame == NextFrame::Continues {
            progress
        } else {
            Progress {
                held_ms: 0,
                ..progress
            }
        }
    }

    /// 次のコマも条件を満たしていれば、検知になるか。
    pub fn is_due(&self, now: u64) -> bool {
        let hold_ms = self.target.params.hold_ms;
        hold_ms == 0
            || (self.next_frame == NextFrame::Continues && self.detector.is_due(now, hold_ms))
    }

    /// 問題が起きて止まっているか([`Self::suspend_and_drop_images`] で基準を捨てたあとも真)。エフェクトや範囲の選択の
    /// 間、休んでいるだけなら偽。
    pub fn is_paused(&self) -> bool {
        self.halt != Halt::No
    }

    /// 次の確認までの間隔(ミリ秒)。
    pub fn interval_ms(&self) -> u32 {
        let is_clearing = self.halt == Halt::Trouble(Trouble::Covered) && self.covers.is_clearing();
        if self.relocated {
            0
        } else if is_clearing || self.tracker.as_ref().is_some_and(Tracker::is_unsettled) {
            UNSETTLED_INTERVAL_MS
        } else if self.halt == Halt::Trouble(Trouble::Unreadable) {
            RETRY_INTERVAL_MS
        } else if self.is_paused() || self.standby != Standby::No || self.closed {
            RESTING_INTERVAL_MS
        } else if self.is_counting_down() {
            COUNTING_INTERVAL_MS
        } else {
            INTERVAL_MS
        }
    }

    /// 条件を満たしていて、もうすぐ検知するかもしれないか。真なら、通知が遅れないように間隔を縮める。
    fn is_counting_down(&self) -> bool {
        let params = &self.target.params;
        self.detector.is_counting()
            && self.next_frame == NextFrame::Continues
            // Still は、前のコマとの違いを見る。間隔を縮めると、ゆっくりした動きが見えなくなる。
            && params.trigger != Trigger::Still
            && params.hold_ms <= LONG_HOLD_MS
    }

    /// モニターの範囲を受け取る。並びが変わっているかもしれないので、休んでいる間は確認のたびに呼ぶ。
    pub fn set_screens(&mut self, screens: Vec<Rect>) {
        self.screens = screens;
    }

    /// 範囲が、画面の外に出ているか。
    fn is_off_screen(&self) -> bool {
        !self.screens.is_empty() && !self.target.region.is_on_screen(&self.screens)
    }

    /// 取り込みの失敗が続いていて、画面を取り込めないとみなすか。
    fn is_unreadable(&self) -> bool {
        self.failures >= MAX_FAILURES
    }

    /// ウィンドウと範囲の様子を見て、判定するか休むかを決める。`now` は経過ミリ秒。
    pub fn check(&mut self, now: u64, sight: Sight, reports: &mut Vec<Report>) -> Step {
        self.seen = sight;
        self.relocated = false;
        if self.closed {
            return self.rest();
        }
        let mut window_trouble = None;
        if let (Some(tracker), Some(window)) = (&mut self.tracker, self.seen.window) {
            match tracker.observe(now, &window) {
                Health::Fine => {}
                Health::Trouble(trouble) => window_trouble = Some(trouble),
                Health::Closed => {
                    self.closed = true;
                    reports.push(Report::Closed);
                    return self.rest();
                }
                Health::Settled { resized } => {
                    self.relocate(now, &window, resized);
                    // 隠しているものは、ずらす前の範囲で調べてある。次の確認で見直してから、続けられるかを決める。
                    return self.rest();
                }
            }
        }
        self.covers.observe(now, &self.seen.covers);
        self.hidden = self.local(self.covers.rects());
        self.unsettled.observe(now, &[]);
        if window_trouble.is_none() {
            // 問題があるとき(動いている途中など)は、ウィンドウと範囲の位置が合っていないので、見ない。
            self.notice_looks(now);
        }
        self.report_trouble(window_trouble.or_else(|| self.region_trouble()), reports);
        self.next_step()
    }

    /// ウィンドウに問題がないとき、範囲の方に、判定を続けられない理由があるか。
    fn region_trouble(&self) -> Option<Trouble> {
        if self.tracker.is_some_and(|t| !t.is_region_inside()) {
            Some(Trouble::OutOfWindow)
        } else if self.is_off_screen() {
            Some(Trouble::OffScreen)
        } else if self.is_covered() {
            Some(Trouble::Covered)
        } else if self.is_unreadable() {
            Some(Trouble::Unreadable)
        } else {
            None
        }
    }

    /// 様子を見終えたあと、監視ワーカーがすること。
    fn next_step(&mut self) -> Step {
        if self.halt == Halt::Trouble(Trouble::Unreadable) {
            self.note_gap();
            Step::Retry
        } else if self.is_paused() || self.standby != Standby::No || self.is_mostly_unsettled() {
            self.rest()
        } else {
            Step::Judge
        }
    }

    fn rest(&mut self) -> Step {
        self.note_gap();
        Step::Rest
    }

    /// この確認では判定を休む。次のコマを、前のコマの続きとみなさない。
    fn note_gap(&mut self) {
        if self.next_frame == NextFrame::Continues {
            self.next_frame = NextFrame::AfterGap;
        }
    }

    /// 画面座標の矩形のうち範囲にかかる部分を、範囲の左上を原点にして返す。
    fn local(&self, rects: impl IntoIterator<Item = Rect>) -> Vec<Rect> {
        let region = self.target.region;
        rects
            .into_iter()
            .filter_map(|rect| rect.intersect(&region))
            .map(|rect| rect.offset(region.x.saturating_neg(), region.y.saturating_neg()))
            .collect()
    }

    /// 範囲から `parts`(範囲の左上が原点)を除いても、半分以上が残るか。
    fn is_mostly_without(&self, parts: &[Rect]) -> bool {
        let Rect { w, h, .. } = self.target.region;
        area(&visible_parts(w, h, parts)) * 2 >= area(&[Rect::new(0, 0, w, h)])
    }

    /// 範囲のうち、ウィンドウの外にはみ出している所(範囲の左上が原点)。
    fn outside_of(&self, window: &Snapshot) -> Vec<Rect> {
        let Rect { w, h, .. } = self.target.region;
        visible_parts(w, h, &self.local([window.visible]))
    }

    /// 範囲のうち、前面かどうかで見た目が変わる帯(タイトルバーと縁。範囲の左上が原点)。`outside` は除く。
    fn bands_of(&self, window: &Snapshot, outside: &[Rect]) -> Vec<Rect> {
        let dpi = window.monitor_dpi;
        let (edge, title) = match (self.is_by_color(), window.title) {
            (false, 1..) => (EDGE_BAND, window.title),
            // 枠のないウィンドウにも、タイトルバーを自分で描くものがある。
            (false, _) => (EDGE_BAND, scaled(OWN_TITLE, dpi)),
            (true, 1..) => (COLORED_EDGE, window.title),
            // 色の条件では帯をずっと数えないことになるので、標準の枠がなければ、帯も縁もないとみなす。
            (true, _) => (0, 0),
        };
        let mut plain = self.local([plain_part(window.visible, scaled(edge, dpi), title)]);
        plain.extend_from_slice(outside);
        let Rect { w, h, .. } = self.target.region;
        visible_parts(w, h, &plain)
    }

    /// 色の条件か。
    fn is_by_color(&self) -> bool {
        matches!(
            self.target.params.trigger,
            Trigger::ColorIn | Trigger::ColorOut
        )
    }

    /// ウィンドウの見た目のうち、出来事と関係なく変わる所を、どう数えるかを決める。
    ///
    /// - 範囲が少しだけウィンドウからはみ出しているなら、外は数えない。後ろのウィンドウが写るだけなので。
    /// - タイトルバーと縁の帯は、前面かどうかで見た目が変わる。条件ごとに扱いが違う([`Self::match_bands`]、
    ///   [`Self::count_bands`])。
    /// - 色の条件には、比べる基準がない。帯の色を出来事と取り違えないよう、範囲の半分以上が帯の外にあるなら、帯を
    ///   数えない。
    fn notice_looks(&mut self, now: u64) {
        self.ignored.clear();
        let Some(window) = self.seen.window else {
            return;
        };
        let focus = Focus {
            front: window.front,
            popup: window.popup,
        };
        let turned = self.focus.replace(focus).is_some_and(|old| old != focus);

        let outside = self.outside_of(&window);
        let near = window.visible.inflate(scaled(OVERHANG, window.monitor_dpi));
        let is_slight_overhang = self.target.region.intersect(&near) == Some(self.target.region);
        if is_slight_overhang && self.is_mostly_without(&outside) {
            self.ignored.clone_from(&outside);
        }

        let bands = self.bands_of(&window, &outside);
        let ignored_bands = std::mem::take(&mut self.ignores_bands);
        if self.target.params.trigger == Trigger::Change {
            self.match_bands(now, &bands, focus, turned);
        } else if self.is_by_color() && self.is_mostly_without(&bands) {
            self.ignored.extend(bands);
            self.ignores_bands = true;
        } else {
            self.count_bands(now, &bands, turned || ignored_bands);
        }
    }

    /// Change での帯の扱い。それぞれの見た目の基準を持ち、替わったらそちらと比べる。
    ///
    /// ほかの所は同じ基準で続ける(切り替えと同時に終わった作業を見逃さないため)。監視先の出した小窓(吹き出しや
    /// ダイアログ)が前面にある間は、帯がどちらの見た目か分からないので、数えず、覚えもしない。
    fn match_bands(&mut self, now: u64, bands: &[Rect], focus: Focus, turned: bool) {
        let swapped = !focus.popup && self.detector.match_look(bands, focus.front);
        if focus.popup || swapped || turned {
            self.unsettled.observe(now, bands);
        }
    }

    /// Still での帯の扱い。色の条件でも、範囲のほとんどが帯なら同じ。帯も数えるが、切り替えで現れた色や
    /// 消えた色は数えない。
    ///
    /// `is_changing` は、切り替わったか、数えていなかった帯を数え始めたか。ウィンドウを縮めて帯がほとんどになると、
    /// 数え始める。前からある色を、現れたとみなさない。
    fn count_bands(&mut self, now: u64, bands: &[Rect], is_changing: bool) {
        if is_changing && !bands.is_empty() {
            self.unsettled.observe(now, bands);
            self.detector.forget_color();
        }
    }

    /// 範囲の半分より多くが、まだ数えない所か。残りだけでは判断できないので、問題とは伝えずに少し休む。
    fn is_mostly_unsettled(&self) -> bool {
        let parts: Vec<Rect> = self.unsettled.rects().collect();
        !parts.is_empty() && !self.is_mostly_without(&parts)
    }

    /// 隠れていて続けられないか。
    ///
    /// Change と ColorIn は、見えている所だけで判断できるので、隠れた所が半分までなら続ける。Still と ColorOut は、
    /// 隠れたことを「止まった」「消えた」と取り違えるので、少しでも隠れたら休む。
    fn is_covered(&self) -> bool {
        if self.hidden.is_empty() {
            return false;
        }
        match self.target.params.trigger {
            Trigger::Still | Trigger::ColorOut => true,
            Trigger::Change | Trigger::ColorIn => !self.is_mostly_without(&self.hidden),
        }
    }

    /// 動くか大きさが変わって止まったウィンドウ `window` に合わせて、範囲を置き直す。
    fn relocate(&mut self, now: u64, window: &Snapshot, resized: bool) {
        let (before, inset) = (self.target.region, self.inset);
        self.place_region();
        self.relocated = true;
        self.covers.clear();
        self.unsettled.clear();
        // 画面の外に出た分を切り取ると、大きさが同じでも、ウィンドウの中の違う所になることがある。
        let region = self.target.region;
        let is_same_part =
            !resized && self.inset == inset && (region.w, region.h) == (before.w, before.h);
        if is_same_part {
            // ウィンドウの中は同じ基準で続ける。外には新しい場所の背景が写るので、少しの間は数えず、そのあとの絵を、
            // そこだけの新しい基準にする。
            let outside = self.outside_of(window);
            self.detector.relearn(&outside);
            self.unsettled.observe(now, &outside);
        } else {
            self.next_frame = NextFrame::NewScene;
        }
    }

    /// 今の問題を、app に伝えてあるものと比べ、変わっていれば伝える。
    fn report_trouble(&mut self, trouble: Option<Trouble>, reports: &mut Vec<Report>) {
        let moved = self.target.region != self.reported;
        if let Some(trouble) = trouble {
            // 画面の外の範囲は伝えない。設定に残ると、止めたあと、ウィンドウを戻しても始められなくなる。
            if moved && !self.is_off_screen() {
                self.mark_region_reported();
                reports.push(Report::Strayed(self.reported));
            }
            if self.halt != Halt::Trouble(trouble) {
                reports.push(Report::Trouble(trouble));
            }
            self.halt = Halt::Trouble(trouble);
            return;
        }
        let was_in_trouble = matches!(self.halt, Halt::Trouble(_));
        if moved || was_in_trouble {
            self.mark_region_reported();
            reports.push(Report::Recovered {
                moved_to: moved.then_some(self.reported),
            });
        }
        if was_in_trouble {
            self.halt = Halt::WaitingForApp;
        }
    }

    /// 今の範囲を、app に伝えたことにする。
    fn mark_region_reported(&mut self) {
        self.reported_before = std::mem::replace(&mut self.reported, self.target.region);
    }

    /// 取り込みの前後で、様子が変わっていないか。偽なら、そのコマは捨てる。
    ///
    /// 取り込んでいる最中に最小化されたり、隠しているものが動いたりしたコマは、判定に使わない。前面かどうかや、
    /// 隠しているものが変わっただけなら、続いた時間は途切れさせない。
    pub fn accepts_frame(&mut self, after: &Sight) -> bool {
        let without_focus = |window: Snapshot| Snapshot {
            front: false,
            popup: false,
            ..window
        };
        if self.seen.window.map(without_focus) != after.window.map(without_focus) {
            self.note_gap();
        }
        self.seen == *after
    }

    /// 取り込めなかった。`MAX_FAILURES` 回続いたら app に伝え、取り込めるようになるまで試し続ける。
    pub fn capture_failed(&mut self, reports: &mut Vec<Report>) {
        self.note_gap();
        self.failures = self.failures.saturating_add(1);
        // 続けて失敗している間は、初めに届いたときだけ伝える。
        if self.failures == MAX_FAILURES {
            self.report_trouble(Some(Trouble::Unreadable), reports);
        }
    }

    /// [`Step::Retry`] で試して、取り込めるようになった。
    pub fn capture_recovered(&mut self, reports: &mut Vec<Report>) {
        self.failures = 0;
        self.report_trouble(None, reports);
    }

    /// 画像を渡して判定する。`marker` を渡すと、条件を満たしたとき、数えた所を集める。
    ///
    /// 初めてのコマは基準になる。休んだあとの最初のコマでは、直前のコマと続いた時間を忘れてから判定する
    /// (基準と「動きを見たか」は保つ)。
    pub fn feed(
        &mut self,
        now: u64,
        frame: &Frame,
        marker: Option<&mut Marker>,
        reports: &mut Vec<Report>,
    ) -> Option<Reading> {
        self.failures = 0;
        match std::mem::replace(&mut self.next_frame, NextFrame::Continues) {
            NextFrame::Continues => {}
            NextFrame::AfterGap => self.detector.forget_last_frame(),
            NextFrame::NewScene => self.detector.begin_new_scene(MotionSeen::Keep),
        }
        self.detector.ignore(&self.ignored);
        let unseen: Vec<Rect> = (self.hidden.iter().copied())
            .chain(self.unsettled.rects())
            .collect();
        let mut params = self.target.params;
        if params.trigger == Trigger::Still && !self.unsettled.is_empty() {
            // 数えていない所が動いているかもしれない。続いた時間は数え続け、止まったとはまだ決めない。
            params.hold_ms = u32::MAX;
        }
        let reading = (self.detector).feed(now, frame, &unseen, &params, marker)?;
        if reading.fired {
            self.standby = Standby::Fired;
            reports.push(Report::Fired);
        }
        Some(reading)
    }

    /// 判定を休む。基準は保つ。
    pub fn suspend(&mut self) {
        if self.standby == Standby::No {
            self.standby = Standby::Suspended;
        }
    }

    /// 判定を続ける。問題が残っていれば、それが解けてもう一度呼ばれるまで休んだままになる。
    ///
    /// 検知を伝えたのと、app が判定を休ませた(範囲の選択に入ったなど)のが行き違うと、app は検知を捨てて
    /// 続ける。条件が続いていればもう一度伝えられるよう、検知しなかったことにする。
    pub fn proceed(&mut self) {
        self.standby = Standby::No;
        if self.halt == Halt::WaitingForApp {
            self.halt = Halt::No;
        }
    }

    /// 基準と画像を捨てて休む。画面のロックなどで監視を中断する間、画面の画像を持たないため。ウィンドウは見続ける。
    /// 続けるには [`Self::restart`] で作り直す。
    pub fn suspend_and_drop_images(&mut self) {
        self.detector.drop_images();
        self.suspend();
        if self.halt == Halt::No {
            self.halt = Halt::WaitingForApp;
        }
    }

    /// `target` が、この監視の続きか。範囲を選び直していたり、追い方が変わっていたりすれば偽。
    pub fn continues_as(&self, target: &Target) -> bool {
        let places = [self.target.region, self.reported, self.reported_before];
        places.contains(&target.region) && self.target.fixed == target.fixed
    }

    /// 同じウィンドウのまま、基準を取り直して始め直す。
    ///
    /// 範囲の中心にあるウィンドウを選び直すと、そのとき重なっている別のウィンドウを監視してしまうので、自動で再開する
    /// ときはこれを使う。ウィンドウの見た目について覚えていることも残す。忘れると、始め直す間に前面のウィンドウが
    /// 替わったときに、タイトルバーの色の変化を出来事と取り違える。
    pub fn restart(&mut self, target: Target, renewal: Renewal, screens: Vec<Rect>) {
        // 範囲は、ウィンドウを追っているこちらが正しい。app がまだ知らなければ、次の確認で伝える。
        (self.reported, self.reported_before) = (target.region, target.region);
        self.retarget(target);
        self.screens = screens;
        // まだ解けていない問題や、ウィンドウが閉じたことは、次の確認で改めて伝える。
        (self.standby, self.halt) = (Standby::No, Halt::No);
        (self.failures, self.closed) = (0, false);
        self.renew(renewal);
    }

    /// 検知のあと・中断のあとの、判定の始め方を決める。最初のコマを渡す前に呼ぶ。
    pub fn renew(&mut self, renewal: Renewal) {
        match renewal {
            Renewal::Resumed => self.detector.drop_images(),
            Renewal::Again => self.detector.await_next_event(),
        }
    }

    /// 設定が変わった。条件が変わったら、判定器が次のコマで基準を取り直す。
    ///
    /// 休んでいることと、監視するウィンドウは変えない(追い方が変わったら [`Self::switch_tracker`] を呼ぶ)。範囲も
    /// 変えない(監視中の範囲は、ウィンドウを追っているこちらが正しい。選び直したときは、始め直しになる)。
    pub fn retarget(&mut self, target: Target) {
        self.target = Target {
            region: self.target.region,
            ..target
        };
    }

    /// 監視するウィンドウを決める。`None` なら、画面の同じ位置を監視する。
    ///
    /// 追っている間は隠れているとみなしていたものが、追わなければ見えているものになる。今までの基準とは比べられない
    /// ので、次のコマから始め直す。数えていない所がなく、見えているものが変わらなければ、そのまま続ける。
    pub fn switch_tracker(&mut self, tracker: Option<Tracker>) {
        let was_off_screen = self.is_off_screen();
        if tracker.is_none() && was_off_screen {
            // ウィンドウを追って画面の外に出ていた。追うのをやめたら、画面の中にあったときの位置に戻る。
            self.target.region = self.reported;
        }
        let is_same_view = tracker.is_none()
            && !was_off_screen
            && !self.is_paused()
            && self.hidden.is_empty()
            && self.ignored.is_empty()
            && self.unsettled.is_empty();
        // 追い始めるときは、今まで見えていたものから、ほかのウィンドウを除いたものになる。
        let motion = if tracker.is_some() {
            MotionSeen::Keep
        } else {
            MotionSeen::Forget
        };
        self.tracker = tracker;
        self.focus = None;
        self.place_region();
        if is_same_view {
            return;
        }
        self.covers.clear();
        self.unsettled.clear();
        if self.next_frame != NextFrame::Continues {
            // 休む前に条件を満たしていた時間は、もう続いていない。先に忘れないと、まだ数えている途中とみなされて、
            // 次の forget_color が何もせず、前からある色を検知する。
            self.detector.forget_last_frame();
        }
        // 隠れていた所に、指定した色があるかもしれない。
        self.detector.forget_color();
        self.detector.begin_new_scene(motion);
    }

    /// 取り込めない事情(UAC の画面など)で、確認を1回飛ばした。続きは、休んだあとと同じに扱う。
    pub fn check_skipped(&mut self) {
        self.note_gap();
    }
}

/// ウィンドウ `window` の中の範囲 `region` を監視するときに、実際に取り込む所。
///
/// 画面の外に出るなら、ウィンドウからはみ出した分と、画面から少しだけ出た分を切り取る。それでも収まらなければ、
/// そのまま返す([`Judge`] は、画面の外に出たと伝えて待つ)。
pub fn trim_to_screens(region: &Rect, window: &Snapshot, screens: &[Rect]) -> Rect {
    if screens.is_empty() || region.is_on_screen(screens) {
        return *region;
    }
    let slack = scaled(OFF_SCREEN_SLACK, window.monitor_dpi);
    let inside = region.intersect(&window.visible);
    inside
        .and_then(|inside| {
            let cut = inside.fit_on_screen(screens)?;
            let is_slight = cut.inflate(slack).intersect(&inside) == Some(inside);
            is_slight.then_some(cut)
        })
        .unwrap_or(*region)
}

/// 拡大率100%での長さを、`dpi` での画素数にする。
fn scaled(length: i32, dpi: u32) -> i32 {
    let wanted = i64::from(length) * i64::from(dpi.max(96)) / 96;
    i32::try_from(wanted).unwrap_or(i32::MAX)
}

/// ウィンドウ `window` のうち、前面かどうかで見た目が変わらない所。高さ `title` のタイトルバーと、幅 `edge` の縁を
/// 除いた残り。
fn plain_part(window: Rect, edge: i32, title: i32) -> Rect {
    let inner = window.inflate(-edge);
    let cut = title.saturating_sub(edge).max(0);
    Rect {
        y: inner.y.saturating_add(cut),
        h: inner.h.saturating_sub(cut),
        ..inner
    }
}

/// 画像を絵にするときに、縦横とも間引く歩幅。`max` の大きさに収まる最小の整数。
pub fn shrink_step(width: u32, height: u32, max: (u32, u32)) -> u32 {
    let across = width.div_ceil(max.0.max(1));
    let down = height.div_ceil(max.1.max(1));
    across.max(down).max(1)
}

/// 画像を、縦横とも `step` 画素おきに間引く。幅、高さ、画素を返す。
///
/// 補間しない(絵から色を拾うとき、画面にある色そのものになるように)。
pub fn shrink(frame: &Frame, step: u32) -> (u32, u32, Vec<u8>) {
    if step <= 1 {
        return (frame.width, frame.height, frame.bgra.to_vec());
    }
    let (width, height) = (frame.width.div_ceil(step), frame.height.div_ceil(step));
    let step = step as usize;
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    let rows = frame
        .bgra
        .as_chunks::<4>()
        .0
        .chunks_exact((frame.width as usize).max(1));
    for row in rows.step_by(step) {
        pixels.extend(row.iter().step_by(step).flatten());
    }
    (width, height, pixels)
}

#[cfg(test)]
mod tests;

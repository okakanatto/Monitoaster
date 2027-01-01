//! ウィンドウの操作をでたらめに組み合わせて、[`Judge`] の判定を確かめる。
//!
//! 切り替え、移動、サイズ変更、最小化、重なり、拡大率の違うモニターへの移動、追い方の変更、画面のロックを混ぜる。中身に何も
//! 起きなければ検知せず、起きたことは必ず検知することを見る。1つずつの試験では見つからない、操作の組み合わせで
//! 起きる誤りを探す。

#![forbid(unsafe_code)]

use super::*;
use crate::random::Rng;

/// 始めの位置と大きさ。1回の確認が軽く済むよう、小さくしてある。
const HOME: Rect = Rect::new(300, 300, 90, 80);

/// タイトルバーの高さ。
const TITLE: i32 = 31;

/// 操作を選ぶさいころ。同じ種なら、同じ並びになる。
struct Dice(Rng);

impl Dice {
    fn below(&mut self, count: i32) -> i32 {
        self.0.below(count as usize) as i32
    }

    fn flip(&mut self) -> bool {
        self.below(2) == 0
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        *self.0.pick(from)
    }
}

/// 利用者がウィンドウにする操作と、ウィンドウの見た目に起きること。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Switch,
    /// 監視先の小窓を開くか、閉じて別のアプリに移る。
    Popup,
    Move,
    Resize,
    Minimize,
    Cover,
    /// タイトルバーの一部が、一瞬だけ変わって戻る。
    Blink,
    /// 拡大率の違うモニターへ移す。
    Scale,
    /// 「画面の同じ位置を監視する」に替え、またウィンドウを追うほうに戻す。
    Fix,
    /// 画面をロックして、戻す。その間に、前面のウィンドウが替わることがある。
    Lock,
}

const ACTS: [Act; 11] = [
    Act::Switch,
    Act::Switch,
    Act::Popup,
    Act::Move,
    Act::Resize,
    Act::Minimize,
    Act::Cover,
    Act::Blink,
    Act::Scale,
    Act::Fix,
    Act::Lock,
];

/// 出来事のあとにしても、検知しなければならない操作。ほかの操作は、そのときの画面を新しい基準にするので、その前の
/// 出来事を検知できない。
const MILD: [Act; 5] = [
    Act::Switch,
    Act::Popup,
    Act::Move,
    Act::Minimize,
    Act::Cover,
];

struct Shuffle {
    /// 並びの番号。同じ番号なら、同じ並びになる。
    seed: u64,
    bench: Bench,
    dice: Dice,
    trigger: Trigger,
    hold_ms: u32,
    region: Rect,
    /// タイトルバーの、前面でないときと前面のときの色。
    colors: [u8; 2],
    /// 小窓が前面にある間も、タイトルバーを前面の色のままにするアプリか。
    stays_lit: bool,
    has_title: bool,
    /// 拡大率の違いに対応しているアプリか。
    knows_dpi: bool,
    /// これまでの操作。失敗したときに見せる。
    log: Vec<(Act, Rect, [bool; 3], Vec<Rect>)>,
}

impl Shuffle {
    fn new(seed: u64, trigger: Trigger, hold_ms: u32) -> Self {
        let mut dice = Dice(Rng::new(seed));
        let region = dice.pick(&[
            HOME,
            Rect::new(300, 331, 90, 49), // タイトルバーを除いた全体
            Rect::new(310, 340, 40, 20), // 中身の一部
            Rect::new(310, 305, 60, 20), // タイトルバーの中
            HOME.inflate(6),             // 大きめに囲んだもの
            Rect::new(300, 364, 90, 16), // 下端の状態の行
        ]);
        let mut target = watching(trigger, region);
        target.params.hold_ms = hold_ms;
        // 枠のないウィンドウの帯の色は、色の条件では数えるので、試さない。
        let has_title = dice.flip() || matches!(trigger, Trigger::ColorIn | Trigger::ColorOut);
        // 指定した色(200)は、タイトルバーや、隠しているウィンドウにもある。
        let colors = dice.pick(&[[90, 200], [200, 90], [90, 140]]);
        let window = Snapshot {
            rect: HOME,
            visible: HOME,
            title: if has_title { TITLE } else { 0 },
            // 指定した色が初めから出ていると、すぐ検知する。出ていない方から始める。
            front: colors[1] != 200,
            ..WINDOW
        };
        let mut bench = Bench::on(window, target);
        bench.is_checked = dice.flip();
        bench.cover_shade = dice.pick(&[255, 200, 0]);
        let mut shuffle = Self {
            seed,
            bench,
            trigger,
            hold_ms,
            region,
            colors,
            stays_lit: dice.flip(),
            has_title,
            knows_dpi: dice.flip(),
            log: Vec::new(),
            dice,
        };
        shuffle.paint();
        shuffle.stays_quiet(3, "始め");
        shuffle
    }

    fn by_color(&self) -> bool {
        matches!(self.trigger, Trigger::ColorIn | Trigger::ColorOut)
    }

    fn in_title(&self) -> bool {
        self.region.bottom() < HOME.y + TITLE
    }

    /// 今の様子に合わせて、タイトルバーを塗る。
    fn paint(&mut self) {
        let window = self.bench.window;
        let lit = window.front || (window.popup && self.stays_lit);
        self.bench.title = Some([self.colors[usize::from(lit)]; 2]);
    }

    /// 確認を `count` 回行い、検知したかを答える。問題が解けたら、app の代わりに判定を続けさせる。
    fn run(&mut self, count: i32) -> bool {
        let mut fired = false;
        for _ in 0..count {
            let reports = self.bench.tick();
            fired |= reports.contains(&Report::Fired);
            if matches!(reports.last(), Some(Report::Recovered { .. })) {
                self.bench.judge.proceed();
            }
        }
        fired
    }

    fn stays_quiet(&mut self, count: i32, when: &str) {
        assert!(!self.run(count), "{when}: {self:?}");
    }

    fn act(&mut self, act: Act) {
        let now = self.bench.window.visible;
        let (b, dice) = (&mut self.bench, &mut self.dice);
        match act {
            Act::Switch => b.window.front = !b.window.front,
            Act::Popup => (b.window.front, b.window.popup) = (false, !b.window.popup),
            Act::Move => {
                let (x, y) = (dice.below(1_850) - 10, dice.below(1_000));
                b.place(Rect::new(x, y, now.w, now.h));
            }
            Act::Resize => {
                let (w, h) = (60 + dice.below(60), 60 + dice.below(40));
                b.place(Rect::new(now.x, now.y, w, h));
            }
            Act::Minimize => b.window.minimized = !b.window.minimized,
            Act::Cover if b.covers.is_empty() => {
                let (x, y) = (dice.below(90) - 40, dice.below(80) - 40);
                b.covers = vec![Rect::new(now.x + x, now.y + y, 60, 60)];
            }
            Act::Cover => b.covers.clear(),
            Act::Blink => {
                // すぐ検知する設定なら、一瞬でも出来事になる。隠れていて今の見た目をまだ見ていないときも除く。
                if self.trigger != Trigger::Change || self.hold_ms == 0 || !b.covers.is_empty() {
                    return;
                }
                self.stays_quiet(40, "一瞬の前");
                let count = self.dice.below(4);
                self.bench.line = Some((Rect::new(now.x + 10, now.y + 5, 50, 20), 10));
                self.stays_quiet(count, "一瞬の間");
                self.bench.line = None;
            }
            Act::Scale => {
                let (old, new) = if b.window.monitor_dpi == 96 {
                    (96, 144)
                } else {
                    (144, 96)
                };
                let scale = |length: i32| length * new / old;
                b.window.monitor_dpi = new as u32;
                if self.knows_dpi {
                    b.window.dpi = new as u32;
                }
                if self.has_title {
                    b.window.title = scaled(TITLE, new as u32);
                }
                let x = dice.pick(&[now.x, 700]);
                b.place(Rect::new(x, now.y, scale(now.w), scale(now.h)));
            }
            Act::Fix => {
                // 追わない間は、動いたものはすべて出来事になる。直前に動いたものも同じなので、先に見ておく。
                self.stays_quiet(1, "固定の前");
                let mut tracker = self.bench.judge.tracker().expect("追っている");
                self.bench.judge.switch_tracker(None);
                self.bench.fixed = true;
                let count = self.dice.below(30);
                self.stays_quiet(count, "固定");
                self.bench.fixed = false;
                tracker.catch_up(&self.bench.window);
                self.bench.judge.switch_tracker(Some(tracker));
            }
            Act::Lock => {
                b.judge.suspend_and_drop_images();
                for _ in 0..dice.below(4) {
                    b.judge.check_skipped();
                }
                b.window.front ^= dice.flip();
                let target = b.judge.target().clone();
                b.restart(target, Renewal::Resumed);
            }
        }
        let window = &mut self.bench.window;
        window.popup &= !window.front;
        let state = [window.front, window.popup, window.minimized];
        let entry = (act, window.visible, state, self.bench.covers.clone());
        self.log.push(entry);
        self.paint();
    }

    /// 隠しているものをどけ、元に戻す。
    fn uncover(&mut self) {
        self.bench.covers.clear();
        (self.bench.window.minimized, self.bench.window.popup) = (false, false);
        self.paint();
    }

    /// 範囲の中身(タイトルバーの中を選んであれば、帯)を、別の色にする。
    fn change(&mut self, shade: u8) {
        if self.in_title() {
            self.bench.title = Some([shade; 2]);
        } else {
            self.bench.shade = shade;
        }
    }

    /// 何も起きなければ検知せず、落ち着いたあとで起きたことは必ず検知する。
    fn nothing_then_something(mut self) {
        for _ in 0..25 {
            let act = self.dice.pick(&ACTS);
            self.act(act);
            let count = self.dice.pick(&[0, 1, 2, 5, 30]);
            self.stays_quiet(count, "操作のあと");
        }
        self.uncover();
        (self.bench.window.dpi, self.bench.window.monitor_dpi) = (96, 96);
        self.bench.window.title = if self.has_title { TITLE } else { 0 };
        self.bench.place(HOME);
        self.stays_quiet(60, "落ち着く前");
        assert!(!self.bench.judge.is_paused(), "止まったまま: {self:?}");
        assert_eq!(self.bench.judge.region(), self.region, "ずれた: {self:?}");
        if self.in_title() && self.by_color() {
            // タイトルバーに、初めから指定した色があるかもしれない。消えたのなら、それが出来事になる。
            self.change(10);
            if self.run(20) {
                assert_eq!(self.trigger, Trigger::ColorOut, "{self:?}");
                return;
            }
        }
        let is_plain = self.in_title() && !self.by_color();
        self.change(if is_plain { 10 } else { 200 });
        if self.trigger == Trigger::ColorOut {
            self.stays_quiet(20, "消える前");
            self.change(10);
        }
        assert!(self.run(60), "気付かない: {self:?}");
    }

    /// 出来事の直後に操作が続いても、必ず検知する。
    fn something_amid_everything(mut self) {
        for _ in 0..self.dice.below(10) {
            let act = self.dice.pick(&ACTS);
            self.act(act);
            let count = self.dice.pick(&[0, 1, 2, 5, 30]);
            self.stays_quiet(count, "操作のあと");
        }
        // 一度は、全体が見えている。
        self.uncover();
        let size = self.bench.window.visible;
        // タイトルバーがほとんどの大きさだと、色の条件では帯も数えるので、帯の色と見分けられない。
        self.bench
            .place(Rect::new(500, 500, size.w, size.h.max(120)));
        self.stays_quiet(40, "起きる前");
        self.change(200);
        for _ in 0..15 {
            let act = self.dice.pick(&MILD);
            self.act(act);
            let Rect { x, y, w, h } = self.bench.window.visible;
            // 画面の外に出た分は切り取り、そのときの画面を新しい基準にするので、外には出さない。
            let place = Rect::new(x.clamp(20, 1_700), y.clamp(20, 850), w, h);
            self.bench.place(place);
            let count = self.dice.pick(&[0, 1, 2, 5, 30]);
            if self.run(count) {
                return;
            }
        }
        self.uncover();
        assert!(self.run(60), "気付かない: {self:?}");
    }
}

impl std::fmt::Debug for Shuffle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let looks = (self.colors, self.stays_lit, self.has_title, self.knows_dpi);
        let condition = (self.trigger, self.hold_ms, self.region);
        write!(f, "{} {condition:?} {looks:?} {:?}", self.seed, self.log)
    }
}

/// 環境変数 `SHUFFLES` に「始め-終わり」を入れると、その番号の並びを試す。判定を変えたら、数千まで試すとよい。
#[test]
fn shuffled_windows_fire_only_for_events() {
    let wanted = std::env::var("SHUFFLES").unwrap_or_else(|_| "1-4".to_owned());
    let (first, last) = wanted.split_once('-').expect("始め-終わり");
    let number = |text: &str| text.parse::<u64>().expect("数");
    for seed in number(first)..=number(last) {
        for hold_ms in [0, 1_000] {
            for trigger in TRIGGERS {
                Shuffle::new(seed, trigger, hold_ms).nothing_then_something();
            }
            for trigger in [Trigger::Change, Trigger::ColorIn] {
                let shuffle = Shuffle::new(seed, trigger, hold_ms);
                if !shuffle.in_title() {
                    shuffle.something_amid_everything();
                }
            }
        }
    }
}

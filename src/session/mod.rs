//! 監視の状態機械。「停止中」「監視中」「検知した」「一時停止」の4つの状態を持つ。app から使う。
//!
//! 出来事([`Input`])を受け取り、状態を変え、するべきこと([`Action`])を返す。画面・音・監視ワーカーには
//! 触れず、時計も見ない(`now` は、起動からの経過ミリ秒を呼び出し側が渡す)。OS に依存しない。
//! 「検知」は、条件を満たすか監視先のウィンドウが閉じて、通知すること。「基準」は、変化を比べる元の画像。
//! 一時停止は、理由がなくなればいつも自分で再開する。利用者が手で再開する操作はない。

#![forbid(unsafe_code)]

use crate::health::Trouble;
use crate::judge::Renewal;
use crate::types::{AfterDetect, ClockTime};

/// エフェクトが終わってから判定を続けるまでの待ち(ミリ秒)。消えかけの姿を、画面の変化と取り違えないため。
const EFFECT_TAIL_MS: u32 = 500;

/// 自分のメニューやバナーを閉じてすぐ始めるときの、基準を取るまでの待ち(ミリ秒)。消えていくところが基準に写ると、消えたことを
/// 画面の変化と取り違えるため。
pub const FADE_SETTLE_MS: u32 = 500;

/// 範囲の選択を閉じてから、判定を続けるか基準を取るまでの待ち(ミリ秒)。選択画面の覆いが消えて、
/// 前面のウィンドウが戻るのを待つ。
pub const PICK_SETTLE_MS: u32 = 300;

/// エフェクトのあとと範囲の選択のあとの待ちのうち、長い方。時計が戻ったときも、基準を取るまでこれより長くは待たない。
const LONGEST_TAIL_MS: u32 = if EFFECT_TAIL_MS > PICK_SETTLE_MS {
    EFFECT_TAIL_MS
} else {
    PICK_SETTLE_MS
};

/// ロックやスリープから戻ってから、監視を再開するまでの待ち(ミリ秒)。画面が落ち着くのを待つ。
const RETURN_WAIT_MS: u64 = 2_000;

/// 監視の状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// 停止中。
    Idle,
    /// 監視中。
    Watching,
    /// 検知して通知した。次に始めるまで残る。
    Notified,
    /// 一時停止。
    Paused(PauseReason),
}

/// 一時停止の理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseReason {
    /// 範囲か、監視先のウィンドウの都合。
    Window(Trouble),
    /// 画面ロック、スリープ、リモートデスクトップの切断。
    Away,
    /// 離席から戻り、画面が落ち着くのを待っている。
    Returning,
    /// ディスプレイの構成が変わり、落ち着くのを待っている。
    DisplayChanged,
}

/// 状態機械の動きを変える設定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// 検知したあと、監視を止めるか続けるか。
    pub after_detect: AfterDetect,
    /// 通知を繰り返すなら、その間隔(ミリ秒)。
    pub repeat_every_ms: Option<u32>,
}

/// 検知したあと、監視がどうなるか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outlook {
    /// 終わった。利用者が始めるまで戻らない。
    Over,
    /// 自分で監視に戻る。
    Returns,
    /// バナーを閉じるなどして通知を止めると、監視に戻る。
    ReturnsWhenDismissed,
}

/// 状態機械に渡す出来事。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// 監視を始める(範囲を選んだ直後など)。`settle_ms` だけ待ってから基準を取り込む。
    Start {
        /// 基準を取り込むまでの待ち(ミリ秒)。フォーカスが戻るのを待つ。
        settle_ms: u32,
    },
    /// 監視を止める。検知したあとなら、停止中に戻る。
    Stop,
    /// 通知を止める(バナーを閉じる、Esc)。エフェクト・音・バナー・繰り返しを止め、「監視を続ける」なら監視に
    /// 戻る。テストのエフェクトも止める。
    Dismiss,
    /// 範囲の選択に入った。監視中なら判定を休む。
    PickOpened,
    /// 範囲の選択を取り消した。元の状態のまま続ける。
    PickCancelled,
    /// 条件を満たしたと、監視ワーカーが伝えてきた。
    Fired {
        /// 検知した時刻(表示用)。
        at: ClockTime,
    },
    /// 監視先のウィンドウが閉じた。検知の一種として通知する。
    Closed {
        /// 閉じた時刻(表示用)。
        at: ClockTime,
    },
    /// エフェクトが終わり、1つも出ていない状態になった。エフェクトを出さない通知でも、直後に送る。
    /// [`Action::StopEffects`] で消したときも、消えたら送る。
    EffectsFinished,
    /// テスト(「通知をテスト」や、エフェクトの「再生」)が始まった。監視中なら、[`Input::EffectsFinished`] まで
    /// 判定を休む。
    TrialStarted,
    /// 監視を続けられない問題が起きたか、その理由が変わった。監視ワーカーは、自分で判定を止めている。
    WindowTrouble(Trouble),
    /// [`Input::WindowTrouble`] の問題が解消した。
    WindowRecovered,
    /// 離席した(真)、戻った(偽)。離席は、画面ロック、スリープ、リモートデスクトップの切断のこと。
    Away(bool),
    /// ディスプレイの構成が変わった。
    DisplayChanged,
    /// ディスプレイの構成の変化が落ち着いた。
    DisplaySettled {
        /// 範囲がすべて画面の中にあるか。
        usable: bool,
    },
    /// [`Session::next_deadline`] の時刻になった(早くても遅くてもよい)。
    Tick,
}

/// 監視ワーカーへの指示。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerAction {
    /// 基準を捨てて監視を始める。`delay_ms` だけ待ってから基準を取り込む。
    Begin {
        /// 基準を取り込むまでの待ち(ミリ秒)。
        delay_ms: u32,
        /// 自分で監視に戻るときに、前の監視から引き継ぐもの。監視先のウィンドウも引き継ぐ。
        /// `None` なら利用者の操作で始めたので、監視先のウィンドウから選び直す。
        renewal: Option<Renewal>,
    },
    /// 監視をやめ、取り込んだ画面を捨てる。
    End,
    /// 基準と取り込んだ画面を捨てて休む。[`WorkerAction::End`] と違い、監視先のウィンドウは見続ける。
    /// 離席の間に閉じたことなどを知るため。続けるときは [`WorkerAction::Begin`] を出す。
    SuspendAndDropImages,
    /// 判定を休む。基準は保つ。監視先のウィンドウは見続ける。
    Suspend,
    /// 判定を続ける。基準は保つ。
    Proceed,
}

/// 出来事を受けて、app がするべきこと。返した順に行う。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Worker(WorkerAction),
    /// 検知を通知する(音、エフェクト、バナー、Windows の通知を同時に)。
    Alert(Detection),
    /// 通知の繰り返し。エフェクトと音だけを、もう一度出す。
    Repeat,
    /// エフェクトと音を止める。
    StopEffects,
    CloseBanner,
}

/// 何を検知したか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// 条件を満たした。
    Met,
    /// 監視先のウィンドウが閉じた。コピーの画面のように、終わると閉じるものにも気付けるように通知する。
    Closed,
}

/// 検知1回分の記録。画面の内容は含まない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detection {
    /// 検知した時刻。
    pub at: ClockTime,
    /// 監視していた時間。「監視を続ける」で戻ったときは、そこから計り直す。一時停止の間は含まない。
    pub elapsed_ms: u64,
    /// この監視で何回目か。始めるたびに1から数える。
    pub count: u32,
    /// 何を検知したか。
    pub cause: Cause,
}

/// 監視ワーカーの様子。出した指示から分かる範囲で覚え、余計な指示を出さないために使う。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkerState {
    /// 監視していない。基準も画面も持っていない。
    Ended,
    /// 判定している。
    Running,
    /// 判定を休んでいる([`WorkerAction::Suspend`] を出したか、問題が起きて自分から止まった)。
    Suspended,
    /// 基準を捨てて、監視先のウィンドウだけを見ている。
    Blank,
}

/// 利用者が画面の前にいるか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presence {
    Here,
    /// 離席中(画面ロック、スリープ、切断)。
    Away,
    /// 戻ったばかり。画面が落ち着く `until` までは、離席中と同じに扱う。
    Returning {
        /// 待ちが終わる時刻。
        until: u64,
    },
}

/// ディスプレイの構成。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Display {
    /// 範囲が見えている。
    Usable,
    /// 変わったばかりで、落ち着くのを待っている。
    Changing,
    /// 落ち着いたが、範囲が画面の外にある。
    Unusable,
}

/// 監視先のウィンドウが閉じたことの記録。
#[derive(Clone, Copy, Debug)]
struct Closing {
    /// 閉じた時刻。
    at: ClockTime,
    /// それまでに監視していた時間。
    elapsed_ms: u64,
}

/// 監視していた時間を計る。
#[derive(Clone, Copy, Debug, Default)]
struct Stopwatch {
    /// これまでに計った時間(ミリ秒)。
    counted_ms: u64,
    /// 計り始めた時刻。止まっていれば `None`。
    since: Option<u64>,
}

impl Stopwatch {
    fn elapsed_ms(&self, now: u64) -> u64 {
        let running = self.since.map_or(0, |since| now.saturating_sub(since));
        self.counted_ms.saturating_add(running)
    }

    /// 動かすか、止める。すでにそうなっていれば、何もしない。
    fn run(&mut self, now: u64, on: bool) {
        if on {
            self.since.get_or_insert(now);
        } else {
            self.counted_ms = self.elapsed_ms(now);
            self.since = None;
        }
    }
}

/// 監視の状態機械。出来事は [`Session::handle`] に渡す。
///
/// 一時停止の理由になる事実(ウィンドウの問題、ディスプレイの構成の変化など)は、状態とは別に覚えておく。
/// エフェクトの途中や離席中に起きたことを、監視に戻るときにまとめて判断するため。
///
/// [`Session::handle`] が戻ったときには、次のことがいつも成り立つ(tests の `World::check` が確かめる)。
///
/// - 判定している(`worker` が `Running`)のは、監視中で、休む理由(`playing`、`tail_until`、`picking`)が1つも
///   ないときだけ。監視中なら、利用者は画面の前にいる。
/// - 停止中なら、監視ワーカーは画面を持たない(`Ended`)。
/// - 検知したあとなら、監視に戻るときは `Blank`、戻らないなら `Ended`。どちらも基準は残っていない。
/// - 一時停止なら `Suspended`。ただし、検知、離席、ディスプレイの構成の変化で基準を捨てたあとは `Blank`。
/// - 検知してから基準を取り直すまで(`renewal` が `Again`)は、`Running` にも `Suspended` にもならない。
#[derive(Debug)]
pub struct Session {
    state: State,
    options: Options,
    /// 監視していた時間。「監視を続ける」で監視に戻ったら、計り直す。
    watched: Stopwatch,
    last: Option<Detection>,
    /// この監視で検知した回数。
    count: u32,
    worker: WorkerState,
    /// 次に自分で基準を取り直すときの引き継ぎ方。離席や構成の変化のあとなら、動きを見たことを引き継ぐ。検知の
    /// あとなら、初めから見直す。
    renewal: Renewal,

    presence: Presence,
    /// この監視の間に、離席かディスプレイの構成の変更で、監視できなかった時間がある。
    missed: bool,
    display: Display,
    /// まだ解消していない問題。
    trouble: Option<Trouble>,
    /// 監視先のウィンドウが閉じたこと。まだ通知していない。
    closed: Option<Closing>,

    /// エフェクト(テストを含む)が出ている。
    playing: bool,
    /// エフェクトか範囲の選択が終わったあと、判定を続けてよくなる時刻。過ぎたら `None`。
    tail_until: Option<u64>,
    /// 範囲の選択の途中。
    picking: bool,
    /// エフェクト、音、バナーのどれかが残っているかもしれない。音はエフェクトより長く鳴ることがある。
    leftovers: bool,

    /// この通知を繰り返している。検知したときの設定で決め、利用者が通知を止めるか、繰り返しをオフにしたら終わる。
    repeats: bool,
    /// 次に繰り返す時刻。検知したあとの間だけ意味を持つ。
    repeat_at: Option<u64>,
}

impl Session {
    /// 停止中の状態で作る。
    pub fn new(options: Options) -> Self {
        Self {
            state: State::Idle,
            options,
            watched: Stopwatch::default(),
            last: None,
            count: 0,
            worker: WorkerState::Ended,
            renewal: Renewal::Resumed,
            presence: Presence::Here,
            missed: false,
            display: Display::Usable,
            trouble: None,
            closed: None,
            playing: false,
            tail_until: None,
            picking: false,
            leftovers: false,
            repeats: false,
            repeat_at: None,
        }
    }

    /// 設定が変わった。監視中でもすぐ効く。
    ///
    /// 繰り返しの間隔は、変えたところから数え直す。繰り返しをオンにしたことは、次の検知から効く。オフにしてから
    /// 戻したときも同じ。今の通知のバナーはもう閉じているかもしれず、繰り返しを止める手段がなくなるため。
    pub fn set_options(&mut self, now: u64, options: Options) {
        let changed = options.repeat_every_ms != self.options.repeat_every_ms;
        if changed && self.repeats {
            self.repeats = options.repeat_every_ms.is_some();
            self.repeat_at = options.repeat_every_ms.map(|every| after(now, every));
        }
        self.options = options;
        if self.moves_on_after_effects() && !self.playing && self.tail_until.is_none() {
            // エフェクトはもう終わっている。次の Tick で、監視に戻るか、監視を終える。
            self.tail_until = Some(now);
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// 出来事を受け取り、するべきことを返す。
    ///
    /// 期限が過ぎていても、出来事を先に扱う。利用者は、画面に見えていた状態に対して操作しているので。
    pub fn handle(&mut self, now: u64, input: Input) -> Vec<Action> {
        let mut out = Vec::new();
        self.apply(now, input, &mut out);
        self.advance(now, &mut out);
        out
    }

    /// 次に [`Input::Tick`] を送ってほしい時刻。なければ `None`(タイマーを止めてよい)。
    ///
    /// 出来事を渡したあとと、設定を変えたあとに見直す。停止中は CPU を使わないよう、常に `None`。
    pub fn next_deadline(&self) -> Option<u64> {
        let here = self.presence == Presence::Here;
        let returning = match self.presence {
            Presence::Returning { until } => Some(until),
            Presence::Here | Presence::Away => None,
        };
        let waits = match self.state {
            State::Idle => [None, None, None],
            State::Watching => [self.tail_until, None, None],
            State::Notified => [
                returning,
                self.tail_until
                    .filter(|_| here && self.moves_on_after_effects()),
                self.repeat_at
                    .filter(|_| here && !self.playing && !self.picking),
            ],
            // 閉じたことは、エフェクトが終わって少したってから通知する。
            State::Paused(_) => [
                returning,
                self.tail_until.filter(|_| here && self.closed.is_some()),
                None,
            ],
        };
        waits.into_iter().flatten().min()
    }

    /// 検知したあと、監視がどうなるか。ほかの状態では [`Outlook::Over`]。
    pub fn outlook(&self) -> Outlook {
        if !self.goes_on() {
            Outlook::Over
        } else if self.returns_by_itself() {
            Outlook::Returns
        } else {
            Outlook::ReturnsWhenDismissed
        }
    }

    /// 監視していた時間(ミリ秒)。監視中と一時停止のときだけある。一時停止の間は進まない。
    pub fn elapsed_ms(&self, now: u64) -> Option<u64> {
        matches!(self.state, State::Watching | State::Paused(_))
            .then(|| self.watched.elapsed_ms(now))
    }

    /// 直近の検知。次に監視を始めるまで残る。
    pub fn last_detection(&self) -> Option<Detection> {
        self.last
    }

    /// この監視の間に、離席かディスプレイの構成の変更で、監視できなかった時間があるか。次に始めるまで変わらない。
    pub fn missed_while_away(&self) -> bool {
        self.missed
    }

    /// 出来事ごとの処理。過ぎた期限は、このあと `advance` が片付ける。
    fn apply(&mut self, now: u64, input: Input, out: &mut Vec<Action>) {
        match input {
            Input::Start { settle_ms } => self.start(now, settle_ms, out),
            Input::Stop => self.stop(now, out),
            Input::Dismiss if self.state == State::Notified => self.dismiss(now, out),
            // 監視に戻ったあとも、音は鳴り続けていることがある。テストのエフェクトもここで止める。
            Input::Dismiss => self.clear_leftovers(now, out),
            Input::PickOpened => {
                self.picking = true;
                self.suspend_worker(out);
            }
            Input::PickCancelled => {
                if std::mem::take(&mut self.picking) {
                    // 前面のウィンドウが戻りきる前の見た目で、判定したり基準を取ったりしない。
                    let until = after(now, PICK_SETTLE_MS);
                    self.tail_until = Some(self.tail_until.map_or(until, |tail| tail.max(until)));
                }
            }
            Input::Fired { at } => {
                // 判定していないときに届いたものは、行き違いなので捨てる。
                if self.state == State::Watching && self.worker == WorkerState::Running {
                    self.detect(now, at, self.watched.elapsed_ms(now), Cause::Met, out);
                }
            }
            Input::Closed { at } => {
                // 監視を終えたあとに届いたものは、行き違いなので捨てる。通知は、してよくなってから advance が行う。
                if self.worker != WorkerState::Ended {
                    let elapsed_ms = self.watched.elapsed_ms(now);
                    self.closed.get_or_insert(Closing { at, elapsed_ms });
                }
            }
            Input::EffectsFinished => {
                if self.playing {
                    self.playing = false;
                    self.tail_until = Some(after(now, EFFECT_TAIL_MS));
                }
            }
            Input::TrialStarted => {
                self.effects_started();
                self.suspend_worker(out);
            }
            Input::WindowTrouble(trouble) => self.window_trouble(now, trouble, out),
            Input::WindowRecovered => {
                self.trouble = None;
                if self.display == Display::Unusable {
                    // 監視ワーカーは、範囲が画面の中にあることも確かめている。
                    self.display = Display::Usable;
                }
                self.reconsider(now, out);
            }
            Input::Away(true) => self.leave(now, out),
            Input::Away(false) => self.come_back(now),
            Input::DisplayChanged => {
                self.display = Display::Changing;
                self.display_moved(now, out);
            }
            Input::DisplaySettled { usable } => {
                self.display = if usable {
                    Display::Usable
                } else {
                    Display::Unusable
                };
                self.display_moved(now, out);
            }
            Input::Tick => {}
        }
    }

    /// 過ぎた期限を片付ける。いくつ過ぎていてもよい。
    fn advance(&mut self, now: u64, out: &mut Vec<Action>) {
        if let Presence::Returning { until } = self.presence
            && now >= until
        {
            self.presence = Presence::Here;
            self.reconsider(now, out);
        }
        self.tail_until = self.tail_until.filter(|&until| now < until);
        if self.returns_by_itself() && self.is_quiet() {
            self.rejoin(now, out);
        }
        self.report_closed(now, out);
        self.run_worker(now, out);
        self.repeat(now, out);
        if self.state == State::Notified && !self.goes_on() {
            // 検知したあとに「監視を停止」に変えた。もう監視に戻らないので、画面を捨てる。
            self.end_worker(out);
        }
    }

    /// 状態を変える。監視していた時間は、監視中にだけ進む。
    fn enter(&mut self, now: u64, state: State) {
        self.state = state;
        self.watched.run(now, state == State::Watching);
    }

    /// 監視を始め直す。前の検知の名残りは片付ける。
    fn start(&mut self, now: u64, settle_ms: u32, out: &mut Vec<Action>) {
        self.clear_leftovers(now, out);
        self.watched = Stopwatch::default();
        self.last = None;
        self.count = 0;
        self.missed = false;
        self.begin(now, settle_ms, None, out);
    }

    /// 監視を止めて停止中に戻る。
    fn stop(&mut self, now: u64, out: &mut Vec<Action>) {
        if self.state == State::Idle {
            return;
        }
        self.end_worker(out);
        self.clear_leftovers(now, out);
        self.enter(now, State::Idle);
    }

    /// 利用者が通知を止めた。「監視を続ける」なら監視に戻る。それ以外なら、検知した状態のまま残す。
    fn dismiss(&mut self, now: u64, out: &mut Vec<Action>) {
        self.clear_leftovers(now, out);
        self.repeats = false;
        self.repeat_at = None;
        if self.goes_on() {
            self.rejoin(now, out);
        }
    }

    /// 検知した状態にして、通知を出す。
    fn detect(
        &mut self,
        now: u64,
        at: ClockTime,
        elapsed_ms: u64,
        cause: Cause,
        out: &mut Vec<Action>,
    ) {
        self.count = self.count.saturating_add(1);
        let detection = Detection {
            at,
            elapsed_ms,
            count: self.count,
            cause,
        };
        self.last = Some(detection);
        self.enter(now, State::Notified);
        self.renewal = Renewal::Again;
        self.closed = None;
        self.repeats = self.options.repeat_every_ms.is_some();
        self.repeat_at = self.options.repeat_every_ms.map(|every| after(now, every));
        // エフェクトが写らないよう、始まる前に判定を止める。監視に戻るときは基準を取り直すので、画面は捨てる。
        if self.goes_on() {
            self.blank_worker(out);
        } else {
            self.end_worker(out);
        }
        self.effects_started();
        out.push(Action::Alert(detection));
    }

    /// 監視先のウィンドウが閉じていて、通知してよければ通知する。
    ///
    /// 離席の間と、ほかのエフェクトや範囲の選択の間は待つ。そのときに通知しても気付けない。
    fn report_closed(&mut self, now: u64, out: &mut Vec<Action>) {
        if matches!(self.state, State::Watching | State::Paused(_))
            && self.is_quiet()
            && !self.picking
            && let Some(Closing { at, elapsed_ms }) = self.closed
        {
            self.detect(now, at, elapsed_ms, Cause::Closed, out);
        }
    }

    /// 監視を続けられない問題が起きた。
    fn window_trouble(&mut self, now: u64, trouble: Trouble, out: &mut Vec<Action>) {
        // 監視を終えたあとに届いたものは、行き違いなので捨てる。
        if self.worker == WorkerState::Ended {
            return;
        }
        self.trouble = Some(trouble);
        match self.state {
            // 判定を休んでいる間なら、続けるときに run_worker が一時停止にする。
            State::Watching if self.worker == WorkerState::Running => {
                self.pause(now, PauseReason::Window(trouble), out);
            }
            State::Paused(_) => self.reconsider(now, out),
            State::Idle | State::Watching | State::Notified => {}
        }
    }

    /// 離席した。基準と画面を捨てる。検知したあとなら、戻るまでそのまま待つ。
    fn leave(&mut self, now: u64, out: &mut Vec<Action>) {
        if self.presence == Presence::Away {
            return;
        }
        self.presence = Presence::Away;
        self.missed |= self.worker != WorkerState::Ended;
        match self.state {
            State::Watching | State::Paused(PauseReason::Returning) => {
                self.pause(now, PauseReason::Away, out);
            }
            State::Paused(_) => self.blank_worker(out),
            State::Idle | State::Notified => {}
        }
    }

    /// 離席から戻った。画面が落ち着くまで待ってから、`advance` が続きを決める。
    fn come_back(&mut self, now: u64) {
        if self.presence != Presence::Away {
            return;
        }
        let until = now.saturating_add(RETURN_WAIT_MS);
        self.presence = Presence::Returning { until };
        if self.state == State::Paused(PauseReason::Away) {
            self.enter(now, State::Paused(PauseReason::Returning));
        }
        // 休んでいた繰り返しは、戻ったところで1回出す。
        self.repeat_at = self.repeat_at.map(|_| until);
    }

    /// ディスプレイの構成が変わった、または落ち着いた。
    fn display_moved(&mut self, now: u64, out: &mut Vec<Action>) {
        // ほかの理由で止まっていても、基準を捨てるので、その間の変化は分からない。
        self.missed |= self.display != Display::Usable && self.worker != WorkerState::Ended;
        match (self.state, self.blocker()) {
            // エフェクトなどで判定を休んでいても、画面の見た目が変わるので、基準を捨てて止まる。
            (State::Watching, Some(reason)) if self.display != Display::Usable => {
                self.pause(now, reason, out);
            }
            _ => self.reconsider(now, out),
        }
    }

    /// 一時停止の理由を見直す。理由がなくなっていれば監視中に戻る。
    fn reconsider(&mut self, now: u64, out: &mut Vec<Action>) {
        if !matches!(self.state, State::Paused(_)) || self.presence != Presence::Here {
            return;
        }
        match self.blocker() {
            Some(reason) => self.pause(now, reason, out),
            None => {
                self.enter(now, State::Watching);
                self.run_worker(now, out);
            }
        }
    }

    /// 監視を妨げているもの(離席を除く)。いくつもあれば、ほかの原因になりやすいものを選ぶ。
    fn blocker(&self) -> Option<PauseReason> {
        match self.display {
            Display::Changing => Some(PauseReason::DisplayChanged),
            Display::Unusable => Some(PauseReason::Window(Trouble::OffScreen)),
            Display::Usable => self.trouble.map(PauseReason::Window),
        }
    }

    /// 検知したあと、監視に戻る。監視していた時間は、ここから計り直す。
    fn rejoin(&mut self, now: u64, out: &mut Vec<Action>) {
        // 利用者の操作で呼ばれたのなら、もう離席から戻っている。
        self.presence = Presence::Here;
        if self.closed.is_some() {
            // 始め直しても、見るものがない。閉じたことを report_closed が通知する。
            self.enter(now, State::Watching);
            return;
        }
        self.watched = Stopwatch::default();
        if let Some(reason) = self.blocker() {
            self.pause(now, reason, out);
            return;
        }
        self.enter(now, State::Watching);
        // 範囲の選択の途中なら、覆いが写らないよう、終わってから run_worker が基準を取る。
        if !self.picking {
            self.begin(now, 0, Some(Renewal::Again), out);
        }
    }

    /// 検知したあと、監視に戻ることになっているか。
    ///
    /// ウィンドウが閉じたのなら、見るものがもうないので戻らない。検知したときに監視を終えていたら、あとで
    /// 「監視を続ける」に変えても、次に始めるまで戻らない。
    fn goes_on(&self) -> bool {
        self.state == State::Notified
            && self.options.after_detect == AfterDetect::Continue
            && self.last.is_some_and(|last| last.cause == Cause::Met)
            && self.worker != WorkerState::Ended
    }

    /// 利用者の操作を待たずに、監視に戻るか。繰り返すなら、利用者が止めるまで待つ。
    fn returns_by_itself(&self) -> bool {
        self.goes_on() && !self.repeats
    }

    /// 検知したあと、エフェクトが終わったら、監視に戻るか監視を終えるか、どちらかをすることになっているか。
    fn moves_on_after_effects(&self) -> bool {
        let ends =
            self.state == State::Notified && self.worker != WorkerState::Ended && !self.goes_on();
        ends || self.returns_by_itself()
    }

    /// 利用者が画面の前にいて、エフェクトも、その直後の待ちもないか。
    fn is_quiet(&self) -> bool {
        self.presence == Presence::Here && !self.playing && self.tail_until.is_none()
    }

    /// 一時停止に入るか、その理由を変える。範囲やウィンドウの都合なら基準を保ち、離席とディスプレイの構成の
    /// 変化なら捨てる。
    fn pause(&mut self, now: u64, reason: PauseReason, out: &mut Vec<Action>) {
        self.enter(now, State::Paused(reason));
        if self.worker == WorkerState::Running {
            // 範囲やウィンドウの都合なら、監視ワーカーは自分で判定を止めている。
            self.worker = WorkerState::Suspended;
        }
        if self.display != Display::Usable || self.presence != Presence::Here {
            self.blank_worker(out);
        }
    }

    /// 基準を取り直して監視中に入る。
    ///
    /// 残っている問題は、監視ワーカーが改めて伝えてくるので、それまでのものは忘れる。利用者の操作で始めた
    /// のなら、離席から戻り、範囲の選択も終わっている。
    fn begin(&mut self, now: u64, settle_ms: u32, renewal: Option<Renewal>, out: &mut Vec<Action>) {
        // 消えかけのエフェクトや選択画面の覆いが、基準に写らないようにする。
        let tail_ms = self.tail_until.take().map_or(0, |until| {
            u32::try_from(until.saturating_sub(now))
                .map_or(LONGEST_TAIL_MS, |ms| ms.min(LONGEST_TAIL_MS))
        });
        self.presence = Presence::Here;
        self.display = Display::Usable;
        self.trouble = None;
        self.closed = None;
        self.picking = false;
        self.renewal = Renewal::Resumed;
        self.enter(now, State::Watching);
        self.worker = WorkerState::Running;
        out.push(Action::Worker(WorkerAction::Begin {
            delay_ms: settle_ms.max(tail_ms),
            renewal,
        }));
    }

    /// 監視中なのに判定が止まっていて、休む理由がもうなければ、判定を続ける。
    ///
    /// 休む理由(エフェクト、その直後の待ち、範囲の選択)は、同時にいくつもありうる。
    fn run_worker(&mut self, now: u64, out: &mut Vec<Action>) {
        if self.state != State::Watching
            || self.worker == WorkerState::Running
            || self.playing
            || self.tail_until.is_some()
            || self.picking
            || self.closed.is_some()
        {
            return;
        }
        if let Some(reason) = self.blocker() {
            self.pause(now, reason, out);
        } else if self.worker == WorkerState::Suspended {
            self.worker = WorkerState::Running;
            out.push(Action::Worker(WorkerAction::Proceed));
        } else {
            self.begin(now, 0, Some(self.renewal), out);
        }
    }

    fn suspend_worker(&mut self, out: &mut Vec<Action>) {
        if self.state == State::Watching && self.worker == WorkerState::Running {
            self.worker = WorkerState::Suspended;
            out.push(Action::Worker(WorkerAction::Suspend));
        }
    }

    /// 基準と画面を捨てさせる。監視先のウィンドウは見続けさせる。
    fn blank_worker(&mut self, out: &mut Vec<Action>) {
        if matches!(self.worker, WorkerState::Running | WorkerState::Suspended) {
            self.worker = WorkerState::Blank;
            out.push(Action::Worker(WorkerAction::SuspendAndDropImages));
        }
    }

    /// 監視をやめさせ、画面を捨てさせる。
    fn end_worker(&mut self, out: &mut Vec<Action>) {
        if self.worker != WorkerState::Ended {
            self.worker = WorkerState::Ended;
            out.push(Action::Worker(WorkerAction::End));
        }
    }

    fn effects_started(&mut self) {
        self.playing = true;
        self.tail_until = None;
        self.leftovers = true;
    }

    /// 残っているかもしれないエフェクト、音、バナーを片付ける。エフェクトは、終わったという出来事を待たずに、
    /// 消えたものとして進める。
    fn clear_leftovers(&mut self, now: u64, out: &mut Vec<Action>) {
        if !std::mem::take(&mut self.leftovers) {
            return;
        }
        if self.playing {
            self.playing = false;
            self.tail_until = Some(after(now, EFFECT_TAIL_MS));
        }
        out.push(Action::StopEffects);
        out.push(Action::CloseBanner);
    }

    /// 時刻が来ていれば、エフェクトと音をもう一度出す。前のエフェクトが続いていれば、終わるまで待つ。
    fn repeat(&mut self, now: u64, out: &mut Vec<Action>) {
        let here = self.presence == Presence::Here;
        if self.state != State::Notified || !here || self.playing || self.picking {
            return;
        }
        if let (Some(at), Some(every)) = (self.repeat_at, self.options.repeat_every_ms)
            && now >= at
        {
            // 遅れて出したときに立て続けにならないよう、出したところから数える。
            self.repeat_at = Some(after(now, every));
            self.effects_started();
            out.push(Action::Repeat);
        }
    }
}

/// `now` の `ms` あとの時刻。端の値でもあふれない。
fn after(now: u64, ms: u32) -> u64 {
    now.saturating_add(u64::from(ms))
}

#[cfg(test)]
mod tests;

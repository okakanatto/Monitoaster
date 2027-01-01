//! session の単体試験。

#![forbid(unsafe_code)]

use super::*;
use crate::random::Rng;
use PauseReason::{Away, DisplayChanged, Returning, Window};
use State::{Idle, Notified, Paused, Watching};
use Trouble::{
    Covered, Minimized, Moved, OffScreen, OtherDesktop, OutOfWindow, Resized, Unreadable,
};

/// 大きいボタンを押す。監視していなければ始め、していれば止める。通知したあとで、監視に戻ることになっていても止める。
fn toggle(s: &mut Session, now: u64) -> Vec<Action> {
    let goes_on = s.goes_on();
    s.handle(
        now,
        match s.state() {
            Notified if goes_on => Input::Stop,
            Idle | Notified => Input::Start { settle_ms: 0 },
            Watching | Paused(_) => Input::Stop,
        },
    )
}

/// 待ち時間。試験の時刻は、これらから作る。待ち時間の定数を変えても、関係のない試験が落ちないように。
const TAIL: u64 = EFFECT_TAIL_MS as u64;
const SETTLE: u64 = PICK_SETTLE_MS as u64;
const RETURN: u64 = RETURN_WAIT_MS;

const AT: ClockTime = ClockTime {
    hour: 14,
    minute: 32,
    second: 10,
};
const FIRED: Input = Input::Fired { at: AT };
const CLOSED: Input = Input::Closed { at: AT };
const SETTLED: Input = Input::DisplaySettled { usable: true };
const SETTLED_OUTSIDE: Input = Input::DisplaySettled { usable: false };

const END: Action = Action::Worker(WorkerAction::End);
const SUSPEND_AND_DROP_IMAGES: Action = Action::Worker(WorkerAction::SuspendAndDropImages);
const SUSPEND: Action = Action::Worker(WorkerAction::Suspend);
const PROCEED: Action = Action::Worker(WorkerAction::Proceed);
const STOP_EFFECTS: Action = Action::StopEffects;
const CLOSE_BANNER: Action = Action::CloseBanner;

const TROUBLES: [Trouble; 8] = [
    Covered,
    Minimized,
    OtherDesktop,
    Moved,
    Resized,
    OutOfWindow,
    OffScreen,
    Unreadable,
];

fn begin(delay_ms: u32) -> Action {
    Action::Worker(WorkerAction::Begin {
        delay_ms,
        renewal: None,
    })
}

/// 検知のあと、「監視を続ける」で戻るときの指示。
fn rejoin(delay_ms: u32) -> Action {
    Action::Worker(WorkerAction::Begin {
        delay_ms,
        renewal: Some(Renewal::Again),
    })
}

/// 中断から自分で再開するときの指示。動きを見たことを引き継ぐ。
fn begin_again() -> Action {
    Action::Worker(WorkerAction::Begin {
        delay_ms: 0,
        renewal: Some(Renewal::Resumed),
    })
}

fn alert(elapsed_ms: u64, count: u32) -> Action {
    Action::Alert(Detection {
        at: AT,
        elapsed_ms,
        count,
        cause: Cause::Met,
    })
}

/// ウィンドウが閉じたことの通知。
fn alert_closed(elapsed_ms: u64, count: u32) -> Action {
    Action::Alert(Detection {
        at: AT,
        elapsed_ms,
        count,
        cause: Cause::Closed,
    })
}

const STOP: Options = Options {
    after_detect: AfterDetect::Stop,
    repeat_every_ms: None,
};
const STOP_REPEAT: Options = Options {
    repeat_every_ms: Some(30_000),
    ..STOP
};
const CONTINUE: Options = Options {
    after_detect: AfterDetect::Continue,
    ..STOP
};
const CONTINUE_REPEAT: Options = Options {
    after_detect: AfterDetect::Continue,
    ..STOP_REPEAT
};

/// 時刻 0 に監視を始めたところ。
fn watching(options: Options) -> Session {
    let mut s = Session::new(options);
    assert_eq!(toggle(&mut s, 0), [begin(0)]);
    s
}

/// 時刻 0 に監視を始め、出来事を順に渡したところ。
fn after_inputs(options: Options, inputs: &[(u64, Input)]) -> Session {
    let mut s = watching(options);
    for &(now, input) in inputs {
        s.handle(now, input);
    }
    s
}

/// 期限ごとに Tick を送りながら `until` まで進める。返した指示を時刻とともに集める。
fn run(s: &mut Session, until: u64) -> Vec<(u64, Vec<Action>)> {
    let mut log = Vec::new();
    while let Some(at) = s.next_deadline().filter(|&at| at <= until) {
        log.push((at, s.handle(at, Input::Tick)));
        assert!(s.next_deadline() > Some(at) || s.next_deadline().is_none());
    }
    log.retain(|(_, actions)| !actions.is_empty());
    log
}

// ---- 状態×入力の表 ----

/// 表の入力を渡す前の様子。時刻 0 に作る。待っているものは、入力を渡す時刻 100 には、まだどれも過ぎていない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    Idle,
    Watching,
    /// 検知した。「監視を停止」。
    Stopped,
    /// 検知した。「監視を続ける」。
    Continuing,
    /// ウィンドウが閉じた。「監視を続ける」。
    Closed,
    Minimized,
    Away,
    /// 離席から戻ったばかり。
    Returned,
    DisplayChanging,
    /// ディスプレイの構成が変わって、範囲が画面の外に出た。
    Outside,
}

impl Before {
    const ALL: [Self; 10] = [
        Self::Idle,
        Self::Watching,
        Self::Stopped,
        Self::Continuing,
        Self::Closed,
        Self::Minimized,
        Self::Away,
        Self::Returned,
        Self::DisplayChanging,
        Self::Outside,
    ];

    fn session(self) -> Session {
        let (options, inputs) = match self {
            Self::Idle => return Session::new(STOP),
            Self::Watching => (STOP, vec![]),
            Self::Stopped => (STOP, vec![FIRED]),
            Self::Continuing => (CONTINUE, vec![FIRED]),
            Self::Closed => (CONTINUE, vec![CLOSED]),
            Self::Minimized => (STOP, vec![Input::WindowTrouble(Minimized)]),
            Self::Away => (STOP, vec![Input::Away(true)]),
            Self::Returned => (STOP, vec![Input::Away(true), Input::Away(false)]),
            Self::DisplayChanging => (STOP, vec![Input::DisplayChanged]),
            Self::Outside => (STOP, vec![Input::DisplayChanged, SETTLED_OUTSIDE]),
        };
        let inputs: Vec<_> = inputs.into_iter().map(|input| (0, input)).collect();
        after_inputs(options, &inputs)
    }

    fn state(self) -> State {
        match self {
            Self::Idle => Idle,
            Self::Watching => Watching,
            Self::Stopped | Self::Continuing | Self::Closed => Notified,
            Self::Minimized => Paused(Window(Minimized)),
            Self::Away => Paused(Away),
            Self::Returned => Paused(Returning),
            Self::DisplayChanging => Paused(DisplayChanged),
            Self::Outside => Paused(Window(OffScreen)),
        }
    }
}

/// すべての様子で、すべての入力を1つずつ試す。
#[test]
fn every_input_in_every_state() {
    /// 入力を渡す前の様子、渡したあとの状態、返す指示。
    type Row = (Before, State, Vec<Action>);
    /// 状態は変わらない。
    fn stays(before: Before, actions: &[Action]) -> Row {
        (before, before.state(), actions.to_vec())
    }
    fn goes(before: Before, state: State, actions: &[Action]) -> Row {
        (before, state, actions.to_vec())
    }
    // どの様子からでも始められる。通知のエフェクトが出ていれば、消えるのを待ってから基準を取る。
    let starts = |settle_ms: u32| {
        Before::ALL.map(|before| match before.state() {
            Notified => {
                let delay_ms = settle_ms.max(EFFECT_TAIL_MS);
                goes(
                    before,
                    Watching,
                    &[STOP_EFFECTS, CLOSE_BANNER, begin(delay_ms)],
                )
            }
            _ => goes(before, Watching, &[begin(settle_ms)]),
        })
    };

    // 挙げていない様子では、何も起きない。
    let table: [(Input, Vec<Row>); 19] = [
        (Input::Start { settle_ms: 300 }, starts(300).to_vec()),
        (Input::Start { settle_ms: 0 }, starts(0).to_vec()),
        (
            Input::Stop,
            vec![
                goes(Before::Watching, Idle, &[END]),
                goes(Before::Stopped, Idle, &[STOP_EFFECTS, CLOSE_BANNER]),
                goes(Before::Continuing, Idle, &[END, STOP_EFFECTS, CLOSE_BANNER]),
                goes(Before::Closed, Idle, &[STOP_EFFECTS, CLOSE_BANNER]),
                goes(Before::Minimized, Idle, &[END]),
                goes(Before::Away, Idle, &[END]),
                goes(Before::Returned, Idle, &[END]),
                goes(Before::DisplayChanging, Idle, &[END]),
                goes(Before::Outside, Idle, &[END]),
            ],
        ),
        (
            Input::Dismiss,
            vec![
                stays(Before::Stopped, &[STOP_EFFECTS, CLOSE_BANNER]),
                goes(
                    Before::Continuing,
                    Watching,
                    &[STOP_EFFECTS, CLOSE_BANNER, rejoin(EFFECT_TAIL_MS)],
                ),
                stays(Before::Closed, &[STOP_EFFECTS, CLOSE_BANNER]),
            ],
        ),
        (Input::PickOpened, vec![stays(Before::Watching, &[SUSPEND])]),
        (Input::PickCancelled, vec![]),
        (
            FIRED,
            vec![goes(Before::Watching, Notified, &[END, alert(100, 1)])],
        ),
        (
            CLOSED,
            // 離席の間は、戻って画面が落ち着くまで待つ。
            vec![
                goes(Before::Watching, Notified, &[END, alert_closed(100, 1)]),
                goes(Before::Minimized, Notified, &[END, alert_closed(0, 1)]),
                goes(
                    Before::DisplayChanging,
                    Notified,
                    &[END, alert_closed(0, 1)],
                ),
                goes(Before::Outside, Notified, &[END, alert_closed(0, 1)]),
            ],
        ),
        (Input::EffectsFinished, vec![]),
        (
            Input::TrialStarted,
            vec![stays(Before::Watching, &[SUSPEND])],
        ),
        (
            Input::WindowTrouble(Covered),
            vec![
                goes(Before::Watching, Paused(Window(Covered)), &[]),
                goes(Before::Minimized, Paused(Window(Covered)), &[]),
            ],
        ),
        (
            Input::WindowTrouble(Minimized),
            vec![goes(Before::Watching, Paused(Window(Minimized)), &[])],
        ),
        (
            Input::WindowRecovered,
            vec![
                goes(Before::Minimized, Watching, &[PROCEED]),
                goes(Before::Outside, Watching, &[begin_again()]),
            ],
        ),
        (
            Input::Away(true),
            vec![
                goes(Before::Watching, Paused(Away), &[SUSPEND_AND_DROP_IMAGES]),
                stays(Before::Minimized, &[SUSPEND_AND_DROP_IMAGES]),
                goes(Before::Returned, Paused(Away), &[]),
            ],
        ),
        (
            Input::Away(false),
            vec![goes(Before::Away, Paused(Returning), &[])],
        ),
        (
            Input::DisplayChanged,
            vec![
                goes(
                    Before::Watching,
                    Paused(DisplayChanged),
                    &[SUSPEND_AND_DROP_IMAGES],
                ),
                goes(
                    Before::Minimized,
                    Paused(DisplayChanged),
                    &[SUSPEND_AND_DROP_IMAGES],
                ),
                goes(Before::Outside, Paused(DisplayChanged), &[]),
            ],
        ),
        (
            SETTLED,
            vec![
                goes(Before::DisplayChanging, Watching, &[begin_again()]),
                goes(Before::Outside, Watching, &[begin_again()]),
            ],
        ),
        (
            SETTLED_OUTSIDE,
            vec![
                goes(
                    Before::Watching,
                    Paused(Window(OffScreen)),
                    &[SUSPEND_AND_DROP_IMAGES],
                ),
                goes(
                    Before::Minimized,
                    Paused(Window(OffScreen)),
                    &[SUSPEND_AND_DROP_IMAGES],
                ),
                goes(Before::DisplayChanging, Paused(Window(OffScreen)), &[]),
            ],
        ),
        (Input::Tick, vec![]),
    ];

    for (input, rows) in &table {
        for before in Before::ALL {
            let listed = rows.iter().find(|row| row.0 == before);
            let (_, state, actions) = listed.cloned().unwrap_or_else(|| stays(before, &[]));
            let mut s = before.session();
            assert_eq!(s.state(), before.state(), "{before:?}");
            assert_eq!(s.handle(100, *input), actions, "{before:?} に {input:?}");
            assert_eq!(s.state(), state, "{before:?} に {input:?} のあと");
        }
    }
}

// ---- 検知したあと ----

/// 「監視を停止」: エフェクトは1回。通知を止めても、検知した状態は、次に始めるまで残る。
#[test]
fn detection_stays_until_the_next_start() {
    let mut s = watching(STOP);
    assert_eq!(s.handle(754_000, FIRED), [END, alert(754_000, 1)]);
    assert_eq!(s.handle(758_000, Input::EffectsFinished), []);
    assert_eq!(s.next_deadline(), None);
    assert_eq!(s.handle(9_999_999, Input::Tick), []);
    assert_eq!(
        s.handle(10_000_000, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER]
    );
    assert_eq!((s.state(), s.next_deadline()), (Notified, None));
    assert!(s.last_detection().is_some());
    // もう止めてあるので、もう一度止めても何も起きない。
    assert_eq!(s.handle(10_000_100, Input::Dismiss), []);
    assert_eq!(toggle(&mut s, 20_000_000), [begin(0)]);
    assert_eq!((s.state(), s.last_detection()), (Watching, None));
    // 「監視を停止」なら、停止中に戻る。
    let mut s = after_inputs(STOP, &[(0, FIRED), (100, Input::Dismiss)]);
    assert_eq!(s.handle(200, Input::Stop), []);
    assert_eq!(s.state(), Idle);
}

/// 「監視を停止」で繰り返しがオン: 一定の間隔でエフェクトを出し直す。利用者が通知を止めたら、もう繰り返さない。
#[test]
fn stop_with_repeat_repeats_until_dismissed() {
    let mut s = watching(STOP_REPEAT);
    s.handle(1_000, FIRED);
    s.handle(5_000, Input::EffectsFinished);
    assert_eq!(s.next_deadline(), Some(31_000));
    assert_eq!(s.handle(30_999, Input::Tick), []);
    assert_eq!(s.handle(31_000, Input::Tick), [Action::Repeat]);
    // エフェクトが終わるまでは、次を待つタイマーも要らない。
    assert_eq!(s.next_deadline(), None);
    s.handle(35_000, Input::EffectsFinished);
    assert_eq!(run(&mut s, 61_000), [(61_000, vec![Action::Repeat])]);
    assert_eq!(
        s.handle(62_000, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER]
    );
    assert_eq!((s.state(), s.next_deadline()), (Notified, None));
    // 止めたあとに間隔を変えても、離席から戻っても、また始まったりしない。
    s.set_options(70_000, STOP);
    s.set_options(70_000, STOP_REPEAT);
    s.handle(80_000, Input::Away(true));
    s.handle(90_000, Input::Away(false));
    assert_eq!(run(&mut s, 900_000), []);
}

/// 「監視を続ける」で繰り返しがオフ: エフェクトが終わって少したったら、自分で監視中に戻り、基準を取り直す。
/// 監視していた時間は、そこから計り直す。
#[test]
fn continue_without_repeat_returns_after_effects() {
    let mut s = watching(CONTINUE);
    assert_eq!(
        s.handle(60_000, FIRED),
        [SUSPEND_AND_DROP_IMAGES, alert(60_000, 1)]
    );
    assert_eq!(s.next_deadline(), None);
    assert_eq!(s.handle(64_000, Input::EffectsFinished), []);
    let back = 64_000 + TAIL;
    assert_eq!(s.next_deadline(), Some(back));
    assert_eq!(s.handle(back - 1, Input::Tick), []);
    assert_eq!(s.state(), Notified);
    // バナーは残す。
    assert_eq!(s.handle(back, Input::Tick), [rejoin(0)]);
    assert_eq!((s.state(), s.next_deadline()), (Watching, None));
    // 残っているバナーを押したら、バナーを閉じ、鳴り続けている音も止める。監視は続く。
    assert_eq!(
        s.handle(back + 500, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER]
    );
    assert_eq!(s.state(), Watching);
    assert_eq!(s.handle(back + 1_500, Input::Dismiss), []);
    assert_eq!(
        s.handle(back + 5_500, FIRED),
        [SUSPEND_AND_DROP_IMAGES, alert(5_500, 2)]
    );
}

/// 「監視を続ける」で繰り返しがオン: 検知した状態のまま、エフェクトを出し直す。通知を止めると監視中に戻り、
/// 基準を取り直す。
#[test]
fn continue_with_repeat_waits_for_dismissal() {
    let mut s = watching(CONTINUE_REPEAT);
    s.handle(0, FIRED);
    s.handle(4_000, Input::EffectsFinished);
    assert_eq!(run(&mut s, 30_000), [(30_000, vec![Action::Repeat])]);
    assert_eq!(s.state(), Notified);
    s.handle(34_000, Input::EffectsFinished);
    assert_eq!(
        s.handle(40_000, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER, rejoin(0)]
    );
    assert_eq!((s.state(), s.next_deadline()), (Watching, None));
    // 次の検知では、繰り返しの回数も初めから。
    assert_eq!(
        s.handle(50_000, FIRED),
        [SUSPEND_AND_DROP_IMAGES, alert(10_000, 2)]
    );
    s.handle(54_000, Input::EffectsFinished);
    assert_eq!(run(&mut s, 80_000), [(80_000, vec![Action::Repeat])]);
}

/// 消したばかりのエフェクトが基準に写らないよう、消えて少したってから基準を取る。
#[test]
fn baseline_waits_for_effects_to_vanish() {
    // エフェクトの途中で通知を止めた。
    let mut s = after_inputs(CONTINUE_REPEAT, &[(0, FIRED)]);
    assert_eq!(
        s.handle(1_000, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER, rejoin(EFFECT_TAIL_MS)]
    );
    // 遅れて届いた「エフェクトが終わった」では、何も起きない。
    assert_eq!(s.handle(1_020, Input::EffectsFinished), []);
    assert_eq!((s.state(), s.next_deadline()), (Watching, None));

    // エフェクトが終わって0.2秒後なら、残りだけ待つ。
    let mut s = after_inputs(
        CONTINUE_REPEAT,
        &[(0, FIRED), (4_000, Input::EffectsFinished)],
    );
    assert_eq!(
        s.handle(4_200, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER, rejoin(EFFECT_TAIL_MS - 200)]
    );

    // 停止中にテストの途中で監視を始めたら、エフェクトを消してから始める。
    let mut s = Session::new(STOP);
    assert_eq!(s.handle(0, Input::TrialStarted), []);
    assert_eq!(
        toggle(&mut s, 100),
        [STOP_EFFECTS, CLOSE_BANNER, begin(EFFECT_TAIL_MS)]
    );
    // 範囲を選んだ直後の待ちの方が長ければ、そちらに合わせる。
    let settle_ms = EFFECT_TAIL_MS + 200;
    let mut s = Session::new(STOP);
    s.handle(0, Input::TrialStarted);
    assert_eq!(
        s.handle(100, Input::Start { settle_ms })[2],
        begin(settle_ms)
    );
}

/// 前のエフェクトが終わっていなければ、繰り返しは終わるまで待つ。遅れて出したら、そこから間隔を数える。
#[test]
fn repeat_waits_for_running_effects() {
    let mut s = after_inputs(STOP_REPEAT, &[(0, FIRED), (4_000, Input::EffectsFinished)]);
    s.handle(29_000, Input::TrialStarted);
    assert_eq!(s.next_deadline(), None);
    assert_eq!(s.handle(30_000, Input::Tick), []);
    assert_eq!(s.handle(33_000, Input::EffectsFinished), [Action::Repeat]);
    s.handle(37_000, Input::EffectsFinished);
    assert_eq!(s.next_deadline(), Some(63_000));
}

/// Tick が何回分も遅れても、まとめて繰り返さない。
#[test]
fn late_tick_repeats_once() {
    let mut s = after_inputs(STOP_REPEAT, &[(0, FIRED), (4_000, Input::EffectsFinished)]);
    assert_eq!(s.handle(1_000_000, Input::Tick), [Action::Repeat]);
    assert_eq!(
        s.handle(1_000_000, Input::EffectsFinished),
        [],
        "すぐ次を出さない"
    );
    assert_eq!(s.next_deadline(), Some(1_030_000));
}

/// 離席中は繰り返しを休み、戻って画面が落ち着いたら1回出してから、間隔を数え直す。
#[test]
fn repeat_rests_while_away() {
    let mut s = after_inputs(STOP_REPEAT, &[(0, FIRED), (4_000, Input::EffectsFinished)]);
    assert_eq!(s.handle(10_000, Input::Away(true)), []);
    assert_eq!(s.state(), Notified);
    assert_eq!(s.next_deadline(), None);
    assert_eq!(s.handle(30_000, Input::Tick), []);
    assert_eq!(s.handle(500_000, Input::Away(false)), []);
    let back = 500_000 + RETURN;
    assert_eq!(s.next_deadline(), Some(back));
    assert_eq!(s.handle(back - 1, Input::Tick), []);
    assert_eq!(s.handle(back, Input::Tick), [Action::Repeat]);
    s.handle(back + 4_000, Input::EffectsFinished);
    assert_eq!(s.next_deadline(), Some(back + 30_000));
    // 次に繰り返す時刻より前に戻っても同じ。
    s.handle(back + 8_000, Input::Away(true));
    s.handle(back + 10_000, Input::Away(false));
    assert_eq!(
        run(&mut s, back + 10_000 + RETURN),
        [(back + 10_000 + RETURN, vec![Action::Repeat])]
    );
}

/// 検知したあとに離席しても、検知した状態のまま。「監視を続ける」なら、戻って画面が落ち着いてから監視に戻る。
#[test]
fn detection_survives_leaving() {
    let mut s = after_inputs(CONTINUE, &[(0, FIRED), (1_000, Input::Away(true))]);
    assert_eq!(s.handle(4_000, Input::EffectsFinished), []);
    assert_eq!(s.next_deadline(), None);
    assert_eq!(s.handle(60_000, Input::Tick), []);
    assert_eq!((s.state(), s.next_deadline()), (Notified, None));
    s.handle(100_000, Input::Away(false));
    let back = 100_000 + RETURN;
    assert_eq!(run(&mut s, 200_000), [(back, vec![rejoin(0)])]);
    assert_eq!(s.elapsed_ms(back + 1_000), Some(1_000));
}

/// 判定を休んでいる間や、監視していないときに届いた検知は、行き違いとして捨てる。
#[test]
fn stale_detection_is_ignored() {
    for held in [Input::TrialStarted, Input::PickOpened] {
        let mut s = after_inputs(STOP, &[(0, held)]);
        assert_eq!(s.handle(100, FIRED), []);
        assert_eq!(s.state(), Watching);
    }
    // 判定を再開したあとの検知は受け付ける。
    let mut s = after_inputs(STOP, &[(0, Input::PickOpened), (100, Input::PickCancelled)]);
    let released = 100 + SETTLE;
    assert_eq!(s.handle(released - 1, FIRED), []);
    assert_eq!(s.handle(released, Input::Tick), [PROCEED]);
    let fired = released + 100;
    assert_eq!(s.handle(fired, FIRED), [END, alert(fired, 1)]);
    assert_eq!(s.last_detection().map(|d| d.count), Some(1));
}

/// 検知の回数は、始めるたびに1から数える。「監視を続ける」の間は数え続ける。直近の検知は、次に監視を
/// 始めるまで残る。
#[test]
fn count_restarts_with_each_watch() {
    let mut s = watching(CONTINUE);
    assert_eq!(s.last_detection(), None);
    s.handle(1_000, FIRED);
    s.handle(2_000, Input::Dismiss);
    assert_eq!(s.last_detection().map(|d| d.count), Some(1));
    assert_eq!(s.handle(5_000, FIRED)[1], alert(3_000, 2));
    s.handle(6_000, Input::Stop);
    assert_eq!(s.last_detection().map(|d| d.count), Some(2));
    toggle(&mut s, 10_000);
    assert_eq!(s.last_detection(), None);
    assert_eq!(s.handle(13_000, FIRED)[1], alert(3_000, 1));

    // 上限でもあふれない。
    s.handle(14_000, Input::Dismiss);
    s.count = u32::MAX;
    assert_eq!(s.handle(15_000, FIRED)[1], alert(1_000, u32::MAX));
}

// ---- ウィンドウが閉じたとき ----

/// 監視中に閉じたら、検知の一種として通知する。見るものがもうないので、「監視を続ける」でも監視に戻らない。
#[test]
fn closing_is_a_detection() {
    for options in [STOP, CONTINUE, CONTINUE_REPEAT] {
        let mut s = watching(options);
        assert_eq!(s.handle(60_000, CLOSED), [END, alert_closed(60_000, 1)]);
        assert_eq!(s.state(), Notified);
        s.handle(64_000, Input::EffectsFinished);
        assert_eq!(
            s.next_deadline(),
            options
                .repeat_every_ms
                .map(|every| 60_000 + u64::from(every))
        );
        assert_eq!(
            s.handle(70_000, Input::Dismiss),
            [STOP_EFFECTS, CLOSE_BANNER]
        );
        assert_eq!((s.state(), s.next_deadline()), (Notified, None));
        assert_eq!(toggle(&mut s, 80_000), [begin(0)]);
    }
}

/// どの理由で一時停止していても、閉じたら通知する。離席の間に閉じたら、戻って画面が落ち着いてから、閉じた
/// 時刻とともに通知する。
#[test]
fn closing_while_paused_is_told() {
    for trouble in TROUBLES {
        let mut s = after_inputs(STOP, &[(10_000, Input::WindowTrouble(trouble))]);
        assert_eq!(s.handle(50_000, CLOSED), [END, alert_closed(10_000, 1)]);
    }
    let mut s = after_inputs(STOP, &[(10_000, Input::Away(true))]);
    let at = ClockTime { hour: 15, ..AT };
    assert_eq!(s.handle(20_000, Input::Closed { at }), []);
    assert_eq!(s.state(), Paused(Away));
    assert_eq!(s.handle(90_000, Input::Away(false)), []);
    let told = Detection {
        at,
        elapsed_ms: 10_000,
        count: 1,
        cause: Cause::Closed,
    };
    assert_eq!(
        run(&mut s, 200_000),
        [(90_000 + RETURN, vec![END, Action::Alert(told)])]
    );
}

/// エフェクトや範囲の選択の途中に閉じたら、終わってから通知する。
#[test]
fn closing_waits_for_effects_and_picking() {
    // 「監視を続ける」で通知している途中。次の通知として出し、基準は取りに行かない。
    let mut s = after_inputs(CONTINUE, &[(30_000, FIRED)]);
    assert_eq!(s.handle(31_000, CLOSED), []);
    assert_eq!(s.handle(34_000, Input::EffectsFinished), []);
    assert_eq!(
        run(&mut s, 100_000),
        [(34_000 + TAIL, vec![END, alert_closed(30_000, 2)])]
    );
    // 通知を止めたときも同じ。
    let mut s = after_inputs(CONTINUE_REPEAT, &[(30_000, FIRED), (31_000, CLOSED)]);
    assert_eq!(
        s.handle(32_000, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER]
    );
    assert_eq!(
        run(&mut s, 50_000),
        [(32_000 + TAIL, vec![END, alert_closed(30_000, 2)])]
    );
    // 監視中のテストと、範囲の選択。
    for (open, close, wait) in [
        (Input::TrialStarted, Input::EffectsFinished, TAIL),
        (Input::PickOpened, Input::PickCancelled, SETTLE),
    ] {
        for paused in [false, true] {
            let mut s = watching(STOP);
            if paused {
                s.handle(0, Input::WindowTrouble(Minimized));
            }
            s.handle(1_000, open);
            assert_eq!(s.handle(2_000, CLOSED), []);
            assert_eq!(s.handle(3_000, close), []);
            let elapsed_ms = if paused { 0 } else { 2_000 };
            assert_eq!(
                run(&mut s, 50_000),
                [(3_000 + wait, vec![END, alert_closed(elapsed_ms, 1)])]
            );
        }
    }
    // 通知する前に始め直したら、もう関係がない。
    let mut s = after_inputs(
        STOP,
        &[
            (0, Input::PickOpened),
            (100, CLOSED),
            (
                200,
                Input::Start {
                    settle_ms: PICK_SETTLE_MS,
                },
            ),
        ],
    );
    assert_eq!(run(&mut s, 50_000), []);
    assert_eq!(s.state(), Watching);
}

// ---- 判定を休む理由 ----

/// テストの間は判定を休み、終わって少したったら、同じ基準で続ける。
#[test]
fn trial_holds_until_its_effects_have_vanished() {
    let mut s = watching(STOP);
    assert_eq!(s.handle(1_000, Input::TrialStarted), [SUSPEND]);
    assert_eq!(s.handle(5_000, Input::EffectsFinished), []);
    let released = 5_000 + TAIL;
    assert_eq!(s.next_deadline(), Some(released));
    assert_eq!(s.handle(released - 1, Input::Tick), []);
    assert_eq!(s.handle(released, Input::Tick), [PROCEED]);
    // 続けて試したら、最後のエフェクトが終わるまで休む。
    assert_eq!(s.handle(7_000, Input::TrialStarted), [SUSPEND]);
    s.handle(8_000, Input::EffectsFinished);
    assert_eq!(s.handle(8_000 + TAIL - 1, Input::TrialStarted), []);
    assert_eq!(s.next_deadline(), None);
    assert_eq!(s.handle(8_000 + TAIL, Input::Tick), []);
    s.handle(10_000, Input::EffectsFinished);
    assert_eq!(run(&mut s, 20_000), [(10_000 + TAIL, vec![PROCEED])]);
    // 監視中のままなので、時間は止まらない。
    assert_eq!(s.elapsed_ms(20_000), Some(20_000));
}

/// 判定を休む理由が重なったら、すべてなくなるまで続けない。
#[test]
fn judging_resumes_only_when_every_reason_is_gone() {
    // エフェクトが先に終わる。
    let mut s = watching(STOP);
    assert_eq!(s.handle(0, Input::TrialStarted), [SUSPEND]);
    assert_eq!(s.handle(100, Input::PickOpened), []);
    s.handle(1_000, Input::EffectsFinished);
    assert_eq!(s.handle(1_000 + TAIL, Input::Tick), []);
    assert_eq!(s.next_deadline(), None);
    assert_eq!(s.handle(3_000, Input::PickCancelled), []);
    assert_eq!(s.handle(3_000 + SETTLE, Input::Tick), [PROCEED]);
    // 範囲の選択が先に終わる。
    assert_eq!(s.handle(4_000, Input::PickOpened), [SUSPEND]);
    assert_eq!(s.handle(4_100, Input::TrialStarted), []);
    assert_eq!(s.handle(4_200, Input::PickCancelled), []);
    assert_eq!(s.handle(5_000, Input::EffectsFinished), []);
    assert_eq!(s.handle(5_000 + TAIL, Input::Tick), [PROCEED]);
}

/// 範囲の選択を取り消したら、どの状態でも入る前のまま。判定は、前面が戻るのを待ってから続ける。
#[test]
fn cancelled_pick_changes_nothing() {
    for (setup, held) in [
        (vec![], true),
        (vec![(0, Input::Stop)], false),
        (vec![(0, FIRED)], false),
        (vec![(0, Input::WindowTrouble(Minimized))], false),
        (vec![(0, Input::Away(true))], false),
    ] {
        let mut s = after_inputs(STOP, &setup);
        let before = s.state();
        let expected = if held { vec![SUSPEND] } else { vec![] };
        assert_eq!(s.handle(100, Input::PickOpened), expected);
        assert_eq!(s.state(), before);
        assert_eq!(s.handle(200, Input::PickCancelled), []);
        assert_eq!(s.handle(200 + SETTLE - 1, Input::Tick), []);
        let expected = if held { vec![PROCEED] } else { vec![] };
        assert_eq!(s.handle(200 + SETTLE, Input::Tick), expected);
        assert_eq!(s.state(), before);
    }
}

/// 範囲の選択の覆いが出ている間は、自分で監視に戻っても基準を取らない。閉じてから取る。
#[test]
fn baseline_is_not_taken_under_the_pick_overlay() {
    let mut s = after_inputs(
        CONTINUE,
        &[
            (0, FIRED),
            (100, Input::PickOpened),
            (4_000, Input::EffectsFinished),
        ],
    );
    assert_eq!(run(&mut s, 60_000), []);
    assert_eq!(s.state(), Watching);
    assert_eq!(s.handle(60_000, Input::PickCancelled), []);
    assert_eq!(s.handle(60_000 + SETTLE, Input::Tick), [rejoin(0)]);
}

/// 範囲の選択の途中で監視を始めたときも、前面のウィンドウが戻るのを待ってから基準を取る。
#[test]
fn starting_right_after_a_cancelled_pick_waits() {
    let setup = [
        (0, Input::Stop),
        (1_000, Input::PickOpened),
        (2_000, Input::PickCancelled),
    ];
    let mut s = after_inputs(STOP, &setup);
    assert_eq!(toggle(&mut s, 2_000), [begin(PICK_SETTLE_MS)]);
    // 時間がたっていれば待たない。
    let mut s = after_inputs(STOP, &setup);
    assert_eq!(toggle(&mut s, 9_000), [begin(0)]);
}

/// テストのエフェクトも、通知を止める操作(Esc)で消せる。監視は続く。
#[test]
fn dismissal_stops_a_trial() {
    let mut s = after_inputs(STOP, &[(0, Input::TrialStarted)]);
    assert_eq!(
        s.handle(1_000, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER]
    );
    assert_eq!(s.state(), Watching);
    s.handle(1_050, Input::EffectsFinished);
    assert_eq!(run(&mut s, 10_000), [(1_000 + TAIL, vec![PROCEED])]);
    // 停止中も同じ。
    let mut s = Session::new(STOP);
    s.handle(0, Input::TrialStarted);
    assert_eq!(
        s.handle(1_000, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER]
    );
}

/// 監視を止めたら、出ているエフェクトとバナーも消す。
#[test]
fn stop_clears_leftovers() {
    let mut s = after_inputs(STOP, &[(0, Input::TrialStarted)]);
    assert_eq!(toggle(&mut s, 1_000), [END, STOP_EFFECTS, CLOSE_BANNER]);
    // もう消したので、次に始めて止めるときは余計な指示を出さない。
    assert_eq!(toggle(&mut s, 10_000), [begin(0)]);
    assert_eq!(toggle(&mut s, 11_000), [END]);
}

// ---- 範囲とウィンドウの都合 ----

/// 理由が解消したら、いつも自分で再開し、同じ基準で続ける。一時停止の間は、監視していた時間が進まない。
#[test]
fn recovery_resumes_with_same_baseline() {
    for trouble in TROUBLES {
        let mut s = watching(STOP);
        assert_eq!(s.handle(1_000, Input::WindowTrouble(trouble)), []);
        assert_eq!(s.state(), Paused(Window(trouble)));
        assert_eq!(s.elapsed_ms(2_000), Some(1_000));
        assert_eq!(s.handle(3_000, Input::WindowRecovered), [PROCEED]);
        assert_eq!((s.state(), s.next_deadline()), (Watching, None));
        assert_eq!(s.elapsed_ms(5_000), Some(3_000));
        assert_eq!(s.handle(10_000, FIRED), [END, alert(8_000, 1)]);
    }
}

/// 理由が変わっても一時停止のまま。大きいボタンは「監視を停止」になる。
#[test]
fn toggle_stops_a_paused_watch() {
    let mut s = after_inputs(STOP, &[(0, Input::WindowTrouble(Moved))]);
    assert_eq!(s.handle(100, Input::WindowTrouble(OutOfWindow)), []);
    assert_eq!(s.state(), Paused(Window(OutOfWindow)));
    assert_eq!(s.next_deadline(), None);
    assert_eq!(toggle(&mut s, 1_000), [END]);
    assert_eq!((s.state(), s.elapsed_ms(1_000)), (Idle, None));
}

/// 基準を取り直したら、それまでの問題は残らない。判定を休んで続けても、一時停止に戻らない。
#[test]
fn new_baseline_forgets_old_problems() {
    for problem in [Input::WindowTrouble(Moved), Input::DisplayChanged] {
        let setup = [(0, problem), (1_000, Input::Start { settle_ms: 0 })];
        let mut s = after_inputs(STOP, &setup);
        assert_eq!(s.handle(2_000, Input::PickOpened), [SUSPEND]);
        s.handle(3_000, Input::PickCancelled);
        assert_eq!(s.handle(3_000 + SETTLE, Input::Tick), [PROCEED]);
        assert_eq!(s.state(), Watching);
    }
    // 「監視を続ける」で戻ったあとは、その基準で続けられる。
    let mut s = after_inputs(CONTINUE, &[(0, FIRED), (4_000, Input::EffectsFinished)]);
    assert_eq!(s.handle(4_000 + TAIL, Input::Tick), [rejoin(0)]);
    s.handle(6_000, Input::WindowTrouble(Minimized));
    assert_eq!(s.handle(7_000, Input::WindowRecovered), [PROCEED]);
}

/// 判定を休んでいる間に起きた問題は覚えておき、監視に戻るときに一時停止にする。
#[test]
fn trouble_while_resting_pauses_later() {
    // 「監視を続ける」で、エフェクトが出ている途中。検知のあとは基準が古いので、戻ったら取り直す。
    let mut s = after_inputs(CONTINUE, &[(0, FIRED)]);
    assert_eq!(s.handle(1_000, Input::WindowTrouble(Minimized)), []);
    assert_eq!(s.state(), Notified);
    s.handle(4_000, Input::EffectsFinished);
    assert_eq!(s.handle(4_000 + TAIL, Input::Tick), []);
    assert_eq!(s.state(), Paused(Window(Minimized)));
    assert_eq!(s.elapsed_ms(5_000 + TAIL), Some(0));
    assert_eq!(s.handle(6_000, Input::WindowRecovered), [rejoin(0)]);

    // 監視中のテストと範囲の選択。
    let mut s = after_inputs(STOP, &[(0, Input::TrialStarted)]);
    assert_eq!(s.handle(1_000, Input::WindowTrouble(Moved)), []);
    assert_eq!(s.state(), Watching);
    s.handle(4_000, Input::EffectsFinished);
    s.handle(4_000 + TAIL, Input::Tick);
    assert_eq!(s.state(), Paused(Window(Moved)));
    assert_eq!(s.handle(5_000, Input::WindowRecovered), [PROCEED]);
    s.handle(6_000, Input::PickOpened);
    s.handle(6_100, Input::WindowTrouble(Covered));
    assert_eq!(s.handle(7_000, Input::PickCancelled), []);
    assert_eq!(s.handle(7_000 + SETTLE, Input::Tick), []);
    assert_eq!(s.state(), Paused(Window(Covered)));
}

/// 休んでいる間に起きて解消した問題では、一時停止にしない。
#[test]
fn trouble_gone_while_resting_is_forgotten() {
    let mut s = after_inputs(
        STOP,
        &[
            (0, Input::TrialStarted),
            (100, Input::WindowTrouble(Moved)),
            (900, Input::WindowRecovered),
            (4_000, Input::EffectsFinished),
        ],
    );
    assert_eq!(run(&mut s, 60_000), [(4_000 + TAIL, vec![PROCEED])]);
    assert_eq!(s.state(), Watching);
}

/// テストの途中で一時停止の理由が解消したら、監視中には戻るが、判定はエフェクトが終わるまで休む。
#[test]
fn resume_during_trial_keeps_resting() {
    let mut s = after_inputs(
        STOP,
        &[(0, Input::WindowTrouble(Moved)), (100, Input::TrialStarted)],
    );
    assert_eq!(s.handle(1_000, Input::WindowRecovered), []);
    assert_eq!(s.state(), Watching);
    assert_eq!(s.handle(1_100, FIRED), []);
    s.handle(4_000, Input::EffectsFinished);
    assert_eq!(run(&mut s, 60_000), [(4_000 + TAIL, vec![PROCEED])]);
}

// ---- 離席 ----

/// 戻って画面が落ち着いたら、基準を取り直して自分で続ける。見ていない時間があったことは、次に始めるまで残る。
#[test]
fn return_resumes_after_the_screen_settles() {
    let mut s = watching(STOP);
    assert!(!s.missed_while_away());
    assert_eq!(
        s.handle(1_000, Input::Away(true)),
        [SUSPEND_AND_DROP_IMAGES]
    );
    assert_eq!((s.state(), s.next_deadline()), (Paused(Away), None));
    // ロックとスリープの両方で届いても、二重に扱わない。
    assert_eq!(s.handle(2_000, Input::Away(true)), []);
    assert_eq!(s.handle(1_800_000, Input::Away(false)), []);
    assert_eq!(s.state(), Paused(Returning));
    let back = 1_800_000 + RETURN;
    assert_eq!(s.next_deadline(), Some(back));
    assert_eq!(s.handle(back - 1, Input::Tick), []);
    assert_eq!(s.handle(back, Input::Tick), [begin_again()]);
    assert_eq!((s.state(), s.next_deadline()), (Watching, None));
    assert_eq!(s.elapsed_ms(back + 1_000), Some(2_000));
    assert!(s.missed_while_away());
    s.handle(back + 2_000, FIRED);
    assert!(s.missed_while_away());
    toggle(&mut s, back + 8_000);
    assert!(!s.missed_while_away());
}

/// 検知から監視に戻ったあとの離席でも、動きを見たことを引き継いで続ける。
#[test]
fn return_after_a_detection_resumes_the_same_way() {
    let mut s = after_inputs(CONTINUE, &[(0, FIRED), (4_000, Input::EffectsFinished)]);
    assert_eq!(s.handle(4_000 + TAIL, Input::Tick), [rejoin(0)]);
    assert_eq!(
        s.handle(10_000, Input::Away(true)),
        [SUSPEND_AND_DROP_IMAGES]
    );
    s.handle(20_000, Input::Away(false));
    assert_eq!(
        run(&mut s, 60_000),
        [(20_000 + RETURN, vec![begin_again()])]
    );
}

/// 見ていない時間を覚えるのは、監視が続いている間だけ。
#[test]
fn being_away_matters_only_while_the_watch_goes_on() {
    let away = (5_000, Input::Away(true));
    for (options, setup, missed) in [
        (STOP, vec![(0, Input::Stop)], false),
        (STOP, vec![(0, FIRED)], false),
        (CONTINUE, vec![(0, CLOSED)], false),
        (CONTINUE, vec![(0, FIRED)], true),
        (STOP, vec![(0, Input::WindowTrouble(Minimized))], true),
    ] {
        let mut s = after_inputs(options, &setup);
        s.handle(away.0, away.1);
        assert_eq!(s.missed_while_away(), missed, "{setup:?}");
    }
}

/// 待っている間にまた離席したら、次に戻ってから数え直す。
#[test]
fn leaving_again_restarts_the_wait() {
    let mut s = after_inputs(
        STOP,
        &[
            (0, Input::Away(true)),
            (10_000, Input::Away(false)),
            (10_000 + RETURN - 1, Input::Away(true)),
        ],
    );
    assert_eq!((s.state(), s.next_deadline()), (Paused(Away), None));
    assert_eq!(s.handle(10_000 + RETURN, Input::Tick), []);
    s.handle(20_000, Input::Away(false));
    assert_eq!(
        run(&mut s, 60_000),
        [(20_000 + RETURN, vec![begin_again()])]
    );
}

/// 離席の間に問題や構成の変化があれば、戻ったときにその理由の一時停止になる。
#[test]
fn problems_while_away_show_up_on_return() {
    let mut s = after_inputs(
        STOP,
        &[
            (0, Input::Away(true)),
            (1_000, Input::WindowTrouble(Minimized)),
            (2_000, Input::DisplayChanged),
        ],
    );
    assert_eq!(s.state(), Paused(Away));
    s.handle(10_000, Input::Away(false));
    assert_eq!(s.handle(10_000 + RETURN, Input::Tick), []);
    assert_eq!(s.state(), Paused(DisplayChanged));
    // 並びが落ち着いても、ウィンドウの問題が残っていれば、その理由に変わる。
    assert_eq!(s.handle(11_000 + RETURN, SETTLED), []);
    assert_eq!(s.state(), Paused(Window(Minimized)));
    // 基準はもう捨てているので、取り直す。
    assert_eq!(s.handle(61_000, Input::WindowRecovered), [begin_again()]);
}

/// 離席の間に起きて解消した問題は、なかったことになる。
#[test]
fn problems_gone_while_away_do_not_matter() {
    let mut s = after_inputs(
        STOP,
        &[
            (0, Input::Away(true)),
            (100, Input::DisplayChanged),
            (200, Input::WindowTrouble(Moved)),
            (300, Input::WindowRecovered),
            (400, SETTLED),
            (10_000, Input::Away(false)),
        ],
    );
    assert_eq!(
        run(&mut s, 60_000),
        [(10_000 + RETURN, vec![begin_again()])]
    );
}

/// 一時停止している間に離席したら、基準と画面を捨てる。理由の表示は変えない。
#[test]
fn leaving_while_paused_discards_the_baseline() {
    let mut s = after_inputs(STOP, &[(0, Input::WindowTrouble(Minimized))]);
    assert_eq!(
        s.handle(3_000, Input::Away(true)),
        [SUSPEND_AND_DROP_IMAGES]
    );
    assert_eq!(s.state(), Paused(Window(Minimized)));
    assert_eq!(s.next_deadline(), None);
    s.handle(100_000, Input::Away(false));
    assert_eq!(run(&mut s, 200_000), []);
    assert_eq!(s.handle(200_000, Input::WindowRecovered), [begin_again()]);

    // 離席の間に解消していれば、画面が落ち着いてから再開する。
    let mut s = after_inputs(
        STOP,
        &[
            (0, Input::WindowTrouble(Minimized)),
            (1_000, Input::Away(true)),
            (2_000, Input::WindowRecovered),
            (10_000, Input::Away(false)),
        ],
    );
    assert_eq!(
        run(&mut s, 60_000),
        [(10_000 + RETURN, vec![begin_again()])]
    );
}

/// 利用者の操作があったなら、「戻った」という出来事を取りこぼしていても、席にいるものとして進める。
#[test]
fn user_action_means_the_user_is_back() {
    let start = Input::Start { settle_ms: 0 };
    let mut s = after_inputs(STOP_REPEAT, &[(0, Input::Away(true))]);
    assert_eq!(s.handle(1_000, start), [begin(0)]);
    assert_eq!(s.state(), Watching);
    s.handle(2_000, FIRED);
    s.handle(6_000, Input::EffectsFinished);
    assert_eq!(s.next_deadline(), Some(32_000));
    // 遅れて届いた「戻った」では、何も起きない。
    assert_eq!(s.handle(7_000, Input::Away(false)), []);
    assert_eq!(s.next_deadline(), Some(32_000));

    // 戻ってすぐの操作でも、「監視を続ける」はそのまま監視に戻る。
    let mut s = after_inputs(
        CONTINUE_REPEAT,
        &[
            (0, FIRED),
            (4_000, Input::EffectsFinished),
            (5_000, Input::Away(true)),
            (9_000, Input::Away(false)),
        ],
    );
    assert_eq!(
        s.handle(9_500, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER, rejoin(0)]
    );
    assert_eq!((s.state(), s.next_deadline()), (Watching, None));
}

// ---- ディスプレイの構成 ----

/// 構成が変わったら基準を捨て、落ち着いたときに範囲が画面の中にあれば、新しい基準で続ける。
#[test]
fn display_change_resumes_when_the_region_is_visible() {
    let mut s = watching(STOP);
    assert_eq!(
        s.handle(1_000, Input::DisplayChanged),
        [SUSPEND_AND_DROP_IMAGES]
    );
    assert_eq!(s.state(), Paused(DisplayChanged));
    // 続けて届くことがある。
    assert_eq!(s.handle(1_500, Input::DisplayChanged), []);
    assert_eq!(s.handle(3_500, SETTLED), [begin_again()]);

    // 画面の外に出たら、そのまま待つ。外れたモニターが戻れば続ける。
    s.handle(10_000, Input::DisplayChanged);
    assert_eq!(s.handle(12_000, SETTLED_OUTSIDE), []);
    assert_eq!(s.state(), Paused(Window(OffScreen)));
    assert_eq!(run(&mut s, 60_000), []);
    assert_eq!(s.handle(61_000, Input::DisplayChanged), []);
    assert_eq!(s.state(), Paused(DisplayChanged));
    assert_eq!(s.handle(63_000, SETTLED), [begin_again()]);

    // ウィンドウを見える所へ動かしたときも続ける。
    s.handle(70_000, Input::DisplayChanged);
    s.handle(72_000, SETTLED_OUTSIDE);
    s.handle(80_000, Input::WindowTrouble(Moved));
    assert_eq!(s.state(), Paused(Window(OffScreen)));
    assert_eq!(s.handle(81_000, Input::WindowRecovered), [begin_again()]);
    assert_eq!(s.state(), Watching);
}

/// 構成が変わるとウィンドウも動かされる。その間も理由は構成の変化のまま示す。
#[test]
fn display_change_outranks_window_trouble() {
    let mut s = after_inputs(STOP, &[(0, Input::DisplayChanged)]);
    assert_eq!(s.handle(100, Input::WindowTrouble(Resized)), []);
    assert_eq!(s.state(), Paused(DisplayChanged));
    assert_eq!(s.handle(1_000, Input::WindowRecovered), []);
    assert_eq!(s.handle(2_000, SETTLED), [begin_again()]);
}

/// 検知したあと、エフェクトの途中で構成が変わったら、監視に戻るときに判断する。
#[test]
fn display_change_while_detected_pauses_later() {
    for (settled, reason) in [
        (None, DisplayChanged),
        (Some(SETTLED_OUTSIDE), Window(OffScreen)),
    ] {
        let mut s = after_inputs(CONTINUE, &[(0, FIRED), (100, Input::DisplayChanged)]);
        if let Some(settled) = settled {
            s.handle(2_100, settled);
        }
        s.handle(4_000, Input::EffectsFinished);
        assert_eq!(s.state(), Notified);
        assert_eq!(s.handle(4_000 + TAIL, Input::Tick), []);
        assert_eq!(s.state(), Paused(reason));
        assert_eq!(s.handle(9_000, SETTLED), [rejoin(0)]);
    }
    // エフェクトが終わるまでに落ち着いていれば、止まらない。
    let mut s = after_inputs(
        CONTINUE,
        &[
            (0, FIRED),
            (100, Input::DisplayChanged),
            (2_100, SETTLED),
            (4_000, Input::EffectsFinished),
        ],
    );
    assert_eq!(s.handle(4_000 + TAIL, Input::Tick), [rejoin(0)]);
}

// ---- 設定の変更 ----

/// 繰り返しをやめることと間隔は、検知したあとに変えてもすぐ効く。オンにしたことは、次の検知から効く。
/// 閉じるバナーがもうないと、止められなくなるため。
#[test]
fn turning_repeat_on_waits_for_the_next_detection() {
    let every = |ms| Options {
        repeat_every_ms: Some(ms),
        ..STOP
    };
    let done = [(0, FIRED), (4_000, Input::EffectsFinished)];
    let mut s = after_inputs(STOP, &done);
    s.set_options(100_000, STOP_REPEAT);
    assert_eq!(run(&mut s, 900_000), []);
    let mut s = after_inputs(CONTINUE, &[(0, FIRED)]);
    s.set_options(1_000, CONTINUE_REPEAT);
    assert_eq!(s.outlook(), Outlook::Returns);
    s.handle(4_000, Input::EffectsFinished);
    assert_eq!(run(&mut s, 60_000), [(4_000 + TAIL, vec![rejoin(0)])]);

    let mut s = after_inputs(STOP_REPEAT, &done);
    assert_eq!(s.next_deadline(), Some(30_000));
    s.set_options(10_000, every(10_000));
    assert_eq!(s.next_deadline(), Some(20_000));
    // 間隔が同じなら、数え直さない。
    s.set_options(15_000, every(10_000));
    assert_eq!(s.next_deadline(), Some(20_000));
    s.set_options(16_000, STOP);
    assert_eq!(s.next_deadline(), None);
    assert_eq!(s.handle(500_000, Input::Tick), []);

    // オフにしたときにバナーを閉じるので、すぐオンに戻しても、今の通知は繰り返さない。
    let mut s = after_inputs(STOP_REPEAT, &done);
    s.set_options(10_000, STOP);
    s.set_options(12_000, STOP_REPEAT);
    assert_eq!(run(&mut s, 900_000), []);
    let mut s = after_inputs(CONTINUE_REPEAT, &[(0, FIRED)]);
    s.set_options(1_000, CONTINUE);
    s.set_options(2_000, CONTINUE_REPEAT);
    assert_eq!(s.outlook(), Outlook::Returns);
}

/// 検知したあとに監視がどうなるかは、今の設定だけでは決まらない。監視を終えていたら、「監視を続ける」に
/// 変えても戻らない。
#[test]
fn outlook_tells_whether_the_watch_goes_on() {
    for (options, expected) in [
        (STOP, Outlook::Over),
        (STOP_REPEAT, Outlook::Over),
        (CONTINUE, Outlook::Returns),
        (CONTINUE_REPEAT, Outlook::ReturnsWhenDismissed),
    ] {
        let mut s = after_inputs(options, &[(0, FIRED)]);
        assert_eq!(s.outlook(), expected);
        s.set_options(1_000, STOP);
        assert_eq!(s.outlook(), Outlook::Over);
    }
    let mut s = after_inputs(STOP, &[(0, FIRED)]);
    s.set_options(1_000, CONTINUE);
    assert_eq!(s.outlook(), Outlook::Over);
    // 閉じたウィンドウは、「監視を続ける」でも戻らない。
    let mut s = after_inputs(CONTINUE, &[(0, CLOSED)]);
    assert_eq!((s.state(), s.outlook()), (Notified, Outlook::Over));
    s.handle(1_000, Input::Stop);
    assert_eq!(s.outlook(), Outlook::Over);
}

/// 範囲の選択の途中には、繰り返しを出さない。
#[test]
fn repeat_rests_while_picking() {
    let mut s = after_inputs(STOP_REPEAT, &[(0, FIRED), (4_000, Input::EffectsFinished)]);
    s.handle(20_000, Input::PickOpened);
    assert_eq!(s.next_deadline(), None);
    assert_eq!(s.handle(40_000, Input::Tick), []);
    assert_eq!(s.handle(41_000, Input::PickCancelled), [Action::Repeat]);
}

/// 「監視を続ける」で繰り返しをやめたら、待つ理由がなくなるので監視に戻る。
#[test]
fn turning_repeat_off_lets_continue_go_on() {
    let mut s = after_inputs(
        CONTINUE_REPEAT,
        &[(0, FIRED), (4_000, Input::EffectsFinished)],
    );
    s.handle(5_000, Input::Tick);
    s.set_options(6_000, CONTINUE);
    assert_eq!(run(&mut s, 6_000), [(6_000, vec![rejoin(0)])]);
    assert_eq!(s.state(), Watching);
}

/// 検知したあとに「監視を停止」に変えたら、監視を終えて画面を捨てる。「監視を続ける」に変えても、監視は
/// もう終わっているので、次に始めるまで戻らない。
#[test]
fn changing_after_detect_while_detected() {
    let mut s = after_inputs(
        CONTINUE_REPEAT,
        &[(0, FIRED), (4_000, Input::EffectsFinished)],
    );
    s.handle(5_000, Input::Tick);
    s.set_options(6_000, STOP_REPEAT);
    assert_eq!(run(&mut s, 6_000), [(6_000, vec![END])]);
    assert_eq!(s.state(), Notified);
    // エフェクトの途中なら、終わったときに捨てる。
    let mut s = after_inputs(CONTINUE, &[(0, FIRED)]);
    s.set_options(1_000, STOP);
    assert_eq!(s.handle(4_000, Input::EffectsFinished), [END]);

    let mut s = after_inputs(STOP, &[(0, FIRED), (4_000, Input::EffectsFinished)]);
    // 監視を終えたあとに行き違いで届いた問題は、次の監視に持ち込まない。
    s.handle(4_100, Input::WindowTrouble(Minimized));
    s.set_options(5_000, CONTINUE);
    assert_eq!(run(&mut s, 60_000), []);
    assert_eq!(
        s.handle(60_000, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER]
    );
    assert_eq!(s.state(), Notified);
    assert_eq!(toggle(&mut s, 61_000), [begin(0)]);
}

// ---- 時刻 ----

/// 停止中は、直前に何があってもタイマーで起こさない。
#[test]
fn idle_never_asks_for_a_timer() {
    let mut s = Session::new(CONTINUE_REPEAT);
    for input in [
        Input::TrialStarted,
        Input::EffectsFinished,
        Input::Away(true),
        Input::Away(false),
        Input::DisplayChanged,
        Input::WindowTrouble(Minimized),
        CLOSED,
        Input::PickOpened,
    ] {
        assert_eq!(s.handle(0, input), []);
        assert_eq!((s.state(), s.next_deadline()), (Idle, None));
        assert_eq!(s.elapsed_ms(1_000), None);
    }
    // 停止中に起きたことは、次に始める監視に影響しない。
    assert_eq!(toggle(&mut s, 10_000)[2], begin(0));
    assert_eq!((s.state(), s.next_deadline()), (Watching, None));
}

/// 1回の Tick で複数の期限が過ぎていたら、順に片付ける。
#[test]
fn one_late_tick_settles_everything() {
    // 離席から戻ったあとの再開。
    let mut s = after_inputs(
        STOP,
        &[(0, Input::Away(true)), (10_000, Input::Away(false))],
    );
    assert_eq!(s.handle(99_000, Input::Tick), [begin_again()]);
    // エフェクトが終わって監視へ戻ろうとしたが、問題があったので一時停止。
    let mut s = after_inputs(
        CONTINUE,
        &[
            (0, FIRED),
            (1_000, Input::WindowTrouble(Minimized)),
            (4_000, Input::EffectsFinished),
        ],
    );
    assert_eq!(s.handle(99_000, Input::Tick), []);
    assert_eq!(s.state(), Paused(Window(Minimized)));
    assert_eq!(s.next_deadline(), None);
}

/// 期限が過ぎていても、利用者の操作は、画面に見えていた状態に対するものとして扱う。
#[test]
fn overdue_deadline_does_not_reinterpret_the_user() {
    // 監視に戻る時刻を過ぎていて、まだ戻っていない。
    let overdue = || after_inputs(CONTINUE, &[(0, FIRED), (4_000, Input::EffectsFinished)]);
    // バナーを閉じたら、監視に戻る。
    let mut s = overdue();
    let dismissed = s.handle(5_000, Input::Dismiss);
    assert_eq!(dismissed, [STOP_EFFECTS, CLOSE_BANNER, rejoin(0)]);
    assert_eq!(s.state(), Watching);
    // 「監視を停止」を押したら、戻らずに止まる。
    let mut s = overdue();
    assert_eq!(toggle(&mut s, 5_000), [END, STOP_EFFECTS, CLOSE_BANNER]);
    assert_eq!(s.state(), Idle);
}

/// 時刻が戻っても、端の値でも panic しない。
#[test]
fn extreme_clock_does_not_panic() {
    let mut s = Session::new(Options {
        repeat_every_ms: Some(u32::MAX),
        ..STOP
    });
    s.handle(
        u64::MAX,
        Input::Start {
            settle_ms: u32::MAX,
        },
    );
    assert_eq!(s.elapsed_ms(0), Some(0));
    assert_eq!(s.handle(0, FIRED), [END, alert(0, 1)]);
    s.handle(u64::MAX, Input::EffectsFinished);
    s.handle(u64::MAX, Input::Tick);
    s.handle(0, Input::Away(true));
    s.handle(u64::MAX, Input::Away(false));
    s.handle(0, Input::Tick);
    s.handle(0, Input::Stop);

    // エフェクトのあとの待ちは、時刻が戻っても、決まった上限を超えない。
    let mut s = after_inputs(
        CONTINUE_REPEAT,
        &[(1_000_000, FIRED), (1_004_000, Input::EffectsFinished)],
    );
    assert_eq!(
        s.handle(0, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER, rejoin(LONGEST_TAIL_MS)]
    );

    // 間隔が 0 でも、1回の呼び出しで1回しか出さない。
    let mut s = after_inputs(
        Options {
            repeat_every_ms: Some(0),
            ..STOP
        },
        &[(0, FIRED)],
    );
    assert_eq!(s.handle(0, Input::EffectsFinished), [Action::Repeat]);
}

// ---- 代表的な筋書き ----

/// 選んですぐ始まり、完了を通知し、通知を止めても結果は残る。
#[test]
fn watch_a_job_once() {
    let mut s = Session::new(STOP);
    // Ctrl+Alt+R、ドラッグ、離す。
    assert_eq!(s.handle(1_000, Input::PickOpened), []);
    let settle_ms = PICK_SETTLE_MS;
    assert_eq!(
        s.handle(4_000, Input::Start { settle_ms }),
        [begin(settle_ms)]
    );
    assert_eq!((s.state(), s.next_deadline()), (Watching, None));
    assert_eq!(s.elapsed_ms(64_000), Some(60_000));
    // 12分34秒後に完了。
    assert_eq!(s.handle(758_000, FIRED), [END, alert(754_000, 1)]);
    assert_eq!(s.state(), Notified);
    // エフェクトの途中で Esc。
    assert_eq!(
        s.handle(760_000, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER]
    );
    assert_eq!((s.state(), s.next_deadline()), (Notified, None));
    assert_eq!(s.handle(760_050, Input::EffectsFinished), []);
    assert_eq!(s.next_deadline(), None);
}

/// 毎日同じ場所を、ショートカットキー1回で始める。止めるのも同じキー。
#[test]
fn watch_the_same_place_again() {
    let mut s = Session::new(STOP);
    assert_eq!(toggle(&mut s, 0), [begin(0)]);
    s.handle(60_000, FIRED);
    s.handle(64_000, Input::EffectsFinished);
    // 検知の記録は、もう一度始めるまで残る。
    assert!(s.last_detection().is_some());
    assert_eq!(
        toggle(&mut s, 90_000),
        [STOP_EFFECTS, CLOSE_BANNER, begin(0)]
    );
    // 前の検知の名残りはない。
    assert_eq!(s.last_detection(), None);
    assert_eq!(s.elapsed_ms(91_000), Some(1_000));
    assert_eq!(toggle(&mut s, 92_000), [END]);
}

/// 検知のたびに通知し、放っておいても監視が続く。
#[test]
fn keep_watching_repeated_events() {
    let mut s = watching(CONTINUE);
    let mut started = 0;
    for count in 1..=20 {
        let fired = started + 100_000;
        assert_eq!(
            s.handle(fired, FIRED),
            [SUSPEND_AND_DROP_IMAGES, alert(100_000, count)]
        );
        assert_eq!(s.handle(fired + 6_000, Input::EffectsFinished), []);
        let back = fired + 6_000 + TAIL;
        assert_eq!(run(&mut s, fired + 99_000), [(back, vec![rejoin(0)])]);
        started = back;
    }
    // 止めるときは、残っているかもしれないバナーも閉じる。
    assert_eq!(
        toggle(&mut s, started + 1_000),
        [END, STOP_EFFECTS, CLOSE_BANNER]
    );
}

/// 不要な通知が出たら、通知を止め、設定を直して、始め直す。
#[test]
fn fix_a_false_detection() {
    let mut s = watching(STOP);
    s.handle(500, FIRED);
    assert_eq!(
        s.handle(2_000, Input::Dismiss),
        [STOP_EFFECTS, CLOSE_BANNER]
    );
    // 監視中でないテストは、監視ワーカーに何も伝えない。
    assert_eq!(s.handle(5_000, Input::TrialStarted), []);
    assert_eq!(s.handle(9_000, Input::EffectsFinished), []);
    s.set_options(10_000, CONTINUE);
    // 試した音が残っているかもしれないので、止めてから始める。
    assert_eq!(
        toggle(&mut s, 20_000),
        [STOP_EFFECTS, CLOSE_BANNER, begin(0)]
    );
    assert_eq!(
        s.handle(80_000, FIRED),
        [SUSPEND_AND_DROP_IMAGES, alert(60_000, 1)]
    );
}

/// 会議中はエフェクトを出さない。通知した直後に「終わった」が届いても、あとで気付けるように、検知した状態の
/// まま残る。
#[test]
fn quiet_detection_stays_visible() {
    let mut s = watching(STOP);
    assert_eq!(s.handle(60_000, FIRED), [END, alert(60_000, 1)]);
    assert_eq!(s.handle(60_000, Input::EffectsFinished), []);
    // 画面をロックして離れ、1時間後に戻っても、まだ残っている。
    s.handle(100_000, Input::Away(true));
    s.handle(3_700_000, Input::Away(false));
    assert_eq!(run(&mut s, 7_200_000), []);
    assert_eq!(s.state(), Notified);
}

/// ウィンドウが動いた、隠れた、消えたときは、変化と取り違えずに一時停止し、戻せば続ける。閉じたら通知する。
#[test]
fn window_moves_and_disappears() {
    let mut s = watching(STOP);
    // 掴んで動かし、1秒止まったら追従する。
    assert_eq!(s.handle(10_000, Input::WindowTrouble(Moved)), []);
    assert_eq!(s.handle(12_000, Input::WindowRecovered), [PROCEED]);
    // 最小化したまま30秒。
    assert_eq!(s.handle(20_000, Input::WindowTrouble(Minimized)), []);
    // 行き違いで届いた検知は、受け付けない。
    assert_eq!(s.handle(20_010, FIRED), []);
    assert_eq!(run(&mut s, 50_000), []);
    assert_eq!(s.handle(51_000, Input::WindowRecovered), [PROCEED]);
    // 動いていた2秒と最小化の31秒は、監視していた時間に入らない。
    assert_eq!(s.handle(60_000, CLOSED), [END, alert_closed(27_000, 1)]);
    assert_eq!((s.state(), s.next_deadline()), (Notified, None));
}

// ---- 不変条件 ----

/// でたらめな設定と操作。種を決めておき、失敗を再現できるようにする。
struct Random(Rng);

impl Random {
    /// 0 以上 `n` 未満。
    fn below(&mut self, n: u64) -> u64 {
        self.0.next() % n
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn options(&mut self) -> Options {
        Options {
            after_detect: if self.chance(50) {
                AfterDetect::Stop
            } else {
                AfterDetect::Continue
            },
            repeat_every_ms: self.chance(50).then_some(10_000),
        }
    }

    fn input(&mut self) -> Input {
        match self.below(28) {
            0..=2 => Input::Start {
                settle_ms: [0, PICK_SETTLE_MS, FADE_SETTLE_MS][self.below(3) as usize],
            },
            3 | 4 => Input::Stop,
            5 => Input::Dismiss,
            6 => Input::PickOpened,
            7 | 8 => Input::PickCancelled,
            9..=12 => FIRED,
            13..=15 => Input::EffectsFinished,
            16 => Input::TrialStarted,
            17 | 18 => Input::WindowTrouble(TROUBLES[self.below(8) as usize]),
            19 | 20 => Input::WindowRecovered,
            21 => CLOSED,
            22 => Input::Away(true),
            23 | 24 => Input::Away(false),
            25 => Input::DisplayChanged,
            26 => Input::DisplaySettled {
                usable: self.chance(70),
            },
            _ => Input::Tick,
        }
    }
}

/// 利用者の操作のうち、監視を始めるか、通知を止めるものか。
fn by_user(input: Input) -> bool {
    matches!(input, Input::Start { .. } | Input::Dismiss)
}

/// 指示どおりに動く app と監視ワーカーの模型。session の中身を見ずに、外から分かることだけで
/// 不変条件を確かめる。
struct World {
    session: Session,
    now: u64,
    worker: WorkerState,
    playing: bool,
    picking: bool,
    away: bool,
    /// この監視で検知した回数。
    count: u32,
    /// この監視の間に、離席したか、ディスプレイの構成が変わった。
    missed: bool,
    /// 前の出来事までに監視していた時間と、そのときの時刻。
    watched: Option<(u64, u64)>,
}

impl World {
    fn step(&mut self, input: Input) {
        let before = self.session.state();
        let was_running = self.worker == WorkerState::Running;
        let was_watched = self.worker != WorkerState::Ended;
        let was_there = self.session.last_detection();
        if matches!(input, Input::WindowTrouble(_) | Input::Closed { .. }) && was_running {
            // 監視ワーカーは、伝える前に自分で判定を止めている。
            self.worker = WorkerState::Suspended;
        }
        match input {
            Input::TrialStarted => self.playing = true,
            Input::EffectsFinished => self.playing = false,
            Input::PickOpened => self.picking = true,
            Input::PickCancelled => self.picking = false,
            Input::Away(away) => {
                self.missed |= away && !self.away && was_watched;
                self.away = away;
            }
            Input::DisplayChanged | SETTLED_OUTSIDE => {
                self.missed |= was_watched;
            }
            _ => {}
        }
        if before == Notified && by_user(input) {
            // 操作したなら、席にいる。
            self.away = false;
        }
        let actions = self.session.handle(self.now, input);
        let starts = actions.iter().any(|action| {
            matches!(
                action,
                Action::Worker(WorkerAction::Begin { renewal: None, .. })
            )
        });
        if starts {
            (self.count, self.missed) = (0, false);
        } else if let Some(there) = was_there {
            let last = self.session.last_detection();
            assert!(last.is_some_and(|last| last.count >= there.count));
        }
        for (i, action) in actions.iter().enumerate() {
            assert!(!actions[..i].contains(action), "同じ指示が2つ: {actions:?}");
            self.carry_out(input, before, was_running, *action);
        }
        self.check(before);
    }

    /// 指示を実行する。その場でしてはいけない指示なら失敗にする。
    fn carry_out(&mut self, input: Input, before: State, was_running: bool, action: Action) {
        let by_user = by_user(input);
        match action {
            Action::Worker(WorkerAction::Begin { delay_ms, renewal }) => {
                assert!(delay_ms <= LONGEST_TAIL_MS);
                let may_start = matches!(input, Input::Start { .. });
                assert!(
                    renewal.is_some() || may_start,
                    "操作で始めたときだけ、ウィンドウから選び直す"
                );
                assert!(!self.playing, "エフェクトの間に基準を取ろうとした");
                assert!(!self.picking || by_user, "範囲の選択中に基準を取ろうとした");
                assert!(!self.away || by_user, "離席中に基準を取ろうとした");
                self.worker = WorkerState::Running;
                self.picking = false;
                self.away = false;
            }
            Action::Worker(WorkerAction::End) => {
                assert_ne!(self.worker, WorkerState::Ended);
                self.worker = WorkerState::Ended;
            }
            Action::Worker(WorkerAction::SuspendAndDropImages) => {
                assert!(matches!(
                    self.worker,
                    WorkerState::Running | WorkerState::Suspended
                ));
                self.worker = WorkerState::Blank;
            }
            Action::Worker(WorkerAction::Suspend) => {
                assert_eq!(self.worker, WorkerState::Running);
                self.worker = WorkerState::Suspended;
            }
            Action::Worker(WorkerAction::Proceed) => {
                assert_eq!(self.worker, WorkerState::Suspended);
                assert!(!self.playing && !self.picking && !self.away);
                self.worker = WorkerState::Running;
            }
            Action::Alert(detection) => {
                match detection.cause {
                    Cause::Met => {
                        assert_eq!((input, before), (FIRED, Watching));
                        assert!(was_running, "休んでいる間の検知を受け付けた");
                    }
                    Cause::Closed => {
                        assert!(!self.picking && !self.playing && !self.away);
                        assert_eq!(self.worker, WorkerState::Ended, "もう見るものがない");
                    }
                }
                self.count += 1;
                assert_eq!(detection.count, self.count);
                assert_ne!(
                    self.worker,
                    WorkerState::Running,
                    "エフェクトの前に判定を止める"
                );
                self.playing = true;
            }
            Action::Repeat => {
                assert_eq!((before, self.session.state()), (Notified, Notified));
                assert!(!self.playing, "前のエフェクトが終わっていない");
                assert!(!self.away, "離席中にエフェクトを出した");
                self.playing = true;
            }
            Action::StopEffects => self.playing = false,
            Action::CloseBanner => {}
        }
    }

    /// 出来事のあと、いつでも成り立つこと。
    fn check(&mut self, before: State) {
        let (state, deadline) = (self.session.state(), self.session.next_deadline());
        let elapsed = self.session.elapsed_ms(self.now);
        match state {
            Idle => {
                assert_eq!(self.worker, WorkerState::Ended, "停止中は画面を持たない");
                assert_eq!(deadline, None, "待機ではタイマーで起こさない");
            }
            Watching => {
                let resting = self.playing || self.picking || deadline.is_some();
                assert_eq!(
                    self.worker == WorkerState::Running,
                    !resting,
                    "監視中は、休む理由があるときだけ判定を休む"
                );
            }
            Notified => {
                assert_ne!(self.worker, WorkerState::Running);
                if self.session.options.after_detect == AfterDetect::Stop {
                    assert_eq!(self.worker, WorkerState::Ended, "もう画面を持たない");
                }
            }
            Paused(reason) => {
                assert_ne!(self.worker, WorkerState::Running);
                if matches!(reason, Away | Returning | DisplayChanged) || self.away {
                    assert_ne!(self.worker, WorkerState::Suspended, "基準を捨てる");
                }
            }
        }
        assert_eq!(
            elapsed.is_some(),
            matches!(state, Watching | Paused(_)),
            "時間があるのは、監視が続いている間だけ"
        );
        // 一時停止の間は、監視していた時間が進まない。
        if let (Some((was, at)), Some(is)) = (self.watched, elapsed)
            && matches!((before, state), (Paused(_), Paused(_)))
        {
            assert_eq!(was, is, "{at} から {}", self.now);
        }
        self.watched = elapsed.map(|ms| (ms, self.now));
        assert_eq!(self.session.missed_while_away(), self.missed);
        assert!(deadline.is_none_or(|at| at > self.now), "期限が過ぎたまま");
        self.check_fields();
    }

    /// [`Session`] の説明に書いた、項目の組み合わせの決まり。
    fn check_fields(&self) {
        let s = &self.session;
        let rests = s.playing || s.tail_until.is_some() || s.picking;
        let here = s.presence == Presence::Here;
        let running = s.state == Watching && !rests;
        assert_eq!(s.worker == WorkerState::Running, running, "{s:?}");
        assert!(s.state != Watching || here, "{s:?}");
        let expected = match s.state {
            Idle => vec![WorkerState::Ended],
            Watching => vec![
                WorkerState::Running,
                WorkerState::Suspended,
                WorkerState::Blank,
            ],
            Notified if s.goes_on() => vec![WorkerState::Blank],
            Notified => vec![WorkerState::Ended],
            Paused(_) if !here || s.display != Display::Usable => vec![WorkerState::Blank],
            Paused(_) => vec![WorkerState::Suspended, WorkerState::Blank],
        };
        assert!(expected.contains(&s.worker), "{s:?}");
        let keeps_baseline = matches!(s.worker, WorkerState::Running | WorkerState::Suspended);
        assert!(s.renewal != Renewal::Again || !keeps_baseline, "{s:?}");
        assert!(s.leftovers || !s.playing, "{s:?}");
    }
}

/// 出来事がどんな順番と間隔で来ても、不変条件が崩れない。
#[test]
fn invariants_hold_for_random_inputs() {
    let mut seen = [0_u32; 4];
    for seed in 1..=400_u64 {
        let mut random = Random(Rng::new(seed));
        let mut world = World {
            session: Session::new(random.options()),
            now: 0,
            worker: WorkerState::Ended,
            playing: false,
            picking: false,
            away: false,
            count: 0,
            missed: false,
            watched: None,
        };
        for _ in 0..500 {
            // たいていは期限どおりに Tick を送る。ときどき遅れる。
            let next = world.now + random.below(4_000);
            if !random.chance(10) {
                while let Some(at) = world.session.next_deadline().filter(|&at| at <= next) {
                    world.now = at;
                    world.step(Input::Tick);
                }
            }
            world.now = next;
            // 早すぎる Tick では、何も起きない。
            if world.session.next_deadline().is_none_or(|at| at > next) {
                assert_eq!(world.session.handle(next, Input::Tick), []);
            }
            let input = random.input();
            world.step(input);
            if random.chance(2) {
                world.session.set_options(world.now, random.options());
                world.step(Input::Tick);
            }
            seen[match world.session.state() {
                Idle => 0,
                Watching => 1,
                Notified => 2,
                Paused(_) => 3,
            }] += 1;
        }

        // 困りごとがすべて解消したら、一時停止のまま取り残されない。
        for input in [
            Input::PickCancelled,
            Input::EffectsFinished,
            Input::WindowRecovered,
            SETTLED,
            Input::Away(true),
            Input::Away(false),
        ] {
            world.step(input);
        }
        world.now += RETURN.max(TAIL).max(SETTLE);
        world.step(Input::Tick);
        let state = world.session.state();
        assert!(!matches!(state, Paused(_)), "種 {seed}: {state:?}");
    }
    // どの状態も十分に通っている。
    assert!(seen.iter().all(|&n| n > 5_000), "{seen:?}");
}

//! face の単体試験。

#![forbid(unsafe_code)]

use super::*;
use crate::config::Settings;
use crate::health::Trouble;
use crate::session::PauseReason;
use crate::types::{ClockTime, Rect};

const DETECTION: Detection = Detection {
    at: ClockTime {
        hour: 14,
        minute: 32,
        second: 10,
    },
    elapsed_ms: 754_000,
    count: 2,
    cause: Cause::Met,
};

fn watch() -> Watch {
    let mut watch = Settings::default().watch().clone();
    watch.region = Some(Rect::new(0, 0, 100, 50));
    watch
}

fn facts(state: State, watch: &Watch) -> Facts<'_> {
    Facts {
        state,
        watch,
        region_usable: true,
        elapsed_ms: None,
        progress: None,
        partly_hidden: false,
        detection: None,
        detected_by: watch.trigger,
        outlook: Outlook::Over,
        quiet: false,
        missed: false,
        problem: None,
    }
}

fn second_line(face: &Face) -> &str {
    match &face.detail {
        Detail::Lines([_, second]) => second,
        other => panic!("{other:?}"),
    }
}

/// 最初の画面では、押すものが1つだけになる。範囲が画面の外にあるときも同じ。
#[test]
fn without_a_usable_region_only_picking_is_offered() {
    let mut none = watch();
    none.region = None;
    let first = face(&facts(State::Idle, &none));
    assert_eq!((first.primary, first.has_mark), (Primary::Pick, false));
    assert_eq!(first.title, "Monitoaster");

    let outside = watch();
    let mut facts = facts(State::Idle, &outside);
    facts.region_usable = false;
    let face = face(&facts);
    assert_eq!(face.primary, Primary::Pick);
    assert_eq!(face.headline, "範囲が画面の外にあります");
}

/// 監視中の色になるのは、実際に監視しているときだけ。
#[test]
fn only_watching_has_the_watching_tone() {
    let watch = watch();
    for (state, tone) in [
        (State::Idle, Tone::Stopped),
        (State::Watching, Tone::Watching),
        (State::Notified, Tone::Notified),
        (
            State::Paused(PauseReason::Window(Trouble::Covered)),
            Tone::Paused,
        ),
        (State::Paused(PauseReason::Away), Tone::Paused),
    ] {
        assert_eq!(face(&facts(state, &watch)).tone, tone, "{state:?}");
    }
}

/// 停止中は、説明の所で条件を選べる。
#[test]
fn stopped_offers_the_condition() {
    let watch = watch();
    let face = face(&facts(State::Idle, &watch));
    assert_eq!(face.detail, Detail::Condition);
    assert_eq!(face.primary, Primary::Start);
}

/// 条件がそろい始めたら線が伸び、少し続いたら見出しも変わる。
#[test]
fn filling_starts_at_once_and_the_headline_follows() {
    let watch = watch();
    let mut facts = facts(State::Watching, &watch);
    facts.elapsed_ms = Some(754_000);
    let quiet = face(&facts);
    assert_eq!((quiet.headline.as_str(), quiet.filling), ("監視中", None));
    assert_eq!(quiet.elapsed.as_deref(), Some("12:34"));
    let mut at = |held_ms| {
        facts.progress = Some(Progress {
            held_ms,
            hold_ms: 1_000,
            waiting: false,
        });
        face(&facts)
    };
    let just = at(100);
    assert_eq!(just.headline, "監視中");
    assert_eq!(just.filling, Some(0.1));
    let later = at(500);
    assert_eq!(later.headline, "変化しています");
    assert_eq!(
        later.detail,
        Detail::Lines(text::lines("変化が1秒続くと通知します。", ""))
    );
}

/// 2行目は、条件の前提がまだ整っていないこと、隠れていること、離席、前の通知の順に選ぶ。
#[test]
fn the_second_line_is_the_most_important_one() {
    let mut watch = watch();
    watch.trigger = Trigger::Still;
    let mut facts = facts(State::Watching, &watch);
    assert_eq!(second_line(&face(&facts)), "");
    facts.detection = Some(DETECTION);
    assert_eq!(second_line(&face(&facts)), "前回の通知: 14:32:10 (2回目)");
    facts.missed = true;
    assert_eq!(second_line(&face(&facts)), text::MISSED_WHILE_AWAY);
    facts.partly_hidden = true;
    assert_eq!(second_line(&face(&facts)), text::PARTLY_HIDDEN);
    facts.progress = Some(Progress {
        held_ms: 0,
        hold_ms: 10_000,
        waiting: true,
    });
    assert_eq!(second_line(&face(&facts)), text::not_yet(Trigger::Still));
}

/// 通知したあとは、起きたことを見出しにし、監視が終わったことを書く。不要な通知だったときの操作も出す。
#[test]
fn notified_says_what_happened_and_that_it_stopped() {
    let watch = watch();
    let mut facts = facts(State::Notified, &watch);
    facts.detection = Some(DETECTION);
    let stopped = face(&facts);
    assert_eq!(stopped.headline, "画面が変化しました");
    assert_eq!(stopped.title, "画面が変化しました - Monitoaster");
    assert_eq!(stopped.primary, Primary::Again);
    assert_eq!(
        stopped.detail,
        Detail::TooEarly("14:32:10に通知し、監視を停止しました。".into())
    );
    facts.quiet = true;
    assert_eq!(second_line(&face(&facts)), text::QUIET);

    facts.quiet = false;
    facts.detection = Some(Detection {
        cause: Cause::Closed,
        ..DETECTION
    });
    // 閉じたのは確かなので、不要な通知だったときの操作は出さない。
    let closed = face(&facts);
    assert_eq!(closed.headline, "ウィンドウが閉じました");
    assert_eq!(second_line(&closed), "");

    facts.detection = Some(DETECTION);
    facts.outlook = Outlook::Returns;
    assert_eq!(face(&facts).primary, Primary::Stop);
    assert_eq!(second_line(&face(&facts)), "");
    // バナーを閉じるまで監視に戻らないことを書く。
    facts.outlook = Outlook::ReturnsWhenDismissed;
    assert_eq!(face(&facts).primary, Primary::Stop);
    assert_eq!(second_line(&face(&facts)), text::CLOSE_TO_RESUME);
    facts.quiet = true;
    let both = text::lines(text::QUIET, text::CLOSE_TO_RESUME);
    assert_eq!(face(&facts).detail, Detail::Lines(both));
    // 音やエフェクトを出せなかったときも、休んでいることは書く。
    let problems = [
        text::effects_unavailable(),
        text::nothing_enabled(),
        text::flash_reduced(),
    ];
    for problem in &problems {
        facts.problem = Some(problem);
        let both = text::lines(&problem[0], text::CLOSE_TO_RESUME);
        assert_eq!(face(&facts).detail, Detail::Problem(both));
        // 2行目が替わることがあるので、1行目だけで意味が通るようにする。
        assert!(problem[0].ends_with('。'), "{problem:?}");
    }
}

/// 通知したあとに設定を変えても、起きたことと、監視が終わったことは変わらない。
#[test]
fn changing_the_settings_does_not_rewrite_what_happened() {
    let before = watch();
    let mut facts = facts(State::Notified, &before);
    facts.detection = Some(DETECTION);
    let told = face(&facts);
    let mut after = before.clone();
    after.trigger = Trigger::Still;
    after.after_detect = crate::types::AfterDetect::Continue;
    facts.watch = &after;
    assert_eq!(face(&facts), told);
}

/// 問題は、どの状態でも説明の代わりに出す。見出しと色は状態のまま。
#[test]
fn problems_replace_only_the_detail() {
    let watch = watch();
    let problem = text::effects_unavailable();
    for state in [State::Idle, State::Watching, State::Notified] {
        let mut facts = facts(state, &watch);
        let before = face(&facts);
        facts.problem = Some(&problem);
        let after = face(&facts);
        assert_eq!(after.detail, Detail::Problem(problem.clone()));
        assert_eq!((after.tone, after.headline), (before.tone, before.headline));
    }
}

/// 監視先のウィンドウが閉じたあとは、同じ範囲に別のものしかないので、範囲を選び直してもらう。
#[test]
fn a_closed_window_needs_a_new_region() {
    assert_eq!(after_notice(true, false), Primary::Again);
    assert_eq!(after_notice(true, true), Primary::Pick);
    assert_eq!(after_notice(false, true), Primary::Stop);
}

/// 「動きが止まったとき」では、待つ時間の半分を過ぎるまで「止まっています」と言わない。ゆっくりした動きの
/// 合間を、止まったと取り違えないため。
#[test]
fn stillness_is_announced_late() {
    let mut watch = watch();
    for (trigger, held_ms, expected) in [
        (Trigger::Change, 300, text::happening(Trigger::Change)),
        (Trigger::Still, 4_900, text::WATCHING),
        (Trigger::Still, 5_000, text::happening(Trigger::Still)),
    ] {
        watch.trigger = trigger;
        let progress = Some(Progress {
            held_ms,
            hold_ms: 10_000,
            waiting: false,
        });
        let facts = Facts {
            progress,
            ..facts(State::Watching, &watch)
        };
        assert_eq!(face(&facts).headline, expected, "{trigger:?} {held_ms}");
    }
}

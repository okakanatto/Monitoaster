//! 状態から、メインウィンドウの色・印・見出し・説明・ボタンを決める。
//!
//! app が [`face`] を呼び、決まった見た目([`Face`])を ui が描く。見せるものをここだけで決めるので、
//! どの状態で何が出るかを、画面なしで試験できる。OS に依存しない。

#![forbid(unsafe_code)]

use crate::config::Watch;
use crate::detect::Progress;
use crate::session::{Cause, Detection, Outlook, State};
use crate::text::{self, Lines, label};
use crate::types::Trigger;

/// 条件を満たし始めてから、見出しを「変化しています」などに変えるまでの時間(ミリ秒)。一瞬の揺れで文字が
/// ちらつかないようにする。進み具合の線は、待たずに伸び始める。
const HAPPENING_AFTER_MS: u32 = 300;

/// ウィンドウの上半分と、タスクバーの印の色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// 監視していない。
    Stopped,
    /// 監視している。実際に画面を見ている間だけ、この色にする。
    Watching,
    /// 一時停止中。監視を始めてあるが、今は範囲が見えない。
    Paused,
    /// 通知した。
    Notified,
}

/// 右の大きいボタン。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primary {
    /// 範囲を選択する(1つだけ横いっぱいに出す)。
    Pick,
    /// 監視を始める。
    Start,
    /// 同じ範囲で、もう一度始める。
    Again,
    /// 監視を止める。
    Stop,
}

impl Primary {
    pub fn text(self) -> &'static str {
        match self {
            Self::Pick => label::PICK,
            Self::Start => label::START,
            Self::Again => label::AGAIN,
            Self::Stop => label::STOP,
        }
    }
}

/// 説明の所に出すもの。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detail {
    /// 2行までの文。
    Lines(Lines),
    /// 2行までの、問題の説明。
    Problem(Lines),
    /// 通知する条件の選択。
    Condition,
    /// 1行の文と、不要な通知だったときの操作(条件を変更、感度を下げて再開)。
    TooEarly(String),
}

/// メインウィンドウの見た目。
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// 上半分と印の色。
    pub tone: Tone,
    /// 状態の印を出すか。範囲が未選択なら出さない。
    pub has_mark: bool,
    pub title: String,
    pub headline: String,
    /// 見出しの右の時計(監視した時間)。
    pub elapsed: Option<String>,
    /// 見出しの下に出すもの。
    pub detail: Detail,
    /// 条件を満たした状態が続くのを待っている間の、進み具合(0.0〜1.0)。
    pub filling: Option<f32>,
    /// 右の大きいボタン。
    pub primary: Primary,
    /// グラフの点線の説明。
    pub graph: &'static str,
}

/// 見た目を決めるのに使う事実。
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    pub state: State,
    pub watch: &'a Watch,
    /// 範囲がすべて画面の中にあるか。
    pub region_usable: bool,
    /// 監視した時間(ミリ秒)。
    pub elapsed_ms: Option<u64>,
    /// 直近の判定の進み具合。
    pub progress: Option<Progress>,
    /// 範囲の一部が隠れている。
    pub partly_hidden: bool,
    /// 直近の通知。
    pub detection: Option<Detection>,
    /// 直近の通知のときの条件。通知したあとに条件を変えても、起きたことは変わらない。
    pub detected_by: Trigger,
    /// 通知したあと、監視がどうなるか。
    pub outlook: Outlook,
    /// 直近の通知で、全画面表示中などのため、音とエフェクトを出さなかった。
    pub quiet: bool,
    /// この監視の間に離席などがあり、監視できなかった時間がある。
    pub missed: bool,
    /// 直近の問題。次の操作まで、説明の代わりに出す。
    pub problem: Option<&'a Lines>,
}

/// 今の状態での見た目を決める。
pub fn face(facts: &Facts<'_>) -> Face {
    let trigger = facts.watch.trigger;
    let elapsed = facts.elapsed_ms.map(text::stopwatch);
    let graph = text::graph_line(trigger);
    let mut face = match facts.state {
        State::Idle if facts.watch.region.is_none() => Face {
            tone: Tone::Stopped,
            has_mark: false,
            title: text::window_title(""),
            headline: text::NO_REGION.to_owned(),
            elapsed: None,
            detail: Detail::Lines(text::no_region_detail()),
            filling: None,
            primary: Primary::Pick,
            graph,
        },
        State::Idle if !facts.region_usable => Face {
            tone: Tone::Stopped,
            has_mark: false,
            title: text::window_title(""),
            headline: text::REGION_OFF_SCREEN.to_owned(),
            elapsed: None,
            detail: Detail::Lines(text::lines(text::PICK_AGAIN, "")),
            filling: None,
            primary: Primary::Pick,
            graph,
        },
        State::Idle => Face {
            tone: Tone::Stopped,
            has_mark: true,
            title: text::window_title(""),
            headline: text::STOPPED.to_owned(),
            elapsed: None,
            detail: Detail::Condition,
            filling: None,
            primary: Primary::Start,
            graph,
        },
        State::Watching => watching(facts, elapsed),
        State::Paused(reason) => Face {
            tone: Tone::Paused,
            has_mark: true,
            title: text::window_title(text::PAUSED),
            headline: text::PAUSED.to_owned(),
            elapsed,
            detail: Detail::Lines(text::pause_lines(reason)),
            filling: None,
            primary: Primary::Stop,
            graph,
        },
        State::Notified => notified(facts),
    };
    if let Some(problem) = facts.problem {
        let mut lines = problem.clone();
        if facts.state == State::Notified && facts.outlook == Outlook::ReturnsWhenDismissed {
            // 監視を休んでいることは、ほかの問題があっても書く。書かないと、再開の仕方が分からない。
            lines[1] = text::CLOSE_TO_RESUME.to_owned();
        }
        face.detail = Detail::Problem(lines);
    }
    face
}

fn watching(facts: &Facts<'_>, elapsed: Option<String>) -> Face {
    let trigger = facts.watch.trigger;
    let progress = facts.progress.filter(|p| p.held_ms > 0 && p.hold_ms > 0);
    // ゆっくりした動きは、とびとびに数えられる。その合間を「止まっています」と言わない。
    let after = |hold_ms: u32| match trigger {
        Trigger::Still => HAPPENING_AFTER_MS.max(hold_ms / 2),
        Trigger::Change | Trigger::ColorIn | Trigger::ColorOut => HAPPENING_AFTER_MS,
    };
    let happening = progress.is_some_and(|p| p.held_ms >= after(p.hold_ms));
    let waiting = facts.progress.is_some_and(|p| p.waiting);
    let first = if happening {
        text::until_notified(trigger, facts.watch.hold())
    } else {
        text::will_notify(trigger).to_owned()
    };
    // 2行目は、知らないと困ることから順に1つだけ。
    let second = if waiting {
        text::not_yet(trigger).to_owned()
    } else if facts.partly_hidden {
        text::PARTLY_HIDDEN.to_owned()
    } else if facts.missed {
        text::MISSED_WHILE_AWAY.to_owned()
    } else if let Some(last) = &facts.detection {
        text::last_notified(last)
    } else {
        String::new()
    };
    Face {
        tone: Tone::Watching,
        has_mark: true,
        title: text::window_title(text::WATCHING),
        headline: if happening {
            text::happening(trigger).to_owned()
        } else {
            text::WATCHING.to_owned()
        },
        elapsed,
        detail: Detail::Lines([first, second]),
        filling: progress.map(|p| (p.held_ms as f32 / p.hold_ms as f32).clamp(0.0, 1.0)),
        primary: Primary::Stop,
        graph: text::graph_line(trigger),
    }
}

/// 通知したあとの大きいボタン。メインウィンドウとバナーで使う。`stopped` は監視が終わったか、`closed` は
/// 監視先のウィンドウが閉じたか。
pub fn after_notice(stopped: bool, closed: bool) -> Primary {
    match (stopped, closed) {
        (false, _) => Primary::Stop,
        (true, false) => Primary::Again,
        // 閉じたウィンドウのあった所には、もう別のものしかない。選び直してもらう。
        (true, true) => Primary::Pick,
    }
}

fn notified(facts: &Facts<'_>) -> Face {
    let closed = facts.detection.is_some_and(|d| d.cause == Cause::Closed);
    // 今の設定ではなく、監視が本当に終わったかで決める。あとで設定を変えても、止まった監視は戻らない。
    let stopped = facts.outlook == Outlook::Over;
    let headline = facts.detection.map_or(text::STOPPED, |d| {
        text::happened(facts.detected_by, d.cause)
    });
    let first = facts
        .detection
        .map_or_else(String::new, |d| text::notified(&d, stopped));
    let resting = facts.outlook == Outlook::ReturnsWhenDismissed;
    let detail = if facts.quiet && resting {
        // どちらも、知らないと困る。通知した時刻は、残っているバナーと履歴で分かる。
        Detail::Lines(text::lines(text::QUIET, text::CLOSE_TO_RESUME))
    } else if facts.quiet {
        Detail::Lines([first, text::QUIET.to_owned()])
    } else if resting {
        Detail::Lines([first, text::CLOSE_TO_RESUME.to_owned()])
    } else if stopped && !closed {
        Detail::TooEarly(first)
    } else {
        Detail::Lines([first, String::new()])
    };
    Face {
        tone: Tone::Notified,
        has_mark: true,
        title: text::window_title(headline),
        headline: headline.to_owned(),
        elapsed: None,
        detail,
        filling: None,
        // 監視に戻る予定なら、まだ終わっていないので「監視を停止」になる。
        primary: after_notice(stopped, closed),
        graph: text::graph_line(facts.detected_by),
    }
}

#[cfg(test)]
mod tests;

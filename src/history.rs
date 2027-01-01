//! 設定の「履歴」タブに出す記録。いつ始まり、いつ止まり、いつ通知したかを、あとから確かめるため。
//!
//! app が足し、ui が表示する。時刻と出来事だけをメモリに持つ。監視していた画面の情報を残さないよう、
//! ファイルには書かず、画面の内容も入れない。OS に依存しない。

#![forbid(unsafe_code)]

use std::collections::VecDeque;

use crate::session::PauseReason;
use crate::types::ClockTime;

/// 持つ件数。タブの中に、スクロールせずに並ぶ数。
pub const CAPACITY: usize = 8;

/// 起きたこと。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// 監視を始めた。
    Started,
    /// 監視を止めた。
    Stopped,
    /// 通知した。見出し([`crate::text::happened`])と、監視した時間(ミリ秒)。
    Notified(&'static str, u64),
    /// 一時停止した。
    Paused(PauseReason),
    /// 再開した。
    Resumed,
}

/// 履歴の1件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub at: ClockTime,
    pub what: What,
}

/// 履歴。新しい順に [`CAPACITY`] 件まで。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    entries: VecDeque<Entry>,
}

impl History {
    /// 1件足し、多すぎれば古いものから捨てる。一時停止の理由が変わっただけなら、前の1件を書き換える。前の1件が
    /// 一時停止でなければ、再開は足さない。
    pub fn push(&mut self, at: ClockTime, what: What) {
        let paused = self
            .entries
            .front_mut()
            .filter(|e| matches!(e.what, What::Paused(_)));
        match (what, paused) {
            (What::Paused(_), Some(last)) => {
                last.what = what;
                return;
            }
            (What::Resumed, None) => return,
            _ => {}
        }
        self.entries.truncate(CAPACITY - 1);
        self.entries.push_front(Entry { at, what });
    }

    /// 新しい順に返す。
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::Trouble;

    fn at(second: u8) -> ClockTime {
        ClockTime {
            hour: 9,
            minute: 0,
            second,
        }
    }

    /// 新しい順に並び、溢れたら古いものから消える。
    #[test]
    fn keeps_the_latest_first() {
        let mut history = History::default();
        for second in 0..20 {
            let what = if second % 2 == 0 {
                What::Started
            } else {
                What::Stopped
            };
            history.push(at(second), what);
        }
        let seconds: Vec<u8> = history.entries().map(|e| e.at.second).collect();
        assert_eq!(seconds, [19, 18, 17, 16, 15, 14, 13, 12]);
    }

    /// 一時停止の理由だけが変わっても、件数は増えない。始まった時刻は残る。
    #[test]
    fn a_changed_pause_reason_replaces_the_last_one() {
        let mut history = History::default();
        history.push(at(1), What::Started);
        history.push(at(2), What::Paused(PauseReason::Window(Trouble::Moved)));
        history.push(at(3), What::Paused(PauseReason::Window(Trouble::Covered)));
        // 一時停止していないのに再開することはない。
        let mut moved = History::default();
        moved.push(at(1), What::Started);
        moved.push(at(2), What::Resumed);
        assert_eq!(moved.entries().count(), 1);
        let all: Vec<Entry> = history.entries().copied().collect();
        assert_eq!(all.len(), 2);
        assert_eq!(
            all[0],
            Entry {
                at: at(2),
                what: What::Paused(PauseReason::Window(Trouble::Covered)),
            }
        );
    }
}

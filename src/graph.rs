//! 直近1分の変化の量。メインウィンドウのグラフ(右から左へ流れる棒)のもとになる。
//!
//! watch が確認のたびに足す。1本が [`BAR_MS`] で、[`BARS`] 本だけ持つ。測っていない間も棒を足し、流れる速さを
//! 一定にする。持つのは数だけで、画面の内容は含まない。「履歴」タブの記録は history にある。
//! OS に依存しない。

#![forbid(unsafe_code)]

use std::collections::VecDeque;

use crate::detect::MAX_GAP_MS;

/// 棒の数。1分ぶん。
pub const BARS: usize = 120;

/// 棒1本の時間(ミリ秒)。
pub const BAR_MS: u64 = 500;

/// 棒の種類。1本の棒にいくつも当てはまるときは、後ろに並べたものを残す。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BarKind {
    /// 監視した。
    Normal,
    /// 監視できなかった。
    Paused,
    /// 検知した(通知した)。
    Fired,
}

/// 棒1本。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// 変化の量 ÷ しきい値。1.0 がグラフの点線(通知する所)。
    pub level: f32,
    pub kind: BarKind,
}

impl Bar {
    /// 監視できなかった間の棒。
    pub const PAUSED: Self = Self {
        level: 0.0,
        kind: BarKind::Paused,
    };

    /// 監視していたウィンドウが閉じた棒。測った値がないので、点線の高さにする。
    pub const CLOSED: Self = Self {
        level: 1.0,
        kind: BarKind::Fired,
    };

    /// 測った棒。`value` は変化の量、`area_ratio` はしきい値(どちらも 0.0〜1.0)、`fired` はここで検知したか。
    pub fn measured(value: f64, area_ratio: f64, fired: bool) -> Self {
        // しきい値が 0 や NaN でも、有限の値にする。
        let level = value / area_ratio.max(0.000_1);
        Self {
            level: if level.is_finite() { level as f32 } else { 0.0 },
            kind: if fired {
                BarKind::Fired
            } else {
                BarKind::Normal
            },
        }
    }
}

/// 直近1分の棒。
#[derive(Clone, Debug, Default)]
pub struct Graph {
    bars: VecDeque<Bar>,
    /// 最後に足した時刻(ミリ秒)。
    last_at: u64,
}

impl Graph {
    /// 時刻 `now` の結果を足す。同じ棒の中なら、大きい方の値と、強い方の種類を残す。
    ///
    /// 間が空いた分は、直前の値で埋める。[`MAX_GAP_MS`] を超えて空いたら、監視できなかったものとして埋める。
    pub fn push(&mut self, now: u64, bar: Bar) {
        // 時計が戻ることはないはずだが、戻っても panic せず、最後の棒に足すだけにする。
        let now = now.max(self.last_at);
        let elapsed = now - self.last_at;
        let behind = now / BAR_MS - self.last_at / BAR_MS;
        self.last_at = now;
        if let Some(last) = self.bars.back_mut() {
            if behind == 0 {
                last.level = last.level.max(bar.level);
                last.kind = last.kind.max(bar.kind);
                return;
            }
            let filler = if elapsed > MAX_GAP_MS {
                Bar::PAUSED
            } else if last.kind == BarKind::Fired {
                // 通知したのは1回だけなので、印は増やさない。
                Bar {
                    kind: BarKind::Normal,
                    ..*last
                }
            } else {
                *last
            };
            let missing = usize::try_from(behind - 1).unwrap_or(BARS).min(BARS);
            self.bars.extend(std::iter::repeat_n(filler, missing));
        }
        self.bars.push_back(bar);
        let excess = self.bars.len().saturating_sub(BARS);
        self.bars.drain(..excess);
    }

    /// 棒の並び(古い順、最大 [`BARS`] 本)。
    pub fn bars(&self) -> Vec<Bar> {
        self.bars.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal(level: f32) -> Bar {
        Bar {
            level,
            kind: BarKind::Normal,
        }
    }

    fn fired(level: f32) -> Bar {
        Bar {
            level,
            kind: BarKind::Fired,
        }
    }

    /// 始めた直後は短く、0.5秒ごとに1本ずつ増える。同じ棒の中では、大きい方の値を残す。
    #[test]
    fn one_bar_per_half_second_keeps_the_larger_value() {
        let mut h = Graph::default();
        assert_eq!(h.bars(), []);
        // 監視を始める時刻は、いつでもよい。前に何もなければ埋めない。
        for (now, level) in [(90_000, 0.1), (90_300, 0.4), (90_499, 0.2), (90_500, 0.3)] {
            h.push(now, normal(level));
        }
        assert_eq!(h.bars(), [normal(0.4), normal(0.3)]);
    }

    /// 同じ棒の中では、通知した > 監視できなかった > 監視した、の順に強いものを残す。
    #[test]
    fn stronger_kind_wins_within_a_bar() {
        let paused = Bar::PAUSED;
        for (first, second, expected) in [
            (normal(0.5), paused, (0.5, BarKind::Paused)),
            (paused, normal(0.5), (0.5, BarKind::Paused)),
            (fired(1.5), paused, (1.5, BarKind::Fired)),
            (normal(2.0), fired(1.5), (2.0, BarKind::Fired)),
        ] {
            let mut h = Graph::default();
            h.push(1_000, first);
            h.push(1_100, second);
            let (level, kind) = expected;
            assert_eq!(h.bars(), [Bar { level, kind }]);
        }
    }

    /// 確認の間隔が長くても、流れる速さは変わらない。間は直前の値で埋め、通知の印は増やさない。
    #[test]
    fn slow_checks_are_filled_with_the_previous_value() {
        let mut h = Graph::default();
        h.push(0, normal(0.2));
        h.push(1_000, fired(1.0));
        h.push(2_500, normal(0.5));
        assert_eq!(
            h.bars(),
            [
                normal(0.2),
                normal(0.2),
                fired(1.0),
                normal(1.0),
                normal(1.0),
                normal(0.5)
            ]
        );
        // 一時停止の間に間が空いたら、一時停止の棒で埋める。
        let mut h = Graph::default();
        h.push(0, Bar::PAUSED);
        h.push(1_000, normal(0.5));
        assert_eq!(h.bars(), [Bar::PAUSED, Bar::PAUSED, normal(0.5)]);
    }

    /// 1分を超えたら、古いものから捨てる。
    #[test]
    fn only_the_last_minute_is_kept() {
        let mut h = Graph::default();
        for i in 0..200_u32 {
            h.push(u64::from(i) * BAR_MS, normal(i as f32));
        }
        let bars = h.bars();
        assert_eq!(bars.len(), BARS);
        assert_eq!((bars[0], bars[BARS - 1]), (normal(80.0), normal(199.0)));
    }

    /// スリープなどで時計が大きく飛んだら、その間は監視できなかった棒で埋める。1分を超える分は持たない。
    #[test]
    fn long_gap_becomes_paused_bars() {
        let mut h = Graph::default();
        h.push(0, normal(0.2));
        h.push(5_000, normal(0.3)); // ちょうど5秒は、ふつうの間
        assert!(h.bars().iter().all(|b| b.kind == BarKind::Normal));
        h.push(11_000, normal(0.4));
        let bars = h.bars();
        assert_eq!(bars.len(), 23);
        assert!(bars[11..22].iter().all(|b| *b == Bar::PAUSED));
        h.push(u64::MAX, normal(0.5));
        let bars = h.bars();
        assert_eq!(bars.len(), BARS);
        assert!(bars[..BARS - 1].iter().all(|b| *b == Bar::PAUSED));
        // 時計が戻っても panic せず、最後の棒に足す。
        h.push(0, normal(9.0));
        assert_eq!(h.bars()[BARS - 1], normal(9.0));
    }

    /// 値は、しきい値で割ったもの。おかしなしきい値でも有限の値になる。
    #[test]
    fn level_is_relative_to_the_threshold() {
        assert_eq!(Bar::measured(0.03, 0.03, true), fired(1.0));
        assert_eq!(Bar::measured(0.015, 0.03, false), normal(0.5));
        for area in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let bar = Bar::measured(1.0, area, false);
            assert!(bar.level.is_finite() && bar.level >= 0.0, "{area}");
        }
        assert_eq!(Bar::measured(f64::NAN, 0.03, false), normal(0.0));
    }
}

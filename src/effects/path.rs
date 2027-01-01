//! 時間と道筋の計算。動きの緩急([`smooth`] など)、値の時間変化([`Track`])、始まりと終わりのある動き
//! ([`Period`])、縁を走る光の道筋([`Rim`]、[`Run`])。
//!
//! presets が組み立て、particles や props などが描くときに値を引く。

#![forbid(unsafe_code)]

use super::RectF;
use std::f32::consts::{FRAC_PI_2, PI};

/// 0〜1 をなめらかに立ち上げる。始めと終わりで速さが 0 になる。
#[inline(never)]
pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 0〜1 を、速く始めてゆっくり止める。
#[inline(never)]
pub(super) fn ease_out(t: f32) -> f32 {
    let t = 1.0 - t.clamp(0.0, 1.0);
    1.0 - t * t * t
}

/// 0〜1 を、少し行き過ぎてから戻して止める(弾む感じ)。
pub(super) fn spring_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.7 * t * t * t + 1.7 * t * t
}

/// 値の時間変化。(時刻ミリ秒, 値)の並びを、なめらかにつなぐ。
///
/// 最初の時刻より前は最初の値、最後の時刻より後は最後の値。
#[derive(Clone, Debug)]
pub(super) struct Track(Vec<(u32, f32)>);

impl Track {
    /// 時刻の順に並べて渡す。
    pub(super) fn new(keys: impl Into<Vec<(u32, f32)>>) -> Self {
        Self(keys.into())
    }

    /// `rise_ms` で立ち上がり、`end_ms` に消え終わる(`fall_ms` かけて消える)1つの山。
    pub(super) fn swell(from_ms: u32, rise_ms: u32, end_ms: u32, fall_ms: u32, peak: f32) -> Self {
        Self::new([
            (from_ms, 0.0),
            (from_ms.saturating_add(rise_ms), peak),
            (end_ms.saturating_sub(fall_ms), peak),
            (end_ms, 0.0),
        ])
    }

    /// 時刻 `t`(ミリ秒)の値。
    pub(super) fn at(&self, t: f32) -> f32 {
        let mut last = None;
        for &(ms, value) in &self.0 {
            let ms = ms as f32;
            if t < ms {
                return match last {
                    Some((m0, v0)) => v0 + (value - v0) * smooth((t - m0) / (ms - m0)),
                    None => value,
                };
            }
            last = Some((ms, value));
        }
        last.map_or(0.0, |(_, v)| v)
    }
}

/// 始まりと終わりの時刻(ミリ秒)。
#[derive(Clone, Copy, Debug)]
pub(super) struct Period {
    pub(super) from: u32,
    pub(super) to: u32,
}

impl Period {
    /// 時刻 `t` での進み具合(0〜1)。
    pub(super) fn progress(&self, t: f32) -> f32 {
        let (from, to) = (self.from as f32, self.to as f32);
        ((t - from) / (to - from).max(1.0)).clamp(0.0, 1.0)
    }
}

/// 角の丸い矩形の縁。左上の角の直後から時計回りに測る。
#[derive(Clone, Copy, Debug)]
pub(super) struct Rim {
    rect: RectF,
    corner: f32,
}

impl Rim {
    /// 角の半径が辺の半分を超えるときは、半分に抑える。
    pub(super) fn new(rect: RectF, corner: f32) -> Self {
        Self {
            rect,
            corner: corner.clamp(0.0, rect.w.min(rect.h).max(0.0) / 2.0),
        }
    }

    /// 1周の長さ。
    pub(super) fn length(&self) -> f32 {
        let c = self.corner;
        2.0 * (self.rect.w + self.rect.h) - 8.0 * c + 2.0 * PI * c
    }

    /// 起点から `d` だけ進んだ点。負でも1周を超えても、回り込む。
    pub(super) fn at(&self, d: f32) -> (f32, f32) {
        let (r, c) = (self.rect, self.corner);
        let arc = FRAC_PI_2 * c;
        let (w, h) = (r.w - 2.0 * c, r.h - 2.0 * c);
        let mut d = d.rem_euclid(self.length().max(1.0));
        // 辺と、その先の角の円弧を順に見る。(辺の長さ, 辺の始点, 進む向き)
        let sides = [
            (w, (r.x + c, r.y), (1.0, 0.0)),
            (h, (r.x + r.w, r.y + c), (0.0, 1.0)),
            (w, (r.x + r.w - c, r.y + r.h), (-1.0, 0.0)),
            (h, (r.x, r.y + r.h - c), (0.0, -1.0)),
        ];
        for (len, (x, y), (dx, dy)) in sides {
            if d <= len {
                return (x + dx * d, y + dy * d);
            }
            d -= len;
            if d <= arc && c > 0.0 {
                let (sin, cos) = (d / c).sin_cos();
                // 辺の終点から、進む向きに c·sin、時計回りの向きに c·(1 - cos)。
                let along = len + c * sin;
                let turn = c * (1.0 - cos);
                return (x + dx * along - dy * turn, y + dy * along + dx * turn);
            }
            d -= arc;
        }
        (r.x + c, r.y)
    }

    /// 縁の全体を、つながった線分に分ける。辺は1本、角は何本かに分けて丸く見せる。
    pub(super) fn outline(&self) -> impl Iterator<Item = ((f32, f32), (f32, f32))> + use<> {
        const ARC_PARTS: u32 = 8;
        let rim = *self;
        let arc = FRAC_PI_2 * rim.corner;
        let sides = [rim.rect.w, rim.rect.h, rim.rect.w, rim.rect.h];
        let mut start = 0.0;
        sides.into_iter().flat_map(move |side| {
            let edge = start;
            let bend = edge + side - 2.0 * rim.corner;
            start = bend + arc;
            let part = arc / ARC_PARTS as f32;
            std::iter::once((edge, bend))
                .chain((0..ARC_PARTS).map(move |i| {
                    let from = bend + part * i as f32;
                    (from, from + part)
                }))
                .map(move |(a, b)| (rim.at(a), rim.at(b)))
        })
    }
}

/// 縁を走る光の道のり。
#[derive(Clone, Copy, Debug)]
pub(super) struct Run {
    /// 走る縁。
    pub(super) rim: Rim,
    /// 起点の位置(1周に対する割合)。
    pub(super) start: f32,
    /// 走る周回数(時計回り)。
    pub(super) laps: f32,
    /// 走り始める時刻(ミリ秒)。
    pub(super) at: u32,
    /// 走る時間(ミリ秒)。
    pub(super) span: u32,
}

impl Run {
    /// 時刻 `t`(ミリ秒)までに走った割合(0〜1)。
    ///
    /// 走り出しで加速し、あとは一定の速さで走り抜ける(止まって見えないように)。
    pub(super) fn progress(&self, t: f32) -> f32 {
        const RAMP: f32 = 0.12;
        let u = ((t - self.at as f32) / (self.span as f32).max(1.0)).clamp(0.0, 1.0);
        let d = if u < RAMP {
            u * u / (2.0 * RAMP)
        } else {
            u - RAMP / 2.0
        };
        d / (1.0 - RAMP / 2.0)
    }

    /// 走った割合 `progress` のときの、起点からの道のり。
    pub(super) fn distance(&self, progress: f32) -> f32 {
        self.rim.length() * (self.start + self.laps * progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT: RectF = RectF {
        x: 10.0,
        y: 20.0,
        w: 300.0,
        h: 200.0,
    };

    /// キーの時刻ではその値、間は両端の値の間、外は端の値。
    #[test]
    fn track_interpolates_and_holds_ends() {
        let t = Track::new([(100, 0.0), (200, 1.0), (300, 0.5)]);
        assert_eq!(t.at(0.0), 0.0);
        assert_eq!(t.at(100.0), 0.0);
        assert!((t.at(150.0) - 0.5).abs() < 1e-6);
        assert_eq!(t.at(200.0), 1.0);
        assert_eq!(t.at(1e9), 0.5);
        assert_eq!(Track::new([]).at(5.0), 0.0);
        // 同じ時刻のキーが並んでも割り算が壊れない。
        assert_eq!(Track::new([(5, 0.0), (5, 1.0)]).at(5.0), 1.0);
    }

    /// 縁の点は、必ず矩形の縁の上(角の丸みの分だけ内側)にあり、道のりに沿ってつながる。
    #[test]
    fn rim_is_continuous_and_stays_on_the_edge() {
        for corner in [0.0, 30.0, 1000.0] {
            let rim = Rim::new(RECT, corner);
            let steps = 2000;
            let step = rim.length() / steps as f32;
            let mut last = rim.at(-step);
            for i in 0..=steps {
                let p = rim.at(step * i as f32);
                let moved = (p.0 - last.0).hypot(p.1 - last.1);
                assert!(moved <= step * 1.02 + 0.01, "{corner} {i}: {moved}");
                assert!(p.0 >= RECT.x - 0.01 && p.0 <= RECT.x + RECT.w + 0.01);
                assert!(p.1 >= RECT.y - 0.01 && p.1 <= RECT.y + RECT.h + 0.01);
                last = p;
            }
        }
    }

    /// 大きさのない矩形でも壊れない。
    #[test]
    fn empty_rim_is_finite() {
        let rim = Rim::new(RectF::default(), 10.0);
        let (x, y) = rim.at(123.0);
        assert!(x.is_finite() && y.is_finite());
    }

    /// 走った割合は 0 から 1 へ、戻らずに進む。
    #[test]
    fn run_progress_is_monotonic() {
        let run = Run {
            rim: Rim::new(RECT, 0.0),
            start: 0.0,
            laps: 2.0,
            at: 100,
            span: 1000,
        };
        assert_eq!(run.progress(0.0), 0.0);
        assert!((run.progress(1100.0) - 1.0).abs() < 1e-5);
        assert!((run.progress(9e9) - 1.0).abs() < 1e-5);
        let mut last = 0.0;
        for t in 0..1300 {
            let p = run.progress(t as f32);
            assert!(p >= last && p - last < 0.01);
            last = p;
        }
    }
}

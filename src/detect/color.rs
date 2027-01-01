//! 指定色とみなす画素の見分け方。色の条件で、判定器([`super::Detector`])が使う。
//!
//! 「緑」を指定したら、濃さの違う緑や、縁のにじんだ小さな文字の緑にも気付きたい。一方で、黒や白の文字の縁は、
//! ClearType で青やオレンジににじむので、それを指定色と取り違えてはいけない。そのため、指定色の性質で見分け方を変える
//! ([`Likeness::new`])。
//!
//! ここでは色を、次の2つの数で表す。
//! - 鮮やかさ: いちばん大きい成分と、いちばん小さい成分の差(0〜255)。灰色では 0。
//! - 色合い: 赤 0、黄 100、緑 200、水色 300、青 400、赤紫 500 で、1周 600([`hue`])。
//!
//! 定数は、Windows が描いた文字の絵(書体8種、高さ11〜29画素、明るい画面と暗い画面)を、よく使われる色ごとに数え、
//! 取り違えと見逃しの両方が少なくなるように決めた。1行では数画素の取り違えでも、行が並べば通知する量に届くので、
//! 何行も並べて数えている。計算で1つに決まる値ではない。変えると、狙った色だけでなくほかの色でも結果が変わるので、
//! このファイルの試験の表と、Windows で流す試験(tests.rs の `drawn_by_windows`)で確かめる。

#![forbid(unsafe_code)]

use std::ops::Range;

use super::Params;
use super::pixels::{Shot, count_near_row, differs, pixels_at, rows, tally};
use crate::marks::Marker;
use crate::types::Rect;

// ---- 鮮やかさの境目 ----

/// 鮮やかさがこれより小さい指定色は、白、黒、灰色とみなす。わずかに青い灰色(#f1f5f9 など)も入る。
const GRAYISH: i32 = 12;

/// 薄い色の許容差は、鮮やかさのこの分の1まで。許容差が広いと、白や灰色まで指定色とみなしてしまう。成分が許容差いっぱい
/// ずれても、画素には指定色の3分の1の鮮やかさが残る。
const PALE_TOLERANCE_SHARE: i32 = 3;

/// 指定色の鮮やかさが、[`least_depth`] のこの割合(%)に届かなければ、薄い色とみなす。薄い色の細い線は、ならすと、黒い文字の
/// 縁に残る色づきと区別できないので、塗られている所だけを数える。
const PALE_PERCENT: i32 = 120;

/// 「似た色」がいちばん狭い段階では、[`PALE_PERCENT`] の代わりに使う。ならさずに比べるので、もっと鮮やかでないと、縁と
/// 区別できない。
const PALE_PERCENT_IF_EXACT: i32 = 200;

// ---- 色の名前の境目([`hue`] の値) ----
//
// 「赤」を選んだ人は、オレンジに反応してほしくない。隣の名前で呼ばれる色には、幅が届いても広げない。

/// 手前は赤(#f44336 は 6)、先はオレンジ(#ff5722 は 23)。
const RED_TO_ORANGE: i32 = 20;
/// 手前はオレンジ(#f59e0b は 62)、先は黄(#eab308 は 75)。
const ORANGE_TO_YELLOW: i32 = 68;
/// 手前は黄緑(#cddc39 は 110)、先は緑(#84cc16 は 140)。
const YELLOW_TO_GREEN: i32 = 130;
/// 手前は緑(#20c997 は 270)、先は青緑(#14b8a6 は 289)。
const GREEN_TO_CYAN: i32 = 275;
/// 手前は水色(#0dcaf0 は 317)、先は青(#03a9f4 は 332)。
const CYAN_TO_BLUE: i32 = 325;
/// 手前は青(#1a0dab は 408)、先は紫(#8b5cf6 は 430)。
const BLUE_TO_PURPLE: i32 = 426;
/// 手前は紫(#b4009e は 513)、先はピンク(#db61a2 は 547)。
const PURPLE_TO_PINK: i32 = 520;
/// 手前はピンク(#d63384 は 551)、先は赤(#e91e63 は 567)。
const PINK_TO_RED: i32 = 565;

/// 色の名前の境目を、小さい順に並べたもの。
const COLOR_EDGES: [i32; 8] = [
    RED_TO_ORANGE,
    ORANGE_TO_YELLOW,
    YELLOW_TO_GREEN,
    GREEN_TO_CYAN,
    CYAN_TO_BLUE,
    BLUE_TO_PURPLE,
    PURPLE_TO_PINK,
    PINK_TO_RED,
];

/// 黄を指定したときだけは、[`ORANGE_TO_YELLOW`] の代わりにここから数え、オレンジの側へ少し重ねる。警告や進行中の印の
/// 濃い黄(#d29922 は 67、#9a6700 は 66)は、境目のすぐ手前にあり、どちらの名前でも呼ばれる。
const YELLOW_FROM: i32 = 66;

/// 名前の境目に近い色を指定したときも、色合いの幅([`super::Tint::spread`])のこの分の1だけは、境目を越えて含める。
/// 指定した色そのものの、わずかな濃淡を落とさないため。
const SURE_SHARE: i32 = 5;

/// 色合いの1周。
const HUE_TURN: i32 = 600;

/// 指定色とみなす画素の見分け方。
pub(super) enum Likeness {
    /// 成分ごとの差が `tol` 以内。
    Near { target: [u8; 4], tol: u8 },
    /// 左右の隣と合わせた3画素とも、成分ごとの差が `tol` 以内。塗られている所だけが当てはまり、文字の縁は
    /// 当てはまらない。
    Solid { target: [u8; 4], tol: u8 },
    /// 左右の隣と合わせた3画素をならした色が、指定色の色合い([`hue`])で、十分に鮮やか。両隣2つずつまで広げた5画素を
    /// ならしても、色合いが変わらない。
    ///
    /// 文字の縁は、左と右で逆の色ににじむ(ClearType)ので、3画素をならすと、黒い文字の縁は灰色に近づき、色の付いた文字は
    /// その色に近づく。ただし、水色の文字の線が半分だけ3画素に入ると、緑に見える。5画素なら線の全体が入るので、水色と
    /// 分かる。
    Tinted(Hues),
}

// ここから [`hue`] までは、画素ごとに使う。`#[inline]` がないと、数えるのが3割遅くなる。

/// 指定色とみなす、色合いと鮮やかさ。
pub(super) struct Hues {
    /// 色合いの範囲の、下の端と幅。両端を含む。
    low: i32,
    width: i32,
    /// 鮮やかさの下限。3画素の和で、0.01 単位。
    least: i32,
}

impl Hues {
    /// 3画素の和 `near` が、指定色の色合いで、十分に鮮やかか。
    #[inline]
    fn contain(&self, near: [i32; 3]) -> bool {
        // たいていの画素は、鮮やかさが足りない。
        depth(without_gray(near)) * 100 >= self.least && self.has_hue_of(near)
    }

    /// `sum` が、指定色の色合いか。画素の数は問わない。
    #[inline]
    fn has_hue_of(&self, sum: [i32; 3]) -> bool {
        (hue(without_gray(sum)) - self.low).rem_euclid(HUE_TURN) <= self.width
    }
}

/// B, G, R から、いちばん小さい成分(灰色の分)を引いた残り。
#[inline]
fn without_gray(color: [i32; 3]) -> [i32; 3] {
    let floor = color[0].min(color[1]).min(color[2]);
    color.map(|value| value - floor)
}

/// 灰色の分を引いた残りの、鮮やかさ。
#[inline]
fn depth([b, g, r]: [i32; 3]) -> i32 {
    b.max(g).max(r)
}

/// 色合い。赤 0、黄 100、緑 200、水色 300、青 400、赤紫 500 で、1周して赤に戻る。`rest` は、B, G, R から、いちばん
/// 小さい成分を引いた残り。
#[inline]
fn hue([b, g, r]: [i32; 3]) -> i32 {
    let top = b.max(g).max(r).max(1);
    let (start, step) = if r == top {
        (0, g - b)
    } else if g == top {
        (200, b - r)
    } else {
        (400, r - g)
    };
    (start + 100 * step / top).rem_euclid(HUE_TURN)
}

/// 色合いが `hue` の指定色で、ならした画素の鮮やかさの下限。これに届かない画素は、指定色とみなさない。
///
/// 黒や白の文字の縁は、ならしても灰色に戻りきらない。残る色づきの強さは色合いごとに違う。下限は、ふだんの大きさの文字が
/// 10行並んでも取り違えないところまで下げてある。もっと下げると、白い文字が並ぶ画面などを指定色と取り違える。上げると、
/// 落ち着いた色や淡い色の細い文字を見逃す。
fn least_depth(hue: i32) -> i32 {
    match hue {
        // オレンジ、黄、水色、青。縁のにじみに出る色合いなので、強く残る。
        RED_TO_ORANGE..YELLOW_TO_GREEN | GREEN_TO_CYAN..BLUE_TO_PURPLE => 85,
        // 緑。ほとんど残らない。「成功」によく使われる落ち着いた緑(#3c763d。鮮やかさ 58)で書いた、太さ2画素の線は、
        // 3画素をならすと 38.7 になる。これに届く値にしてある。
        YELLOW_TO_GREEN..GREEN_TO_CYAN => 38,
        // 赤、紫、ピンク。
        _ => 60,
    }
}

impl Likeness {
    /// 指定色の性質で、見分け方を決める。上から順に、初めに当てはまったものを使う。
    ///
    /// | 指定色 | 見分け方 |
    /// |---|---|
    /// | 白、黒、灰色 | 成分ごとの差。色合いがないので |
    /// | 薄い色 | 塗られている所だけを、小さめの許容差で |
    /// | 「似た色」がいちばん狭い段階([`Params::tint`] がない) | 成分ごとの差 |
    /// | そのほか | 色合いと鮮やかさ |
    pub(super) fn new(p: &Params) -> Self {
        let (target, tol) = (bgrx(p.color), p.tolerance);
        let [b, g, r, _] = target.map(i32::from);
        let rest = without_gray([b, g, r]);
        let depth = depth(rest);
        if depth < GRAYISH {
            return Self::Near { target, tol };
        }

        let center = hue(rest);
        let least = least_depth(center);
        let pale_percent = match p.tint {
            Some(_) => PALE_PERCENT,
            None => PALE_PERCENT_IF_EXACT,
        };
        if depth * 100 < least * pale_percent {
            let tol = tol.min((depth / PALE_TOLERANCE_SHARE) as u8);
            return Self::Solid { target, tol };
        }
        let Some(tint) = p.tint else {
            return Self::Near { target, tol };
        };

        let (low, high) = hue_range(center, i32::from(tint.spread));
        // 割合が % なので、100倍した値で比べる。
        let least = (depth * i32::from(tint.depth)).max(least * 100);
        Self::Tinted(Hues {
            low,
            width: high - low,
            least: least * 3,
        })
    }

    /// 指定色とみなす標本の数。
    pub(super) fn count(&self, shot: &Shot) -> u64 {
        count_alike(shot.data, shot.w, shot.step, &shot.counted, self)
    }

    /// 指定色とみなす標本の場所を集める。
    pub(super) fn mark(&self, shot: &Shot, marker: &mut Marker) {
        marker.collect((shot.w, shot.h), shot.step, &shot.counted, |row, at| {
            let at = at.start - row.start..at.end - row.start;
            self.count_row(pixels_at(shot.data, row), at, shot.step) > 0
        });
    }

    /// 1行 `row` の、番号が `at` の画素を `step` 個おきに見た、指定色とみなす画素の数。
    ///
    /// 隣も見る見分け方では、`at` の外の画素も読む。`row` の両端の近くの画素は、片方の隣が見えないので、数えない。文字の
    /// 途中で切れていると、縁の色が片側だけ残り、灰色に戻らないため。
    fn count_row(&self, row: &[[u8; 4]], at: Range<usize>, step: usize) -> u64 {
        match *self {
            Self::Near { target, tol } => {
                count_near_row(row.get(at).unwrap_or_default(), target, step, tol)
            }
            Self::Solid { target, tol } => {
                let is_near = |px: [u8; 4]| !differs(px, target, tol);
                tally(with_neighbors(row, at, step), |&[a, b, c]| {
                    u32::from(is_near(a) & is_near(b) & is_near(c))
                })
            }
            Self::Tinted(ref hues) => count_tinted(with_neighbors(row, at, step), hues),
        }
    }
}

/// 色合いが `center` の指定色とみなす、色合いの範囲(下の端と上の端。両端を含む)。`spread` まで離れた色合いを含めるが、
/// 別の名前で呼ばれる色には広げない。
fn hue_range(center: i32, spread: i32) -> (i32, i32) {
    // 赤だけは、0 をまたいで、PINK_TO_RED から RED_TO_ORANGE まで。
    let below = COLOR_EDGES.into_iter().rfind(|edge| *edge <= center);
    let lower = match below {
        Some(ORANGE_TO_YELLOW) => YELLOW_FROM,
        Some(edge) => edge,
        None => PINK_TO_RED - HUE_TURN,
    };
    let above = COLOR_EDGES.into_iter().find(|edge| *edge > center);
    let upper = above.unwrap_or(RED_TO_ORANGE + HUE_TURN);
    let sure = spread / SURE_SHARE;
    (
        (center - spread).max(lower).min(center - sure),
        (center + spread).min(upper).max(center + sure),
    )
}

/// 1行 `row` の、番号が `at` の画素を `step` 個おきに、左右の隣と合わせて `N` 個ずつ返す。隣のそろわない、`row` の両端の
/// 近くの画素は除く。
fn with_neighbors<const N: usize>(
    row: &[[u8; 4]],
    at: Range<usize>,
    step: usize,
) -> impl Iterator<Item = &[[u8; 4]; N]> {
    let side = N / 2;
    let first = if at.start < side {
        at.start + (side - at.start).next_multiple_of(step)
    } else {
        at.start
    };
    let around = first - side..(at.end + side).min(row.len());
    let around = row.get(around).unwrap_or_default();
    around.array_windows().step_by(step)
}

/// 横に並んだ5画素の組のうち、まん中の画素が指定色とみなせるものの数。
fn count_tinted<'a>(groups: impl Iterator<Item = &'a [[u8; 4]; 5]>, hues: &Hues) -> u64 {
    // 成分を16ビットずつに分けて、まとめて足す。
    let spread = |px: &[u8; 4]| {
        let px = u64::from(u32::from_le_bytes(*px));
        (px & 0xff) | (px & 0xff00) << 8 | (px & 0xff_0000) << 16
    };
    let parts = |sum: u64| [0, 16, 32].map(|shift| (sum >> shift & 0xffff) as i32);
    // 画面のほとんどは、隣と同じ色が続く。同じ和なら、前の答えを使う。
    let mut known = (u64::MAX, false);
    let mut count = 0u32;
    for [a, b, c, d, e] in groups {
        let near = spread(b).wrapping_add(spread(c)).wrapping_add(spread(d));
        if near != known.0 {
            known = (near, hues.contain(parts(near)));
        }
        // 塗られている所は、広げるまでもない。
        let is_alike = known.1
            && ((b == c && c == d) || {
                let wide = near.wrapping_add(spread(a)).wrapping_add(spread(e));
                hues.has_hue_of(parts(wide))
            });
        count = count.wrapping_add(u32::from(is_alike));
    }
    u64::from(count)
}

/// `parts` の中で、指定色とみなす標本の数。
pub(super) fn count_alike(
    data: &[u8],
    w: usize,
    step: usize,
    parts: &[Rect],
    likeness: &Likeness,
) -> u64 {
    let count_part = |part: &Rect| -> u64 {
        let rows = rows(data, w, part, step);
        rows.map(|row| likeness.count_row(row, 0..row.len(), step))
            .sum()
    };
    parts.iter().map(count_part).sum()
}

/// 指定色(R, G, B)を画素の並び(B, G, R, X)に直す。
pub(super) fn bgrx([r, g, b]: [u8; 3]) -> [u8; 4] {
    [b, g, r, 0]
}

#[cfg(test)]
mod tests {
    //! 定数の境目を、すぐ内側の色と、すぐ外側の色で確かめる。
    //!
    //! 今の値を「正しい」ものとして固定する試験。定数を変えると、どの色の結果が変わるかがここに出る。狙いどおりの
    //! 変わり方なら、表の方を直す。

    use super::super::Tint;
    use super::*;
    use crate::types::Trigger;

    /// 「似た色」のいちばん広い段階の幅。
    const WIDE: Option<Tint> = Some(Tint {
        spread: 92,
        depth: 33,
    });
    /// 「似た色」のまん中の段階の幅。
    const MIDDLE: Option<Tint> = Some(Tint {
        spread: 60,
        depth: 36,
    });
    /// 色合いを使わない。
    const EXACT: Option<Tint> = None;

    /// 成分ごとの許容差。
    const TOLERANCE: u8 = 32;

    /// 横に並んだ画素 `row` のうち、`color` とみなす画素の数。
    fn count(color: [u8; 3], tint: Option<Tint>, row: &[[u8; 3]]) -> u64 {
        let likeness = Likeness::new(&Params {
            trigger: Trigger::ColorIn,
            tolerance: TOLERANCE,
            area_ratio: 0.0,
            full_pixels: 1,
            hold_ms: 0,
            color,
            tint,
        });
        let row: Vec<[u8; 4]> = row.iter().map(|px| bgrx(*px)).collect();
        likeness.count_row(&row, 0..row.len(), 1)
    }

    /// `fill` で塗られた所を、`color` とみなすか。
    fn finds(color: [u8; 3], tint: Option<Tint>, fill: [u8; 3]) -> bool {
        count(color, tint, &[fill; 5]) > 0
    }

    /// 色合いが `wanted` の、いちばん鮮やかな色。
    fn vivid(wanted: i32) -> [u8; 3] {
        let (sixth, rest) = (wanted / 100, wanted % 100);
        let level = |percent: i32| ((255 * percent + 99) / 100) as u8;
        let (up, down) = (level(rest), level(100 - rest));
        let color = match sixth {
            0 => [255, up, 0],
            1 => [down, 255, 0],
            2 => [0, 255, up],
            3 => [0, down, 255],
            4 => [up, 0, 255],
            _ => [255, 0, down],
        };
        let [b, g, r, _] = bgrx(color).map(i32::from);
        assert_eq!(hue([b, g, r]), wanted);
        color
    }

    /// 幅を広くしても、別の名前で呼ばれる色とはみなさない。
    #[test]
    fn hues_stop_at_the_next_color_name() {
        for (name, color, inside, outside) in [
            ("赤。オレンジの側", [0xdc, 0x35, 0x45], 20, 21),
            ("赤。ピンクの側", [0xdc, 0x35, 0x45], 565, 564),
            ("色合いが 0 の赤。オレンジの側", [0xef, 0x44, 0x44], 20, 21),
            ("色合いが 0 の赤。ピンクの側", [0xef, 0x44, 0x44], 565, 564),
            ("オレンジ。赤の側", [0xf2, 0x7d, 0x16], 20, 19),
            ("オレンジ。黄の側", [0xf2, 0x7d, 0x16], 68, 69),
            ("黄。オレンジの側。少し重ねる", [0xff, 0xeb, 0x3b], 66, 65),
            ("黄。緑の側", [0xff, 0xeb, 0x3b], 130, 131),
            ("緑。黄の側", [0x52, 0xc4, 0x1a], 130, 129),
            ("緑。水色の側", [0x28, 0xa7, 0x45], 275, 276),
            ("水色。緑の側", [0x0d, 0xca, 0xf0], 275, 274),
            ("青。水色の側", [0x0d, 0x6e, 0xfd], 325, 324),
            ("青。紫の側", [0x1f, 0x6f, 0xeb], 426, 427),
            ("紫。青の側", [0x9c, 0x27, 0xb0], 426, 425),
            ("紫。ピンクの側", [0x9c, 0x27, 0xb0], 520, 521),
            ("ピンク。紫の側", [0xd6, 0x33, 0x84], 520, 519),
            // 境目のすぐそばの色を指定したときは、そのまわりだけ、境目を越えて含める。
            ("青に近い水色。青の側", [0x0d, 0xca, 0xf0], 335, 336),
            ("赤に近いピンク。赤の側", [0xd6, 0x33, 0x84], 569, 570),
            ("黄に近いオレンジ。黄の側", [0xd2, 0x99, 0x22], 85, 86),
        ] {
            assert!(finds(color, WIDE, vivid(inside)), "{name} {inside}");
            assert!(!finds(color, WIDE, vivid(outside)), "{name} {outside}");
        }
    }

    /// 鮮やかさの足りない画素は、色合いが合っていても数えない。下限は、文字の縁のにじみに出る色合いかどうかと、指定色の
    /// 鮮やかさで決まる。
    #[test]
    fn dull_pixels_are_not_the_color() {
        for (name, color, inside, outside) in [
            (
                "にじみに出る青(鮮やかさ 111)。下限は 85",
                [0x2b, 0x57, 0x9a],
                [100, 130, 185],
                [100, 130, 184],
            ),
            (
                "にじみに出るオレンジ(鮮やかさ 112)。下限は 85",
                [0xa0, 0x60, 0x30],
                [185, 135, 100],
                [184, 135, 100],
            ),
            (
                "落ち着いた緑(鮮やかさ 80)。下限は 38",
                [0x60, 0xb0, 0x60],
                [100, 138, 100],
                [100, 137, 100],
            ),
            (
                "落ち着いた赤(鮮やかさ 80)。下限は 60",
                [0xb0, 0x60, 0x60],
                [160, 100, 100],
                [159, 100, 100],
            ),
            (
                "鮮やかな赤(鮮やかさ 200)。下限は、その36%",
                [220, 20, 20],
                [172, 100, 100],
                [171, 100, 100],
            ),
        ] {
            assert!(finds(color, MIDDLE, inside), "{name}");
            assert!(!finds(color, MIDDLE, outside), "{name}");
        }
    }

    /// 灰色と薄い色は、色合いで見分けず、成分ごとの差で見分ける。その境目は、指定色の鮮やかさで決まる。
    #[test]
    fn gray_and_pale_colors_are_matched_by_difference() {
        // 鮮やかさが 11 までは灰色とみなし、許容差をそのまま使う。12 からは薄い色とみなし、許容差を縮める。
        let darker = [180, 180, 190];
        assert!(finds([200, 200, 211], MIDDLE, darker));
        assert!(!finds([200, 200, 212], MIDDLE, darker));
        // 薄い色の許容差は、鮮やかさ(51)の3分の1の 17 まで。白は、指定色とみなさない。
        let pale_blue = [0xcc, 0xe5, 0xff];
        assert!(finds(pale_blue, MIDDLE, [0xcc - 17, 0xe5, 0xff]));
        assert!(!finds(pale_blue, MIDDLE, [0xcc - 18, 0xe5, 0xff]));
        assert!(!finds(pale_blue, MIDDLE, [255; 3]));
        // 鮮やかさが足りれば色合いで見分けるので、ずっと暗い色も見つける。
        for (name, pale, colorful, darker) in [
            (
                "青は 102 から",
                [100, 150, 201],
                [100, 150, 202],
                [0, 60, 131],
            ),
            (
                "赤は 72 から",
                [171, 100, 100],
                [172, 100, 100],
                [80, 20, 20],
            ),
            (
                "緑は 46 から",
                [100, 145, 100],
                [100, 146, 100],
                [20, 75, 20],
            ),
        ] {
            assert!(!finds(pale, MIDDLE, darker), "{name}");
            assert!(finds(colorful, MIDDLE, darker), "{name}");
        }
    }

    /// どんな色を指定しても、その色で塗られた所は見つける。どれかの下限に、指定した色そのものが届かないと、
    /// いつまでも通知しないことになる。
    #[test]
    fn every_color_finds_itself() {
        let levels = || (0..=255).step_by(5);
        for tint in [EXACT, MIDDLE, WIDE] {
            for r in levels() {
                for g in levels() {
                    for b in levels() {
                        assert!(finds([r, g, b], tint, [r, g, b]), "{r} {g} {b} {tint:?}");
                    }
                }
            }
        }
        // 強調表示などの薄い黄と水色。緑の成分も同じだけ大きい。
        for color in [[0xff, 0xff, 0xcc], [0xcc, 0xff, 0xff], [0xaf, 0xee, 0xee]] {
            assert!(finds(color, MIDDLE, color), "{color:?}");
            assert!(!finds(color, MIDDLE, [255; 3]), "{color:?}");
        }
    }

    /// Windows が描いた文字の、縦線1本を横に切った画素。別の色とは取り違えない。黒と白の文字は、薄い赤とも取り違えない。
    #[test]
    fn strokes_drawn_by_windows_have_one_color() {
        const RED: [u8; 3] = [0xdc, 0x35, 0x45];
        const ORANGE: [u8; 3] = [0xf2, 0x7d, 0x16];
        const YELLOW: [u8; 3] = [0xf5, 0xc5, 0x18];
        const GREEN: [u8; 3] = [0x28, 0xa7, 0x45];
        const PURPLE: [u8; 3] = [0x8b, 0x5c, 0xd6];
        const ROSE: [u8; 3] = [0xbf, 0x61, 0x6a];
        const PINK: [u8; 3] = [0xf3, 0x8b, 0xa8];
        let (white, black) = (0xffffff, 0x0c0c0c);
        for (name, back, stroke, found, not_found) in [
            (
                "黄",
                black,
                [0x0d3313, 0xd4c514, 0x670d0d],
                vec![YELLOW],
                vec![ORANGE],
            ),
            (
                "水色",
                black,
                [0x0d0d5b, 0x48d6d6, 0x485b0d],
                vec![],
                vec![GREEN],
            ),
            (
                "ピンク",
                black,
                [0x0d2273, 0xdc7990, 0x6b0d0d],
                vec![],
                vec![RED, PURPLE],
            ),
            (
                "リンクの青",
                white,
                [0xffdcd6, 0x480dc8, 0xbaffff],
                vec![],
                vec![PURPLE],
            ),
            (
                "黒",
                white,
                [0xffffb6, 0x660039, 0x8fdbff],
                vec![],
                vec![RED, ORANGE, YELLOW, GREEN, PURPLE, ROSE, PINK],
            ),
            (
                "白",
                0x1e1e2e,
                [0x1f4b9e, 0xdeffc0, 0x731f2e],
                vec![],
                vec![RED, ORANGE, YELLOW, GREEN, PURPLE, ROSE, PINK],
            ),
        ] {
            let parts = |px: u32| [(px >> 16) as u8, (px >> 8) as u8, px as u8];
            let [a, b, c] = stroke;
            let row = [back, back, back, a, b, c, back, back, back].map(parts);
            for color in found {
                assert!(count(color, MIDDLE, &row) > 0, "{name} 指定 {color:?}");
            }
            for color in not_found {
                assert_eq!(count(color, MIDDLE, &row), 0, "{name} 指定 {color:?}");
            }
        }
    }

    /// 色合いを使わない段階では、文字の縁と取り違えそうな色を、3画素続いて塗られている所に限る。縁より鮮やかな色は、
    /// 細い線でも数える。
    #[test]
    fn exact_match_skips_thin_lines_of_fringe_like_colors() {
        for (name, color, is_fringe_like) in [
            ("オレンジの始まり(色合い 20)", [165, 33, 0], true),
            ("その手前の赤", [165, 32, 0], false),
            ("黄緑の終わり(色合い 129)", [118, 165, 0], true),
            ("その先の緑", [117, 165, 0], false),
            ("青緑の始まり(色合い 275)", [0, 165, 124], true),
            ("その手前の緑", [0, 165, 123], false),
            ("青の終わり(色合い 425)", [42, 0, 165], true),
            ("その先の紫", [43, 0, 165], false),
            ("鮮やかさ 169 の青", [0, 100, 169], true),
            ("鮮やかさ 170 の青", [0, 100, 170], false),
            ("鮮やかさ 119 の赤", [219, 100, 100], true),
            ("鮮やかさ 120 の赤", [220, 100, 100], false),
            ("鮮やかさ 75 の緑", [100, 175, 100], true),
            ("鮮やかさ 76 の緑", [100, 176, 100], false),
        ] {
            let line = [[255; 3], [255; 3], color, [255; 3], [255; 3]];
            let expected = if is_fringe_like { 0 } else { 1 };
            assert_eq!(count(color, EXACT, &line), expected, "{name} {color:?}");
            assert!(finds(color, EXACT, color), "{name} {color:?}");
        }
    }
}

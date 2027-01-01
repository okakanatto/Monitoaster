//! 1コマのどの画素を数えるかを決め、違う画素を速く数える。
//!
//! 数えるのは、見えている所の標本([`MAX_SAMPLES`])だけ。数百万画素を1秒に数回数えるので、この中の書き方は速さを
//! 優先している。素直な数え方と答えが同じことは、試験で確かめてある。判定器([`super::Detector`])と、その仲間の
//! base、color、trail が使う。矩形を切り分ける [`visible_parts`] と [`area`] は、[`crate::judge`] も使う。

#![forbid(unsafe_code)]

use std::ops::Range;

use super::Frame;
use crate::marks::Marker;
use crate::types::Rect;

/// 1コマで数える画素数の上限。これより大きな画像は、縦横を同じ歩幅で間引いて数える。数える画素を「標本」と呼ぶ。
const MAX_SAMPLES: u64 = 1_000_000;

/// 判定する1コマと、その中で見る所。
pub(super) struct Shot<'a> {
    /// 画素データ([`Frame::bgra`])。
    pub(super) data: &'a [u8],
    /// 幅(画素)。
    pub(super) w: usize,
    /// 高さ(画素)。
    pub(super) h: usize,
    /// 標本の間隔。1 なら、すべての画素が標本になる。
    pub(super) step: usize,
    /// 見えている所。重ならない。
    pub(super) visible: Vec<Rect>,
    /// 数える所。見えている所のうち、数えないと決めた所を除いたもの。重ならない。
    pub(super) counted: Vec<Rect>,
    /// 変化の量が 1.0 になる標本の数。
    pub(super) full: f64,
}

impl<'a> Shot<'a> {
    /// コマが正しくなければ `None`。`hidden` は隠れている所、`ignored` は見えていても数えない所。
    pub(super) fn new(
        frame: &Frame<'a>,
        hidden: &[Rect],
        ignored: &[Rect],
        full_pixels: u32,
    ) -> Option<Self> {
        let (w, h) = frame_dims(frame)?;
        let visible = visible_parts(
            i32::try_from(frame.width).ok()?,
            i32::try_from(frame.height).ok()?,
            hidden,
        );
        let step = sample_step(w, h);
        Some(Self {
            data: frame.bgra,
            w,
            h,
            step,
            counted: cut_all(visible.clone(), ignored),
            visible,
            full: full_scale(w, h, step, full_pixels),
        })
    }

    /// 標本の数を、変化の量(0.0〜1.0)に直す。
    pub(super) fn share(&self, count: u64) -> f64 {
        share(count, self.full)
    }

    /// 前の画像 `before` と違う標本の数。
    pub(super) fn count_changed(&self, before: &[u8], tol: u8) -> u64 {
        count_changed(before, self.data, self.w, self.step, &self.counted, tol)
    }

    /// 前の画像 `before` と違う標本の場所を集める。
    pub(super) fn mark_changed(&self, before: &[u8], tol: u8, marker: &mut Marker) {
        marker.collect((self.w, self.h), self.step, &self.counted, |_, at| {
            count_row(
                pixels_at(before, &at),
                pixels_at(self.data, &at),
                self.step,
                tol,
            ) > 0
        });
    }
}

/// コマが正しければ (幅, 高さ) を usize で返す。
fn frame_dims(frame: &Frame) -> Option<(usize, usize)> {
    let w = usize::try_from(frame.width).ok()?;
    let h = usize::try_from(frame.height).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let len = w.checked_mul(h)?.checked_mul(4)?;
    (len == frame.bgra.len()).then_some((w, h))
}

/// 幅 `w`、高さ `h` の画像から `hidden` を除いた残りを、重ならない矩形に分ける。
///
/// 何も隠れていなければ、画像全体の1つだけになる。
pub fn visible_parts(w: i32, h: i32, hidden: &[Rect]) -> Vec<Rect> {
    cut_all(vec![Rect::new(0, 0, w, h)], hidden)
}

/// 重ならない矩形 `parts` から、`holes` をすべて除いた残り。
pub(super) fn cut_all(mut parts: Vec<Rect>, holes: &[Rect]) -> Vec<Rect> {
    for hole in holes {
        parts = parts.iter().flat_map(|part| cut_out(part, hole)).collect();
    }
    parts
}

/// `part` から `hole` を除いた残り。上、左、右、下の4つまで。
fn cut_out(part: &Rect, hole: &Rect) -> impl Iterator<Item = Rect> {
    let pieces = match part.intersect(hole) {
        None => [*part, Rect::default(), Rect::default(), Rect::default()],
        Some(cut) => [
            Rect::new(part.x, part.y, part.w, cut.y - part.y),
            Rect::new(part.x, cut.y, cut.x - part.x, cut.h),
            Rect::new(cut.right(), cut.y, part.right() - cut.right(), cut.h),
            Rect::new(part.x, cut.bottom(), part.w, part.bottom() - cut.bottom()),
        ],
    };
    pieces.into_iter().filter(|piece| !piece.is_empty())
}

/// 重ならない矩形の、合わせた広さ(画素)。
pub fn area(parts: &[Rect]) -> u64 {
    let size = |r: &Rect| u64::from(r.w.unsigned_abs()) * u64::from(r.h.unsigned_abs());
    parts.iter().map(size).sum()
}

/// 間引きの歩幅。標本数 `ceil(w/s) * ceil(h/s)` が [`MAX_SAMPLES`] 以下になる最小の s。
pub(super) fn sample_step(w: usize, h: usize) -> usize {
    let count = |s: usize| (w.div_ceil(s) as u64) * (h.div_ceil(s) as u64);
    let mut s = 1;
    while count(s) > MAX_SAMPLES {
        s += 1;
    }
    s
}

/// 変化の量が 1.0 になる標本の数。大きな範囲では、範囲全体ではなく `full_pixels` 分。
///
/// 隠れた画素も分母に含める。隠れ方によって、同じ変化の量が変わらないようにするため。
pub(super) fn full_scale(w: usize, h: usize, step: usize, full_pixels: u32) -> f64 {
    let samples = w.div_ceil(step) * h.div_ceil(step);
    let full = usize::try_from(full_pixels).unwrap_or(usize::MAX);
    samples.min(full.div_ceil(step * step)).max(1) as f64
}

/// 数えた標本を、0.0〜1.0 の値に直す。
pub(super) fn share(count: u64, full: f64) -> f64 {
    (count as f64 / full).min(1.0)
}

/// 確保済みの領域を使い回してコピーする。
pub(super) fn copy_into(dst: &mut Vec<u8>, src: &[u8]) {
    dst.clear();
    dst.extend_from_slice(src);
}

/// 矩形の中の標本の範囲(始まりと終わり)。標本は、画像の端から `step` の倍数の位置にある。
pub(super) fn sampled(start: i32, end: i32, step: usize) -> (usize, usize) {
    let at = |v: i32| usize::try_from(v).unwrap_or(0);
    (at(start).next_multiple_of(step), at(end))
}

/// `part` の中の、標本にする行を順に返す。行の先頭の画素は標本。
pub(super) fn rows<'a>(
    data: &'a [u8],
    w: usize,
    part: &Rect,
    step: usize,
) -> impl Iterator<Item = &'a [[u8; 4]]> + use<'a> {
    let (left, right) = sampled(part.x, part.right(), step);
    let (top, bottom) = sampled(part.y, part.bottom(), step);
    data.as_chunks::<4>()
        .0
        .chunks_exact(w)
        .take(bottom)
        .skip(top)
        .step_by(step)
        .map(move |row| row.get(left..right).unwrap_or_default())
}

/// `part` の中の行を、書き換えられるように順に返す。
pub(super) fn rows_mut<'a>(
    data: &'a mut [u8],
    w: usize,
    part: &Rect,
) -> impl Iterator<Item = &'a mut [[u8; 4]]> + use<'a> {
    let (left, right) = sampled(part.x, part.right(), 1);
    let (top, bottom) = sampled(part.y, part.bottom(), 1);
    data.as_chunks_mut::<4>()
        .0
        .chunks_exact_mut(w)
        .take(bottom)
        .skip(top)
        .map(move |row| row.get_mut(left..right).unwrap_or_default())
}

/// 「違う画素」か。B・G・R のいずれかの差が tol を超える。4バイト目は見ない。
///
/// 1つ目の差で打ち切らず、3つとも比べる(`||` ではなく `|`)。打ち切ると分岐になり、違う画素と
/// 同じ画素が入り混じる画像で分岐予測が外れて、数倍遅くなる。
pub(super) fn differs(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    (a[0].abs_diff(b[0]) > tol) | (a[1].abs_diff(b[1]) > tol) | (a[2].abs_diff(b[2]) > tol)
}

/// 2画素ずつの「違う画素」の数(0〜2)。[`differs`] と同じ答えを、2画素まとめて半分の時間で出す。
///
/// 8バイトを16ビットの枠4つに分け、`a + tol >= b` と `b + tol >= a` を、枠の最上位ビットで求める。
fn count_pair(a: u64, b: u64, tol: u8) -> u32 {
    const LANES: u64 = 0x00ff_00ff_00ff_00ff;
    const TOPS: u64 = 0x8000_8000_8000_8000;
    let tol = u64::from(tol) * 0x0001_0001_0001_0001;
    let within = |a: u64, b: u64| {
        let (a, b) = (a & LANES, b & LANES);
        (a | TOPS).wrapping_add(tol).wrapping_sub(b) & (b | TOPS).wrapping_add(tol).wrapping_sub(a)
    };
    let blue_red = !within(a, b) & TOPS;
    // 枠は G と X。X は見ない。
    let green = !within(a >> 8, b >> 8) & 0x0000_8000_0000_8000;
    let any = blue_red | (blue_red >> 16) | green;
    (((any >> 15) & 1) + ((any >> 47) & 1)) as u32
}

/// 2つの行を `step` 個おきに見た、「違う画素」の数。
pub(super) fn count_row(a: &[[u8; 4]], b: &[[u8; 4]], step: usize, tol: u8) -> u64 {
    let one = |(a, b): (&[u8; 4], &[u8; 4])| u32::from(differs(*a, *b, tol));
    if step > 1 {
        return tally(a.iter().zip(b).step_by(step), one);
    }
    let (pairs_a, rest_a) = a.as_flattened().as_chunks::<8>();
    let (pairs_b, rest_b) = b.as_flattened().as_chunks::<8>();
    let two = |(a, b): (&[u8; 8], &[u8; 8])| {
        count_pair(u64::from_le_bytes(*a), u64::from_le_bytes(*b), tol)
    };
    let rest = rest_a.as_chunks().0.iter().zip(rest_b.as_chunks().0);
    tally(pairs_a.iter().zip(pairs_b), two) + tally(rest, one)
}

/// 1行を `step` 個おきに見た、画素の並びに直した指定色 `target` と違わない画素の数。
pub(super) fn count_near_row(row: &[[u8; 4]], target: [u8; 4], step: usize, tol: u8) -> u64 {
    let one = |px: &[u8; 4]| u32::from(!differs(*px, target, tol));
    if step > 1 {
        return tally(row.iter().step_by(step), one);
    }
    let (pairs, rest) = row.as_flattened().as_chunks::<8>();
    let target = u64::from(u32::from_le_bytes(target)) * 0x1_0000_0001;
    let two = |px: &[u8; 8]| 2 - count_pair(u64::from_le_bytes(*px), target, tol);
    tally(pairs.iter(), two) + tally(rest.as_chunks().0.iter(), one)
}

/// 1行分の数を合わせる。
///
/// 1行の画素数は u32 に収まるので、あふれない。リリースでも有効なあふれの検査を画素ごとに挟まないよう、
/// `wrapping_add` で足す。
pub(super) fn tally<T>(items: impl Iterator<Item = T>, count: impl Fn(T) -> u32) -> u64 {
    u64::from(items.fold(0, |n: u32, item| n.wrapping_add(count(item))))
}

/// `parts` の中で、2枚の画像の間で「違う画素」になる標本の数。
pub(super) fn count_changed(
    a: &[u8],
    b: &[u8],
    w: usize,
    step: usize,
    parts: &[Rect],
    tol: u8,
) -> u64 {
    let count_part = |part: &Rect| -> u64 {
        rows(a, w, part, step)
            .zip(rows(b, w, part, step))
            .map(|(a, b)| count_row(a, b, step, tol))
            .sum()
    };
    parts.iter().map(count_part).sum()
}

/// 画像の中の、番号が `at` の画素の並び(1つの行の中)。
pub(super) fn pixels_at<'a>(data: &'a [u8], at: &Range<usize>) -> &'a [[u8; 4]] {
    data.as_chunks().0.get(at.clone()).unwrap_or_default()
}

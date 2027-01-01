//! 判定(detect)で数えた画素の場所を、プレビューに重ねる矩形にまとめる。何に反応しているのかを、見て
//! 分かるようにするため。
//!
//! 画素を1つずつは覚えず、絵の上の小さな升目(`CELL` 四方)ごとに「数えた画素があるか」だけを集める。
//! 1画素だけの違いでも升目1つ分の大きさになるので、絵を縮めて見せても消えない。OS に依存しない。

#![forbid(unsafe_code)]

use std::ops::Range;

use crate::types::Rect;

/// 升目の大きさ(絵の画素)。
const CELL: usize = 6;

/// 矩形の数の上限。これより多ければ、近いものをまとめる。
pub const MAX_MARKS: usize = 12;

/// 近いものを総当たりで探せる数。これより多いと時間がかかるので、先に升目を粗くする。
const MAX_CANDIDATES: usize = 64;

/// 数えた画素のある升目を集め、矩形にする。
#[derive(Clone, Debug)]
pub struct Marker {
    /// 取り込んだ画像を、絵にするときに間引く歩幅。
    shrink: usize,
    /// 絵の大きさ。
    size: (usize, usize),
    grid: Grid,
}

#[derive(Clone, Debug, Default)]
struct Grid {
    columns: usize,
    rows: usize,
    on: Vec<bool>,
}

/// 升目で数えた矩形。右端と下端は含まない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Marker {
    /// 縦横を `shrink` 画素おきに間引いて絵にするときの、空の升目。
    pub fn new(shrink: u32) -> Self {
        Self {
            shrink: usize::try_from(shrink).unwrap_or(1).max(1),
            size: (0, 0),
            grid: Grid::default(),
        }
    }

    /// 幅 `w`、高さ `h` の画像の、`parts` の中の数えた画素を集める。前に集めたものは捨てる。
    ///
    /// 大きな画像は、縦横とも `step` の倍数の位置にある画素(標本)だけを数えてある。`any` は、画素の番号の2つの
    /// 範囲、行(数えた部分の中の1行)とその一部を受け取り、行の一部に、数えた標本があるかを答える。どちらも標本から
    /// 始まる。行も渡すのは、隣の画素も見て数えるものがあるため。
    pub(crate) fn collect(
        &mut self,
        (w, h): (usize, usize),
        step: usize,
        parts: &[Rect],
        any: impl Fn(&Range<usize>, Range<usize>) -> bool,
    ) {
        let cell = CELL * self.shrink;
        self.size = (w.div_ceil(self.shrink), h.div_ceil(self.shrink));
        self.grid = Grid::new(w.div_ceil(cell), h.div_ceil(cell));
        for part in parts {
            let (left, top) = (index(part.x), index(part.y));
            let (right, bottom) = (index(part.right()).min(w), index(part.bottom()).min(h));
            for y in (top.next_multiple_of(step)..bottom).step_by(step) {
                let start = y * w;
                let mut x = left.next_multiple_of(step);
                let row = start + x..start + right;
                // たいていの行には何もない。先にまとめて確かめると、升目ごとに尋ねるより速い。
                if row.is_empty() || !any(&row, row.clone()) {
                    continue;
                }
                while x < right {
                    let end = ((x / cell + 1) * cell).min(right);
                    if any(&row, start + x..start + end) {
                        self.grid.set(x / cell, y / cell);
                    }
                    x = end.next_multiple_of(step);
                }
            }
        }
    }

    /// 数えた画素を囲む矩形(絵の座標)。多くて [`MAX_MARKS`] 個。
    pub fn rects(&self) -> Vec<Rect> {
        let mut grid = self.grid.clone();
        let mut cell = CELL;
        let mut areas = grid.clusters();
        while areas.len() > MAX_CANDIDATES {
            grid = grid.halved();
            cell *= 2;
            areas = grid.clusters();
        }
        merge_near(&mut areas);
        let (w, h) = self.size;
        let to_rect = |area: &Area| {
            let (left, top) = (area.left * cell, area.top * cell);
            let (right, bottom) = ((area.right * cell).min(w), (area.bottom * cell).min(h));
            let int = |v: usize| i32::try_from(v).unwrap_or(i32::MAX);
            Rect::new(int(left), int(top), int(right - left), int(bottom - top))
        };
        areas.iter().map(to_rect).collect()
    }
}

/// 座標を画素の番号に直す。負なら 0。
fn index(v: i32) -> usize {
    usize::try_from(v).unwrap_or(0)
}

impl Grid {
    fn new(columns: usize, rows: usize) -> Self {
        Self {
            columns,
            rows,
            on: vec![false; columns * rows],
        }
    }

    fn set(&mut self, column: usize, row: usize) {
        if let Some(on) = self.on.get_mut(row * self.columns + column) {
            *on = true;
        }
    }

    /// 縦横2つずつを1つにまとめた升目。
    fn halved(&self) -> Self {
        let mut half = Self::new(self.columns.div_ceil(2), self.rows.div_ceil(2));
        for (i, _) in self.on.iter().enumerate().filter(|(_, on)| **on) {
            half.set(i % self.columns / 2, i / self.columns / 2);
        }
        half
    }

    /// 隣り合う(斜めも含む)升目の集まりごとに、囲む矩形を求める。
    fn clusters(&self) -> Vec<Area> {
        let mut rest = self.on.clone();
        let mut areas = Vec::new();
        let mut queue = Vec::new();
        for start in 0..rest.len() {
            if !std::mem::take(&mut rest[start]) {
                continue;
            }
            let mut area = Area::cell(start % self.columns, start / self.columns);
            queue.push(start);
            while let Some(at) = queue.pop() {
                let (column, row) = (at % self.columns, at / self.columns);
                area = area.union(&Area::cell(column, row));
                for y in row.saturating_sub(1)..(row + 2).min(self.rows) {
                    for x in column.saturating_sub(1)..(column + 2).min(self.columns) {
                        let next = y * self.columns + x;
                        if std::mem::take(&mut rest[next]) {
                            queue.push(next);
                        }
                    }
                }
            }
            areas.push(area);
        }
        areas
    }
}

impl Area {
    fn cell(column: usize, row: usize) -> Self {
        Self {
            left: column,
            top: row,
            right: column + 1,
            bottom: row + 1,
        }
    }

    fn union(&self, other: &Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }

    fn size(&self) -> usize {
        (self.right - self.left) * (self.bottom - self.top)
    }
}

/// 重なるものと、多すぎるときは近いものを、1つにまとめる。
///
/// 近さは、まとめたときに増える余白の広さで測る。
fn merge_near(areas: &mut Vec<Area>) {
    loop {
        let mut best: Option<(usize, usize, usize)> = None;
        for (i, a) in areas.iter().enumerate() {
            for (j, b) in areas.iter().enumerate().skip(i + 1) {
                let cost = if a.overlaps(b) {
                    0
                } else if areas.len() > MAX_MARKS {
                    a.union(b).size() + 1 - a.size() - b.size()
                } else {
                    continue;
                };
                if best.is_none_or(|(least, ..)| cost < least) {
                    best = Some((cost, i, j));
                }
            }
        }
        let Some((_, i, j)) = best else {
            return;
        };
        let merged = areas[i].union(&areas[j]);
        areas.swap_remove(j);
        areas[i] = merged;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `w` × `h` の画像で、`hits` の画素だけを数えたときの矩形。
    fn rects(w: usize, h: usize, shrink: u32, step: usize, hits: &[(usize, usize)]) -> Vec<Rect> {
        let whole = Rect::new(0, 0, w as i32, h as i32);
        let mut marker = Marker::new(shrink);
        marker.collect((w, h), step, &[whole], |_, at| {
            hits.iter().any(|(x, y)| at.contains(&(y * w + x)))
        });
        marker.rects()
    }

    /// 1画素だけでも升目1つ分になり、隣り合う升目は1つにまとまる。離れたものは分かれる。
    #[test]
    fn neighbouring_cells_become_one_box() {
        assert_eq!(rects(100, 50, 1, 1, &[]), []);
        assert_eq!(rects(100, 50, 1, 1, &[(7, 13)]), [Rect::new(6, 12, 6, 6)]);
        // 隣と、斜め隣。
        assert_eq!(
            rects(100, 50, 1, 1, &[(5, 0), (6, 0), (12, 6), (60, 30)]),
            [Rect::new(0, 0, 18, 12), Rect::new(60, 30, 6, 6)]
        );
        // 右下の半端な升目は、絵からはみ出さない。
        assert_eq!(rects(100, 50, 1, 1, &[(99, 49)]), [Rect::new(96, 48, 4, 2)]);
    }

    /// 絵を間引くときは、縮めたあとの座標で返す。
    #[test]
    fn boxes_are_in_image_coordinates() {
        assert_eq!(
            rects(2001, 900, 2, 2, &[(1200, 600)]),
            [Rect::new(600, 300, 6, 6)]
        );
        assert_eq!(
            rects(2001, 900, 2, 2, &[(2000, 898)]),
            [Rect::new(996, 444, 5, 6)]
        );
    }

    /// 重なる矩形は、1つにまとめる。
    #[test]
    fn overlapping_boxes_are_merged() {
        // L字と、その内側の離れた点。
        let mut hits: Vec<_> = (0..10).map(|i| (i * 6, 0)).collect();
        hits.extend((0..8).map(|i| (0, i * 6)));
        hits.push((40, 30));
        assert_eq!(rects(100, 50, 1, 1, &hits), [Rect::new(0, 0, 60, 48)]);
    }

    /// 多いときは近いものをまとめ、12個までにする。どの画素も、どれかの矩形に入ったまま。
    #[test]
    fn many_spots_are_merged_without_losing_any() {
        for (columns, rows) in [(5, 4), (40, 25), (3, 60)] {
            let hits: Vec<_> = (0..columns * rows)
                .map(|i| (i % columns * 30 + 3, i / columns * 30 + 2))
                .collect();
            let (w, h) = (columns * 30, rows * 30);
            let found = rects(w, h, 1, 1, &hits);
            assert!((1..=MAX_MARKS).contains(&found.len()), "{found:?}");
            for (x, y) in hits {
                let point = crate::types::Point {
                    x: x as i32,
                    y: y as i32,
                };
                assert!(found.iter().any(|r| r.contains(point)), "{point:?}");
            }
            for (i, a) in found.iter().enumerate() {
                assert!(found[i + 1..].iter().all(|b| a.intersect(b).is_none()));
            }
        }
    }

    /// まとめるのは近いものから。遠くの1つは分けたまま残す。
    #[test]
    fn far_spot_stays_alone() {
        let mut hits: Vec<_> = (0..13).map(|i| (i * 18, 0)).collect();
        hits.push((1_000, 500));
        let found = rects(1_200, 600, 1, 1, &hits);
        assert_eq!(found.len(), MAX_MARKS);
        assert!(found.contains(&Rect::new(996, 498, 6, 6)), "{found:?}");
    }

    /// 見えている部分だけを尋ねる。
    #[test]
    fn only_visible_parts_are_asked() {
        let parts = [Rect::new(0, 0, 100, 10), Rect::new(0, 30, 50, 20)];
        let mut marker = Marker::new(1);
        marker.collect((100, 50), 1, &parts, |_, _| true);
        assert_eq!(
            marker.rects(),
            [Rect::new(0, 0, 100, 12), Rect::new(0, 30, 54, 20)]
        );
    }
}

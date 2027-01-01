//! 画面の部品の形(角の丸い四角、円、線、グラフ)を、縁が滑らかになるように計算で塗る。
//!
//! メインウィンドウの部品(ui)と、エフェクトを選ぶ小さな絵(effects/thumbnail)に使う。GDI の図形は縁が
//! ぎざぎざになる。画像や描画のライブラリを足さず、exe を小さく保つために、画素の並びに直接塗る。文字は GDI が
//! 同じ並びに重ねる(platform/gdi.rs)。
//!
//! 座標は画素の単位で、画素 (x, y) は x〜x+1、y〜y+1 の四角を占める。OS に依存しない。

#![forbid(unsafe_code)]

use crate::types::{Rect, Rgb};

/// 塗る先。上から下、1画素4バイト(B, G, R, X)。
#[derive(Debug)]
pub struct Pixels<'a> {
    data: &'a mut [u8],
    width: i32,
    height: i32,
}

/// 小数の座標の点。
pub type Dot = (f32, f32);

impl<'a> Pixels<'a> {
    /// `data` の長さが `width * height * 4` でなければ `None`。
    pub fn new(data: &'a mut [u8], width: i32, height: i32) -> Option<Self> {
        let len = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)?;
        (len == data.len()).then_some(Self {
            data,
            width,
            height,
        })
    }

    pub fn fill(&mut self, rect: Rect, color: Rgb) {
        let area = self.clip(rect);
        for y in area.y..area.bottom() {
            for pixel in self.row(y, area.x, area.w).as_chunks_mut::<4>().0 {
                pixel[..3].copy_from_slice(&[color.b, color.g, color.r]);
            }
        }
    }

    /// 角の丸い四角を塗る。`opacity` は 0〜255。
    pub fn rounded(&mut self, rect: Rect, radius: f32, color: Rgb, opacity: u8) {
        let shape = Rounded::new(rect, radius);
        self.shape(rect, color, opacity, |x, y| shape.distance(x, y));
    }

    /// 角の丸い四角の内側に、太さ `width` の枠を描く。
    pub fn rounded_frame(&mut self, rect: Rect, radius: f32, width: f32, color: Rgb) {
        let shape = Rounded::new(rect, radius);
        self.shape(rect, color, 255, |x, y| {
            let d = shape.distance(x, y);
            d.max(-d - width)
        });
    }

    /// 円を塗る。
    pub fn circle(&mut self, (cx, cy): Dot, radius: f32, color: Rgb, opacity: u8) {
        let bounds = around(cx - radius, cy - radius, cx + radius, cy + radius);
        self.shape(bounds, color, opacity, |x, y| {
            (x - cx).hypot(y - cy) - radius
        });
    }

    /// 端の丸い折れ線を描く。
    pub fn stroke(&mut self, points: &[Dot], width: f32, color: Rgb) {
        let half = width / 2.0;
        let Some(bounds) = bounds(points, half) else {
            return;
        };
        self.shape(bounds, color, 255, |x, y| {
            points
                .windows(2)
                .map(|ends| segment_distance((x, y), ends[0], ends[1]))
                .fold(f32::INFINITY, f32::min)
                - half
        });
    }

    /// 多角形を塗る。交わった所は、内と外が入れ替わる。
    pub fn polygon(&mut self, points: &[Dot], color: Rgb) {
        /// 1画素を縦横いくつに分けて数えるか。
        const GRID: i32 = 4;
        let Some(bounds) = bounds(points, 0.0) else {
            return;
        };
        let area = self.clip(bounds);
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let mut hits = 0;
                for i in 0..GRID * GRID {
                    let at = |n: i32| (n as f32 + 0.5) / GRID as f32;
                    let point = (x as f32 + at(i % GRID), y as f32 + at(i / GRID));
                    hits += i32::from(is_inside(point, points));
                }
                self.blend(x, y, color, hits * 255 / (GRID * GRID));
            }
        }
    }

    /// 折れ線の下を塗る(グラフ)。`heights` は、`rect` の左端から1画素ごとの、下の辺からの高さ。
    pub fn area(&mut self, rect: Rect, heights: &[f32], color: Rgb, opacity: u8) {
        let area = self.clip(rect);
        for x in area.x..area.right() {
            let index = usize::try_from(x - rect.x).unwrap_or(usize::MAX);
            let Some(height) = heights.get(index) else {
                break;
            };
            let top = rect.bottom() as f32 - height.clamp(0.0, rect.h as f32);
            for y in area.y..area.bottom() {
                let cover = (y as f32 + 1.0 - top).clamp(0.0, 1.0);
                self.blend(x, y, color, (cover * f32::from(opacity)) as i32);
            }
        }
    }

    /// 画像(B, G, R, X)を `dest` に合わせて縮めるか広げて描く。`strength` は 0〜255 で、255 なら元の色。
    ///
    /// 1画素に重なる元の画素を、重なる広さで平均する。間引くと、縮めた文字が欠けて読めなくなるため。
    /// 長さが `width * height * 4` でなければ、何も描かない。
    pub fn image(&mut self, dest: Rect, (width, height): (i32, i32), source: &[u8], strength: u8) {
        let len = i64::from(width.max(0)) * i64::from(height.max(0)) * 4;
        if len == 0 || source.len() as i64 != len || dest.is_empty() {
            return;
        }
        let area = self.clip(dest);
        let columns: Vec<_> = (area.x..area.right())
            .map(|x| span(x - dest.x, dest.w, width))
            .collect();
        for y in area.y..area.bottom() {
            let rows = span(y - dest.y, dest.h, height);
            for (x, columns) in (area.x..).zip(&columns) {
                let mut sum = [0.0f32; 3];
                let mut total = 0.0;
                for &(row, tall) in &rows {
                    for &(column, wide) in columns {
                        let weight = tall * wide;
                        let at = (row * width as usize + column) * 4;
                        for (sum, value) in sum.iter_mut().zip(&source[at..at + 3]) {
                            *sum += f32::from(*value) * weight;
                        }
                        total += weight;
                    }
                }
                let [b, g, r] = sum.map(|v| (v / total + 0.5) as u8);
                self.blend(x, y, Rgb::new(r, g, b), i32::from(strength));
            }
        }
    }

    /// 形を塗る。`distance` は画素の中心から形の縁までの距離(内側が負)。
    fn shape(&mut self, bounds: Rect, color: Rgb, opacity: u8, distance: impl Fn(f32, f32) -> f32) {
        let area = self.clip(bounds);
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let cover = 0.5 - distance(x as f32 + 0.5, y as f32 + 0.5);
                if cover > 0.0 {
                    let alpha = cover.min(1.0) * f32::from(opacity);
                    self.blend(x, y, color, alpha as i32);
                }
            }
        }
    }

    /// 1画素に色を重ねる。`alpha` は 0〜255。画素は中にあること。
    fn blend(&mut self, x: i32, y: i32, color: Rgb, alpha: i32) {
        if alpha <= 0 {
            return;
        }
        let pixel = self.row(y, x, 1);
        for (old, new) in pixel.iter_mut().zip([color.b, color.g, color.r]) {
            let (from, to) = (i32::from(*old), i32::from(new));
            let mixed = from + ((to - from) * alpha.min(255) + 127).div_euclid(255);
            *old = mixed.clamp(0, 255) as u8;
        }
    }

    /// 塗る先に収まる部分。
    fn clip(&self, rect: Rect) -> Rect {
        rect.intersect(&Rect::new(0, 0, self.width, self.height))
            .unwrap_or_default()
    }

    /// `y` 行目の、`x` から `w` 画素分。中に収まっていること([`Self::clip`])。
    fn row(&mut self, y: i32, x: i32, w: i32) -> &mut [u8] {
        let at = |y: i32, x: i32| (y as usize * self.width as usize + x as usize) * 4;
        let (from, to) = (at(y, x), at(y, x + w));
        &mut self.data[from..to]
    }
}

/// 角の丸い四角の、縁までの距離。
struct Rounded {
    center: Dot,
    half: Dot,
    radius: f32,
}

impl Rounded {
    fn new(rect: Rect, radius: f32) -> Self {
        let half = (rect.w as f32 / 2.0, rect.h as f32 / 2.0);
        Self {
            center: (rect.x as f32 + half.0, rect.y as f32 + half.1),
            half,
            radius: radius.clamp(0.0, half.0.min(half.1).max(0.0)),
        }
    }

    fn distance(&self, x: f32, y: f32) -> f32 {
        let dx = (x - self.center.0).abs() - self.half.0 + self.radius;
        let dy = (y - self.center.1).abs() - self.half.1 + self.radius;
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - self.radius
    }
}

/// `length` 画素に合わせた `source` 画素のうち、`at` 番目に重なるものと、重なる長さ。
fn span(at: i32, length: i32, source: i32) -> Vec<(usize, f32)> {
    let ratio = source as f32 / length as f32;
    let (from, to) = (at as f32 * ratio, (at + 1) as f32 * ratio);
    let last = source - 1;
    let (first, end) = (
        (from as i32).clamp(0, last),
        (to.ceil() as i32 - 1).clamp(0, last),
    );
    (first..=end.max(first))
        .map(|i| {
            let overlap = (to.min((i + 1) as f32) - from.max(i as f32)).max(1e-3);
            (i as usize, overlap)
        })
        .collect()
}

/// 五角の星の頂点。`radius` は中心から先端まで。上の先端から右回り。
pub fn star((cx, cy): Dot, radius: f32) -> [Dot; 10] {
    std::array::from_fn(|i| {
        let length = if i % 2 == 0 { radius } else { radius * 0.5 };
        let angle = i as f32 * std::f32::consts::PI / 5.0;
        (cx + length * angle.sin(), cy - length * angle.cos())
    })
}

/// 点 `p` から、`a` と `b` を結ぶ線分までの距離。
fn segment_distance(p: Dot, a: Dot, b: Dot) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// 点が多角形の中にあるか。点から右へ伸ばした線が、辺を奇数回横切れば中。
fn is_inside((x, y): Dot, points: &[Dot]) -> bool {
    let mut inside = false;
    let mut previous = points[points.len() - 1];
    for &point in points {
        let (low, high) = (previous.1, point.1);
        if (low > y) != (high > y) {
            let cross = previous.0 + (y - low) / (high - low) * (point.0 - previous.0);
            inside ^= x < cross;
        }
        previous = point;
    }
    inside
}

/// 点をすべて含み、さらに `margin` だけ広い四角。点がなければ `None`。
fn bounds(points: &[Dot], margin: f32) -> Option<Rect> {
    let &(x, y) = points.first()?;
    let (mut left, mut top, mut right, mut bottom) = (x, y, x, y);
    for &(x, y) in points {
        (left, right) = (left.min(x), right.max(x));
        (top, bottom) = (top.min(y), bottom.max(y));
    }
    Some(around(
        left - margin,
        top - margin,
        right + margin,
        bottom + margin,
    ))
}

/// 小数の四角を含む、縁のにじみの分だけ広い四角。
fn around(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
    let (x, y) = (left.floor() as i32 - 1, top.floor() as i32 - 1);
    Rect::new(
        x,
        y,
        (right.ceil() as i32 + 1).saturating_sub(x),
        (bottom.ceil() as i32 + 1).saturating_sub(y),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgb = Rgb::new(200, 0, 0);

    /// 黒い `w`×`h` に描いて、赤の強さを返す。
    fn drawn(w: i32, h: i32, draw: impl FnOnce(&mut Pixels<'_>)) -> Vec<Vec<u8>> {
        let mut data = vec![0; (w * h * 4) as usize];
        draw(&mut Pixels::new(&mut data, w, h).expect("長さ"));
        data.chunks_exact((w * 4) as usize)
            .map(|row| row.as_chunks::<4>().0.iter().map(|p| p[2]).collect())
            .collect()
    }

    /// 長さが合わない並びは受け取らない。
    #[test]
    fn size_must_match() {
        assert!(Pixels::new(&mut [0; 16], 2, 2).is_some());
        assert!(Pixels::new(&mut [0; 16], 2, 3).is_none());
        assert!(Pixels::new(&mut [0; 16], -2, -2).is_none());
    }

    /// 角は欠け、辺と中は塗り切る。上下左右で対称になる。
    #[test]
    fn rounded_rect_has_soft_symmetric_corners() {
        let rows = drawn(20, 16, |p| {
            p.rounded(Rect::new(2, 2, 16, 12), 5.0, RED, 255);
        });
        assert_eq!(rows[2][2], 0);
        assert_eq!((rows[2][10], rows[8][2], rows[8][10]), (200, 200, 200));
        assert_eq!((rows[1][10], rows[8][1]), (0, 0));
        assert!(rows.iter().flatten().any(|v| (1..200).contains(v)));
        for (y, row) in rows.iter().enumerate() {
            for (x, value) in row.iter().enumerate() {
                assert_eq!(*value, row[19 - x], "{x},{y}");
                assert_eq!(*value, rows[15 - y][x], "{x},{y}");
            }
        }
    }

    /// 枠は内側だけに描き、中は塗らない。
    #[test]
    fn frame_stays_inside() {
        let rows = drawn(20, 20, |p| {
            p.rounded_frame(Rect::new(2, 2, 16, 16), 4.0, 1.0, RED);
        });
        assert_eq!((rows[2][10], rows[3][10], rows[1][10]), (200, 0, 0));
        assert_eq!(rows[10][10], 0);
    }

    /// 塗る先からはみ出しても、中だけを塗る。
    #[test]
    fn drawing_is_clipped() {
        let rows = drawn(4, 4, |p| {
            p.fill(Rect::new(-5, -5, 7, 7), RED);
            p.circle((3.0, 3.0), 50.0, RED, 255);
            p.rounded(Rect::new(-100, -100, 10, 10), 3.0, RED, 255);
            p.stroke(&[(-10.0, 2.0), (50.0, 2.0)], 2.0, RED);
            p.polygon(&star((0.0, 0.0), 40.0), RED);
            p.area(Rect::new(-2, -2, 20, 20), &[9.0; 20], RED, 255);
        });
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[3][3], 200);
    }

    /// 半分の濃さで塗ると、下の色と混ざる。
    #[test]
    fn opacity_blends() {
        let rows = drawn(3, 3, |p| p.rounded(Rect::new(0, 0, 3, 3), 0.0, RED, 128));
        assert!((99..=101).contains(&rows[1][1]), "{}", rows[1][1]);
    }

    /// 画像は、縮めると平均の色に、同じ大きさなら元のままになる。大きさの合わないものは描かない。
    #[test]
    fn images_are_averaged() {
        let source: Vec<u8> = [0u8, 200, 200, 0]
            .iter()
            .flat_map(|r| [0, 0, *r, 0])
            .collect();
        let rows = drawn(2, 2, |p| {
            p.image(Rect::new(0, 0, 2, 2), (2, 2), &source, 255);
        });
        assert_eq!(rows, [[0, 200], [200, 0]]);
        let rows = drawn(1, 1, |p| {
            p.image(Rect::new(0, 0, 1, 1), (2, 2), &source, 255);
        });
        assert_eq!(rows, [[100]]);
        // 広げても、はみ出しても、元の外を読まない。
        for dest in [Rect::new(-3, -1, 7, 5), Rect::new(0, 0, 999, 1)] {
            drawn(3, 3, |p| p.image(dest, (2, 2), &source, 255));
        }
        let rows = drawn(2, 2, |p| {
            p.image(Rect::new(0, 0, 2, 2), (3, 2), &source, 255);
        });
        assert_eq!(rows, [[0, 0], [0, 0]]);
    }

    /// 線は太さの分だけ塗る。点が1つなら何も描かない。
    #[test]
    fn stroke_covers_its_width() {
        let rows = drawn(12, 9, |p| p.stroke(&[(2.0, 4.5), (10.0, 4.5)], 3.0, RED));
        assert_eq!(
            (rows[3][6], rows[4][6], rows[5][6], rows[2][6]),
            (200, 200, 200, 0)
        );
        let empty = drawn(4, 4, |p| {
            p.stroke(&[(2.0, 2.0)], 3.0, RED);
            p.stroke(&[], 3.0, RED);
            p.polygon(&[], RED);
        });
        assert!(empty.iter().flatten().all(|v| *v == 0));
    }

    /// 星は上が尖り、中心が塗られ、左右対称。
    #[test]
    fn star_points_up() {
        let rows = drawn(21, 21, |p| p.polygon(&star((10.5, 10.5), 10.0), RED));
        assert_eq!(rows[10][10], 200);
        assert!(rows[1][10] > 0 && rows[19][10] == 0);
        for row in &rows {
            for x in 0..10 {
                assert!(row[x].abs_diff(row[20 - x]) <= 13);
            }
        }
    }

    /// 折れ線の下は、高さの端数だけ薄く塗る。高さが足りない列より右は塗らない。
    #[test]
    fn area_fills_up_to_the_height() {
        let rows = drawn(4, 4, |p| {
            p.area(Rect::new(0, 0, 4, 4), &[2.5, 9.0, 0.0], RED, 255);
        });
        assert_eq!((rows[3][0], rows[2][0], rows[0][0]), (200, 200, 0));
        assert!((95..=105).contains(&rows[1][0]), "{}", rows[1][0]);
        assert_eq!((rows[0][1], rows[3][2], rows[3][3]), (200, 0, 0));
    }
}

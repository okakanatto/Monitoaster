//! 部品を組み立てて描くペン。部品の座標で描くと、画面の図形([`Shape`])になる。
//!
//! 花びらやトーストのように図形をいくつも重ねる絵は、形を部品の座標で1度だけ書く。裏返りや弾みは、
//! ペンの向きと伸び縮みで表す。

#![forbid(unsafe_code)]

use super::palette::faded;
use super::path::Rim;
use super::{Color, RectF, Shape};
use std::f32::consts::PI;

type Vec2 = (f32, f32);

/// 部品を描くペン。
pub(super) struct Pen<'a> {
    out: &'a mut Vec<Shape>,
    /// 部品の原点の、画面での位置。
    at: Vec2,
    /// 部品の横の軸と縦の軸の、画面での向きと長さ。
    axes: (Vec2, Vec2),
    /// 部品の全体に掛ける不透明度。
    alpha: f32,
}

impl<'a> Pen<'a> {
    /// 部品の原点を `at` に置き、長さ 1 を `size` ピクセルで描く。
    pub(super) fn new(out: &'a mut Vec<Shape>, at: Vec2, size: f32, alpha: f32) -> Self {
        Self {
            out,
            at,
            axes: ((size, 0.0), (0.0, size)),
            alpha,
        }
    }

    /// 時計回りに `angle` ラジアン回す。
    #[inline(never)]
    pub(super) fn turned(mut self, angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        let (x, y) = self.axes;
        self.axes = (
            (x.0 * cos + y.0 * sin, x.1 * cos + y.1 * sin),
            (y.0 * cos - x.0 * sin, y.1 * cos - x.1 * sin),
        );
        self
    }

    /// 横を `x` 倍、縦を `y` 倍にする。回した後に呼ぶと、回した後の軸に沿って伸び縮みする。
    #[inline(never)]
    pub(super) fn stretched(mut self, x: f32, y: f32) -> Self {
        let (ax, ay) = self.axes;
        self.axes = ((ax.0 * x, ax.1 * x), (ay.0 * y, ay.1 * y));
        self
    }

    /// `at` を原点にして続きを描くペン。向きと伸び縮みは引き継ぐ。
    #[inline(never)]
    pub(super) fn part(&mut self, at: Vec2, alpha: f32) -> Pen<'_> {
        Pen {
            at: self.place(at),
            axes: self.axes,
            alpha: self.alpha * alpha,
            out: self.out,
        }
    }

    /// 描き込む先。続きを、別の座標のペンで描くときに使う。
    pub(super) fn sink(&mut self) -> &mut Vec<Shape> {
        self.out
    }

    /// 部品の座標のベクトルを、画面でのベクトルに直す。
    fn aim(&self, (x, y): Vec2) -> Vec2 {
        let (ax, ay) = self.axes;
        (ax.0 * x + ay.0 * y, ax.1 * x + ay.1 * y)
    }

    /// 部品の座標の点の、画面での位置。
    pub(super) fn place(&self, p: Vec2) -> Vec2 {
        let (x, y) = self.aim(p);
        (self.at.0 + x, self.at.1 + y)
    }

    /// 楕円。中心、半径(横、縦)、傾き。つぶれた座標の中で傾いていても、正しい形になる。
    #[inline(never)]
    pub(super) fn ellipse(&mut self, at: Vec2, (rx, ry): Vec2, tilt: f32, color: Color) {
        let (sin, cos) = tilt.sin_cos();
        let u = self.aim((cos * rx, sin * rx));
        let v = self.aim((-sin * ry, cos * ry));
        // 2本の半径ベクトルを、直交する長い半径と短い半径に直す(2×2 の特異値分解)。
        let (e, f) = ((u.0 + v.1) / 2.0, (u.0 - v.1) / 2.0);
        let (g, h) = ((u.1 + v.0) / 2.0, (u.1 - v.0) / 2.0);
        let (q, r) = (e.hypot(h), f.hypot(g));
        let (x, y) = self.place(at);
        self.push(Shape::Ellipse {
            x,
            y,
            rx: q + r,
            ry: (q - r).abs(),
            angle: (h.atan2(e) + g.atan2(f)) / 2.0,
            color,
        });
    }

    /// 円。つぶれた座標では楕円になる。
    #[inline(never)]
    pub(super) fn disc(&mut self, at: Vec2, r: f32, color: Color) {
        self.ellipse(at, (r, r), 0.0, color);
    }

    /// 長方形。中心、大きさ、傾き。
    #[inline(never)]
    pub(super) fn quad(&mut self, at: Vec2, (w, h): Vec2, tilt: f32, color: Color) {
        let (sin, cos) = tilt.sin_cos();
        let (u, v) = (self.aim((cos, sin)), self.aim((-sin, cos)));
        let (x, y) = self.place(at);
        self.push(Shape::Quad {
            x,
            y,
            w: w * u.0.hypot(u.1),
            h: h * v.0.hypot(v.1),
            angle: u.1.atan2(u.0),
            color,
        });
    }

    /// 端の丸い棒。つぶれた座標では、太さもつぶれる。
    #[inline(never)]
    pub(super) fn bar(&mut self, a: Vec2, b: Vec2, width: f32, color: Color) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        // 長さのない棒(点)は、縦の軸の縮みに合わせる。
        let side = if length > 1e-6 {
            self.aim((-dy / length, dx / length))
        } else {
            self.axes.1
        };
        let ((x1, y1), (x2, y2)) = (self.place(a), self.place(b));
        self.push(Shape::Line {
            x1,
            y1,
            x2,
            y2,
            width: width * side.0.hypot(side.1),
            color,
        });
    }

    /// 点をつないだ、端の平らな帯。半透明でも、継ぎ目が濃くならない。
    pub(super) fn ribbon(
        &mut self,
        points: impl IntoIterator<Item = Vec2>,
        width: f32,
        color: Color,
    ) {
        let mut last: Option<Vec2> = None;
        for p in points {
            if let Some(q) = last {
                let (dx, dy) = (p.0 - q.0, p.1 - q.1);
                self.quad(
                    ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0),
                    (dx.hypot(dy), width),
                    dy.atan2(dx),
                    color,
                );
            }
            last = Some(p);
        }
    }

    /// 角の丸い板。幅と高さの半分、角の半径。図形どうしが重ならないので、半透明でも濃さがそろう。
    pub(super) fn plate(&mut self, (w, h): Vec2, r: f32, color: Color) {
        let r = r.min(w).min(h);
        // 角の丸みは、幅の違う細い帯を積んで作る。
        const STEPS: u32 = 13;
        self.quad((0.0, 0.0), (2.0 * w, 2.0 * (h - r)), 0.0, color);
        for i in 0..STEPS {
            let edge = |i: u32| r * i as f32 / STEPS as f32;
            let y = (edge(i) + edge(i + 1)) / 2.0;
            let half = w - r + (r * r - y * y).sqrt();
            for side in [-1.0, 1.0] {
                let at = (0.0, side * (h - r + y));
                self.quad(at, (2.0 * half, edge(1)), 0.0, color);
            }
        }
    }

    /// [`Self::plate`] と同じ形を、少ない図形で、縁をなめらかに描く。図形どうしが重なるので、不透明な
    /// 色だけに使う。
    #[inline(never)]
    pub(super) fn slab(&mut self, (w, h): Vec2, r: f32, color: Color) {
        let r = r.min(w).min(h);
        self.quad((0.0, 0.0), (2.0 * w, 2.0 * (h - r)), 0.0, color);
        for side in [-1.0, 1.0] {
            let y = side * (h - r);
            self.bar((r - w, y), (w - r, y), 2.0 * r, color);
        }
    }

    /// 角の丸い枠。幅と高さの半分、角の半径、太さ。色は、何番目の線分かで決める。
    #[inline(never)]
    pub(super) fn frame(
        &mut self,
        (w, h): Vec2,
        corner: f32,
        width: f32,
        color: impl Fn(usize) -> Color,
    ) {
        let rect = RectF {
            x: -w,
            y: -h,
            w: 2.0 * w,
            h: 2.0 * h,
        };
        for (i, (a, b)) in Rim::new(rect, corner).outline().enumerate() {
            self.ribbon([a, b], width, color(i));
        }
    }

    /// 光。つぶれた座標でも円のままで、同じ広さになるように半径を変える。
    #[inline(never)]
    pub(super) fn glow(&mut self, at: Vec2, r: f32, color: Color) {
        let (x, y) = self.place(at);
        let r = r * self.area().sqrt();
        self.push(Shape::Glow { x, y, r, color });
    }

    /// 下半分の半円(平らな縁が上)。口の形に使う。
    pub(super) fn bowl(&mut self, at: Vec2, r: f32, color: Color) {
        let (x, y) = self.place(at);
        let ((ax, ay), r) = (self.axes.0, r * self.area().sqrt());
        self.push(Shape::HalfDisc {
            x,
            y,
            r,
            angle: ay.atan2(ax) - PI / 2.0,
            color,
        });
    }

    /// 横書きの1行。中心、幅の上限、文字の大きさ。
    pub(super) fn text(&mut self, at: Vec2, width: f32, size: f32, text: &str, color: Color) {
        let (x, y) = self.place(at);
        let (ax, ay) = self.axes.0;
        let scale = self.area().sqrt();
        let (w, h) = (width * scale, size * scale * 1.3);
        self.push(Shape::Text {
            rect: RectF {
                x: x - w / 2.0,
                y: y - h / 2.0,
                w,
                h,
            },
            size: size * scale,
            text: text.to_owned(),
            vertical: false,
            angle: ay.atan2(ax),
            color,
        });
    }

    /// 長さ 1 の正方形の、画面での広さ。
    fn area(&self) -> f32 {
        let (x, y) = self.axes;
        (x.0 * y.1 - x.1 * y.0).abs()
    }

    /// 全体の不透明度を掛けて足す。見えないものは足さない。
    #[inline(never)]
    fn push(&mut self, mut shape: Shape) {
        let color = match &mut shape {
            Shape::Quad { color, .. }
            | Shape::Circle { color, .. }
            | Shape::Ellipse { color, .. }
            | Shape::Glow { color, .. }
            | Shape::Line { color, .. }
            | Shape::HalfDisc { color, .. }
            | Shape::Fill { color }
            | Shape::FillExcept { color, .. }
            | Shape::Text { color, .. } => color,
        };
        *color = faded(*color, self.alpha);
        if color.a > 0.0 {
            self.out.push(shape);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::palette::WHITE;
    use super::*;

    /// (100, 50) に置き、2倍の大きさ、0.6 ラジアンの向きで、半透明に描いた図形。
    fn draw(shape: impl FnOnce(&mut Pen)) -> Shape {
        let mut out = Vec::new();
        shape(&mut Pen::new(&mut out, (100.0, 50.0), 2.0, 0.5).turned(0.6));
        assert_eq!(out.len(), 1);
        out.remove(0)
    }

    /// 楕円の上の点が、変形した後も、返した楕円の上にある。
    #[test]
    fn ellipses_stay_exact_when_squashed() {
        for (angle, tilt, (sx, sy)) in [
            (0.0, 0.0, (1.0, 1.0)),
            (0.7, 0.0, (1.0, 0.3)),
            (-1.9, 0.8, (1.4, 0.2)),
            (2.6, -0.5, (0.5, 1.0)),
        ] {
            let mut out = Vec::new();
            let mut pen = Pen::new(&mut out, (40.0, -7.0), 10.0, 1.0)
                .turned(angle)
                .stretched(sx, sy);
            pen.ellipse((1.0, 2.0), (3.0, 1.5), tilt, WHITE);
            let points: Vec<Vec2> = (0..12)
                .map(|i| {
                    let (sin, cos) = (i as f32 * 0.5).sin_cos();
                    let (ts, tc) = tilt.sin_cos();
                    let (x, y) = (3.0 * cos, 1.5 * sin);
                    pen.place((1.0 + x * tc - y * ts, 2.0 + x * ts + y * tc))
                })
                .collect();
            let Shape::Ellipse {
                x,
                y,
                rx,
                ry,
                angle,
                ..
            } = out[0]
            else {
                panic!("{out:?}");
            };
            let (sin, cos) = angle.sin_cos();
            for (px, py) in points {
                let (dx, dy) = (px - x, py - y);
                let u = (dx * cos + dy * sin) / rx;
                let v = (dy * cos - dx * sin) / ry;
                assert!((u.hypot(v) - 1.0).abs() < 1e-3, "{angle} {u} {v}");
            }
        }
    }

    /// 回した長方形と棒は、同じ場所に、同じ向きで出る。
    #[test]
    fn quads_and_bars_agree() {
        let quad = draw(|pen| pen.quad((10.0, 0.0), (20.0, 4.0), 0.0, WHITE));
        let bar = draw(|pen| pen.bar((0.0, 0.0), (20.0, 0.0), 4.0, WHITE));
        let (
            Shape::Quad {
                x,
                y,
                w,
                h,
                angle,
                color,
            },
            Shape::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                ..
            },
        ) = (quad, bar)
        else {
            panic!("図形の種類が違う");
        };
        let close = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} {b}");
        close(x, (x1 + x2) / 2.0);
        close(y, (y1 + y2) / 2.0);
        close(w, (x2 - x1).hypot(y2 - y1));
        close(h, width);
        close(angle, (y2 - y1).atan2(x2 - x1));
        close(color.a, 0.5);
    }

    /// 透明な図形は足さない。
    #[test]
    fn invisible_shapes_are_skipped() {
        let mut out = Vec::new();
        Pen::new(&mut out, (0.0, 0.0), 10.0, 0.0).disc((0.0, 0.0), 1.0, WHITE);
        assert!(out.is_empty());
    }
}

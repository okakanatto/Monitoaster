//! 図形([`Shape`])を、縁をなめらかにして画素に塗る層。エフェクトの小さな絵だけが使う(本物のエフェクトは
//! Direct2D が塗る)。
//!
//! draw の `Pixels` とは別に塗る。こちらは、傾いた楕円や光を半透明のまま何十枚も重ねるので、途中で8ビットに
//! 丸めずに小数で重ね、最後に1度だけ札へ移す。1画素より細い線も、その分だけ薄く塗る。

#![forbid(unsafe_code)]

use super::super::{Color, Shape};
use crate::draw::Pixels;
use crate::types::{Rect, Rgb};

/// 札に重ねる前の絵。画素ごとの赤、緑、青、不透明度(色には不透明度を掛けてある)。
pub(super) struct Layer {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Layer {
    pub(super) fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0.0; 4]; width * height],
        }
    }

    /// 図形を重ねる。図形の座標を `scale` 倍し、`corner` だけずらした所に描く。
    pub(super) fn paint(&mut self, shape: &Shape, scale: f32, corner: (f32, f32)) {
        let Some(blob) = Blob::new(shape) else {
            return;
        };
        let pixel = 1.0 / scale;
        let reach = blob.reach + pixel;
        let span = |middle: f32, corner: f32, limit: usize| {
            let from = ((middle - reach) * scale + corner).max(0.0) as usize;
            let to = ((middle + reach) * scale + corner).ceil().max(0.0) as usize;
            from..to.min(limit)
        };
        let (sin, cos) = blob.angle.sin_cos();
        let Color { r, g, b, a } = blob.color;
        for row in span(blob.at.1, corner.1, self.height) {
            for column in span(blob.at.0, corner.0, self.width) {
                let x = (column as f32 + 0.5 - corner.0) * pixel - blob.at.0;
                let y = (row as f32 + 0.5 - corner.1) * pixel - blob.at.1;
                let cover = blob
                    .form
                    .cover((x * cos + y * sin, y * cos - x * sin), pixel);
                let alpha = (a * cover).clamp(0.0, 1.0);
                let under = &mut self.pixels[row * self.width + column];
                for (old, new) in under.iter_mut().zip([r, g, b, 1.0]) {
                    *old = *old * (1.0 - alpha) + new * alpha;
                }
            }
        }
    }

    /// 札の上に、左上の角を (`x`, `y`) に合わせて重ねる。
    pub(super) fn blend_into(&self, pixels: &mut Pixels<'_>, x: i32, y: i32) {
        for (i, &[r, g, b, a]) in self.pixels.iter().enumerate() {
            let opacity = (a * 255.0).round() as u8;
            if opacity == 0 {
                continue;
            }
            let level = |v: f32| (v / a * 255.0).round() as u8;
            let (column, row) = ((i % self.width) as i32, (i / self.width) as i32);
            let at = Rect::new(x + column, y + row, 1, 1);
            pixels.rounded(at, 0.0, Rgb::new(level(r), level(g), level(b)), opacity);
        }
    }
}

/// 図形の中心と向きを、形から分けたもの。
struct Blob {
    at: (f32, f32),
    angle: f32,
    /// 中心からいちばん遠い所までの距離。
    reach: f32,
    form: Form,
    color: Color,
}

/// 中心を原点とし、傾けていない形。
enum Form {
    /// 長方形(幅と高さ)。
    Box(f32, f32),
    /// 端の丸い棒(端の中心どうしの距離と太さ)。
    Bar(f32, f32),
    /// 楕円(横と縦の半径)。
    Oval(f32, f32),
    /// 左半分の円(半径)。
    Half(f32),
    /// 光(半径)。
    Glow(f32),
}

impl Blob {
    /// 全画面を塗る図形と文字は、小さな絵では使わないので `None`。
    fn new(shape: &Shape) -> Option<Self> {
        let (at, angle, reach, form, color) = match *shape {
            Shape::Quad {
                x,
                y,
                w,
                h,
                angle,
                color,
            } => ((x, y), angle, w.hypot(h) / 2.0, Form::Box(w, h), color),
            Shape::Circle { x, y, r, color } => ((x, y), 0.0, r, Form::Oval(r, r), color),
            Shape::Ellipse {
                x,
                y,
                rx,
                ry,
                angle,
                color,
            } => ((x, y), angle, rx.max(ry), Form::Oval(rx, ry), color),
            Shape::Glow { x, y, r, color } => ((x, y), 0.0, r, Form::Glow(r), color),
            Shape::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                color,
            } => {
                let (dx, dy) = (x2 - x1, y2 - y1);
                let length = dx.hypot(dy);
                (
                    (x1 + dx / 2.0, y1 + dy / 2.0),
                    dy.atan2(dx),
                    (length + width) / 2.0,
                    Form::Bar(length, width),
                    color,
                )
            }
            Shape::HalfDisc {
                x,
                y,
                r,
                angle,
                color,
            } => ((x, y), angle, r, Form::Half(r), color),
            Shape::Fill { .. } | Shape::FillExcept { .. } | Shape::Text { .. } => return None,
        };
        Some(Self {
            at,
            angle,
            reach,
            form,
            color,
        })
    }
}

impl Form {
    /// 点 (`x`, `y`) を中心とする、一辺 `pixel` の画素を覆う割合。
    fn cover(&self, (x, y): (f32, f32), pixel: f32) -> f32 {
        // 幅 `size` の帯が、画素の幅のどれだけを占めるか。細い線は、その分だけ薄くなる。
        let band = |distance: f32, size: f32| {
            let (from, to) = (distance - pixel / 2.0, distance + pixel / 2.0);
            ((to.min(size / 2.0) - from.max(-size / 2.0)) / pixel).clamp(0.0, 1.0)
        };
        match *self {
            Self::Box(w, h) => band(x, w) * band(y, h),
            Self::Bar(length, width) => band((x.abs() - length / 2.0).max(0.0).hypot(y), width),
            Self::Oval(rx, ry) => {
                let (rx, ry) = (rx.max(1e-3), ry.max(1e-3));
                // 縁までの距離の近似。中心からの割合と、その変わる速さから求める。
                let k = (x / rx).hypot(y / ry);
                let slope = (x / (rx * rx)).hypot(y / (ry * ry)) / k.max(1e-6);
                let edge = (1.0 - k) / slope.max(1e-6);
                let thin = (2.0 * rx.min(ry) / pixel).min(1.0);
                if k < 1e-6 {
                    thin
                } else {
                    (0.5 + edge / pixel).clamp(0.0, 1.0) * thin
                }
            }
            Self::Half(r) => {
                let round = (0.5 + (r - x.hypot(y)) / pixel).clamp(0.0, 1.0);
                round * (0.5 - x / pixel).clamp(0.0, 1.0)
            }
            Self::Glow(r) => {
                let rest = (1.0 - (x * x + y * y) / (r * r).max(1e-6)).max(0.0);
                rest * rest
            }
        }
    }
}

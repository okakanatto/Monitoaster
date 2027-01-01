//! 流れ星の絵。presets::nature が作り、props が描く。大きさと濃さの係数は、見た目で決めた。

#![forbid(unsafe_code)]

use super::palette::{WHITE, faded, mix, shade};
use super::path::smooth;
use super::{Color, Shape};

/// 流れ星1つ。まっすぐ走り、先細りの尾を引く。
#[derive(Clone, Debug)]
pub(super) struct Meteor {
    /// 走り始める位置と、消える位置。
    pub(super) from: (f32, f32),
    pub(super) to: (f32, f32),
    /// 走り始める時刻と、走る時間(ミリ秒)。
    pub(super) at: u32,
    pub(super) span: u32,
    /// 尾の長さ。
    pub(super) tail: f32,
    /// 頭の太さ。
    pub(super) width: f32,
    pub(super) color: Color,
}

impl Meteor {
    /// 走り終えたあと、尾が消えるまでの時間(走る時間に対する割合)。
    const AFTERGLOW: f32 = 0.45;

    #[inline(never)]
    pub(super) fn draw(&self, t: f32, out: &mut Vec<Shape>) {
        let u = (t - self.at as f32) / self.span as f32;
        if u <= 0.0 || u >= 1.0 + Self::AFTERGLOW {
            return;
        }
        let (dx, dy) = (self.to.0 - self.from.0, self.to.1 - self.from.1);
        let length = dx.hypot(dy).max(1.0);
        let (ux, uy) = (dx / length, dy / length);
        let head = length * u.min(1.0);
        // 頭から `back` だけ手前の点。
        let behind = |back: f32| {
            let d = head - back;
            (self.from.0 + ux * d, self.from.1 + uy * d)
        };
        // 燃え尽きたあとは、尾が頭へ縮みながら消える。
        let burnt = ((u - 1.0) / Self::AFTERGLOW).max(0.0);
        let tail = self.tail.min(head) * (1.0 - burnt * 0.5);
        let alpha = smooth(u / 0.12) * (1.0 - smooth((u - 0.72) / (0.28 + Self::AFTERGLOW)));
        self.draw_tail(tail, alpha, behind, out);
        self.draw_head(behind(0.0), alpha * (1.0 - smooth(burnt * 2.0)), out);
    }

    /// 先細りの尾。影、にじみ、色の帯、白い芯の順に重ねる。影は、白い画面の上で明るい色を浮かせる。
    fn draw_tail(
        &self,
        tail: f32,
        alpha: f32,
        behind: impl Fn(f32) -> (f32, f32),
        out: &mut Vec<Shape>,
    ) {
        const PARTS: u32 = 16;
        for (k, color, a, reach) in [
            (2.5, shade(self.color, 0.42), 0.34, 0.85),
            (5.5, self.color, 0.16, 0.7),
            (1.5, self.color, 0.95, 1.0),
            (0.6, mix(self.color, WHITE, 0.85), 1.0, 0.55),
        ] {
            let part = tail * reach / PARTS as f32;
            for i in (0..PARTS).rev() {
                let rest = 1.0 - (i as f32 + 0.5) / PARTS as f32;
                out.push(Shape::ribbon(
                    behind(part * (i + 1) as f32),
                    behind(part * i as f32),
                    self.width * k * (0.15 + 0.85 * rest),
                    faded(color, alpha * a * rest.powf(1.6)),
                ));
            }
        }
    }

    /// 光る頭と、十字の光。
    fn draw_head(&self, (x, y): (f32, f32), alpha: f32, out: &mut Vec<Shape>) {
        let w = self.width;
        for (r, color, a) in [
            (w * 7.5, self.color, 0.50),
            (w * 2.8, mix(self.color, WHITE, 0.6), 0.95),
        ] {
            out.push(Shape::glow((x, y), r, faded(color, alpha * a)));
        }
        out.push(Shape::circle((x, y), w * 0.95, faded(WHITE, alpha)));
        for (sx, sy, k) in [(0.0, 1.0, 1.0), (1.0, 0.0, 0.8)] {
            let r = w * 6.0 * k;
            out.push(Shape::line(
                (x - sx * r, y - sy * r),
                (x + sx * r, y + sy * r),
                (w * 0.28).max(0.7),
                faded(mix(self.color, WHITE, 0.5), alpha * 0.85),
            ));
        }
    }
}

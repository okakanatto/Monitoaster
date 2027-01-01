//! 風船の絵。ゆれながら昇り、いくつかは途中ではじける。presets::party が作り、props が描く。位置、大きさ、
//! 動きの数は、見た目で決めた。

#![forbid(unsafe_code)]

use super::palette::{BLACK, WHITE, faded, mix, shade};
use super::path::smooth;
use super::pen::Pen;
use super::{Color, Shape};
use std::f32::consts::{PI, TAU};

/// 風船1つ。長さはピクセル、時刻はミリ秒。
#[derive(Clone, Debug)]
pub(super) struct Balloon {
    /// 昇る道の横の位置。ここを中心に、左右へゆれる。
    pub(super) x: f32,
    /// 画面の高さ。
    pub(super) floor: f32,
    /// 横幅の半分。
    pub(super) size: f32,
    pub(super) color: Color,
    /// 下から現れる時刻と、上へ抜けるまでの時間。
    pub(super) at: u32,
    pub(super) climb: u32,
    /// ゆれの位相。
    pub(super) phase: f32,
    /// はじける時刻。
    pub(super) pop: Option<u32>,
}

/// ひもの長さ(横幅の半分の何倍か)。
const STRING: f32 = 2.6;

impl Balloon {
    /// 時刻 `t` の中心の位置と傾き。
    pub(super) fn pose(&self, t: f32) -> ((f32, f32), f32) {
        let time = (t - self.at as f32) / 1000.0;
        let u = time * 1000.0 / self.climb as f32;
        let (from, to) = (self.floor + self.size * 1.4, -self.size * (1.6 + STRING));
        // 出だしは勢いよく、あとは一定の速さで昇る。
        let u = u + 0.06 * (1.0 - (-u.max(0.0) * 9.0).exp());
        let wave = self.phase + time * 1.5;
        let sway = self.size * 0.55;
        (
            (self.x + sway * wave.sin(), from + (to - from) * u),
            0.13 * wave.cos(),
        )
    }

    pub(super) fn draw(&self, t: f32, out: &mut Vec<Shape>) {
        if t < self.at as f32 {
            return;
        }
        let (at, tilt) = self.pose(t);
        let (above, below) = (-self.size * (1.3 + STRING), self.floor + self.size * 1.2);
        if !(above..below).contains(&at.1) {
            return;
        }
        let mut swell = 1.0;
        if let Some(pop) = self.pop {
            let u = (t - pop as f32) / 1000.0;
            if u >= 0.0 {
                self.draw_burst(at, u / 0.26, out);
                return;
            }
            // はじける直前に、ふくらむ。
            swell += 0.16 * smooth((u + 0.14) / 0.14);
        }
        let mut pen = Pen::new(out, at, self.size, 1.0).turned(tilt);
        let wave = self.phase + t / 1000.0 * 2.6;
        draw_balloon(&mut pen, self.color, wave, tilt, swell);
    }

    /// はじけた瞬間の、放射状の線。
    fn draw_burst(&self, at: (f32, f32), u: f32, out: &mut Vec<Shape>) {
        if u >= 1.0 {
            return;
        }
        let mut pen = Pen::new(out, at, self.size, 1.0);
        let (from, to) = (0.85 + 0.75 * u, 1.25 + 0.85 * u.sqrt());
        for i in 0..12 {
            let (sin, cos) = (TAU * i as f32 / 12.0 + self.phase).sin_cos();
            let k = if i % 2 == 0 { 1.0 } else { 0.86 };
            pen.bar(
                (cos * from * k, sin * from * k),
                (cos * to * k, sin * to * k),
                0.075 * (1.0 - u) + 0.01,
                faded(self.color, (PI * (0.25 + 0.75 * u)).sin().max(0.0)),
            );
        }
    }
}

/// 風船1つ。横幅の半分が 1。`wave` はひもの波の位相、`tilt` は体の傾き、`swell` は体のふくらみ。
#[inline(never)]
pub(super) fn draw_balloon(pen: &mut Pen, color: Color, wave: f32, tilt: f32, swell: f32) {
    // ひも。体のゆれに遅れて、波打つ。
    pen.ribbon(
        (0..=9).map(|i| {
            let u = i as f32 / 9.0;
            (
                0.16 * u * (wave - u * 4.2).sin() - tilt * 0.9 * u,
                1.36 + STRING * 0.92 * u,
            )
        }),
        0.035,
        faded(mix(color, BLACK, 0.30), 0.85),
    );
    let mut pen = pen.part((0.0, 0.0), 0.95).stretched(swell, swell);
    // 結び目。
    pen.bar((-0.085, 1.36), (0.085, 1.36), 0.075, shade(color, 0.62));
    pen.bar((0.0, 1.22), (0.0, 1.32), 0.13, shade(color, 0.72));
    // 体。上は丸く、下へ細くなる。大きさの違う円をつないだ輪郭を、濃い縁から明るい面へ重ねる。
    for (k, x, y, color) in [
        (1.0, 0.0, 0.0, shade(color, 0.72)),
        (0.955, -0.015, -0.015, shade(color, 0.89)),
        (0.87, -0.045, -0.045, color),
    ] {
        pen.ellipse((x, y - 0.05), (k, 1.06 * k), 0.0, color);
        for (low, r) in [(0.33, 0.805), (0.62, 0.565), (0.86, 0.345)] {
            pen.disc((x, y + low * k), r * k, color);
        }
    }
    pen.glow((0.24, 0.34), 0.66, faded(shade(color, 0.62), 0.30));
    pen.glow((-0.34, -0.40), 0.58, faded(WHITE, 0.48));
    pen.ellipse((-0.44, -0.58), (0.21, 0.11), -0.75, faded(WHITE, 0.90));
    pen.ellipse((-0.66, -0.24), (0.055, 0.075), 0.3, faded(WHITE, 0.70));
}

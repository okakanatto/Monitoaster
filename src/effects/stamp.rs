//! スタンプの絵。判が画面に押され、文言の入った印影が残る。presets::party が作り、props が描く。
//!
//! 画面を机に見立て、真上から見た形で描く。判は手前(大きく、影が離れている)から下りてくる。
//! 長さは、`scale` ピクセルを 1 とする。位置と大きさの数は、見た目で決めた。

#![forbid(unsafe_code)]

use super::lettering::Lettering;
use super::palette::{BLACK, WHITE, faded, hex, shade};
use super::path::{Period, ease_out, smooth};
use super::pen::Pen;
use super::{Color, Shape};
use crate::random::Rng;
use std::f32::consts::PI;

/// 判の木の色。
const WOOD: Color = hex(0xa8_6a_38);

/// スタンプ。時刻はミリ秒。
#[derive(Clone, Debug)]
pub(super) struct Stamp {
    /// 印影の中心。
    pub(super) center: (f32, f32),
    /// 長さ 1 が何ピクセルか。
    pub(super) scale: f32,
    /// 傾き。
    pub(super) tilt: f32,
    /// 印影の幅と高さの半分。
    pub(super) half: (f32, f32),
    /// 押す時刻と、持ち上げ始める時刻。
    pub(super) press: u32,
    pub(super) lift: u32,
    /// 消える間の時刻。
    pub(super) leave: Period,
    /// 文言。なければ、チェックの印にする。
    pub(super) words: Option<Lettering>,
    /// 朱肉の色と、下地の色。
    pub(super) ink: Color,
    pub(super) paper: Color,
    /// 持ち手の飾りと、押した瞬間に広がる輪の色。
    pub(super) accent: Color,
}

impl Stamp {
    pub(super) fn draw(&self, t: f32, out: &mut Vec<Shape>) {
        let (press, lift) = (self.press as f32, self.lift as f32);
        if t >= press {
            self.draw_print(t, out);
        }
        // 判は、遠くから加速して下り、押している間は止まり、持ち上がりながら消える。
        let falling = (t / press).clamp(0.0, 1.0);
        let rising = ((t - lift) / 420.0).clamp(0.0, 1.0);
        let height = if t < lift {
            1.0 - falling * falling * falling
        } else {
            rising * rising
        };
        let alpha = smooth(falling / 0.35) * (1.0 - smooth((rising - 0.25) / 0.75));
        if alpha > 0.0 {
            self.draw_block(t, height, alpha, out);
        }
    }

    /// 印影。押した瞬間に、輪が広がる。
    fn draw_print(&self, t: f32, out: &mut Vec<Shape>) {
        self.draw_shock((t - self.press as f32) / 620.0, out);
        let (w, h) = self.half;
        let leaving = smooth(self.leave.progress(t));
        let grow = 1.0 + 0.05 * leaving;
        let mut pen =
            Pen::new(out, self.center, self.scale * grow, 1.0 - leaving).turned(self.tilt);
        // 下地。暗い画面でも、文字の多い画面でも、印影が読めるようにする。
        for (spread, a) in [(13.0, 0.05), (7.0, 0.08)] {
            pen.plate((w + spread, h + spread + 3.0), 34.0, faded(BLACK, a));
        }
        pen.plate((w, h), 26.0, self.paper);
        // 朱の付き方に、ほんの少しむらを付ける。
        let ink = self.ink;
        let uneven = move |i: usize| shade(ink, 0.94 + 0.12 * ((i * 7 % 11) as f32 / 10.0));
        pen.frame((w - 15.0, h - 15.0), 18.0, 10.0, uneven);
        pen.frame((w - 29.0, h - 29.0), 10.0, 3.2, uneven);
        if let Some(words) = &self.words {
            for (i, line) in words.lines.iter().enumerate() {
                let at = (0.0, words.offset(i));
                pen.text(at, (w - 40.0) * 2.0, words.size, line, ink);
            }
        } else {
            pen.bar((-42.0, 4.0), (-12.0, 36.0), 20.0, ink);
            pen.bar((-12.0, 36.0), (48.0, -36.0), 20.0, ink);
        }
        // かすれ。下地の色の小さな点を散らす。
        let mut rng = Rng::new(5);
        for _ in 0..22 {
            let at = (rng.signed() * (w - 16.0), rng.signed() * (h - 16.0));
            pen.disc(at, rng.range((0.8, 2.6)), faded(self.paper, 0.75));
        }
    }

    /// 押した勢いで広がる、2本の四角い輪。`u` は広がる進み具合で、1 で消える。
    fn draw_shock(&self, u: f32, out: &mut Vec<Shape>) {
        if u >= 1.0 {
            return;
        }
        let (w, h) = self.half;
        let mut pen = Pen::new(out, self.center, self.scale, 1.0).turned(self.tilt);
        for (delay, k) in [(0.0, 1.0), (0.16, 0.6)] {
            let u = ((u - delay) / (1.0 - delay)).clamp(0.0, 1.0);
            let reach = 90.0 * ease_out(u);
            let color = faded(self.accent, 0.80 * k * (1.0 - u) * smooth(u / 0.05));
            let width = 9.0 * (1.0 - 0.7 * u);
            pen.frame((w + reach, h + reach), 30.0 + reach, width, |_| color);
        }
    }

    /// 判。`height` は画面からの高さ(0 で接している)。
    fn draw_block(&self, t: f32, height: f32, alpha: f32, out: &mut Vec<Shape>) {
        let (w, h) = self.half;
        let size = self.scale * (1.0 + 0.75 * height);
        let away = height * self.scale;
        let at = (self.center.0 + 60.0 * away, self.center.1 - 190.0 * away);
        let tilt = self.tilt + height * 0.10;
        // 影は、高いほど離れて薄くなる。
        let shadow = (
            at.0 + (10.0 + 90.0 * height) * self.scale,
            at.1 + (12.0 + 240.0 * height) * self.scale,
        );
        let mut pen = Pen::new(out, shadow, size, alpha).turned(tilt);
        for (spread, a) in [(16.0, 0.07), (4.0, 0.12)] {
            let a = a * (1.0 - 0.6 * height);
            pen.plate((w + spread, h + spread), 30.0, faded(BLACK, a));
        }
        // 押している間は、わずかに縮む。
        let pressed = t >= self.press as f32 && t < self.lift as f32;
        let squeeze = if pressed { 0.985 } else { 1.0 };
        let mut pen = Pen::new(out, at, size * squeeze, alpha).turned(tilt);
        self.draw_wood(&mut pen);
        self.draw_grip(&mut pen);
    }

    /// 判の背。濃い木の台に、面取りした縁と木目を付ける。
    fn draw_wood(&self, pen: &mut Pen) {
        let (w, h) = self.half;
        for (inset, dy, color) in [
            (-5.0, 7.0, shade(WOOD, 0.40)),
            (-2.0, 2.0, shade(WOOD, 0.62)),
            (0.0, -1.0, shade(WOOD, 1.22)),
            (6.0, 1.0, shade(WOOD, 0.86)),
            (9.0, 1.0, WOOD),
        ] {
            pen.part((0.0, dy), 1.0)
                .slab((w - inset, h - inset), 28.0 - inset, color);
        }
        let mut rng = Rng::new(3);
        for i in 0..9 {
            let y = (i as f32 - 4.0) * h * 0.20;
            let bend = rng.signed() * 8.0;
            let (from, to) = (rng.range((-0.95, -0.6)), rng.range((0.6, 0.95)));
            let color = faded(shade(WOOD, 0.55), rng.range((0.25, 0.55)));
            pen.ribbon(
                (0..=8).map(|k| {
                    let u = k as f32 / 8.0;
                    let x = (from + (to - from) * u) * (w - 22.0);
                    (x, y + bend * (u * PI).sin())
                }),
                2.2,
                color,
            );
        }
    }

    /// 握り。上から見た、木のつまみ。付け根に `accent` の色の輪が入る。
    fn draw_grip(&self, pen: &mut Pen) {
        let (w, h) = self.half;
        let r = h.min(w) * 0.66;
        for (k, dx, dy, color) in [
            (1.16, 7.0, 13.0, faded(BLACK, 0.16)),
            (1.06, 4.0, 7.0, faded(BLACK, 0.20)),
            (1.0, 0.0, 0.0, shade(self.accent, 0.62)),
            (0.95, 0.0, -1.0, self.accent),
            (0.82, 0.0, -2.0, shade(WOOD, 0.46)),
            (0.79, -1.0, -4.0, shade(WOOD, 0.84)),
            (0.66, -3.0, -8.0, shade(WOOD, 1.06)),
            (0.46, -6.0, -13.0, shade(WOOD, 1.24)),
        ] {
            pen.disc((dx, dy), r * k, color);
        }
        pen.glow((-r * 0.22, -r * 0.30), r * 0.42, faded(WHITE, 0.55));
    }
}

/// 押した瞬間に舞う紙吹雪の出どころ。印影の中ほどの円の半径。`(w, h)` は、印影の幅と高さの半分。
pub(super) fn burst_radius((w, h): (f32, f32)) -> f32 {
    (w * h).sqrt() * 0.59
}

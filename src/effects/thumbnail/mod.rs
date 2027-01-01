//! エフェクトを選ぶ札に出す小さな絵。ui::parts が札を描くときに使う。
//!
//! 本物と同じ部品を、小さくても分かる配置で幅 84、高さ 37 の座標に並べ、札に合わせて伸縮する。位置、
//! 大きさ、色は、見た目で決めた。濃い色の札に合わせた配色で、地は塗らない(呼び出し側が先に塗っておく)。

#![forbid(unsafe_code)]

mod layer;

use super::balloon::draw_balloon;
use super::kusudama::{Cloth, Kusudama, Layout};
use super::meteor::Meteor;
use super::motifs::{self, Film};
use super::palette::{GOLD, GOLD_LIGHT, WHITE, faded, hex, mix};
use super::path::{Period, Rim, Run, Track};
use super::pen::Pen;
use super::props::{Comet, Tube};
use super::toaster::{Toast, Toaster, Tones, draw_toast};
use super::{Color, RectF, Shape};
use crate::draw::Pixels;
use crate::random::Rng;
use crate::types::{EffectKind, Rect};
use layer::Layer;
use std::f32::consts::TAU;

/// 絵を並べる座標の広さ。
const SIZE: (f32, f32) = (84.0, 37.0);

/// 紙吹雪などに使う、濃い地の上で映える色。
const BRIGHT: [Color; 6] = [
    hex(0xff_d4_2a),
    hex(0xff_5c_6c),
    hex(0x4c_b4_ff),
    hex(0x52_d0_8a),
    hex(0xff_9a_3c),
    hex(0xb0_86_ff),
];

/// エフェクトの小さな絵を、`area` の中央に収まる大きさで描く。`area` の外には何も描かない。
pub fn thumbnail(kind: EffectKind, pixels: &mut Pixels<'_>, area: Rect) {
    let (Ok(w), Ok(h)) = (usize::try_from(area.w), usize::try_from(area.h)) else {
        return;
    };
    if w == 0 || h == 0 {
        return;
    }
    let mut shapes = Vec::new();
    compose(kind, &mut shapes);
    let scale = (w as f32 / SIZE.0).min(h as f32 / SIZE.1);
    let corner = (
        (w as f32 - SIZE.0 * scale) / 2.0,
        (h as f32 - SIZE.1 * scale) / 2.0,
    );
    let mut layer = Layer::new(w, h);
    for shape in &shapes {
        layer.paint(shape, scale, corner);
    }
    layer.blend_into(pixels, area.x, area.y);
}

/// エフェクトを表す絵を、[`SIZE`] の座標に並べる。
fn compose(kind: EffectKind, out: &mut Vec<Shape>) {
    match kind {
        EffectKind::Toaster => toaster(out),
        EffectKind::Cracker => cracker(out),
        EffectKind::Confetti => confetti(out, 34, (2.0, 2.0, 80.0, 33.0), 1.15),
        EffectKind::Fireworks => fireworks(out),
        EffectKind::Kusudama => kusudama(out),
        EffectKind::Sakura => sakura(out),
        EffectKind::Balloons => balloons(out),
        EffectKind::Bubbles => bubbles(out),
        EffectKind::Coins => coins(out),
        EffectKind::Hearts => hearts(out),
        EffectKind::Stamp => stamp(out),
        EffectKind::Meteor => meteor(out),
        EffectKind::Snow => snow(out),
        EffectKind::Spotlight => spotlight(out),
        EffectKind::Flash => flash(out),
        EffectKind::Neon => neon(out),
    }
}

/// 紙吹雪を、`area`(左、上、幅、高さ)の中にむらなく散らす。
fn confetti(out: &mut Vec<Shape>, count: u32, area: (f32, f32, f32, f32), size: f32) {
    let mut rng = Rng::new(21);
    for i in 0..count {
        // 無理数の倍数の端数を使うと、少ない数でも片寄らずに散らばる。
        let u = (i as f32 * 0.754_878 + 0.2).fract();
        let v = (i as f32 * 0.569_84 + 0.35).fract();
        out.push(Shape::Quad {
            x: area.0 + area.2 * u,
            y: area.1 + area.3 * v,
            w: size * rng.range((1.3, 3.2)),
            h: size * rng.range((3.2, 4.8)),
            angle: rng.unit() * TAU,
            color: BRIGHT[i as usize % BRIGHT.len()],
        });
    }
}

/// 十字のきらめき。
fn sparkle(out: &mut Vec<Shape>, at: (f32, f32), r: f32, color: Color) {
    let mut pen = Pen::new(out, at, r, 1.0);
    pen.glow((0.0, 0.0), 0.9, faded(color, 0.7));
    pen.bar((0.0, -1.0), (0.0, 1.0), 0.14, mix(color, WHITE, 0.6));
    pen.bar((-0.75, 0.0), (0.75, 0.0), 0.14, mix(color, WHITE, 0.6));
    pen.disc((0.0, 0.0), 0.2, WHITE);
}

fn toaster(out: &mut Vec<Shape>) {
    let tones = Tones {
        crust: hex(0xb0_62_24),
        crumb: hex(0xfa_d0_8a),
    };
    confetti(out, 12, (4.0, 3.0, 76.0, 20.0), 0.75);
    for (x, y, half, angle) in [(13.0, 17.0, 6.4, -0.45), (71.0, 15.0, 6.4, 0.5)] {
        let mut pen = Pen::new(out, (x, y), half, 1.0).turned(angle);
        draw_toast(&mut pen, 0.35, tones);
    }
    // 足元を札の下に隠し、顔を大きく見せる。
    let machine = Toaster {
        foot: (42.0, 48.5),
        scale: 0.118,
        body: BRIGHT[0],
        band: WHITE,
        up: 300,
        pops: vec![1000],
        leave: Period {
            from: 8000,
            to: 8000,
        },
        toast: Toast {
            center: (42.0, 10.4),
            half: 9.0,
            flight: 600,
            brand: None,
            ink: WHITE,
            tones,
        },
        slices: Vec::new(),
    };
    machine.draw(1620.0, out);
}

fn cracker(out: &mut Vec<Shape>) {
    for (side, color) in [(1.0_f32, BRIGHT[2]), (-1.0, BRIGHT[1])] {
        // 真ん中へ伸びる紙テープ。
        let x = |v: f32| SIZE.0 / 2.0 - side * (SIZE.0 / 2.0 - v);
        let mut pen = Pen::new(out, (0.0, 0.0), 1.0, 1.0);
        pen.ribbon(
            (0..=28).map(|i| {
                let u = i as f32 / 28.0;
                let wave = (u * 17.0).sin() * 1.9;
                (x(15.0 + 21.0 * u + wave * 0.7), 22.0 - 19.0 * u + wave)
            }),
            1.3,
            color,
        );
    }
    confetti(out, 17, (17.0, 3.0, 50.0, 26.0), 0.8);
    for side in [1.0_f32, -1.0] {
        Tube {
            tip: (SIZE.0 / 2.0 - side * 42.5, 39.0),
            angle: (-0.86_f32).sin().atan2(side * 0.86_f32.cos()),
            length: 20.0,
            mouth: 6.2,
            stripes: (BRIGHT[0], hex(0xf4_4b_55)),
            shots: Vec::new(),
            leave: 9000,
        }
        .draw(1000.0, out);
    }
}

fn fireworks(out: &mut Vec<Shape>) {
    for (at, r, rays, color, core) in [
        ((27.0, 18.0), 16.0, 18, BRIGHT[1], BRIGHT[0]),
        ((59.0, 15.0), 12.5, 16, BRIGHT[2], WHITE),
        ((76.0, 29.0), 6.5, 11, BRIGHT[0], WHITE),
    ] {
        let mut pen = Pen::new(out, at, r, 1.0);
        pen.glow((0.0, 0.0), 1.1, faded(color, 0.35));
        for i in 0..rays {
            let (sin, cos) = (TAU * (i as f32 + 0.25) / rays as f32).sin_cos();
            let k = if i % 2 == 0 { 1.0 } else { 0.84 };
            let point = |v: f32| (cos * v * k, sin * v * k + 0.06 * v * v);
            pen.bar(point(0.34), point(0.66), 0.045, faded(color, 0.55));
            pen.bar(point(0.62), point(0.95), 0.085, color);
            pen.disc(point(0.97), 0.075, mix(color, WHITE, 0.55));
            pen.disc(point(0.20), 0.045, core);
        }
    }
}

fn kusudama(out: &mut Vec<Shape>) {
    confetti(out, 16, (6.0, 12.0, 72.0, 23.0), 0.85);
    Kusudama {
        center: (42.0, 17.4),
        radius: 10.0,
        open_at: 0,
        leave: Period {
            from: 9000,
            to: 9000,
        },
        shell: hex(0xf0_44_4a),
        trim: GOLD_LIGHT,
        band: BRIGHT[0],
        cloth: Some(Cloth {
            layout: Layout {
                size: 3.7,
                columns: vec![Vec::new()],
                rows: 3,
            },
            unroll_ms: 1,
            color: hex(0xff_fb_f0),
            border: GOLD,
            ink: WHITE,
        }),
    }
    .draw(3000.0, out);
    // 垂れ幕の文字のかわりの印。
    let mut pen = Pen::new(out, (42.0, 0.0), 1.0, 1.0);
    for y in [20.2, 23.9, 27.6] {
        pen.quad((0.0, y - 0.3), (2.6, 0.8), 0.0, hex(0x5a_2b_20));
        pen.quad((0.0, y), (0.8, 2.6), 0.0, hex(0x5a_2b_20));
    }
}

fn sakura(out: &mut Vec<Shape>) {
    let (pink, deep) = (hex(0xff_b6_cf), hex(0xee_62_96));
    for (x, y, size, angle, facing) in [
        (40.0, 8.0, 8.0, 0.8, 0.9),
        (47.0, 25.0, 10.0, 2.2, 0.7),
        (78.0, 8.0, 8.5, -0.6, 0.95),
        (8.0, 31.0, 7.5, 1.3, 0.8),
        (5.0, 7.0, 6.5, 2.6, 0.6),
        (36.0, 32.5, 6.0, -1.0, 0.9),
        (56.0, 5.5, 5.5, 0.2, 0.7),
        (80.0, 29.0, 7.0, 1.8, 0.5),
    ] {
        let mut pen = Pen::new(out, (x, y), size, 1.0)
            .turned(angle)
            .stretched(facing, 1.0);
        motifs::petal(&mut pen, pink, deep);
    }
    for (x, y, size, angle) in [(22.0, 18.0, 13.5, 0.15), (64.0, 20.0, 11.0, 0.7)] {
        let mut pen = Pen::new(out, (x, y), size, 1.0).turned(angle);
        motifs::blossom(&mut pen, pink, deep);
    }
}

fn balloons(out: &mut Vec<Shape>) {
    for (x, y, size, color, tilt) in [
        (9.0, 11.0, 6.6, BRIGHT[5], 0.10),
        (75.0, 13.0, 7.4, BRIGHT[4], -0.10),
        (25.0, 15.0, 9.4, BRIGHT[1], 0.08),
        (59.0, 14.0, 9.2, BRIGHT[3], -0.06),
        (42.0, 13.0, 10.4, BRIGHT[0], 0.04),
    ] {
        let mut pen = Pen::new(out, (x, y), size, 1.0).turned(tilt);
        draw_balloon(&mut pen, color, x, tilt, 1.0);
    }
}

fn bubbles(out: &mut Vec<Shape>) {
    for (x, y, r, hue, time) in [
        (19.0, 21.0, 13.5, BRIGHT[0], 0.4),
        (59.0, 19.0, 15.0, BRIGHT[2], 1.7),
        (39.0, 10.0, 7.5, BRIGHT[1], 0.9),
        (38.5, 28.5, 5.0, BRIGHT[3], 0.1),
        (78.5, 8.0, 4.6, BRIGHT[5], 0.6),
        (79.5, 29.0, 3.2, BRIGHT[0], 0.2),
        (4.0, 5.5, 3.4, BRIGHT[4], 1.2),
    ] {
        let film = Film {
            hue,
            spread: 300.0,
            haze: hex(0xc8_d4_f4),
            parts: 28,
        };
        // 小さい絵では縁が細くなりすぎるので、2度重ねて濃くする。
        for _ in 0..2 {
            motifs::bubble(&mut Pen::new(out, (x, y), r, 1.0), &film, time, 0.0);
        }
    }
}

fn coins(out: &mut Vec<Shape>) {
    for (x, y, r, flip, angle) in [
        (11.0, 11.0, 5.6, 1.15, 0.5),
        (74.0, 9.0, 6.0, 1.0, -0.4),
        (28.0, 9.0, 6.6, 0.75, -0.3),
        (58.0, 11.0, 7.0, 0.2, 0.2),
        (43.0, 15.0, 10.0, 0.4, 0.0),
        (17.0, 30.0, 7.6, 0.95, 0.15),
        (67.0, 29.0, 7.8, 0.85, -0.2),
        (33.0, 32.5, 7.6, 1.15, -0.1),
        (51.0, 32.5, 7.6, 1.05, 0.1),
    ] {
        motifs::coin(&mut Pen::new(out, (x, y), r, 1.0).turned(angle), flip);
    }
    sparkle(out, (84.0 - 5.0, 21.0), 4.2, GOLD_LIGHT);
    sparkle(out, (4.5, 22.0), 3.6, GOLD_LIGHT);
}

fn hearts(out: &mut Vec<Shape>) {
    for (x, y, size, color, tilt) in [
        (29.0, 8.0, 5.0, hex(0xff_8f_b2), 0.25),
        (57.0, 31.0, 5.4, hex(0xff_8f_b2), -0.2),
        (7.5, 9.5, 5.2, BRIGHT[1], -0.25),
        (77.0, 29.0, 5.8, BRIGHT[1], 0.3),
        (19.0, 23.0, 9.6, hex(0xf6_3a_60), -0.18),
        (65.0, 14.0, 9.8, hex(0xff_6a_92), 0.2),
        (42.0, 19.5, 15.0, hex(0xff_45_78), 0.0),
    ] {
        motifs::heart(&mut Pen::new(out, (x, y), size, 1.0).turned(tilt), color);
    }
}

fn stamp(out: &mut Vec<Shape>) {
    let ink = hex(0xdc_2c_38);
    confetti(out, 14, (2.0, 2.0, 80.0, 33.0), 0.8);
    let mut pen = Pen::new(out, (42.0, 18.5), 1.0, 1.0).turned(-0.10);
    let pen = &mut pen;
    pen.slab((28.0, 14.2), 3.6, hex(0xff_fb_f4));
    pen.frame((26.0, 12.2), 2.6, 1.7, |_| ink);
    // 文言のかわりに、チェックの印。
    pen.bar((-7.5, 0.5), (-2.2, 5.6), 3.4, ink);
    pen.bar((-2.2, 5.6), (8.0, -5.6), 3.4, ink);
}

fn meteor(out: &mut Vec<Shape>) {
    for (from, to, tail, width, color) in [
        ((66.0, -8.0), (12.0, 11.0), 34.0, 0.75, BRIGHT[2]),
        ((98.0, 14.0), (50.0, 31.0), 34.0, 0.85, BRIGHT[5]),
        ((92.0, -4.0), (21.0, 24.0), 64.0, 1.75, BRIGHT[0]),
    ] {
        Meteor {
            from,
            to,
            at: 0,
            span: 1000,
            tail,
            width,
            color,
        }
        .draw(720.0, out);
    }
    for (x, y, r) in [(8.0, 29.0, 2.6), (74.0, 5.0, 2.0), (33.0, 33.0, 1.8)] {
        sparkle(out, (x, y), r, GOLD_LIGHT);
    }
}

fn snow(out: &mut Vec<Shape>) {
    let ice = hex(0xb4_de_ff);
    for (x, y, r, angle) in [
        (22.0, 19.0, 13.0, 0.1),
        (54.0, 12.0, 8.6, 0.4),
        (71.0, 25.5, 9.4, 0.25),
        (41.0, 30.0, 5.2, 0.0),
    ] {
        motifs::crystal(
            &mut Pen::new(out, (x, y), r, 1.0).turned(angle),
            ice,
            r > 8.0,
        );
    }
    for (x, y, r) in [
        (5.0, 6.0, 1.3),
        (39.0, 7.0, 1.5),
        (80.0, 7.0, 1.4),
        (69.0, 5.0, 0.9),
        (53.0, 32.0, 1.2),
        (7.0, 33.0, 1.1),
        (41.0, 18.0, 1.0),
    ] {
        Pen::new(out, (x, y), r, 1.0).disc((0.0, 0.0), 1.0, WHITE);
    }
}

fn spotlight(out: &mut Vec<Shape>) {
    let mut pen = Pen::new(out, (0.0, 0.0), 1.0, 1.0);
    let pen = &mut pen;
    // 暗くなった画面の文字。
    for (y, parts) in [
        (6.5, [(5.0, 16.0), (26.0, 14.0), (46.0, 9.0)]),
        (13.5, [(5.0, 9.0), (18.0, 8.0), (72.0, 7.0)]),
        (20.5, [(5.0, 13.0), (22.0, 5.0), (73.0, 6.0)]),
        (27.5, [(5.0, 7.0), (16.0, 11.0), (70.0, 9.0)]),
        (33.5, [(5.0, 15.0), (24.0, 20.0), (50.0, 12.0)]),
    ] {
        for (x, w) in parts {
            pen.bar((x, y), (x + w, y), 2.0, WHITE.with_alpha(0.13));
        }
    }
    // 照らされた範囲。
    let mut pen = pen.part((48.0, 18.5), 1.0);
    let pen = &mut pen;
    pen.glow((0.0, 0.0), 29.0, faded(BRIGHT[0], 0.60));
    for (spread, a) in [(2.6, 0.22), (1.3, 0.40)] {
        pen.plate((17.0 + spread, 8.5 + spread), 3.5, faded(BRIGHT[0], a));
    }
    pen.slab((17.0, 8.5), 2.4, BRIGHT[0]);
    pen.slab((15.6, 7.1), 1.4, hex(0xff_fd_f4));
    for (y, w) in [(-3.0, 20.0), (2.6, 13.0)] {
        pen.bar((-11.0, y), (w - 11.0, y), 2.4, hex(0x7c_88_a4));
    }
}

fn flash(out: &mut Vec<Shape>) {
    // 札の角にはかからない大きさにする(角の丸い札でも使えるように)。
    let mut pen = Pen::new(out, (42.0, 18.5), 1.0, 1.0);
    pen.glow((0.0, 0.0), 42.0, faded(BRIGHT[0], 1.0));
    pen.glow((0.0, 0.0), 36.0, faded(BRIGHT[0], 0.7));
    pen.glow((0.0, 0.0), 23.0, hex(0xff_fb_e0));
    for (x, y, r) in [
        (42.0, 18.5, 11.0),
        (17.0, 11.0, 5.0),
        (67.0, 27.0, 5.6),
        (64.0, 7.0, 3.4),
    ] {
        sparkle(out, (x, y), r, WHITE);
    }
}

fn neon(out: &mut Vec<Shape>) {
    let room = RectF {
        x: 4.0,
        y: 4.0,
        w: SIZE.0 - 8.0,
        h: SIZE.1 - 8.0,
    };
    let rim = Rim::new(room, 7.0);
    let mut pen = Pen::new(out, (0.0, 0.0), 1.0, 1.0);
    for (a, b) in rim.outline() {
        pen.ribbon([a, b], 1.1, faded(BRIGHT[2], 0.45));
    }
    for (start, color) in [(0.02, BRIGHT[0]), (0.52, hex(0x3c_d6_ff))] {
        Comet {
            run: Run {
                rim,
                start,
                laps: 1.0,
                at: 0,
                span: 1000,
            },
            tail: 0.38,
            width: 1.45,
            color,
            alpha: Track::new([(0, 1.0)]),
            backlight: None,
        }
        .draw(470.0, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Choice, Rgb};

    const GROUND: Rgb = Rgb::new(0x16, 0x20, 0x2b);

    /// 幅 `w`、高さ `h` の札の地に描いた画素。
    fn drawn(kind: EffectKind, (w, h): (i32, i32), area: Rect) -> Vec<[u8; 4]> {
        let mut data = vec![0; (w * h * 4) as usize];
        let mut pixels = Pixels::new(&mut data, w, h).expect("長さ");
        pixels.fill(Rect::new(0, 0, w, h), GROUND);
        thumbnail(kind, &mut pixels, area);
        data.as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2], p[3]])
            .collect()
    }

    /// 拡大率 100%〜200% の札で、どの種類も、札の広い範囲に何かが見え、ほかの種類と違う絵になる。
    #[test]
    fn every_kind_has_its_own_picture() {
        let ground = [GROUND.b, GROUND.g, GROUND.r, 0];
        for (w, h) in [(84, 37), (105, 46), (126, 56), (168, 74)] {
            let mut seen: Vec<Vec<[u8; 4]>> = Vec::new();
            for kind in EffectKind::ALL {
                let picture = drawn(*kind, (w, h), Rect::new(0, 0, w, h));
                let far = |p: &&[u8; 4]| p.iter().zip(ground).any(|(a, b)| a.abs_diff(b) > 60);
                let marked = picture.iter().filter(far).count();
                assert!(marked * 100 > picture.len() * 9, "{kind:?} {w}: {marked}");
                assert!(!seen.contains(&picture), "{kind:?}");
                seen.push(picture);
            }
        }
    }

    /// 札の外には描かない。大きさがない場所や、画素の外にはみ出す場所でも落ちない。
    #[test]
    fn nothing_spills_out_of_the_area() {
        let ground = [GROUND.b, GROUND.g, GROUND.r, 0];
        let area = Rect::new(10, 8, 84, 37);
        for kind in EffectKind::ALL {
            let picture = drawn(*kind, (104, 53), area);
            for (i, pixel) in picture.iter().enumerate() {
                let (x, y) = ((i % 104) as i32, (i / 104) as i32);
                let inside = (10..94).contains(&x) && (8..45).contains(&y);
                assert!(inside || *pixel == ground, "{kind:?} {x},{y}");
            }
            for odd in [
                Rect::new(0, 0, 0, 37),
                Rect::new(0, 0, -5, 10),
                Rect::new(5, 5, 1, 1),
                Rect::new(-40, -20, 84, 37),
                Rect::new(60, 30, 200, 9),
            ] {
                drawn(*kind, (84, 37), odd);
            }
        }
    }
}

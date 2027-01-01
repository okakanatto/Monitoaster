//! 粒子の絵(花びら、花、雪の結晶、金貨、小判、ハート、シャボン玉)。particles が描くときに使う。
//!
//! どれも [`Pen`] の座標で、長さ 1 くらいに描く。数が多く出るので、1つあたりの図形の数を抑える。位置、大きさ、
//! 濃さの数は、見た目で決めた。

#![forbid(unsafe_code)]

use super::Color;
use super::palette::{GOLD, GOLD_DEEP, GOLD_LEAF, GOLD_LIGHT, WHITE, faded, mix, shade, turn_hue};
use super::path::{ease_out, smooth};
use super::pen::Pen;
use std::f32::consts::{PI, TAU};

/// 桜の花びら。長さ 1 で、先(上)に切れ込みがある。`base` は付け根の色。
#[inline(never)]
pub(super) fn petal(pen: &mut Pen, color: Color, base: Color) {
    // 少しずつ傾けた2枚の楕円を、付け根でそろえる。先が割れて、桜の形になる。
    for side in [-1.0, 1.0] {
        pen.ellipse((side * 0.125, 0.0), (0.245, 0.50), side * 0.24, color);
    }
    pen.ellipse((0.0, 0.25), (0.12, 0.25), 0.0, faded(base, 0.55));
}

/// 桜の花。5枚の花びらと、しべ。半径が 1 くらい。
#[inline(never)]
pub(super) fn blossom(pen: &mut Pen, color: Color, base: Color) {
    for i in 0..5 {
        let a = TAU * i as f32 / 5.0;
        for side in [-1.0, 1.0] {
            let tilt = a + side * 0.24;
            let (sin, cos) = (a + side * 0.22).sin_cos();
            pen.ellipse((sin * 0.55, -cos * 0.55), (0.25, 0.47), tilt, color);
        }
    }
    pen.glow((0.0, 0.0), 0.62, base);
    for i in 0..5 {
        let (sin, cos) = (TAU * (i as f32 + 0.5) / 5.0).sin_cos();
        pen.bar((0.0, 0.0), (sin * 0.30, -cos * 0.30), 0.045, base);
        pen.disc((sin * 0.32, -cos * 0.32), 0.05, GOLD_LEAF);
    }
}

/// 雪の結晶。半径 1。`fine` なら、先の細かい枝まで描く。
#[inline(never)]
pub(super) fn crystal(pen: &mut Pen, color: Color, fine: bool) {
    let point = |a: f32, r: f32| (a.cos() * r, a.sin() * r);
    pen.glow((0.0, 0.0), 1.25, faded(color, 0.35));
    for i in 0..3 {
        let a = PI * i as f32 / 3.0;
        pen.bar(point(a, 1.0), point(a + PI, 1.0), 0.075, color);
    }
    let twigs: &[(f32, f32)] = if fine {
        &[(0.42, 0.30), (0.70, 0.20)]
    } else {
        &[(0.52, 0.32)]
    };
    for i in 0..6 {
        let a = PI * i as f32 / 3.0;
        for &(from, length) in twigs {
            let (x, y) = point(a, from);
            for side in [-1.0, 1.0] {
                let (dx, dy) = point(a + side * PI / 3.0, length);
                pen.bar((x, y), (x + dx, y + dy), 0.06, color);
            }
        }
    }
    pen.disc((0.0, 0.0), 0.15, color);
}

/// 金貨。半径 1。`flip` は、画面の中の横の軸のまわりに回った角度。
///
/// 表の面と裏の面を厚みの分だけずらして重ね、間を縁の色で埋める。
#[inline(never)]
pub(super) fn coin(pen: &mut Pen, flip: f32) {
    const THICKNESS: f32 = 0.20;
    let (sin, cos) = flip.sin_cos();
    let (flat, side) = (cos.abs().max(0.03), sin * cos.signum());
    let edge = THICKNESS * side / 2.0;
    let light = coin_light(flip);
    let rim = shade(GOLD_DEEP, 0.92);
    pen.ellipse((0.0, edge), (1.0, flat), 0.0, rim);
    pen.quad((0.0, 0.0), (2.0, edge.abs() * 2.0), 0.0, rim);
    let face = |k: f32| (k, flat * k);
    let at = (0.0, -edge);
    pen.ellipse(at, face(1.0), 0.0, shade(GOLD_LEAF, light));
    pen.ellipse(at, face(0.80), 0.0, shade(GOLD_DEEP, light));
    pen.ellipse(
        (0.0, -edge + 0.03 * flat),
        face(0.77),
        0.0,
        shade(GOLD, light),
    );
    if flat > 0.25 {
        // 星の刻印。
        for i in 0..5 {
            let (s, c) = (TAU * i as f32 / 5.0).sin_cos();
            pen.bar(
                (0.0, -edge),
                (s * 0.42, -edge - c * 0.42 * flat),
                0.20,
                shade(GOLD_LIGHT, light),
            );
        }
    }
    let glint = coin_glint(flip);
    if glint > 0.1 {
        pen.ellipse(
            (-0.32, -edge - 0.34 * flat),
            (0.34, 0.20 * flat),
            -0.5,
            WHITE.with_alpha(glint * 0.75),
        );
    }
}

/// 小判。横の半径が 1.35、縦の半径が 0.8。回り方は [`coin`] と同じ。
#[inline(never)]
pub(super) fn koban(pen: &mut Pen, flip: f32) {
    let (sin, cos) = flip.sin_cos();
    let flat = cos.abs().max(0.04);
    let edge = 0.12 * sin * cos.signum() / 2.0;
    let light = coin_light(flip);
    let (wide, tall) = (1.35, 0.80 * flat);
    pen.ellipse((0.0, edge), (wide, tall), 0.0, shade(GOLD_DEEP, 0.9));
    let at = (0.0, -edge);
    pen.ellipse(at, (wide, tall), 0.0, shade(GOLD_LEAF, light));
    pen.ellipse(at, (wide * 0.91, tall * 0.87), 0.0, shade(GOLD, light));
    // 打ち目の筋と、上下の刻印。
    for i in -3..=3 {
        let x = i as f32 * 0.27;
        let half = 0.62 * (1.0 - (x / 1.3) * (x / 1.3)).sqrt() * flat;
        let color = faded(shade(GOLD_DEEP, light), 0.55);
        pen.bar((x, -edge - half), (x, -edge + half), 0.045, color);
    }
    pen.ellipse(at, (0.26, 0.24 * flat), 0.0, shade(GOLD_LIGHT, light));
    let glint = coin_glint(flip);
    if glint > 0.1 {
        pen.ellipse(
            (-0.50, -edge - 0.34 * flat),
            (0.42, 0.16 * flat),
            -0.3,
            WHITE.with_alpha(glint * 0.75),
        );
    }
}

/// 金貨と小判の明るさ。傾くにつれて、上からの光を受けて明るくなったり陰ったりする。
fn coin_light(flip: f32) -> f32 {
    0.84 + 0.22 * (flip - 0.5).cos().abs()
}

/// 金貨と小判が、光をまともに返した瞬間の照りの強さ(0〜1)。ほとんどの向きでは 0 に近い。
fn coin_glint(flip: f32) -> f32 {
    (flip * 2.0 - 1.0).cos().max(0.0).powi(8)
}

/// ハート。幅が 1.8 くらい。
#[inline(never)]
pub(super) fn heart(pen: &mut Pen, color: Color) {
    let mut body = |k: f32, dy: f32, color: Color| {
        // 角で立てた正方形と、上の2辺の中点を中心とする円。
        pen.quad((0.0, 0.10 * k + dy), (k, k), PI / 4.0, color);
        for side in [-1.0, 1.0] {
            pen.disc((side * 0.345 * k, -0.245 * k + dy), 0.512 * k, color);
        }
    };
    body(1.06, 0.01, shade(color, 0.72));
    body(0.97, -0.02, color);
    pen.glow((0.16, 0.14), 0.62, faded(shade(color, 0.66), 0.26));
    pen.glow((-0.36, -0.30), 0.44, faded(WHITE, 0.45));
    pen.ellipse((-0.48, -0.42), (0.17, 0.095), -0.75, faded(WHITE, 0.85));
}

/// シャボン玉の膜。
pub(super) struct Film {
    /// もとの色。
    pub(super) hue: Color,
    /// 縁に沿って変わる色相の幅(度)。
    pub(super) spread: f32,
    /// 縁の色に混ぜて、どぎつさを抑える色。
    pub(super) haze: Color,
    /// 縁を何本に分けるか。
    pub(super) parts: u32,
}

/// シャボン玉。半径 1。`time` は出てからの秒数、`pop` ははじける進み具合(0 なら、まだ)。
#[inline(never)]
pub(super) fn bubble(pen: &mut Pen, film: &Film, time: f32, pop: f32) {
    let Film {
        hue,
        spread,
        haze,
        parts,
    } = *film;
    let point = |a: f32, r: f32| (a.cos() * r, a.sin() * r);
    if pop > 0.0 {
        // 膜が消えて、しずくが輪になって散る。
        let rest = 1.0 - pop;
        let reach = 1.0 + 0.55 * ease_out(pop);
        for i in 0..9 {
            let a = TAU * i as f32 / 9.0 + time;
            let color = turn_hue(hue, spread * 0.13 * i as f32);
            let (x, y) = point(a, reach);
            pen.disc((x, y + 0.25 * pop * pop), 0.075 * rest, faded(color, rest));
        }
        return;
    }
    // 膜の色。淡い色の光を、縁に寄せて3つ置く。
    pen.disc((0.0, 0.0), 0.98, faded(mix(hue, WHITE, 0.75), 0.09));
    for (i, a) in [0.9_f32, 2.9, 5.0].into_iter().enumerate() {
        let (x, y) = point(a + time * 0.4, 0.32);
        let tint = turn_hue(hue, spread * (0.4 * i as f32 + time * 0.13));
        pen.glow((x, y), 0.68, faded(mix(tint, WHITE, 0.30), 0.24));
    }
    // 虹色の縁。色相をぐるりと回し、上と下を明るくする。白い画面でも輪郭が残る濃さにする。
    let step = TAU / parts as f32;
    for i in 0..parts {
        let a = step * i as f32;
        let tint = turn_hue(hue, spread * (a * 0.5 + time * 0.35).sin());
        let tint = mix(tint, haze, 0.38);
        let shine = 0.50 + 0.45 * (a + 0.7 + time * 0.5).sin().abs();
        let (p, q) = (point(a, 0.97), point(a + step * 1.02, 0.97));
        pen.ribbon([p, q], 0.062, faded(tint, shine));
        if parts > 20 {
            // 大きな玉では、縁の内側に柔らかい厚みを付ける。
            let (p, q) = (point(a, 0.90), point(a + step * 1.02, 0.90));
            pen.ribbon([p, q], 0.11, faded(tint, shine * 0.28));
        }
    }
    // 窓の映り込み。
    pen.ellipse((-0.46, -0.50), (0.27, 0.13), -0.80, faded(WHITE, 0.85));
    pen.ellipse((-0.70, -0.16), (0.075, 0.05), -1.3, faded(WHITE, 0.7));
    pen.ellipse((0.50, 0.55), (0.20, 0.055), -0.80, faded(WHITE, 0.55));
}

/// 現れるときの大きさ(0 から、少し膨らんで 1 に落ち着く)。
pub(super) fn appearing_size(age: f32, seconds: f32) -> f32 {
    let u = age / seconds;
    smooth(u / 0.7) * (1.0 + 0.14 * (PI * (u / 0.7 - 0.6).clamp(0.0, 1.0)).sin())
}

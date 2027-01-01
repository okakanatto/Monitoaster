//! エフェクトの色。色どうしの計算と、調和のとれた配色の用意。
//!
//! エフェクトは、白い画面の上にも暗い画面の上にも重なる。どちらでも沈まないよう、紙の色は中くらいの
//! 明るさで鮮やかなものだけを使い、裏の色と陰影で紙らしさを出す。

#![forbid(unsafe_code)]

use super::Color;
use crate::random::Rng;
use crate::types::Rgb;

/// `0xRRGGBB` の不透明な色。
pub(super) const fn hex(v: u32) -> Color {
    Color {
        r: ((v >> 16) & 0xff) as f32 / 255.0,
        g: ((v >> 8) & 0xff) as f32 / 255.0,
        b: (v & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

pub(super) const WHITE: Color = hex(0xff_ff_ff);
/// 黒。影に使う。
pub(super) const BLACK: Color = hex(0);
/// 金(中間)。
pub(super) const GOLD: Color = hex(0xf2_b4_1b);
/// 明るい金。
pub(super) const GOLD_LIGHT: Color = hex(0xff_e2_7a);
/// 金の箔。明るい金のうち、白い画面の上でも色が残るもの。
pub(super) const GOLD_LEAF: Color = hex(0xff_cf_45);
/// 深い金。白い画面の上で金の形を保つ。
pub(super) const GOLD_DEEP: Color = hex(0xb8_78_0c);
/// 画面を暗くするときに敷く、夜の色。真っ黒より柔らかく、火の色が映える。
pub(super) const NIGHT: Color = hex(0x05_08_18);

/// `a` から `b` へ `t`(0〜1)だけ寄せた色。不透明度も寄せる。
#[inline(never)]
pub(super) fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let f = |x: f32, y: f32| x + (y - x) * t;
    Color {
        r: f(a.r, b.r),
        g: f(a.g, b.g),
        b: f(a.b, b.b),
        a: f(a.a, b.a),
    }
}

/// 明るさを `k` 倍にする(1.0 で頭打ち)。
#[inline(never)]
pub(super) fn shade(c: Color, k: f32) -> Color {
    let f = |v: f32| (v * k).clamp(0.0, 1.0);
    Color {
        r: f(c.r),
        g: f(c.g),
        b: f(c.b),
        a: c.a,
    }
}

/// 不透明度に `alpha` を掛けた色。
#[inline(never)]
pub(super) fn faded(c: Color, alpha: f32) -> Color {
    c.with_alpha((c.a * alpha).clamp(0.0, 1.0))
}

/// 光らせるための色。暗すぎる色は、色味を保って明るくする(黒でも光が見えるように)。
pub(super) fn lit(c: Color) -> Color {
    let max = c.r.max(c.g).max(c.b);
    if max < 0.02 {
        return hex(0x9a_a0_b0).with_alpha(c.a);
    }
    shade(c, (0.85 / max).max(1.0))
}

/// 色相を `degrees` 度回す。灰色は変わらない。
pub(super) fn turn_hue(c: Color, degrees: f32) -> Color {
    let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let d = max - min;
    if d < 1e-4 {
        return c;
    }
    let h = if max == c.r {
        (c.g - c.b) / d
    } else if max == c.g {
        (c.b - c.r) / d + 2.0
    } else {
        (c.r - c.g) / d + 4.0
    };
    let h = (h + degrees / 60.0).rem_euclid(6.0);
    let f = |n: f32| {
        let k = (n + h).rem_euclid(6.0);
        max - d * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    Color {
        r: f(5.0),
        g: f(3.0),
        b: f(1.0),
        a: c.a,
    }
}

/// 粒子の色の組。紙なら表と裏。ほかの見た目での使い方は、[`super::particles::Emitter::colors`] の表にある。
pub(super) type Pair = (Color, Color);

/// 紙の表の色から、表と裏の組を作る。裏は白っぽく褪せた色にする。
fn paper(front: Color) -> Pair {
    (front, mix(front, WHITE, 0.38))
}

/// 1回のエフェクトで使う配色。
#[derive(Clone, Debug)]
pub(super) struct Palette {
    /// 紙(紙吹雪、紙テープ)の表と裏。先頭は主役の色。
    pub(super) papers: Vec<Pair>,
    /// 光(花火の星)の色。先頭は主役の色。
    pub(super) lights: Vec<Color>,
    /// 主役の色。
    pub(super) accent: Color,
    /// 光らせるときの主役の色。
    pub(super) accent_light: Color,
}

/// 紙の配色。どれも、主役の色を混ぜても濁らないよう、暖色と寒色を両方含める。
const PAPERS: [[u32; 5]; 3] = [
    // 祭り: 朱、橙、青緑、空色、桃色。
    [0xf0_44_4f, 0xff_8a_1f, 0x0f_b5_a2, 0x2f_8f_f5, 0xf5_5d_a8],
    // 飴玉: 苺、蜜柑、若葉、葡萄、水色。
    [0xf4_3f_72, 0xff_a0_26, 0x4c_bf_4b, 0x8a_5c_f0, 0x1f_b2_e0],
    // 和: 紅、山吹、松葉、藍、藤。
    [0xd9_2e_3a, 0xf2_a5_1a, 0x2f_9a_5f, 0x2c_68_c4, 0xa3_6f_e0],
];

/// 花火の色。
const LIGHTS: [[u32; 4]; 3] = [
    [0xff_5a_4a, 0x4a_c8_ff, 0xff_c8_4a, 0xc0_7a_ff],
    [0xff_5f_a8, 0x54_e0_b0, 0x6a_9c_ff, 0xff_b0_50],
    [0xff_4d_60, 0x7a_e8_60, 0xff_9e_3d, 0x5a_b4_ff],
];

impl Palette {
    /// 配色を決める。レアなら金色を中心にし、主役の色は差し色に回す。
    pub(super) fn new(accent: Rgb, rare: bool, rng: &mut Rng) -> Self {
        let accent = Color::new(accent, 1.0);
        let accent_light = lit(accent);
        if rare {
            return Self {
                papers: vec![
                    paper(accent),
                    (GOLD, GOLD_LEAF),
                    (GOLD, GOLD_DEEP),
                    (GOLD_LEAF, GOLD),
                    (hex(0xe0_9a_12), GOLD_LEAF),
                    (GOLD_DEEP, GOLD),
                    (GOLD_LEAF, GOLD_DEEP),
                    (GOLD, GOLD_LIGHT),
                ],
                lights: vec![accent_light, GOLD_LIGHT, GOLD, hex(0xff_f0_c0), GOLD],
                accent,
                accent_light,
            };
        }
        let mut papers = vec![paper(accent)];
        papers.extend(rng.pick(&PAPERS).iter().map(|c| paper(hex(*c))));
        let mut lights = vec![accent_light];
        lights.extend(rng.pick(&LIGHTS).iter().map(|c| hex(*c)));
        Self {
            papers,
            lights,
            accent,
            accent_light,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.01 && (a.g - b.g).abs() < 0.01 && (a.b - b.b).abs() < 0.01
    }

    /// 色相を回すと、赤は緑、青を経て赤に戻る。灰色は変わらない。
    #[test]
    fn hue_turns_around_the_wheel() {
        let (red, green, blue) = (hex(0xff_00_00), hex(0x00_ff_00), hex(0x00_00_ff));
        assert!(close(turn_hue(red, 120.0), green));
        assert!(close(turn_hue(red, -120.0), blue));
        assert!(close(turn_hue(green, 240.0), red));
        assert!(close(turn_hue(hex(0x12_34_56), 360.0), hex(0x12_34_56)));
        assert!(close(turn_hue(hex(0x80_80_80), 90.0), hex(0x80_80_80)));
    }

    /// 光らせる色は、黒を選んでも見える明るさになる。明るい色はそのまま。
    #[test]
    fn dark_accent_becomes_visible_light() {
        for c in [hex(0), hex(0x01_00_00), hex(0x10_00_20), hex(0x00_30_00)] {
            let l = lit(c);
            assert!(l.r.max(l.g).max(l.b) >= 0.6, "{c:?} -> {l:?}");
        }
        assert_eq!(lit(GOLD), GOLD);
    }

    /// 主役の色は、ふつうでもレアでも、紙と光の両方の配色に入る。
    #[test]
    fn accent_is_always_in_the_palette() {
        let accent = Rgb::new(0x12, 0x88, 0xee);
        for rare in [false, true] {
            let p = Palette::new(accent, rare, &mut Rng::new(3));
            assert_eq!(p.papers[0].0, Color::new(accent, 1.0));
            assert_eq!(p.lights[0], p.accent_light);
        }
    }
}

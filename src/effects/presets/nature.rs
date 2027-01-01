//! 景色のエフェクト: 桜吹雪、シャボン玉、流れ星、雪。presets から呼ばれる。

#![forbid(unsafe_code)]

use super::super::Color;
use super::super::meteor::Meteor;
use super::super::palette::{
    GOLD, GOLD_DEEP, GOLD_LEAF, GOLD_LIGHT, Pair, WHITE, hex, mix, turn_hue,
};
use super::super::particles::{Emitter, Launch, Look, Source};
use super::super::props::Prop;
use super::{Context, RectF, Script, single_colors};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// 桜吹雪: 花びらが、風に乗って斜めに舞う。
pub(super) fn sakura(c: &mut Context) -> Script {
    let mut script = Script::lasting(c.by([5200, 6600, 7900]));
    // 風向き。右へ吹くなら 1、左へなら -1。
    let wind = if c.rng.unit() < 0.5 { 1.0 } else { -1.0 };
    // 風下へ、少し下向きに。
    let blow = |reach| Launch::Fan {
        angle: if wind > 0.0 { 0.30 } else { PI - 0.30 },
        spread: 0.35,
        reach,
    };
    let (above, beside) = upwind_sources(c, wind);
    let petals = Emitter {
        span: c.by([2600, 3900, 5000]),
        source: above,
        launch: blow((60.0, 620.0)),
        look: Look::Petal,
        life: (4.4, 6.2),
        size: (20.0, 36.0),
        aspect: (1.0, 1.0),
        drag: 1.7,
        fall: 190.0,
        glide: 85.0,
        drift: wind * 270.0,
        colors: petal_colors(c),
        ..c.paper(c.by([64, 150, 250]))
    };
    script.emitters.extend([
        // 奥の小さな花びら。
        Emitter {
            count: c.by([44, 90, 140]),
            size: (10.0, 17.0),
            fall: 130.0,
            drift: wind * 180.0,
            ..petals.clone()
        },
        petals.clone(),
        // 手前の大きな花びら。
        Emitter {
            at: 200,
            count: c.by([6, 13, 22]),
            size: (46.0, 66.0),
            fall: 240.0,
            drift: wind * 380.0,
            ..petals.clone()
        },
        Emitter {
            at: 300,
            count: c.by([4, 9, 15]),
            look: Look::Blossom,
            size: (19.0, 33.0),
            fall: 165.0,
            drift: wind * 210.0,
            ..petals.clone()
        },
    ]);
    // 突風。始めに1度吹き込み、強いほど後にも何度か吹く。
    let gusts: &[u32] = c.by([&[0][..], &[0, 2300], &[0, 2000, 3900]]);
    script.emitters.extend(gusts.iter().map(|&at| Emitter {
        at,
        span: 420,
        count: c.by([52, 84, 96]),
        source: beside,
        launch: blow((260.0, 1700.0)),
        life: (3.2, 4.0),
        ..petals.clone()
    }));
    c.gild(&mut script);
    script
}

/// 花びらの色(花びら、付け根)。
fn petal_colors(c: &Context) -> Vec<Pair> {
    let accent = c.palette.accent_light;
    if c.design.rare {
        return vec![
            (GOLD_LEAF, GOLD_DEEP),
            (GOLD, GOLD_DEEP),
            (GOLD_LIGHT, GOLD),
            (GOLD, GOLD_DEEP),
            (mix(GOLD, accent, 0.5), GOLD_DEEP),
        ];
    }
    let (pink, deep) = (hex(0xff_ae_c9), hex(0xe8_5f_92));
    vec![
        (pink, deep),
        (hex(0xff_c2_d6), hex(0xee_7c_a6)),
        (hex(0xfb_9c_bd), hex(0xd9_4c_82)),
        (hex(0xff_d2_e0), hex(0xf0_8c_b0)),
        // 主役の色を、桜になじむ淡さで混ぜる。
        (mix(pink, accent, 0.20), mix(deep, accent, 0.20)),
    ]
}

/// 花びらの入ってくる所。画面の上(風上の側へ広げる)と、風上の横。
fn upwind_sources(c: &Context, wind: f32) -> (Source, Source) {
    let upwind = |x: f32| if wind > 0.0 { x } else { 1.0 - x };
    let (a, b) = (upwind(-0.55), upwind(0.95));
    let above = Source::Field(RectF {
        x: c.w * a.min(b),
        y: -c.px(90.0),
        w: c.w * 1.5,
        h: c.px(60.0),
    });
    let beside = Source::Field(RectF {
        x: if wind > 0.0 {
            -c.px(60.0)
        } else {
            c.w + c.px(20.0)
        },
        y: -c.h * 0.10,
        w: c.px(40.0),
        h: c.h * 0.80,
    });
    (above, beside)
}

/// シャボン玉: 虹色の玉が、下の両隅から吹き出されて漂い、1つずつはじける。
pub(super) fn bubbles(c: &mut Context) -> Script {
    let mut script = Script::lasting(c.by([5400, 6600, 7800]));
    let accent = c.palette.accent_light;
    let colors = if c.design.rare {
        single_colors(&[GOLD, GOLD_LEAF, GOLD, GOLD_LEAF, accent])
    } else {
        single_colors(&[accent, turn_hue(accent, 120.0), turn_hue(accent, -110.0)])
    };
    // (吹く時刻, 左から吹くなら 1、右からなら -1)。左右から交互に、ひと息ずつ吹く。
    let breaths: &[(u32, f32)] = c.by([
        &[(0, 1.0), (900, -1.0)][..],
        &[(0, 1.0), (500, -1.0), (1700, 1.0), (2500, -1.0)],
        &[
            (0, 1.0),
            (350, -1.0),
            (1300, 1.0),
            (1900, -1.0),
            (2900, 1.0),
            (3500, -1.0),
        ],
    ]);
    for &(at, side) in breaths {
        script.emitters.extend(breath(c, at, side, &colors));
    }
    c.gild(&mut script);
    script
}

/// ひと息分のシャボン玉。小さい玉、大きい玉、特大の1つ。`side` は、左から吹くなら 1、右からなら -1。
fn breath(c: &Context, at: u32, side: f32, colors: &[Pair]) -> [Emitter; 3] {
    let blow = |spread, reach| Launch::Fan {
        angle: if side > 0.0 { -0.95 } else { 0.95 - PI },
        spread,
        reach,
    };
    let small = Emitter {
        at,
        span: 620,
        source: Source::Disc {
            center: (
                if side > 0.0 { c.w * 0.04 } else { c.w * 0.96 },
                c.h + c.px(10.0),
            ),
            radius: c.px(40.0),
        },
        launch: blow(0.60, (200.0, 1500.0)),
        look: Look::Bubble {
            rainbow: !c.design.rare,
        },
        life: (2.6, 4.2),
        size: (12.0, 30.0),
        aspect: (1.0, 1.0),
        drag: 1.25,
        fall: -52.0,
        glide: 26.0,
        colors: colors.to_vec(),
        ..c.paper(c.by([10, 12, 12]))
    };
    let large = Emitter {
        at: at + 120,
        count: c.by([3, 4, 4]),
        size: (40.0, 66.0),
        ..small.clone()
    };
    let huge = Emitter {
        at: at + 300,
        span: 0,
        count: 1,
        size: (84.0, 116.0),
        fall: -66.0,
        launch: blow(0.35, (560.0, 1250.0)),
        life: (3.2, 4.2),
        ..small.clone()
    };
    [small, large, huge]
}

/// 流れ星の、1回のエフェクトを通して変わらないもの。
struct Sky {
    /// 右上から左下へ流れるなら 1、左上から右下へなら -1。どれも同じ空から来たように、向きをそろえる。
    side: f32,
    /// 星の色。順に使う。
    tints: [Color; 4],
    /// 締めの1本が走り始める時刻。
    finale: u32,
}

/// 流れ星: 光の尾が何本も走り、最後に大きな1本が画面を横切る。画面は暗くしない。
pub(super) fn meteor(c: &mut Context) -> Script {
    let count = c.by([10_u32, 22, 38]);
    let end = c.by([4300, 5800, 7600]);
    let mut script = Script::lasting(end);
    let accent = c.palette.accent_light;
    let sky = Sky {
        side: if c.rng.unit() < 0.5 { 1.0 } else { -1.0 },
        tints: c.rare(
            [accent, hex(0x5a_b0_ff), hex(0xa0_7c_ff), hex(0x38_c8_d8)],
            [GOLD, GOLD_LEAF, GOLD, accent],
        ),
        finale: end - 2500,
    };
    // 始点は、横に並べた8つの枠を飛び飛びに使って散らし、片寄らせない。
    let first = c.rng.below(4) as u32;
    for i in 0..count {
        let slot = (first + i * 5) % 8;
        let star = small_meteor(c, &sky, i, count, slot);
        script.emitters.push(stardust(c, &star));
        script.props.push(Prop::Meteor(star));
    }
    add_great_meteor(c, &sky, &mut script);
    c.gild(&mut script);
    script
}

/// `count` 本のうち `i` 番目の流れ星。`slot` は、始点の横の位置の枠(0〜7。大きいほど、流れて
/// 来る側)。
fn small_meteor(c: &mut Context, sky: &Sky, i: u32, count: u32, slot: u32) -> Meteor {
    /// 水平から下へ傾ける角度(ラジアン)。
    const SLOPE: f32 = 0.50;
    let side = sky.side;
    // 手前(大きく、速い)ほど 1 に近い。
    let near = c.rng.unit();
    let at = sky.finale * i / count + c.rng.below(90) as u32;
    let slot = slot as f32 / 8.0 + 0.10 * c.rng.unit();
    let along = 0.02 + 1.10 * slot;
    let from = (
        c.w * if side > 0.0 { along } else { 1.0 - along } + side * c.w * 0.05,
        c.h * (0.66 * c.rng.unit() * (1.1 - 0.7 * slot)) - c.px(50.0),
    );
    let reach = c.stretch.0 * (680.0 + 640.0 * near);
    let angle = SLOPE + 0.05 * c.rng.signed();
    let to = (
        from.0 - side * reach * angle.cos(),
        from.1 + reach * angle.sin(),
    );
    Meteor {
        from,
        to,
        at,
        span: (720.0 + 260.0 * c.rng.unit()) as u32,
        tail: reach * (0.42 + 0.20 * near),
        width: c.px(2.6 + 3.0 * near),
        color: sky.tints[i as usize % sky.tints.len()],
    }
}

/// 流れ星からこぼれる星くず。走り出して少ししてから、終わりまでこぼす。
fn stardust(c: &Context, star: &Meteor) -> Emitter {
    let Meteor {
        from,
        to,
        at,
        span,
        color,
        ..
    } = *star;
    let start = (
        from.0 + (to.0 - from.0) * 0.2,
        from.1 + (to.1 - from.1) * 0.2,
    );
    Emitter {
        at: at + span / 5,
        span: span * 4 / 5,
        source: Source::Glide(start, to),
        launch: Launch::Fan {
            angle: 0.0,
            spread: TAU,
            reach: (2.0, 26.0),
        },
        look: Look::Spark {
            tail: 0.0,
            halo: 3.0,
        },
        life: (0.35, 0.9),
        size: (1.2, 2.6),
        fall: 40.0,
        ..c.spark(c.by([5, 7, 8]), vec![(mix(color, WHITE, 0.5), color)])
    }
}

/// 締めの1本。画面の端から端まで、ゆっくり走る。両わきに、小さな星を2つ従える。
fn add_great_meteor(c: &Context, sky: &Sky, script: &mut Script) {
    let Sky { side, finale, .. } = *sky;
    let color = c.rare(c.palette.accent_light, GOLD);
    let (from, to) = (
        (c.w * (0.5 + side * 0.60), c.h * 0.02),
        (c.w * (0.5 - side * 0.60), c.h * 0.80),
    );
    let span = 1350;
    let width = c.px(c.by([10.0, 12.5, 15.0]));
    let length = (to.0 - from.0).hypot(to.1 - from.1);
    for (late, aside, k, color) in [
        (150, -62.0, 0.30, sky.tints[1]),
        (90, 74.0, 0.36, sky.tints[1]),
        (0, 0.0, 1.0, color),
    ] {
        let shift = |p: (f32, f32)| (p.0, p.1 + c.px(aside));
        script.props.push(Prop::Meteor(Meteor {
            from: shift(from),
            to: shift(to),
            at: finale + late,
            span,
            tail: length * (0.30 + 0.34 * k),
            width: width * k,
            color,
        }));
    }
    let dust = Emitter {
        at: finale + 40,
        span: span - 80,
        source: Source::Glide(from, to),
        launch: Launch::Fan {
            angle: 0.0,
            spread: TAU,
            reach: (6.0, 90.0),
        },
        look: Look::Spark {
            tail: 0.05,
            halo: 3.0,
        },
        life: (0.6, 1.5),
        size: (1.8, 4.4),
        fall: 60.0,
        ..c.spark(
            c.by([50, 90, 150]),
            vec![(mix(color, WHITE, 0.6), color), (GOLD_LIGHT, GOLD)],
        )
    };
    script.emitters.extend([
        Emitter {
            look: Look::Twinkle,
            size: (12.0, 34.0),
            life: (0.5, 1.1),
            count: c.by([14, 24, 40]),
            colors: vec![(color, WHITE), (GOLD, GOLD_LIGHT)],
            fall: 20.0,
            ..dust.clone()
        },
        dust,
    ]);
}

/// 雪: 大小の結晶と粒が、静かに降る。
pub(super) fn snow(c: &mut Context) -> Script {
    let end = c.by([5600, 6800, 7900]);
    let mut script = Script::lasting(end);
    // 降り始めは、画面の全体にふわりと現れる。あとは上から降ってくる。
    let sky = c.field((-0.04, -0.08, 1.08, 0.86));
    let above = c.field((-0.06, -0.10, 1.12, 0.06));
    let grains = Emitter {
        source: sky,
        launch: Launch::Fan {
            angle: FRAC_PI_2,
            spread: 0.3,
            reach: (0.0, 20.0),
        },
        look: Look::Flake,
        life: (3.6, 5.8),
        size: (4.5, 10.5),
        aspect: (1.0, 1.0),
        drag: 1.6,
        fall: 145.0,
        glide: 28.0,
        drift: 16.0,
        colors: snow_colors(c),
        ..c.paper(c.by([66, 120, 190]))
    };
    let crystals = Emitter {
        count: c.by([10, 18, 28]),
        size: (14.0, 21.0),
        fall: 135.0,
        ..grains.clone()
    };
    let large = Emitter {
        count: c.by([3, 5, 9]),
        size: (26.0, 46.0),
        fall: 165.0,
        glide: 38.0,
        ..grains.clone()
    };
    let falling = |count: u32, e: &Emitter| Emitter {
        span: end - 3100,
        source: above,
        count,
        life: (4.6, 7.0),
        ..e.clone()
    };
    script.emitters.extend([
        falling(c.by([60, 130, 230]), &grains),
        falling(c.by([10, 20, 34]), &crystals),
        falling(c.by([3, 6, 10]), &large),
        grains,
        crystals,
        large,
    ]);
    c.gild(&mut script);
    script
}

/// 雪の色(本体、粒の縁取り)。
fn snow_colors(c: &Context) -> Vec<Pair> {
    let accent = c.palette.accent_light;
    if c.design.rare {
        return vec![
            (GOLD, GOLD_DEEP),
            (GOLD_LEAF, GOLD_DEEP),
            (GOLD, GOLD_DEEP),
            (mix(GOLD, accent, 0.4), GOLD_DEEP),
        ];
    }
    let ice = hex(0x86_c2_f2);
    let rim = hex(0x4f_94_d2).with_alpha(0.80);
    vec![
        (ice, rim),
        (hex(0xa4_d2_f6), rim),
        (hex(0x6a_ac_e8), rim),
        (mix(ice, accent, 0.10), mix(rim, accent, 0.10)),
    ]
}

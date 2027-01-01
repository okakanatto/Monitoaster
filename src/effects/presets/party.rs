//! にぎやかなエフェクト: トースター、風船、コイン、ハート、スタンプ。presets から呼ばれる。

#![forbid(unsafe_code)]

use super::super::balloon::Balloon;
use super::super::lettering::Lettering;
use super::super::palette::{GOLD, GOLD_LEAF, GOLD_LIGHT, Pair, WHITE, hex, mix, shade};
use super::super::particles::{Emitter, Launch, Look, Source};
use super::super::path::Period;
use super::super::props::Prop;
use super::super::stamp::{self, Stamp};
use super::super::toaster::{BRAND_AREA, SLOT, Slice, Toast, Toaster, Tones};
use super::{Context, RectF, SMOKE, Script, single_colors};
use crate::types::EffectKind;
use std::f32::consts::{FRAC_PI_2, TAU};

/// 真上。
const UP: f32 = -FRAC_PI_2;

/// トースター: 下からせり上がり、震えて焼き上がり、文言の入ったトーストが飛び出す。
pub(super) fn toaster(c: &mut Context) -> Script {
    let end = c.by([5400, 6800, 7900]);
    let pops: &[u32] = c.by([&[1250][..], &[1250, 1950], &[1250, 1750, 2250, 2750]]);
    let scale = c.px(c.by([0.84, 1.0, 1.16]));
    let (x, room) = c.seat(EffectKind::Toaster);
    let center = (x, c.h * 0.43);
    let half = c.px(c.by([172.0, 208.0, 244.0])).min(room * 0.44);
    let mut script = Script::lasting(end);
    for (i, &at) in pops.iter().enumerate() {
        // 1回目を最も大きくする。
        let power = if i == 0 { 1.0 } else { 0.72 };
        script.emitters.extend(toaster_pop(c, at, x, scale, power));
    }
    // 焼きたてのきらめき。
    script.emitters.push(Emitter {
        at: pops[0] + 820,
        span: 1500,
        source: Source::Disc {
            center,
            radius: half * 1.5,
        },
        ..c.twinkle(
            c.by([8, 14, 24]),
            vec![(c.palette.accent_light, WHITE), (GOLD, GOLD_LIGHT)],
        )
    });
    let (wheat, gold) = (
        Tones {
            crust: hex(0xa8_5c_20),
            crumb: hex(0xf6_ca_82),
        },
        Tones {
            crust: hex(0xc4_82_10),
            crumb: hex(0xff_d8_5e),
        },
    );
    script.props.push(Prop::Toaster(Box::new(Toaster {
        foot: (x, c.h),
        scale,
        body: c.rare(mix(c.palette.accent_light, hex(0xff_f4_dc), 0.10), GOLD),
        band: c.rare(hex(0xff_f8_ea), c.palette.accent),
        up: 420,
        pops: pops.to_vec(),
        leave: Period {
            from: end - 850,
            to: end - 20,
        },
        toast: Toast {
            center,
            half,
            flight: 950,
            brand: Lettering::new(&c.design.message, BRAND_AREA, 0.50, 4),
            ink: c.rare(hex(0x5a_2b_10), hex(0x8a_1c_18)),
            tones: c.rare(wheat, gold),
        },
        slices: slices(c, pops, x, scale),
    })));
    c.gild(&mut script);
    script
}

/// 2回目からの焼き上がりで、左右へ飛んでいく小さなトースト。`x` はトースターの中央。
fn slices(c: &mut Context, pops: &[u32], x: f32, scale: f32) -> Vec<Slice> {
    let mut slices = Vec::new();
    for (i, &at) in pops.iter().enumerate().skip(1) {
        for side in [-1.0, 1.0] {
            slices.push(Slice {
                at: at + if side > 0.0 { 60 } else { 0 },
                from: (x + side * 46.0 * scale, c.h + (SLOT + 40.0) * scale),
                speed: side * c.stretch.0 * (200.0 + 90.0 * i as f32 + 60.0 * c.rng.unit()),
                height: c.stretch.1 * c.rng.range((330.0, 520.0)),
                climb: c.rng.range((0.62, 0.74)),
                half: c.scale * c.rng.range((56.0, 74.0)),
                spin: side * c.rng.range((2.6, 3.8)),
            });
        }
    }
    slices
}

/// 焼き上がりの1回に口から出るもの: 閃光、紙吹雪、パンくず、煙。`power` は閃光の大きさと飛ばす勢いの倍率。
fn toaster_pop(c: &Context, at: u32, x: f32, scale: f32, power: f32) -> [Emitter; 4] {
    let mouth = (x, c.h + (SLOT - 10.0) * scale);
    let source = Source::Field(RectF {
        x: mouth.0 - 88.0 * scale,
        y: mouth.1,
        w: 176.0 * scale,
        h: 1.0,
    });
    let fan = |spread, reach| Launch::Fan {
        angle: UP,
        spread,
        reach,
    };
    [
        c.flare(at, mouth, 300.0 * power, 0.34, hex(0xff_d0_78)),
        Emitter {
            at,
            source,
            launch: fan(0.95, (160.0 * power, 900.0 * power)),
            ..c.paper(c.by([44, 76, 90]))
        },
        Emitter {
            at,
            source,
            launch: fan(0.8, (60.0, 420.0 * power)),
            size: (3.0, 7.0),
            fall: 420.0,
            glide: 12.0,
            colors: vec![
                (hex(0xb8_70_2a), hex(0xe8_b0_65)),
                (hex(0xe8_b0_65), hex(0x9a_58_1e)),
            ],
            ..c.paper(c.by([10, 14, 18]))
        },
        Emitter {
            at,
            span: 500,
            source,
            launch: fan(0.35, (40.0, 190.0)),
            ..c.puff(c.by([7, 9, 10]), (46.0, 92.0), SMOKE)
        },
    ]
}

/// 風船: 色とりどりの風船が、ゆれながら昇る。いくつかは途中ではじけて、中の紙吹雪が舞う。
pub(super) fn balloons(c: &mut Context) -> Script {
    let end = c.by([5200, 6600, 7800]);
    let count = c.by([10_u32, 18, 30]);
    let pops = c.by([2_u32, 4, 7]);
    let mut script = Script::lasting(end);
    // 横の位置は、等分した枠を飛び飛びに使い、続けて同じあたりから出ないようにする。
    let stride = c.by([7, 7, 11]);
    let first = c.rng.below(count as usize) as u32;
    let mut balloons: Vec<Balloon> = Vec::new();
    for i in 0..count {
        let slot = (first + i * stride) % count;
        let near = c.rng.unit();
        let climb = (4300.0 - 1300.0 * near) as u32;
        // 始めにまとめて出し、あとは少しずつ。
        let u = i as f32 / count as f32;
        let at = ((end - climb) as f32 * u.powf(1.25)) as u32;
        let colors = &c.palette.papers;
        // 1つ目は主役の色。
        let color = colors[(i as usize * 5) % colors.len()].0;
        // 大きな面に深い金を使うと、茶色に見えるので、明るい金に寄せる。
        let color = c.rare(color, mix(color, GOLD_LEAF, 0.45));
        let mut balloon = Balloon {
            x: c.w * (0.03 + 0.94 * (slot as f32 + 0.5 + 0.3 * c.rng.signed()) / count as f32),
            floor: c.h,
            size: c.px(44.0 + 44.0 * near),
            color,
            at,
            climb,
            phase: c.rng.unit() * TAU,
            pop: None,
        };
        // 早く出たものから、間を空けてはじける。
        let gap = count / pops;
        if i % gap == 1 && i / gap < pops {
            burst(c, &mut balloon, &mut script);
        }
        // 小さい(遠い)ものが先に並ぶように入れる。描く順になる。
        let place = balloons.partition_point(|b| b.size < balloon.size);
        balloons.insert(place, balloon);
    }
    script.props.extend(balloons.into_iter().map(Prop::Balloon));
    c.gild(&mut script);
    script
}

/// 風船がはじける時刻を決め、ゴムの切れ端と、中の紙吹雪を飛ばす。
fn burst(c: &mut Context, balloon: &mut Balloon, script: &mut Script) {
    let at = balloon.at + (balloon.climb as f32 * c.rng.range((0.42, 0.66))) as u32;
    balloon.pop = Some(at);
    let (center, _) = balloon.pose(at as f32);
    let scrap = Emitter {
        at,
        source: Source::Disc {
            center,
            radius: balloon.size * 0.5,
        },
        launch: Launch::Fan {
            angle: 0.0,
            spread: TAU,
            reach: (60.0, 210.0),
        },
        size: (9.0, 17.0),
        aspect: (0.8, 1.6),
        fall: 330.0,
        life: (1.0, 1.7),
        colors: vec![(balloon.color, shade(balloon.color, 0.72))],
        ..c.paper(10)
    };
    script.emitters.push(Emitter {
        at,
        source: scrap.source,
        launch: Launch::Fan {
            angle: 0.0,
            spread: TAU,
            reach: (60.0, 330.0),
        },
        size: (7.0, 14.0),
        life: (1.8, 2.8),
        ..c.paper(c.by([16, 22, 26]))
    });
    script.emitters.push(scrap);
}

/// コイン: 金貨が、下から噴水のように吹き上がり、回りながら落ちて弾む。レアでは小判になる。
pub(super) fn coins(c: &mut Context) -> Script {
    let mut script = Script::lasting(c.by([4200, 5400, 7000]));
    let span = c.by([1500, 2500, 3900]);
    // 吹き出し口。画面の下の中央。
    let mouth = Source::Field(RectF {
        x: c.w * 0.5 - c.px(60.0),
        y: c.h + c.px(30.0),
        w: c.px(120.0),
        h: 1.0,
    });
    script.emitters.extend([
        c.flare(0, c.at(0.5, 1.0), 420.0, 0.5, hex(0xff_d8_70)),
        // 吹き上がる光の粒。
        Emitter {
            span,
            source: mouth,
            launch: Launch::Fan {
                angle: UP,
                spread: 0.42,
                reach: (300.0, 1100.0),
            },
            life: (0.7, 1.3),
            size: (2.4, 4.6),
            look: Look::Spark {
                tail: 0.10,
                halo: 3.0,
            },
            zoom: c.zoom_filling_screen(),
            ..c.spark(
                c.by([30, 64, 120]),
                vec![
                    (c.palette.accent_light, c.palette.accent_light),
                    (GOLD_LIGHT, GOLD),
                ],
            )
        },
    ]);
    script.emitters.extend(coin_fountain(c, mouth, span));
    script.emitters.push(Emitter {
        at: 300,
        span,
        source: c.field((0.18, 0.12, 0.64, 0.70)),
        size: (16.0, 38.0),
        ..c.twinkle(c.by([10, 20, 36]), vec![(GOLD, GOLD_LIGHT), (GOLD, WHITE)])
    });
    c.gild(&mut script);
    script
}

/// `mouth` から吹き上がる金貨。始めにどっと、あとは `span` の間じゅう続く。
fn coin_fountain(c: &Context, mouth: Source, span: u32) -> [Emitter; 3] {
    /// 空気抵抗は小さくし、放物線を描かせる。落ちる速さは、重力 ÷ 抵抗。
    const DRAG: f32 = 0.5;
    const GRAVITY: f32 = 1750.0;
    // 高さ h まで上がる速さは √(2・重力・h)。止まるまでに進む距離は、速さ ÷ 抵抗。
    let reach = |height: f32| (2.0 * GRAVITY * height).sqrt() / DRAG;
    let blow = |spread, low, high| Launch::Fan {
        angle: UP,
        spread,
        reach: (reach(low), reach(high)),
    };
    let first = Emitter {
        span: 260,
        count: c.by([20, 34, 46]),
        source: mouth,
        launch: blow(0.40, 520.0, 1080.0),
        look: Look::Coin {
            oval: c.design.rare,
        },
        life: (3.4, 3.8),
        size: (17.0, 31.0),
        aspect: (1.0, 1.0),
        drag: DRAG,
        fall: GRAVITY / DRAG,
        glide: 0.0,
        // colors は使わない。金貨の色は、motifs が持っている。
        ..c.paper(0)
    };
    let rest = Emitter {
        at: 260,
        span: span - 260,
        count: c.by([30, 72, 134]),
        ..first.clone()
    };
    // 手前の大きな金貨。
    let large = Emitter {
        at: 120,
        span: span - 400,
        count: c.by([3, 7, 13]),
        size: (40.0, 52.0),
        launch: blow(0.50, 440.0, 860.0),
        ..first.clone()
    };
    [first, rest, large]
}

/// ハート: 大小のハートが、下からふくらみながら、ゆらゆら昇る。
pub(super) fn hearts(c: &mut Context) -> Script {
    let mut script = Script::lasting(c.by([5000, 6200, 7600]));
    let span = c.by([2100, 3200, 4500]);
    let rising = Emitter {
        span,
        source: Source::Field(RectF {
            x: c.w * 0.03,
            y: c.h + c.px(30.0),
            w: c.w * 0.94,
            h: c.px(30.0),
        }),
        launch: Launch::Fan {
            angle: UP,
            spread: 0.25,
            reach: (60.0, 420.0),
        },
        look: Look::Heart,
        life: (2.6, 4.2),
        aspect: (1.0, 1.0),
        size: (18.0, 34.0),
        drag: 2.0,
        fall: -200.0,
        glide: 42.0,
        colors: heart_colors(c),
        ..c.paper(c.by([30, 66, 116]))
    };
    script.emitters.extend([
        rising.clone(),
        // 始めに、画面の半ばまで一気に舞い上がる分。
        Emitter {
            span: 220,
            count: c.by([14, 26, 38]),
            launch: Launch::Fan {
                angle: UP,
                spread: 0.30,
                reach: (220.0, 860.0),
            },
            ..rising.clone()
        },
        // 大きいものと、手前の特大のもの。
        Emitter {
            at: 160,
            count: c.by([5, 9, 15]),
            size: (48.0, 74.0),
            fall: -230.0,
            ..rising.clone()
        },
        Emitter {
            at: 500,
            span: span * 3 / 4,
            count: c.by([1, 3, 5]),
            size: (96.0, 124.0),
            fall: -190.0,
            glide: 30.0,
            ..rising
        },
        Emitter {
            at: 300,
            span,
            source: c.field((0.05, 0.15, 0.90, 0.75)),
            ..c.twinkle(
                c.by([8, 16, 28]),
                vec![(c.palette.accent_light, WHITE), (hex(0xff_86_ab), WHITE)],
            )
        },
    ]);
    c.gild(&mut script);
    script
}

/// ハートの色。
fn heart_colors(c: &Context) -> Vec<Pair> {
    let accent = c.palette.accent_light;
    if c.design.rare {
        single_colors(&[GOLD, GOLD_LEAF, hex(0xe0_9a_12), accent])
    } else {
        single_colors(&[
            hex(0xff_4d_7e),
            hex(0xf2_2f_52),
            hex(0xff_86_ab),
            hex(0xff_6a_6a),
            accent,
        ])
    }
}

/// スタンプ: 判が画面の真ん中に押され、文言の入った印影が残る。
pub(super) fn stamp(c: &mut Context) -> Script {
    let end = c.by([4200, 5200, 6400]);
    let press = 420;
    let scale = c.px(c.by([0.82, 1.0, 1.18]));
    let (x, room) = c.seat(EffectKind::Stamp);
    let center = (x, c.h * 0.47);
    // 文字の左右に、枠と余白の分を残す。
    let width = (room * 0.90 / scale - 116.0).clamp(60.0, 640.0);
    let words = Lettering::new(&c.design.message, (width, 270.0), 168.0, 3);
    // 印影の幅と高さの半分。文言がなければ、チェックの印に合わせる。
    let half = words.as_ref().map_or((130.0, 120.0), |w| {
        ((w.width / 2.0 + 58.0).max(150.0), w.height() / 2.0 + 48.0)
    });
    let mut script = Script::lasting(end);
    let edge = Source::Disc {
        center,
        radius: stamp::burst_radius(half) * scale,
    };
    script.emitters.extend(stamp_burst(c, press, edge));
    // 押したあとの余韻。
    script.emitters.push(Emitter {
        at: press + 500,
        span: end - press - 1900,
        source: Source::Disc {
            center,
            radius: c.px(430.0),
        },
        ..c.twinkle(
            c.by([8, 14, 24]),
            vec![(c.palette.accent_light, WHITE), (GOLD, GOLD_LIGHT)],
        )
    });
    script.props.push(Prop::Stamp(Box::new(Stamp {
        center,
        scale,
        tilt: -0.10,
        half,
        press,
        lift: press + 260,
        leave: Period {
            from: end - 650,
            to: end,
        },
        words,
        ink: c.rare(hex(0xd9_28_34), GOLD_LIGHT),
        paper: c.rare(hex(0xff_fb_f4), hex(0xa8_14_28)),
        accent: c.rare(c.palette.accent_light, GOLD),
    })));
    c.gild(&mut script);
    script
}

/// 判を押した瞬間に、まわりへ広がるもの: 煙、紙吹雪、火花。
fn stamp_burst(c: &Context, at: u32, source: Source) -> [Emitter; 3] {
    let around = |reach| Launch::Fan {
        angle: 0.0,
        spread: TAU,
        reach,
    };
    [
        Emitter {
            at,
            source,
            launch: around((120.0, 420.0)),
            zoom: c.zoom_filling_screen(),
            ..c.puff(c.by([10, 14, 18]), (60.0, 130.0), SMOKE)
        },
        Emitter {
            at,
            source,
            launch: around((140.0, 760.0)),
            ..c.paper(c.by([46, 84, 140]))
        },
        Emitter {
            at,
            source,
            launch: around((180.0, 560.0)),
            zoom: c.zoom_filling_screen(),
            ..c.spark(
                c.by([14, 24, 40]),
                vec![
                    (c.palette.accent_light, c.palette.accent_light),
                    (GOLD_LIGHT, GOLD),
                ],
            )
        },
    ]
}

//! 紙の舞うエフェクト: クラッカー、紙吹雪、くす玉。presets から呼ばれる。

#![forbid(unsafe_code)]

use super::super::kusudama::{CLOTH_DROP, Cloth, Kusudama, Layout};
use super::super::palette::{GOLD, GOLD_DEEP, GOLD_LIGHT, hex};
use super::super::particles::{Emitter, Launch, Source};
use super::super::path::Period;
use super::super::props::{Prop, Tube};
use super::{Context, RectF, SMOKE, Script};
use crate::types::EffectKind;
use std::f32::consts::{FRAC_PI_2, PI};

/// クラッカー: 下の両隅の筒が、時間差で破裂する。紙テープと紙吹雪が、扇状に飛び出す。
pub(super) fn cracker(c: &mut Context) -> Script {
    /// 真ん中へ向けた角度(ラジアン)。
    const AIM: f32 = 0.97;
    let mut script = Script::lasting(c.by([4600, 6000, 7600]));
    // (左の筒の破裂、右の筒の破裂)。強いほど何度も鳴らす。
    let [left, right]: [&[u32]; 2] = c.by([
        [&[90], &[330]],
        [&[90, 1050], &[300, 1330]],
        [&[90, 950, 1900], &[270, 1180, 1900]],
    ]);
    for (foot, angle, shots) in [
        (c.px(26.0), -AIM, left),
        (c.w - c.px(26.0), AIM - PI, right),
    ] {
        let tube = tube(c, foot, angle, shots);
        for (i, &at) in shots.iter().enumerate() {
            // 1発目を最も大きくし、あとの発は少し控えて、山を作る。
            let power = if i == 0 { 1.0 } else { 0.86 };
            let shot = cracker_shot(c, at, tube.muzzle(), angle, power);
            script.emitters.extend(shot);
        }
        script.props.push(Prop::Tube(tube));
    }
    c.gild(&mut script);
    script
}

/// クラッカーの筒。`foot` はとがった端の横の位置、`angle` は紙を飛ばす向き。
fn tube(c: &Context, foot: f32, angle: f32, shots: &[u32]) -> Tube {
    let (sin, cos) = angle.sin_cos();
    let length = c.px(c.by([170.0, 200.0, 235.0]));
    Tube {
        tip: (foot, c.h - c.px(8.0)),
        // 筒の向きは、画面に合わせて伸ばした後の、紙の飛ぶ向きにそろえる。
        angle: (sin * c.stretch.1).atan2(cos * c.stretch.0),
        length,
        mouth: length * 0.30,
        stripes: c.rare(
            (c.palette.accent, hex(0xf4_4b_55)),
            (GOLD, c.palette.accent),
        ),
        shots: shots.to_vec(),
        leave: shots.last().map_or(0, |s| s + 700),
    }
}

/// クラッカーの1回の破裂: 煙、閃光、紙吹雪、紙テープ、火花。`power` は飛ばす勢いの倍率。
fn cracker_shot(c: &Context, at: u32, muzzle: (f32, f32), angle: f32, power: f32) -> [Emitter; 5] {
    let source = Source::Point(muzzle);
    let fan = |spread, reach| Launch::Fan {
        angle,
        spread,
        reach,
    };
    [
        Emitter {
            at,
            source,
            launch: fan(0.8, (20.0, 300.0)),
            ..c.puff(9, (45.0, 130.0), SMOKE)
        },
        c.flare(at, muzzle, 230.0, 0.30, hex(0xff_d9_80)),
        Emitter {
            at,
            source,
            launch: fan(0.68, (240.0 * power, 1220.0 * power)),
            ..c.paper(c.by([64, 84, 98]))
        },
        Emitter {
            at,
            source,
            launch: fan(0.50, (620.0 * power, 1160.0 * power)),
            ..c.tape(c.by([3, 4, 5]))
        },
        Emitter {
            at,
            source,
            launch: fan(0.55, (220.0, 620.0)),
            zoom: c.zoom_filling_screen(),
            ..c.spark(c.by([8, 12, 16]), vec![(GOLD, GOLD_DEEP)])
        },
    ]
}

/// 紙吹雪: 画面の上端から、色紙がひらひら回りながら降る。
pub(super) fn confetti(c: &mut Context) -> Script {
    let mut script = Script::lasting(c.by([5000, 6400, 7900]));
    let span = c.by([1900, 2900, 4100]);
    // 画面の上端の外、`depth` の高さまで。
    let above = |depth: f32| {
        Source::Field(RectF {
            x: -c.w * 0.04,
            y: -c.px(depth),
            w: c.w * 1.08,
            h: c.px(depth - 20.0),
        })
    };
    // 出た直後は速く、すぐに落ちる速さに落ち着く。最初の1枚が見えるまでを短くする。
    let toss = Launch::Fan {
        angle: FRAC_PI_2,
        spread: 0.5,
        reach: (60.0, 420.0),
    };
    let falling = Emitter {
        span,
        source: above(60.0),
        launch: toss,
        fall: 285.0,
        glide: 95.0,
        size: (10.0, 23.0),
        life: (4.0, 5.2),
        ..c.paper(c.by([110, 250, 460]))
    };
    script.emitters.extend([
        // 奥の小さな紙。遅く落ちて、奥行きが出る。
        Emitter {
            fall: 170.0,
            size: (6.0, 9.0),
            count: falling.count / 3,
            ..falling.clone()
        },
        // 始めの一降り。勢いよく降らせて、すぐに画面の半ばまで届かせる。
        Emitter {
            span: 0,
            count: c.by([36, 64, 90]),
            source: above(420.0),
            launch: Launch::Fan {
                angle: FRAC_PI_2,
                spread: 0.6,
                reach: (260.0, 860.0),
            },
            ..falling.clone()
        },
        falling,
    ]);
    let tapes = c.by(c.rare([0, 5, 12], [5, 9, 16]));
    if tapes > 0 {
        script.emitters.push(Emitter {
            at: 200,
            span,
            source: above(60.0),
            launch: toss,
            fall: 240.0,
            life: (4.0, 5.2),
            ..c.tape(tapes)
        });
    }
    c.gild(&mut script);
    script
}

/// くす玉: 上部中央の玉が揺れて割れ、殻が左右に開き、垂れ幕が伸びて、紙吹雪が落ちる。
pub(super) fn kusudama(c: &mut Context) -> Script {
    let end = c.by([5600, 6800, 7900]);
    let open = 880;
    let radius = c.px(c.by([92.0, 108.0, 126.0]));
    // 画面の上部中央にはバナーが出るので、玉はその下に下げる。
    let center = (
        c.seat(EffectKind::Kusudama).0,
        (c.h * 0.235).max(radius * 1.6),
    );
    let mut script = Script::lasting(end);
    script
        .emitters
        .extend(kusudama_spill(c, open, center, radius));
    let red = hex(0xe5_3a_40);
    script.props.push(Prop::Kusudama(Box::new(Kusudama {
        center,
        radius,
        open_at: open,
        leave: Period {
            from: end - 800,
            to: end,
        },
        shell: c.rare(red, GOLD),
        trim: c.rare(GOLD, hex(0xff_f0_bc)),
        band: c.palette.accent,
        cloth: kusudama_cloth(c, center.1 - radius + radius * CLOTH_DROP),
    })));
    c.gild(&mut script);
    script
}

/// 垂れ幕。`top` は布の上端の高さ。文言が空なら `None`。
fn kusudama_cloth(c: &Context, top: f32) -> Option<Cloth> {
    let size = c.by([70.0, 86.0, 104.0]);
    // 布の上下の余白の分だけ、文字に使える高さを減らす。
    let room = c.h * 0.95 - top - c.px(size) * 1.5;
    let layout = Layout::new(&c.design.message, room, (c.px(42.0), c.px(size)))?;
    Some(Cloth {
        layout,
        unroll_ms: 850,
        color: c.rare(hex(0xff_fb_f0), hex(0xb0_16_2c)),
        border: c.rare(c.palette.accent, GOLD),
        ink: c.rare(hex(0x2a_16_14), hex(0xff_e4_96)),
    })
}

/// 割れたくす玉からこぼれるもの: 閃光、紙吹雪、紙テープ、火花。
fn kusudama_spill(c: &Context, open: u32, center: (f32, f32), radius: f32) -> [Emitter; 5] {
    let source = Source::Disc {
        center: (center.0, center.1 + radius * 0.35),
        radius: radius * 0.45,
    };
    let spill = |spread, reach| Launch::Fan {
        angle: FRAC_PI_2,
        spread,
        reach,
    };
    let paper = c.by([56, 110, 200]);
    [
        c.flare(open, center, 330.0, 0.40, hex(0xff_e6_a0)),
        // 割れた勢いで、左右に大きく飛び散る。
        Emitter {
            at: open,
            source,
            launch: spill(2.3, (120.0, 640.0)),
            fall: 190.0,
            ..c.paper(paper)
        },
        // 残りが、しばらくこぼれ落ちる。
        Emitter {
            at: open + 120,
            span: c.by([900, 1500, 2300]),
            source,
            launch: spill(1.5, (60.0, 330.0)),
            fall: 200.0,
            ..c.paper(paper * 3 / 4)
        },
        Emitter {
            at: open,
            source,
            launch: spill(1.9, (330.0, 700.0)),
            fall: 170.0,
            ..c.tape(c.by([4, 7, 11]))
        },
        Emitter {
            at: open,
            source,
            launch: spill(2.6, (120.0, 460.0)),
            ..c.spark(c.by([12, 20, 30]), vec![(GOLD_LIGHT, GOLD)])
        },
    ]
}

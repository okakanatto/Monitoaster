//! 光のエフェクト: スポットライト、フラッシュ、ネオン。presets から呼ばれる。

#![forbid(unsafe_code)]

use super::super::Color;
use super::super::palette::{GOLD, GOLD_LIGHT, WHITE, mix, shade, turn_hue};
use super::super::particles::{Emitter, Launch, Look, Source};
use super::super::path::{Rim, Run, Track};
use super::super::props::{Comet, Halo, Iris, Prop, Veil, Wash, grow};
use super::{Context, RectF, Script};
use std::f32::consts::{FRAC_PI_2, TAU};

/// スポットライト: 全体が暗くなり、監視していた範囲だけが明るく残る。
pub(super) fn spotlight(c: &mut Context) -> Script {
    let end = c.by([3600, 4800, 6400]);
    let mut script = Script::lasting(end);
    let Some(region) = visible_region(c) else {
        // 範囲のない画面は、少し暗くするだけ。範囲のある画面へ目を向けてもらう。
        script.props.push(Prop::Veil(Veil {
            alpha: Track::swell(0, 450, end, 800, c.by([0.20, 0.28, 0.36])),
            hole: None,
        }));
        return script;
    };
    let iris = Iris {
        from: c.whole_screen(),
        to: region,
        close_ms: 520,
        feather: c.px(26.0),
    };
    let color = c.rare(c.palette.accent_light, GOLD);
    script.props.push(Prop::Veil(Veil {
        alpha: Track::swell(0, 520, end, 800, c.by([0.46, 0.60, 0.72])),
        hole: Some(iris),
    }));
    script.props.push(Prop::Halo(Halo {
        iris,
        width: c.px(c.by([3.0, 4.0, 5.5])),
        color,
        alpha: Track::swell(60, 500, end, 700, 1.0),
        beat_ms: 1500,
        rings: c.by([1, 2, 3]),
        ring_reach: c.px(c.by([60.0, 95.0, 150.0])),
    }));
    // 枠から立ちのぼる光の粒。
    let from = 420;
    script.emitters.push(Emitter {
        at: from,
        span: end - from - 900,
        source: Source::Rim(Rim::new(grow(region, c.px(6.0)), 0.0)),
        launch: Launch::Fan {
            angle: -FRAC_PI_2,
            spread: 0.9,
            reach: (10.0, 70.0),
        },
        life: (0.8, 1.6),
        size: (1.6, 3.4),
        fall: -34.0,
        look: Look::Spark {
            tail: 0.0,
            halo: 3.5,
        },
        ..c.spark(
            c.by([26, 60, 130]),
            vec![
                (c.palette.accent_light, color),
                (GOLD_LIGHT, c.palette.accent_light),
            ],
        )
    });
    c.gild(&mut script);
    script
}

/// 照らす矩形。このモニターに見える部分に余白を付ける。見える部分がなければ `None`。
fn visible_region(c: &Context) -> Option<RectF> {
    let r = c.region?;
    if ![r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) {
        return None;
    }
    let clip = |from: f32, len: f32, limit: f32| {
        let (a, b) = (from.max(0.0), (from + len).min(limit));
        (len > 0.0 && b > a).then_some((a, b))
    };
    let (x0, x1) = clip(r.x, r.w, c.w)?;
    let (y0, y1) = clip(r.y, r.h, c.h)?;
    // 極端に小さい範囲でも目に留まる大きさまで広げ、枠が画面の外に出ないように収める。
    let pad = c.px(26.0);
    let fit = |a: f32, b: f32, least: f32, limit: f32| {
        let half = ((b - a) / 2.0 + pad).max(least / 2.0);
        let mid = (a + b) / 2.0;
        let edge = c.px(8.0).min(limit * 0.1);
        let from = (mid - half).max(edge);
        let to = (mid + half).min(limit - edge);
        (from, (to - from).max(1.0))
    };
    let (x, w) = fit(x0, x1, c.px(150.0), c.w);
    let (y, h) = fit(y0, y1, c.px(96.0), c.h);
    Some(RectF { x, y, w, h })
}

/// フラッシュの、明るさの山の間隔(ミリ秒)。
///
/// 光過敏の人のために、山は 1.1 秒に1つにする。上限の「1秒に3回」より十分に遅い。
const BEAT: u32 = 1100;

/// フラッシュ: 画面全体が、主役の色でゆっくり明滅する。
pub(super) fn flash(c: &mut Context) -> Script {
    let beats = c.by([2, 3, 5]);
    let mut script = Script::lasting(beats * BEAT);
    script.props.push(Prop::Wash(Wash {
        color: c.rare(c.palette.accent, GOLD),
        corner: c.palette.accent,
        alpha: flash_track(beats, c.by([0.20, 0.27, 0.34])),
        size: (c.w, c.h),
    }));
    // 山に合わせて、光の粒がきらめく。
    let tint = shade(c.palette.accent_light, 0.8);
    for i in 0..beats {
        script.emitters.push(Emitter {
            at: i * BEAT + 60,
            span: 420,
            source: c.field((0.04, 0.06, 0.92, 0.88)),
            size: (16.0, 40.0),
            life: (0.35, 0.6),
            ..c.twinkle(c.by([10, 18, 30]), vec![(tint, c.palette.accent_light)])
        });
    }
    if c.design.rare {
        // 金箔が舞い降りる。主役の色(黄)は金色に近く、色だけではふつうのフラッシュと見分けにくい。
        script.emitters.push(Emitter {
            span: script.end / 2,
            source: c.field((0.0, -0.06, 1.0, 0.04)),
            launch: Launch::Fan {
                angle: FRAC_PI_2,
                spread: 0.6,
                reach: (100.0, 700.0),
            },
            ..c.paper(c.by([60, 110, 190]))
        });
    }
    c.gild(&mut script);
    script
}

/// フラッシュの不透明度の時間変化。`beats` 個の山で、後の山ほど低くして、余韻を残す。
fn flash_track(beats: u32, peak: f32) -> Track {
    let mut keys = vec![(0, 0.0)];
    for i in 0..beats {
        let k = 1.0 - 0.45 * i as f32 / beats as f32;
        let last = i + 1 == beats;
        keys.push((i * BEAT + 380, peak * k));
        keys.push(((i + 1) * BEAT, if last { 0.0 } else { peak * 0.12 }));
    }
    Track::new(keys)
}

/// ネオン: 画面の縁を、光が尾を引いて走る。
pub(super) fn neon(c: &mut Context) -> Script {
    let runners = c.by([1_u32, 2, 3]) + u32::from(c.design.rare);
    let end = c.by([3350, 4950, 6750]);
    let width = c.px(c.by([8.0, 10.5, 13.0]));
    let inset = width * 1.5;
    let rim = Rim::new(
        RectF {
            x: inset,
            y: inset,
            w: (c.w - inset * 2.0).max(1.0),
            h: (c.h - inset * 2.0).max(1.0),
        },
        c.px(60.0),
    );
    let accent = c.palette.accent_light;
    let mut script = Script::lasting(end);
    for i in 0..runners {
        // 1本目は主役の色(レアでは金)。ほかは色相を回して、1本ずつ見分けられるようにする。
        let color = c.rare(
            turn_hue(accent, [0.0, 150.0, -70.0, 40.0][i as usize % 4]),
            [GOLD, accent, GOLD_LIGHT, GOLD][i as usize % 4],
        );
        let run = Run {
            rim,
            start: i as f32 / runners as f32,
            laps: c.by([1.25, 2.0, 3.0]),
            at: 0,
            span: end,
        };
        script.props.push(Prop::Comet(Comet {
            run,
            tail: (0.56 / runners as f32).min(0.30),
            width,
            color,
            alpha: Track::swell(0, 160, end, 700, 1.0),
            backlight: (i == 0).then(|| c.whole_screen()),
        }));
        script.emitters.push(neon_sparks(c, run, color));
    }
    c.gild(&mut script);
    script
}

/// 縁を走る光の先頭がこぼす火花。
fn neon_sparks(c: &Context, run: Run, color: Color) -> Emitter {
    Emitter {
        at: 60,
        span: run.span - 700,
        source: Source::Run(run),
        launch: Launch::Fan {
            angle: 0.0,
            spread: TAU,
            reach: (10.0, 90.0),
        },
        life: (0.4, 0.9),
        size: (2.4, 5.0),
        look: Look::Spark {
            tail: 0.08,
            halo: 3.0,
        },
        fall: 90.0,
        ..c.spark(c.by([26, 46, 80]), vec![(mix(color, WHITE, 0.5), color)])
    }
}

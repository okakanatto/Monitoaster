//! 花火。presets から呼ばれる。

#![forbid(unsafe_code)]

use super::super::Color;
use super::super::palette::{GOLD, GOLD_LIGHT, WHITE, hex, mix, turn_hue};
use super::super::particles::{Emitter, Launch, Look, Source};
use super::super::path::Track;
use super::super::props::{Prop, Veil};
use super::{Context, SMOKE, Script};
use std::f32::consts::FRAC_PI_2;

/// 花火の型。
#[derive(Clone, Copy, PartialEq)]
enum Bloom {
    /// 菊: 星が尾を引いて、丸く開く。
    Kiku,
    /// 牡丹: 尾がなく、光の粒が咲く。
    Botan,
    /// 輪: 傾いた輪と、芯。
    Ring,
    /// しだれ: 金色の長い尾が、柳のように垂れる。
    Willow,
    /// 錦冠: しだれをさらに大きく、長く、濃くしたもの。レアの締めに使う。
    Crown,
}

/// 花火の1発。
struct Shell {
    /// 打ち上げる時刻と、開くまでの時間。
    at: u32,
    rise: u32,
    /// 開く位置。
    top: (f32, f32),
    /// 開いたときの半径。
    radius: f32,
    bloom: Bloom,
    /// 星の数。
    stars: u32,
    colors: ShellColors,
}

/// 花火の色。
struct ShellColors {
    /// 星が開いたときの色と、消えるまでに移っていく色。
    start: Color,
    end: Color,
    /// 中に咲く、小さな芯の色。
    core: Color,
}

impl Shell {
    /// 開く時刻。
    fn burst(&self) -> u32 {
        self.at + self.rise
    }
}

/// 花火: 下から打ち上がり、上空で放射状に開いて、尾を引きながら消える。
pub(super) fn fireworks(c: &mut Context) -> Script {
    let count = c.by([3_u32, 4, 5]);
    // レアでは、最後に特大の1発を足す分、間を詰める。
    let gap = c.by(c.rare([800, 760, 720], [800, 740, 640]));
    let (small, large) = c.by([(215.0, 265.0), (250.0, 340.0), (290.0, 420.0)]);
    let stars = c.by([72, 110, 150]);
    // 終わる時刻は、打ち上げるたびに延ばす。
    let mut script = Script::default();

    let first = c.rng.below(count as usize) as u32;
    let blooms = [Bloom::Kiku, Bloom::Ring, Bloom::Willow, Bloom::Botan];
    let turn = c.rng.below(blooms.len());
    for i in 0..count {
        let place = slot(first, i, count) as f32 + 0.5 + 0.22 * c.rng.signed();
        let height = c.rng.range((0.22, 0.42));
        // 最後の1発は、主役の色(光の配色の先頭)の菊で、いちばん大きく開く。
        let last = i + 1 == count;
        let (bloom, hue) = if last {
            (Bloom::Kiku, 0)
        } else {
            let (i, others) = (i as usize, c.palette.lights.len() - 1);
            (blooms[(turn + i) % blooms.len()], 1 + i % others)
        };
        let colors = shell_colors(c, bloom, hue);
        let radius = if last {
            large
        } else {
            small + (large - small) * c.rng.unit() * 0.7
        };
        let shell = Shell {
            at: i * gap,
            rise: 640,
            top: c.at(0.16 + 0.68 * place / count as f32, height),
            radius,
            bloom,
            stars,
            colors,
        };
        shoot(c, &shell, &mut script);
    }
    if c.design.rare {
        shoot_finale(c, count * gap + 120, &mut script);
    }
    // 夜の色で暗くして、明るい画面でも光が見えるようにする。
    script.props.push(Prop::Veil(Veil {
        alpha: Track::swell(0, 450, script.end, 1100, c.by([0.46, 0.60, 0.70])),
        hole: None,
    }));
    c.gild(&mut script);
    script
}

/// `count` 発のうち `i` 発目が開く、横に等分した枠の番号。`first` は1発目の枠。
///
/// 枠を1つずつ使い、続けて同じあたりに開かないよう、1つ飛ばしで回る。
fn slot(first: u32, i: u32, count: u32) -> u32 {
    let slot = (first + i * 2) % count;
    // 発数が偶数だと、途中で1発目の枠に戻る。そこからは1つずらす。
    if count.is_multiple_of(2) && i >= count / 2 {
        (slot + 1) % count
    } else {
        slot
    }
}

/// 光の配色の `hue` 番目で開く花火の色。しだれは、どの色でも金色に燃える。
fn shell_colors(c: &mut Context, bloom: Bloom, hue: usize) -> ShellColors {
    let lights = &c.palette.lights;
    let (color, next) = (lights[hue], lights[(hue + 1) % lights.len()]);
    // 隣り合う色相へ移す。離れた色へ混ぜていくと、途中で濁った灰色になる。
    let tint = turn_hue(color, if c.rng.unit() < 0.5 { 38.0 } else { -38.0 });
    match bloom {
        Bloom::Willow | Bloom::Crown => ShellColors {
            start: GOLD_LIGHT,
            end: hex(0xe0_8a_1a),
            core: color,
        },
        Bloom::Kiku | Bloom::Botan | Bloom::Ring => ShellColors {
            start: color,
            end: c.rare(tint, GOLD),
            core: next,
        },
    }
}

/// レアの締めの、特大の花火。画面を覆うほどの錦冠に、菊と、主役の色の輪を重ねる。
fn shoot_finale(c: &mut Context, at: u32, script: &mut Script) {
    let accent = c.palette.accent_light;
    for (bloom, k, stars, [start, end, core]) in [
        (
            Bloom::Crown,
            1.0,
            [80, 100, 150],
            [GOLD_LIGHT, GOLD, accent],
        ),
        (Bloom::Kiku, 0.62, [44, 60, 90], [GOLD_LIGHT, GOLD, accent]),
        (
            Bloom::Ring,
            0.80,
            [56, 72, 104],
            [accent, WHITE, GOLD_LIGHT],
        ),
    ] {
        let shell = Shell {
            at,
            rise: 760,
            top: c.at(0.5, 0.36),
            radius: c.by([470.0, 560.0, 640.0]) * k,
            bloom,
            stars: c.by(stars),
            colors: ShellColors { start, end, core },
        };
        shoot(c, &shell, script);
    }
}

/// 花火を1発打ち上げる。
fn shoot(c: &mut Context, shell: &Shell, script: &mut Script) {
    script.emitters.extend(rising(c, shell));
    script.emitters.extend(flash_and_smoke(c, shell));
    let stars = stars(c, shell);
    // 星が消え終わるまでは、終わらない。
    let gone = shell.burst() + (stars.life.1 * 1000.0) as u32;
    script.end = script.end.max(gone);
    script.emitters.push(stars);
    if !matches!(shell.bloom, Bloom::Willow | Bloom::Crown) {
        script.emitters.push(core(c, shell));
    }
    script.emitters.push(glitter(c, shell));
}

/// 打ち上がる玉と、玉がこぼす火の粉。
fn rising(c: &mut Context, shell: &Shell) -> [Emitter; 2] {
    /// 玉の空気抵抗。ほとんどなくし、投げ上げた物と同じように止まらせる。
    const THIN: f32 = 0.05;
    let Shell { at, rise, top, .. } = *shell;
    // 少し斜めに上がる。
    let foot = (top.0 + c.px(70.0) * c.rng.signed(), c.h + c.px(20.0));
    let secs = rise as f32 / 1000.0;
    let (dx, dy) = ((top.0 - foot.0) / c.scale, (foot.1 - top.1) / c.scale);
    // 高さ h でちょうど止まる重力は 2h/t²、初速は 2h/t。Emitter には、どちらも空気抵抗で割って渡す。
    let reach = (2.0 * dy).hypot(dx) / secs / THIN;
    let ball = Emitter {
        at,
        source: Source::Point(foot),
        launch: Launch::Fan {
            angle: (-2.0 * dy).atan2(dx),
            spread: 0.0,
            reach: (reach, reach),
        },
        look: Look::Spark {
            tail: 0.16,
            halo: 5.0,
        },
        life: (secs, secs),
        size: (4.2, 4.2),
        drag: THIN,
        fall: 2.0 * dy / (secs * secs) / THIN,
        ..c.spark(1, vec![(GOLD_LIGHT, GOLD_LIGHT)])
    };
    let sparks = Emitter {
        at,
        span: rise * 9 / 10,
        source: Source::Rise(foot, top),
        launch: Launch::Fan {
            angle: FRAC_PI_2,
            spread: 1.6,
            reach: (2.0, 22.0),
        },
        life: (0.25, 0.6),
        size: (1.2, 2.4),
        ..c.spark(c.by([16, 22, 28]), vec![(GOLD_LIGHT, GOLD)])
    };
    [ball, sparks]
}

/// 開く瞬間の光と、色に染まった煙。
fn flash_and_smoke(c: &Context, shell: &Shell) -> [Emitter; 2] {
    let radius = shell.radius;
    let light = mix(shell.colors.start, WHITE, 0.25);
    let flash = c.flare(shell.burst(), shell.top, radius * 1.05, 0.42, light);
    let smoke = Emitter {
        at: shell.burst(),
        source: Source::Point(shell.top),
        launch: Launch::Sphere {
            reach: radius * 0.45,
            jitter: 0.3,
        },
        life: (1.2, 1.9),
        ..c.puff(
            5,
            (radius * 0.45, radius * 0.7),
            mix(SMOKE, shell.colors.end, 0.5).with_alpha(0.16),
        )
    };
    [flash, smoke]
}

/// 開いた星。型ごとに、開き方、尾の長さ、残る時間が違う。
fn stars(c: &mut Context, shell: &Shell) -> Emitter {
    let radius = shell.radius;
    let ball = |reach, jitter| Launch::Sphere { reach, jitter };
    let star = Emitter {
        at: shell.burst(),
        source: Source::Point(shell.top),
        ..c.spark(shell.stars, vec![(shell.colors.start, shell.colors.end)])
    };
    match shell.bloom {
        Bloom::Kiku => Emitter {
            launch: ball(radius, 0.05),
            look: Look::Spark {
                tail: 0.40,
                halo: 0.0,
            },
            life: (1.35, 1.9),
            size: (3.2, 4.6),
            drag: 2.7,
            fall: 62.0,
            ..star
        },
        Bloom::Botan => Emitter {
            launch: ball(radius, 0.10),
            look: Look::Spark {
                tail: 0.07,
                halo: 3.2,
            },
            life: (1.2, 1.8),
            size: (4.4, 6.4),
            drag: 3.0,
            fall: 54.0,
            ..star
        },
        Bloom::Ring => Emitter {
            launch: Launch::Ring {
                reach: radius,
                tilt: c.rng.range((0.5, 1.15)),
                roll: c.rng.signed() * 0.7,
            },
            look: Look::Spark {
                tail: 0.16,
                halo: 2.8,
            },
            life: (1.35, 1.7),
            size: (4.4, 5.4),
            drag: 3.0,
            fall: 50.0,
            count: star.count / 2,
            ..star
        },
        Bloom::Willow => Emitter {
            launch: ball(radius * 0.95, 0.14),
            look: Look::Spark {
                tail: 0.85,
                halo: 0.0,
            },
            life: (2.0, 2.9),
            size: (3.0, 4.4),
            drag: 2.0,
            fall: 120.0,
            count: star.count * 2 / 3,
            ..star
        },
        Bloom::Crown => Emitter {
            launch: ball(radius, 0.12),
            look: Look::Spark {
                tail: 1.15,
                halo: 0.0,
            },
            life: (2.7, 3.7),
            size: (4.0, 6.2),
            drag: 1.9,
            fall: 135.0,
            ..star
        },
    }
}

/// 芯。違う色の小さな球が、中に咲く。
fn core(c: &Context, shell: &Shell) -> Emitter {
    let color = shell.colors.core;
    Emitter {
        at: shell.burst(),
        source: Source::Point(shell.top),
        launch: Launch::Sphere {
            reach: shell.radius * 0.42,
            jitter: 0.08,
        },
        look: Look::Spark {
            tail: 0.10,
            halo: 2.6,
        },
        life: (1.0, 1.4),
        size: (3.4, 4.6),
        fall: 50.0,
        ..c.spark(c.by([12, 18, 26]), vec![(color, mix(color, WHITE, 0.4))])
    }
}

/// 消え際の、ちりちりとしたきらめき。
fn glitter(c: &Context, shell: &Shell) -> Emitter {
    let ShellColors { start, end, .. } = shell.colors;
    Emitter {
        at: shell.burst() + 520,
        span: 620,
        source: Source::Disc {
            center: (shell.top.0, shell.top.1 + c.px(26.0)),
            radius: shell.radius * 0.92 * c.scale,
        },
        size: (8.0, 20.0),
        life: (0.25, 0.55),
        ..c.twinkle(c.by([10, 16, 26]), vec![(end, WHITE), (start, GOLD_LIGHT)])
    }
}

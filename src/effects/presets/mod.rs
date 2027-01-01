//! エフェクトの種類ごとの構成。放出([`Emitter`])と粒子以外の絵([`Prop`])の並び([`Script`])で表す。
//!
//! 共通の材料([`Context`])と種類の振り分け([`script`])をここに置き、種類ごとの関数は題材で分けたファイルに置く。
//!
//! # 種類を増やす
//!
//! [`Script`] を返す関数を足す。types の `EffectKind`、text の名前、effects/thumbnail の小さな絵にも足す(どれも、
//! 忘れるとコンパイルが通らない)。設定の札と、上限の試験は、`EffectKind::ALL` から自動で作る。ほかに、次を直す。
//!
//! - 文言を見せる種類なら、[`SPEAKERS`] に足す。忘れると試験が落ちる。
//! - 設定の札は、4列4段でいっぱい。増やすと下にはみ出すので、ui/main_window/pages の札かウィンドウの高さも変える。
//!   はみ出すと試験が落ちるが、この試験は Windows でしか動かない。
//! - 札の数は、通し試験(tools/e2e)が決め打ちで確かめている。README にも数を書いてある。
//!
//! 時刻はミリ秒。大きさ・距離・速さは高さ 1080 の画面での値で書き、[`Context`] が画面に合わせる。強さ3段階で
//! 変わる値は `c.by([弱, 標準, 強])`、レアで変わる値は `c.rare(ふつう, レア)` と書く。数は見た目で決めた。

#![forbid(unsafe_code)]

mod fireworks;
mod light;
mod nature;
mod paper;
mod party;

use super::palette::{GOLD, GOLD_DEEP, GOLD_LEAF, GOLD_LIGHT, Pair, Palette, WHITE, hex, mix};
use super::particles::{Emitter, Launch, Look, Source, Zoom};
use super::props::Prop;
use super::{Color, Design, Order, RectF};
use crate::random::Rng;
use crate::types::{Choice, EffectKind};

/// エフェクト1つの構成。同時に出す分は、[`Self::append`] で1つにまとめる。
#[derive(Debug, Default)]
pub(super) struct Script {
    /// 放出。時刻の順でなくてよい。先に出た粒子ほど奥に描き、同じ時刻なら先に書いたものが奥。
    pub(super) emitters: Vec<Emitter>,
    /// 粒子以外の絵。
    pub(super) props: Vec<Prop>,
    /// 終わる時刻。
    pub(super) end: u32,
}

impl Script {
    /// `end` ミリ秒で終わる、まだ何もない構成。
    fn lasting(end: u32) -> Self {
        Self {
            end,
            ..Self::default()
        }
    }

    /// 同時に出すエフェクトを足す。長いほうに合わせて終わる。
    pub(super) fn append(&mut self, other: Self) {
        self.emitters.extend(other.emitters);
        self.props.extend(other.props);
        self.end = self.end.max(other.end);
    }
}

/// 文言を見せる種類。同時に出すときは、この順に横へ並べる([`Context::seat`])。
pub(super) const SPEAKERS: [EffectKind; 3] =
    [EffectKind::Toaster, EffectKind::Kusudama, EffectKind::Stamp];

/// 画面の幅と高さ。0 や無限大などの描けない値は、小さな画面として扱う。
pub(super) fn screen(order: &Order) -> (f32, f32) {
    // Direct2D で作れるビットマップの大きさの上限(16384)より大きいモニターはない。
    let f = |v: f32| {
        if v.is_finite() {
            v.clamp(1.0, 16_384.0)
        } else {
            1.0
        }
    };
    (f(order.width), f(order.height))
}

/// `kind` のエフェクトの構成を作る。
pub(super) fn script(kind: EffectKind, order: &Order) -> Script {
    let build = match kind {
        EffectKind::Toaster => party::toaster,
        EffectKind::Cracker => paper::cracker,
        EffectKind::Confetti => paper::confetti,
        EffectKind::Fireworks => fireworks::fireworks,
        EffectKind::Kusudama => paper::kusudama,
        EffectKind::Sakura => nature::sakura,
        EffectKind::Balloons => party::balloons,
        EffectKind::Bubbles => nature::bubbles,
        EffectKind::Coins => party::coins,
        EffectKind::Hearts => party::hearts,
        EffectKind::Stamp => party::stamp,
        EffectKind::Meteor => nature::meteor,
        EffectKind::Snow => nature::snow,
        EffectKind::Spotlight => light::spotlight,
        EffectKind::Flash => light::flash,
        EffectKind::Neon => light::neon,
    };
    let mut script = build(&mut Context::new(kind, order));
    if order.design.reduce_flash {
        script.emitters.retain(|e| e.look != Look::Flare);
    }
    script
}

/// エフェクトを組み立てるときに使う、注文、画面の大きさ、配色、乱数。presets の中では `c` と書く。
struct Context<'a> {
    design: &'a Design,
    region: Option<RectF>,
    /// 画面の大きさ。
    w: f32,
    h: f32,
    /// 高さ 1080 の画面に対する倍率。縦長の画面では、はみ出さないよう幅に合わせる。
    scale: f32,
    /// 横と縦の動きの倍率。画面の端まで同じ時間で届くよう、大きさとは別に決める。
    stretch: (f32, f32),
    palette: Palette,
    /// 引く順番を変えると、同じ種から違う絵になる。
    rng: Rng,
}

impl<'a> Context<'a> {
    fn new(kind: EffectKind, order: &'a Order) -> Self {
        let design = &order.design;
        let (w, h) = screen(order);
        let scale = w.min(h) / 1080.0;
        Self {
            design,
            region: order.region,
            w,
            h,
            scale,
            stretch: (
                (w / 1920.0).clamp(0.5 * scale, 1.7 * scale),
                (h / 1080.0).clamp(scale, 1.9 * scale),
            ),
            // 配色は種だけで決め、同時に出すエフェクトどうしで色をそろえる。
            palette: Palette::new(design.accent, design.rare, &mut Rng::new(order.seed)),
            rng: Rng::new(order.seed ^ ((kind.index() as u64 + 1) << 32)),
        }
    }
}

impl Context<'_> {
    /// 強さに応じた値。`table` は [弱, 標準, 強]。
    #[inline(never)]
    fn by<T: Copy>(&self, table: [T; 3]) -> T {
        table[self.design.intensity.index()]
    }

    /// ふつうのときの値か、レアのときの値を選ぶ。
    fn rare<T>(&self, normal: T, rare: T) -> T {
        if self.design.rare { rare } else { normal }
    }

    /// 画面の幅と高さに対する割合の位置。
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.w * x, self.h * y)
    }

    /// 画面の全体。
    fn whole_screen(&self) -> RectF {
        RectF {
            x: 0.0,
            y: 0.0,
            w: self.w,
            h: self.h,
        }
    }

    /// 文言を見せる大きなものを置く、横の位置と、使ってよい幅(ピクセル)。
    ///
    /// いくつも同時に出すときは、文言どうしが重ならないように横へ並べる。`kind` は [`SPEAKERS`] のもの。
    fn seat(&self, kind: EffectKind) -> (f32, f32) {
        debug_assert!(SPEAKERS.contains(&kind), "{kind:?} を SPEAKERS に足す");
        let shown = SPEAKERS.iter().filter(|k| self.design.kinds.contains(k));
        let seat = shown.clone().position(|k| *k == kind).unwrap_or(0);
        let width = self.w / shown.count().max(1) as f32;
        ((seat as f32 + 0.5) * width, width)
    }

    /// 高さ 1080 の画面での長さを、物理ピクセルにする。
    fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    /// 形を保つ動き(花火など)の倍率。
    fn zoom_keeping_shape(&self) -> Zoom {
        Zoom {
            size: self.scale,
            x: self.scale,
            y: self.scale,
        }
    }

    /// 画面に合わせて伸ばす動き(紙吹雪など)の倍率。
    fn zoom_filling_screen(&self) -> Zoom {
        Zoom {
            size: self.scale,
            x: self.stretch.0,
            y: self.stretch.1,
        }
    }

    /// 紙吹雪の、もとになる設定。種類ごとの違いは、呼ぶ側で上書きする。
    fn paper(&self, count: u32) -> Emitter {
        Emitter {
            at: 0,
            span: 0,
            count,
            source: Source::Point((0.0, 0.0)),
            launch: Launch::Fan {
                angle: 0.0,
                spread: 0.0,
                reach: (0.0, 0.0),
            },
            look: Look::Paper {
                foil: self.design.rare,
            },
            life: (3.4, 5.0),
            size: (10.0, 19.0),
            aspect: (1.1, 2.0),
            drag: 2.6,
            fall: 230.0,
            glide: 70.0,
            drift: 0.0,
            colors: self.palette.papers.clone(),
            zoom: self.zoom_filling_screen(),
        }
    }

    /// 紙テープ。
    fn tape(&self, count: u32) -> Emitter {
        Emitter {
            look: Look::Tape,
            size: (5.0, 7.5),
            drag: 2.3,
            fall: 210.0,
            glide: 55.0,
            ..self.paper(count)
        }
    }

    /// 火花。色は (始め, 終わり)。
    fn spark(&self, count: u32, colors: Vec<Pair>) -> Emitter {
        Emitter {
            look: Look::Spark {
                tail: 0.12,
                halo: 0.0,
            },
            life: (0.5, 1.1),
            size: (1.6, 3.2),
            drag: 3.0,
            fall: 260.0,
            glide: 0.0,
            colors,
            zoom: self.zoom_keeping_shape(),
            ..self.paper(count)
        }
    }

    /// 十字のきらめき。
    fn twinkle(&self, count: u32, colors: Vec<Pair>) -> Emitter {
        Emitter {
            look: Look::Twinkle,
            life: (0.5, 1.0),
            size: (14.0, 34.0),
            drag: 2.0,
            fall: 14.0,
            ..self.spark(count, colors)
        }
    }

    /// 閃光。
    fn flare(&self, at: u32, center: (f32, f32), size: f32, life: f32, color: Color) -> Emitter {
        Emitter {
            at,
            source: Source::Point(center),
            look: Look::Flare,
            life: (life, life),
            size: (size, size),
            fall: 0.0,
            colors: vec![(color, mix(color, WHITE, 0.85))],
            ..self.spark(1, Vec::new())
        }
    }

    /// 煙。
    fn puff(&self, count: u32, size: (f32, f32), color: Color) -> Emitter {
        Emitter {
            look: Look::Puff,
            life: (0.9, 1.7),
            size,
            drag: 3.2,
            fall: -26.0,
            colors: vec![(color, color)],
            ..self.spark(count, Vec::new())
        }
    }

    /// 画面の割合 `area`(左、上、幅、高さ)の中のどこか。
    fn field(&self, area: (f32, f32, f32, f32)) -> Source {
        Source::Field(RectF {
            x: self.w * area.0,
            y: self.h * area.1,
            w: self.w * area.2,
            h: self.h * area.3,
        })
    }

    /// レアの目印。画面のあちこちで金色の星がきらめき、どの種類でも一目で分かる。
    fn gild(&self, script: &mut Script) {
        if self.design.rare {
            script.emitters.push(Emitter {
                at: 60,
                span: script.end.saturating_sub(1200),
                source: self.field((0.03, 0.04, 0.94, 0.86)),
                size: (22.0, 60.0),
                life: (0.6, 1.2),
                ..self.twinkle(self.by([30, 48, 70]), GILT.to_vec())
            });
        }
    }
}

/// 金色のきらめきの色(光の輪、十字)。
const GILT: [Pair; 3] = [
    (GOLD, GOLD_LIGHT),
    (GOLD_DEEP, GOLD),
    (GOLD_DEEP, GOLD_LEAF),
];

/// 煙の色。白い画面でも暗い画面でも、うっすら見える灰色。
const SMOKE: Color = Color {
    a: 0.20,
    ..hex(0x9a_9c_a8)
};

/// 1つ目の色だけを使う見た目(ハート、シャボン玉)の、色の組。
fn single_colors(colors: &[Color]) -> Vec<Pair> {
    colors.iter().map(|c| (*c, *c)).collect()
}

#[cfg(test)]
mod tests {
    use super::super::particles::Swarm;
    use super::super::{MAX_DURATION_MS, MAX_PARTICLES, Shape};
    use super::*;
    use crate::types::{Level, Rgb};

    fn order(intensity: Level, rare: bool, seed: u64) -> Order {
        Order {
            design: Design {
                kinds: Vec::new(),
                intensity,
                rare,
                reduce_flash: false,
                accent: Rgb::new(0xff, 0xd4, 0x00),
                message: "ジョブ完了".to_string(),
            },
            width: 1920.0,
            height: 1080.0,
            region: Some(RectF {
                x: 100.0,
                y: 100.0,
                w: 200.0,
                h: 50.0,
            }),
            seed,
        }
    }

    /// 点滅を減らすときは、どの種類でも閃光を出さない。ほかの放出は変わらない。
    #[test]
    fn reduce_flash_removes_flares() {
        for kind in EffectKind::ALL {
            for rare in [false, true] {
                let normal = order(Level::High, rare, 3);
                let mut calm = normal.clone();
                calm.design.reduce_flash = true;
                let (normal, calm) = (script(*kind, &normal), script(*kind, &calm));
                let flares =
                    |s: &Script| s.emitters.iter().filter(|e| e.look == Look::Flare).count();
                assert_eq!(flares(&calm), 0, "{kind:?}");
                assert_eq!(calm.emitters.len(), normal.emitters.len() - flares(&normal));
                assert_eq!(calm.end, normal.end);
            }
        }
    }

    fn each_script(seeds: u64, mut check: impl FnMut(EffectKind, Level, bool, Script)) {
        for kind in EffectKind::ALL {
            for level in Level::ALL {
                for rare in [false, true] {
                    for seed in 0..seeds {
                        let s = script(*kind, &order(*level, rare, seed));
                        check(*kind, *level, rare, s);
                    }
                }
            }
        }
    }

    /// 構成そのものが8秒以内に収まっている(後から打ち切ると、消え際のフェードが途中で切れる)。
    #[test]
    fn scripts_end_within_limit() {
        each_script(20, |kind, level, rare, s| {
            assert!(
                s.end > 1000 && s.end <= MAX_DURATION_MS,
                "{kind:?} {level:?} {rare}: {}",
                s.end
            );
            for e in &s.emitters {
                assert!(e.at + e.span <= s.end, "{kind:?} {level:?} {rare}: {e:?}");
                assert!(!e.colors.is_empty());
            }
        });
    }

    /// 始めに数を減らすだけで、粒子の上限に収まる。上限で打ち切られて、後の放出が欠けることがない。
    #[test]
    fn particle_cap_is_never_hit() {
        each_script(1, |kind, level, rare, s| {
            let mut swarm = Swarm::new(s.emitters, s.end, 1080.0, Rng::new(3));
            for t in (0..s.end).step_by(48) {
                swarm.run_to(t);
                assert!(swarm.len() < MAX_PARTICLES, "{kind:?} {level:?} {rare} {t}");
            }
        });
    }

    /// 花火の玉は、開く位置まで上がって、そこで止まる。
    #[test]
    fn shell_reaches_the_burst_point() {
        let s = script(EffectKind::Fireworks, &order(Level::High, true, 5));
        let shells = s
            .emitters
            .iter()
            .filter(|e| e.count == 1 && matches!(e.look, Look::Spark { .. }));
        let mut checked = 0;
        for shell in shells {
            let burst = shell.at + (shell.life.0 * 1000.0) as u32;
            let reached = s.emitters.iter().any(|e| {
                let Source::Point((x, y)) = e.source else {
                    return false;
                };
                let mut swarm = Swarm::new(vec![shell.clone()], s.end, 1080.0, Rng::new(1));
                let mut out = Vec::new();
                swarm.run_to(burst - 40);
                swarm.draw(burst - 40, &mut out);
                e.at == burst
                    && e.look == Look::Flare
                    && out.iter().any(|shape| {
                        matches!(shape, Shape::Circle { x: cx, y: cy, .. }
                            if (cx - x).abs() < 20.0 && (cy - y).abs() < 20.0)
                    })
            });
            assert!(reached, "{shell:?}");
            checked += 1;
        }
        // 5発と、重ねて開く特大の3発。
        assert_eq!(checked, 8);
    }

    /// 花火は3〜5発。続けて同じ場所では開かない。
    #[test]
    fn fireworks_shoot_three_to_five_shells() {
        for (level, shells) in Level::ALL.iter().zip([3, 4, 5]) {
            for seed in 0..30 {
                let s = script(EffectKind::Fireworks, &order(*level, false, seed));
                let tops: Vec<f32> = s
                    .emitters
                    .iter()
                    .filter(|e| e.look == Look::Flare)
                    .filter_map(|e| match e.source {
                        Source::Point((x, _)) => Some(x),
                        _ => None,
                    })
                    .collect();
                assert_eq!(tops.len(), shells);
                for (i, a) in tops.iter().enumerate() {
                    assert!(
                        tops[i + 1..].iter().all(|b| (a - b).abs() > 80.0),
                        "{tops:?}"
                    );
                }
            }
        }
    }

    /// 照らす矩形は、範囲の見える部分だけから作る。見えない範囲と壊れた値では照らさない。
    #[test]
    fn invisible_regions_are_ignored() {
        let lit = |x: f32, y: f32, w: f32, h: f32| {
            let o = Order {
                region: Some(RectF { x, y, w, h }),
                ..order(Level::Normal, false, 0)
            };
            let s = script(EffectKind::Spotlight, &o);
            s.props.iter().any(|p| matches!(p, Prop::Halo(_)))
        };
        assert!(lit(0.0, 0.0, 10.0, 10.0));
        assert!(lit(-50.0, -50.0, 60.0, 60.0));
        assert!(!lit(-50.0, 0.0, 50.0, 50.0));
        assert!(!lit(1920.0, 0.0, 50.0, 50.0));
        assert!(!lit(10.0, 10.0, 0.0, 50.0));
        assert!(!lit(10.0, 10.0, -5.0, 50.0));
        assert!(!lit(f32::NAN, 10.0, 50.0, 50.0));
        assert!(!lit(10.0, 10.0, f32::INFINITY, 50.0));
    }
}

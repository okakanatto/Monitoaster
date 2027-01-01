//! パーティクルエンジン。放出の設定([`Emitter`])から、粒子([`Particle`])と紙テープ([`Tape`])を出して
//! 動かし、図形にする。入口は [`Swarm`] で、`Animation` が1つずつ持つ。
//!
//! エフェクトの種類は知らない。種類ごとの違いは、presets が書く放出の設定だけで決まる。
//!
//! 動きは「目標の速度へ、空気抵抗で近づく」という1つの式で表す。目標の速度は、紙なら落ちる速さとひらひら、
//! 火花なら重力と釣り合う速さになる。固定の刻み([`STEP_MS`])で進めるので、コマの間隔が変わっても同じ
//! 動きになる。

#![forbid(unsafe_code)]

mod particle;
mod tape;

use super::palette::Pair;
use super::path::{Rim, Run};
use super::{MAX_PARTICLES, RectF, Shape};
use crate::random::Rng;
use particle::Particle;
use std::f32::consts::TAU;
use tape::Tape;

/// 計算の刻み(ミリ秒)。
const STEP_MS: u32 = 8;

/// 計算の刻み(秒)。
const STEP: f32 = STEP_MS as f32 / 1000.0;

/// 粒子の見た目。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Look {
    /// 紙。回るにつれて幅が変わり、表と裏の色が見える。
    Paper {
        /// 箔か。光を返してきらめく。
        foil: bool,
    },
    /// 火花。
    Spark {
        /// 尾の長さ(秒)。
        tail: f32,
        /// 光の輪の大きさ(芯の何倍か)。0 なら出さない。
        halo: f32,
    },
    /// 十字のきらめき。
    Twinkle,
    /// 煙。
    Puff,
    /// 閃光。
    Flare,
    /// 紙テープ。[`Tape`] として動かす。
    Tape,
    /// 桜の花びら。紙と同じように、裏返りながら落ちる。
    Petal,
    /// 桜の花。回りながら落ちる。
    Blossom,
    /// 雪。大きいものは結晶、小さいものは粒になる。
    Flake,
    /// 金貨。画面の下端で弾む。
    Coin {
        /// 小判か。
        oval: bool,
    },
    /// ハート。左右にゆれながら動く。
    Heart,
    /// シャボン玉。ゆらぎながら漂い、最後にはじける。
    Bubble {
        /// 虹色か。でなければ、粒子の色だけで描く。
        rainbow: bool,
    },
}

/// 粒子の出どころ。位置は物理ピクセル。
#[derive(Clone, Copy, Debug)]
pub(super) enum Source {
    /// 1点。
    Point((f32, f32)),
    /// 矩形の中のどこか。幅か高さを 0 にすれば線分になる。
    Field(RectF),
    /// 円の中のどこか。
    Disc { center: (f32, f32), radius: f32 },
    /// 打ち上がる途中の位置。始点から終点へ、放出の時間をかけて減速しながら進む。
    Rise((f32, f32), (f32, f32)),
    /// 流れ星の通り道。始点から終点へ、放出の時間をかけて一定の速さで進む。
    Glide((f32, f32), (f32, f32)),
    /// 縁の上のどこか。
    Rim(Rim),
    /// 縁を走る光の先頭。
    Run(Run),
}

/// 飛び出す向きと勢い。
///
/// 勢いは「空気抵抗で止まるまでに進む距離」で表す(速さより決めやすい)。
#[derive(Clone, Copy, Debug)]
pub(super) enum Launch {
    /// 扇状。`angle` を中心に、左右へ `spread`(ラジアン)くらいまで。
    Fan {
        /// 中心の向き(ラジアン。0 が右、負が上)。
        angle: f32,
        /// 片側の広がりの目安。中心ほど濃く、端のわずかな数は3割ほど外まで出る。
        spread: f32,
        /// 進む距離の範囲。
        reach: (f32, f32),
    },
    /// 球状に開く。奥行きのある球を正面から見た形なので、縁の近くが濃くなる。
    Sphere {
        /// 半径。
        reach: f32,
        /// 半径のばらつき(割合)。
        jitter: f32,
    },
    /// 輪。`tilt` だけ傾いた円を正面から見た形(楕円)。
    Ring {
        /// 半径。
        reach: f32,
        /// 傾き(ラジアン)。
        tilt: f32,
        /// 画面の中での回転(ラジアン)。
        roll: f32,
    },
}

/// 高さ 1080 の画面での値を、画面に合わせる倍率。
#[derive(Clone, Copy, Debug)]
pub(super) struct Zoom {
    /// 大きさ。
    pub(super) size: f32,
    /// 横の動き。
    pub(super) x: f32,
    /// 縦の動き。
    pub(super) y: f32,
}

/// 放出(エミッター)の設定。エフェクトは、これをいくつも組み合わせて作る。
///
/// 位置は物理ピクセル、大きさ・距離・速さは高さ 1080 の画面での値(`zoom` で画面に合わせる)。
#[derive(Clone, Debug)]
pub(super) struct Emitter {
    /// 出し始める時刻(ミリ秒)。
    pub(super) at: u32,
    /// 出し続ける時間(ミリ秒)。0 なら一度に出す。
    pub(super) span: u32,
    /// 出す数。
    pub(super) count: u32,
    pub(super) source: Source,
    pub(super) launch: Launch,
    pub(super) look: Look,
    /// 寿命の範囲(秒)。
    pub(super) life: (f32, f32),
    /// 大きさの範囲。大きいものほど手前にあるとみなし、速く落とす。
    pub(super) size: (f32, f32),
    /// 縦横比の範囲(紙の長さ ÷ 幅)。
    pub(super) aspect: (f32, f32),
    /// 空気抵抗(1秒あたり)。大きいほど早く止まる。
    pub(super) drag: f32,
    /// 落ちる速さ(空気抵抗と釣り合ったとき。毎秒)。
    pub(super) fall: f32,
    /// ひらひらの横揺れの速さ(毎秒)。0 なら揺れず、風にも流されない。
    pub(super) glide: f32,
    /// 風に流される速さ(毎秒。右が正)。`glide` が 0 なら効かない。
    pub(super) drift: f32,
    /// 色の組の候補。粒子ごとに1組を選ぶ。2色の使い方は、見た目で決まる。
    ///
    /// | 見た目 | 1つ目 | 2つ目 |
    /// |---|---|---|
    /// | 紙、紙テープ | 表 | 裏 |
    /// | 火花 | 始めの色 | 終わりの色 |
    /// | きらめき | 光の輪 | 十字 |
    /// | 閃光 | 外側 | 中心 |
    /// | 花びら、桜の花 | 花びら | 付け根 |
    /// | 雪 | 本体 | 粒の縁取り |
    /// | 煙、ハート、シャボン玉 | 全体 | 使わない |
    /// | 金貨 | 使わない | 使わない |
    pub(super) colors: Vec<Pair>,
    pub(super) zoom: Zoom,
}

impl Emitter {
    /// `i` 番目を出す時刻(ミリ秒)。
    fn birth(&self, i: u32) -> u64 {
        let offset = u64::from(self.span) * u64::from(i) / u64::from(self.count.max(1));
        u64::from(self.at) + offset
    }

    /// 寿命の範囲を等分した値(ミリ秒)。寿命は範囲の中に均等に散らばるので、これで代表させる。
    fn lives(&self) -> [f32; 5] {
        let (short, long) = self.life;
        [0.0, 0.25, 0.5, 0.75, 1.0].map(|f| (short + (long - short) * f) * 1000.0)
    }

    /// 時刻 `t`(ミリ秒)に生きている粒子の数の見積もり。
    fn alive_at(&self, t: f32) -> f32 {
        let (at, span) = (self.at as f32, self.span as f32);
        let emitted = |t: f32| {
            if t < at {
                0.0
            } else if span <= 0.0 {
                1.0
            } else {
                ((t - at) / span).min(1.0)
            }
        };
        let lives = self.lives();
        let dead = lives.iter().map(|life| emitted(t - life)).sum::<f32>() / lives.len() as f32;
        self.count as f32 * (emitted(t) - dead)
    }

    /// `i` 番目を出す位置。
    fn origin(&self, i: u32, rng: &mut Rng) -> (f32, f32) {
        match self.source {
            Source::Point(at) => at,
            Source::Field(r) => (r.x + r.w * rng.unit(), r.y + r.h * rng.unit()),
            Source::Disc { center, radius } => {
                let (sin, cos) = (rng.unit() * TAU).sin_cos();
                // 平方根で、面積に対して均等に散らす。
                let r = radius * rng.unit().sqrt();
                (center.0 + r * cos, center.1 + r * sin)
            }
            Source::Rise(a, b) => {
                let left = 1.0 - i as f32 / self.count.max(1) as f32;
                let f = 1.0 - left * left;
                (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)
            }
            Source::Glide(a, b) => {
                let f = i as f32 / self.count.max(1) as f32;
                (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)
            }
            Source::Rim(rim) => rim.at(rim.length() * rng.unit()),
            Source::Run(run) => run.rim.at(run.distance(run.progress(self.birth(i) as f32))),
        }
    }

    /// `i` 番目が、飛び出してから止まるまでに進む距離(横、縦)。高さ 1080 の画面での値。
    fn throw(&self, i: u32, rng: &mut Rng) -> (f32, f32) {
        match self.launch {
            Launch::Fan {
                angle,
                spread,
                reach,
            } => {
                // 2つの乱数の平均で、扇の中心を濃くする。
                let lean = (rng.signed() + rng.signed()) * 0.5 * 1.35;
                let (sin, cos) = (angle + spread * lean).sin_cos();
                let r = rng.range(reach);
                (r * cos, r * sin)
            }
            Launch::Sphere { reach, jitter } => {
                // 黄金角のらせんで、球の表面にむらなく並べる。
                let f = (i as f32 + 0.5) / self.count.max(1) as f32;
                let z = 1.0 - 2.0 * f;
                let ring = (1.0 - z * z).max(0.0).sqrt();
                let (sin, cos) = (i as f32 * 2.399_963 + rng.signed() * 0.12).sin_cos();
                let r = reach * (1.0 + jitter * rng.signed());
                // 奥行きの軸を画面の奥へ向ける(縁が濃く、中心が薄い円になる)。
                (r * ring * cos, r * ring * sin)
            }
            Launch::Ring { reach, tilt, roll } => {
                let (sin, cos) = (TAU * i as f32 / self.count.max(1) as f32).sin_cos();
                let (x, y) = (reach * cos, reach * sin * tilt.cos());
                let (rs, rc) = roll.sin_cos();
                (x * rc - y * rs, x * rs + y * rc)
            }
        }
    }
}

/// 同時に生きる粒子の数の最大の見積もり。
///
/// 数の増減が切り替わるのは、出し始め、出し終わりと、寿命が尽き始めるときだけなので、その時刻を
/// すべて調べればよい。
fn peak_count(emitters: &[Emitter]) -> f32 {
    let mut peak = 0.0_f32;
    for e in emitters {
        let at = e.at as f32;
        let turns = e.lives().map(|life| at + life);
        for t in [at, at + e.span as f32].into_iter().chain(turns) {
            // ちょうどの時刻では消え始めているので、わずかに手前も見る。
            for t in [t, t - 0.5] {
                peak = peak.max(emitters.iter().map(|e| e.alive_at(t)).sum());
            }
        }
    }
    peak
}

/// 放出の設定と、次に出す粒子の番号。
#[derive(Debug)]
struct Outlet {
    emitter: Emitter,
    next: u32,
}

/// 1つの画面の、粒子と紙テープのすべて。放出の設定に従って、出し、動かし、消す。
#[derive(Debug)]
pub(super) struct Swarm {
    outlets: Vec<Outlet>,
    particles: Vec<Particle>,
    tapes: Vec<Tape>,
    /// 計算を終えた時刻(ミリ秒)。[`STEP_MS`] の倍数。
    now: u32,
    /// すべての粒子が消え終わる時刻(ミリ秒)。
    end: u32,
    /// 何個に1個を出すか。半分にするたびに倍になる。
    thin: u32,
    /// 風の位相。
    breeze: f32,
    /// 画面の下端(ここより下に出た粒子は消す)。
    floor: f32,
    rng: Rng,
}

impl Swarm {
    /// `end` までに消え終わる群れを作る。`floor` は画面の高さ。
    ///
    /// 同時に生きる粒子が [`MAX_PARTICLES`] を超えそうなら、全部の放出を同じ割合で減らす。
    /// 複数のエフェクトを同時に出しても、どれかだけが欠けることがない。
    pub(super) fn new(mut emitters: Vec<Emitter>, end: u32, floor: f32, mut rng: Rng) -> Self {
        let peak = peak_count(&emitters);
        // 寿命は乱数で決めるので、見積もりを超えることがある。少し余裕を残す。
        let room = MAX_PARTICLES as f32 * 0.96;
        if peak > room {
            let share = room / peak;
            for e in &mut emitters {
                e.count = ((e.count as f32 * share) as u32).max(1);
            }
        }
        Self {
            outlets: emitters
                .into_iter()
                .map(|emitter| Outlet { emitter, next: 0 })
                .collect(),
            particles: Vec::with_capacity(MAX_PARTICLES),
            tapes: Vec::new(),
            now: 0,
            end,
            thin: 1,
            breeze: rng.unit() * TAU,
            floor,
            rng,
        }
    }

    /// 今ある粒子の数(紙テープは1本で1つ)。
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.particles.len() + self.tapes.len()
    }

    /// 2つに1つを消し、以後に出す数も半分にする。
    pub(super) fn halve(&mut self) {
        // 隣り合う2つのどちらを残すかは、乱数で決める。1つおきに消すと、花火のように規則正しく
        // 並んだ粒子では、特定の向きの星だけが残って形が偏る。
        fn one_of_two<T>(items: &mut Vec<T>, rng: &mut Rng) {
            let mut keep = false;
            let mut second = false;
            items.retain(|_| {
                keep = if second { !keep } else { rng.unit() < 0.5 };
                second = !second;
                keep
            });
        }
        one_of_two(&mut self.particles, &mut self.rng);
        one_of_two(&mut self.tapes, &mut self.rng);
        self.thin = self.thin.saturating_mul(2);
    }

    /// 時刻 `t`(ミリ秒)まで進める。
    ///
    /// 呼び出し側が `t` をエフェクトの長さまでに抑えるので、刻みは多くても 8000 ÷ [`STEP_MS`] 回。
    pub(super) fn run_to(&mut self, t: u32) {
        while t.saturating_sub(self.now) >= STEP_MS {
            self.step();
        }
    }

    /// 1刻み進める。今あるものを動かし、消えたものを除いてから、新しく出す。
    fn step(&mut self) {
        let (wind, floor) = (self.wind(), self.floor);
        for p in &mut self.particles {
            p.step(wind, floor);
        }
        for t in &mut self.tapes {
            t.step(wind);
        }
        // 並び順は重なり順なので、詰め替えずに順を保って消す(手前と奥が入れ替わらないように)。
        self.particles.retain(|p| p.is_alive(floor));
        self.tapes.retain(|t| t.is_alive(floor));
        self.emit();
        self.now += STEP_MS;
    }

    /// この刻みの間に出す分を出す。
    fn emit(&mut self) {
        let until = u64::from(self.now) + u64::from(STEP_MS);
        let left = self.end.saturating_sub(self.now) as f32 / 1000.0;
        for Outlet { emitter: e, next } in &mut self.outlets {
            while *next < e.count && e.birth(*next) < until {
                let i = *next;
                *next += 1;
                let full = self.particles.len() + self.tapes.len() >= MAX_PARTICLES;
                if full || !is_kept(i, e.count, self.thin) {
                    continue;
                }
                if e.look == Look::Tape {
                    self.tapes.push(Tape::new(e, i, left, &mut self.rng));
                } else {
                    let particle = Particle::new(e, i, left, &mut self.rng);
                    self.particles.push(particle);
                }
            }
        }
    }

    /// 今の風(-1〜1 くらい)。紙がそろって、ゆっくり左右に流される。
    fn wind(&self) -> f32 {
        let t = self.now as f32 / 1000.0;
        0.6 * (self.breeze + t * 0.9).sin() + 0.4 * (self.breeze * 1.7 + t * 2.3).sin()
    }

    /// 時刻 `t`(ミリ秒)の姿を描く。
    pub(super) fn draw(&self, t: u32, out: &mut Vec<Shape>) {
        let lead = t.saturating_sub(self.now).min(STEP_MS) as f32 / 1000.0;
        for p in &self.particles {
            p.draw(lead, out);
        }
        for t in &self.tapes {
            t.draw(lead, out);
        }
    }
}

/// 間引いた後も出す番号か。続く `thin` 個のうち1個だけを残す。
///
/// 1個だけの放出(花火の玉、閃光)は、間引くとエフェクトの要の所が抜けるので、いつも出す。
fn is_kept(i: u32, count: u32, thin: u32) -> bool {
    let winner = Rng::new(u64::from(i / thin)).next() % u64::from(thin);
    count == 1 || u64::from(i % thin) == winner
}

#[cfg(test)]
mod tests {
    use super::super::palette::WHITE;
    use super::*;

    /// 試験で使う放出の設定。(100, 200) から右へ、揺れも落ちもせずに 300 だけ進む火花を `count` 個。
    pub(super) fn sample(count: u32) -> Emitter {
        Emitter {
            at: 0,
            span: 0,
            count,
            source: Source::Point((100.0, 200.0)),
            launch: Launch::Fan {
                angle: 0.0,
                spread: 0.0,
                reach: (300.0, 300.0),
            },
            look: Look::Spark {
                tail: 0.2,
                halo: 0.0,
            },
            life: (5.0, 5.0),
            size: (4.0, 4.0),
            aspect: (1.0, 1.0),
            drag: 3.0,
            fall: 0.0,
            glide: 0.0,
            drift: 0.0,
            colors: vec![(WHITE, WHITE)],
            zoom: Zoom {
                size: 1.0,
                x: 1.0,
                y: 1.0,
            },
        }
    }

    /// 数の見積もりは、一度に出すときも、続けて出すときも、実際の最大とほぼ同じになる。
    #[test]
    fn peak_estimate_matches_reality() {
        let steady = Emitter {
            span: 3000,
            life: (0.8, 1.6),
            ..sample(300)
        };
        let late = Emitter {
            at: 1500,
            life: (0.5, 1.0),
            ..sample(150)
        };
        for set in [
            vec![steady.clone()],
            vec![late.clone()],
            vec![steady, late.clone(), Emitter { at: 2100, ..late }],
        ] {
            let estimate = peak_count(&set);
            let mut swarm = Swarm::new(set, 8000, 1e6, Rng::new(1));
            let mut peak = 0;
            for t in 0..1000 {
                swarm.run_to(t * STEP_MS);
                peak = peak.max(swarm.len());
            }
            let ratio = peak as f32 / estimate;
            assert!((0.93..1.07).contains(&ratio), "{peak} / {estimate}");
        }
        assert_eq!(peak_count(&[]), 0.0);
    }

    /// 上限を超える注文は、全部の放出を同じ割合で減らす。1個だけの放出は残す。
    #[test]
    fn overflow_is_shared_evenly() {
        let swarm = Swarm::new(
            vec![sample(900), sample(300), sample(1)],
            8000,
            1080.0,
            Rng::new(1),
        );
        let counts: Vec<u32> = swarm.outlets.iter().map(|o| o.emitter.count).collect();
        assert!(counts.iter().sum::<u32>() as usize <= MAX_PARTICLES);
        assert!(counts[0].abs_diff(counts[1] * 3) <= 3, "{counts:?}");
        assert!(counts[0] > 350 && counts[2] == 1, "{counts:?}");
    }

    /// 間引きは、続く `thin` 個のうちちょうど1個を残す。1個だけの放出は、いつも出す。
    #[test]
    fn thinning_keeps_one_of_each_group() {
        for thin in [1, 2, 4, 64] {
            for group in 0..10 {
                let kept = (group * thin..(group + 1) * thin)
                    .filter(|i| is_kept(*i, 1000, thin))
                    .count();
                assert_eq!(kept, 1);
            }
            assert!(is_kept(0, 1, thin));
        }
        assert!(is_kept(0, 1, u32::MAX));
    }
}

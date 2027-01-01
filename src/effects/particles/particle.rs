//! 粒子1つの動きと絵。[`super::Swarm`] が放出の設定から作り、刻みごとに動かし、コマごとに描く。
//!
//! 動きは、どの見た目でも「目標の速度へ、空気抵抗で近づく」という1つの式で表す。絵の大きさや濃さの係数は、
//! 見た目で決めた。

#![forbid(unsafe_code)]

use super::super::palette::{GOLD_DEEP, GOLD_LIGHT, Pair, WHITE, faded, hex, mix, shade};
use super::super::path::{ease_out, smooth};
use super::super::pen::Pen;
use super::super::{Color, Shape, motifs};
use super::{Emitter, Look, STEP, Zoom};
use crate::random::Rng;
use std::f32::consts::{PI, TAU};

/// 見た目ごとの動き方。
struct Manner {
    /// 空気に乗って揺れるか。大きさや落ちる速さが1つずつ違い、手前のものほど速い。
    floats: bool,
    /// 回る速さの範囲(毎秒。ラジアン)。
    spin: (f32, f32),
    /// 裏返る速さの範囲(毎秒。ラジアン)。
    flip: (f32, f32),
}

impl Manner {
    fn of(look: Look) -> Self {
        let (floats, spin, flip) = match look {
            Look::Paper { .. } => (true, (0.4, 2.6), (4.0, 9.5)),
            Look::Petal => (true, (0.3, 1.6), (1.8, 4.6)),
            Look::Blossom => (true, (0.5, 1.3), (0.9, 1.8)),
            Look::Flake => (true, (0.15, 0.7), (0.5, 1.3)),
            Look::Heart => (true, (0.0, 0.0), (1.3, 2.6)),
            Look::Bubble { .. } => (true, (0.0, 0.0), (0.9, 1.9)),
            Look::Coin { .. } => (false, (0.0, 0.0), (8.0, 15.0)),
            Look::Spark { .. } | Look::Twinkle | Look::Puff | Look::Flare | Look::Tape => {
                (false, (0.0, 0.0), (26.0, 44.0))
            }
        };
        Self { floats, spin, flip }
    }
}

/// 動いている粒子1つ。
#[derive(Clone, Debug)]
pub(super) struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    /// 経過と寿命(秒)。
    age: f32,
    life: f32,
    /// 消え始めてから消えるまで(秒)。
    fade: f32,
    size: f32,
    aspect: f32,
    drag: f32,
    /// 1刻みで残る速度の割合(`drag` から決まる)。
    decay: f32,
    fall: f32,
    glide: f32,
    drift: f32,
    angle: f32,
    spin: f32,
    /// 裏返りの角度と速さ。火花では、またたきの位相に使う。
    flip: f32,
    flip_rate: f32,
    /// 大きさの倍率(高さ 1080 の画面で 1)。細かさを、画面によらず同じ基準で決めるために使う。
    scale: f32,
    /// 画面の下端で弾む残りの回数。
    hops: u8,
    colors: Pair,
    look: Look,
}

/// あるコマでの粒子の姿。
struct Pose {
    at: (f32, f32),
    /// 画面の中での向きと、裏返りの角度。
    angle: f32,
    flip: f32,
    /// 寿命のうち、過ぎた割合。
    u: f32,
    alpha: f32,
}

impl Particle {
    /// `i` 番目の粒子を作る。`left` はエフェクトの残り時間(秒)で、寿命をその中に収める。
    ///
    /// 乱数を引く順番を変えると、同じ種から違う絵になる。
    pub(super) fn new(e: &Emitter, i: u32, left: f32, rng: &mut Rng) -> Self {
        let Zoom {
            size: scale,
            x: zx,
            y: zy,
        } = e.zoom;
        let (x, y) = e.origin(i, rng);
        let (rx, ry) = e.throw(i, rng);
        // 手前(大きい)ほど 1 に近い。
        let near = rng.unit();
        let life = rng.range(e.life).min(left).max(STEP);
        let Manner { floats, spin, flip } = Manner::of(e.look);
        // 紙は形がまちまちなので、抵抗もばらつかせる。火花は設定どおりに動かす(花火の玉が、開く位置で
        // ちょうど止まるように)。
        let drag = e.drag.max(0.01) * if floats { rng.range((0.88, 1.12)) } else { 1.0 };
        let either_way = |rng: &mut Rng| if rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let (spin, flip_rate) = if floats {
            (
                either_way(rng) * rng.range(spin),
                either_way(rng) * rng.range(flip),
            )
        } else {
            (0.0, rng.range(flip))
        };
        // 紙や花びらはどの向きでも出る。向きの決まったものは、少しだけ傾ける。
        let angle = match e.look {
            Look::Heart => rng.signed() * 0.20,
            Look::Coin { .. } => rng.signed() * 0.55,
            _ if floats => rng.unit() * TAU,
            _ => 0.0,
        };
        let aspect = rng.range(e.aspect);
        let weight = if floats { rng.range((0.8, 1.2)) } else { 1.0 };
        let flip = rng.unit() * TAU;
        let colors = *rng.pick(&e.colors);
        // 揺れて落ちるものは、手前ほど速い。
        let depth = if floats { 0.75 + 0.5 * near } else { 1.0 };
        Self {
            x,
            y,
            vx: rx * e.drag * zx,
            vy: ry * e.drag * zy,
            age: 0.0,
            life,
            fade: (life * 0.35).clamp(STEP, 0.6),
            size: (e.size.0 + (e.size.1 - e.size.0) * near) * scale,
            aspect,
            drag,
            decay: (-drag * STEP).exp(),
            fall: e.fall * zy * depth * weight,
            glide: e.glide * zx * depth,
            drift: e.drift * zx * depth,
            angle,
            spin,
            flip,
            flip_rate,
            scale,
            hops: if matches!(e.look, Look::Coin { .. }) {
                2
            } else {
                0
            },
            colors,
            look: e.look,
        }
    }

    /// まだ寿命があり、画面に見えているか、これから見えるか。`floor` は画面の下端。
    pub(super) fn is_alive(&self, floor: f32) -> bool {
        let reach = self.size * self.aspect.max(1.0) * 2.0;
        let sunk = self.y - reach > floor && self.vy > 0.0;
        // 浮かび上がるものは、上へ出たら戻ってこない。
        let risen = self.y + reach < 0.0 && self.vy < 0.0 && self.fall < 0.0;
        self.age < self.life && !sunk && !risen
    }

    /// 1刻み進める。`floor` は画面の下端。
    pub(super) fn step(&mut self, wind: f32, floor: f32) {
        self.fly(wind);
        self.hop(floor);
    }

    /// 目標の速度。
    fn target(&self, wind: f32) -> (f32, f32) {
        if self.glide > 0.0 {
            // 紙は、裏返りながら左右に滑り、水平に近いときほどゆっくり落ちる。
            (
                self.drift + wind * self.glide + self.glide * self.flip.sin(),
                self.fall * (1.0 - 0.35 * (2.0 * self.flip).cos()),
            )
        } else {
            (0.0, self.fall)
        }
    }

    /// 空気の中を1刻み進む。空気抵抗のある運動の厳密な式を使う(刻みの粗さで軌道がずれない)。
    fn fly(&mut self, wind: f32) {
        let (tx, ty) = self.target(wind);
        let (ox, oy) = (self.vx - tx, self.vy - ty);
        let travel = (1.0 - self.decay) / self.drag;
        self.x += tx * STEP + ox * travel;
        self.y += ty * STEP + oy * travel;
        self.vx = tx + ox * self.decay;
        self.vy = ty + oy * self.decay;
        self.angle += self.spin * STEP;
        self.flip += self.flip_rate * STEP;
        self.age += STEP;
    }

    /// 下端 `floor` に当たったら弾む。弾むたびに勢いが落ち、回る速さも変わる。
    fn hop(&mut self, floor: f32) {
        if self.hops > 0 && self.vy > 0.0 && self.y > floor - self.size {
            self.hops -= 1;
            self.y = floor - self.size;
            self.vy *= -0.42;
            self.vx *= 0.8;
            self.flip_rate *= -0.7;
        }
    }

    /// `back` 秒前にいた位置(火花の尾に使う)。運動の式を逆にたどる。
    fn past(&self, back: f32) -> (f32, f32) {
        let travel = ((self.drag * back).exp() - 1.0) / self.drag;
        (
            self.x - self.vx * travel,
            self.y - self.fall * back - (self.vy - self.fall) * travel,
        )
    }

    /// 出てすぐと消え際の不透明度。
    fn envelope(&self) -> f32 {
        // 雪は、画面の中にもふわりと現れる。
        let appear = if self.look == Look::Flake { 0.7 } else { 0.04 };
        smooth(self.age / appear) * smooth((self.life - self.age) / self.fade)
    }

    /// `lead` 秒先の姿を描く。刻みの途中のコマでも、動きがなめらかに見えるようにする。
    pub(super) fn draw(&self, lead: f32, out: &mut Vec<Shape>) {
        let pose = Pose {
            at: (self.x + self.vx * lead, self.y + self.vy * lead),
            angle: self.angle + self.spin * lead,
            flip: self.flip + self.flip_rate * lead,
            u: (self.age / self.life).clamp(0.0, 1.0),
            alpha: self.envelope(),
        };
        if pose.alpha <= 0.0 {
            return;
        }
        match self.look {
            Look::Paper { foil } => self.draw_paper(&pose, foil, out),
            Look::Spark { tail, halo } => self.draw_spark(&pose, tail, halo, out),
            Look::Twinkle => self.draw_twinkle(&pose, out),
            Look::Puff => self.draw_puff(&pose, out),
            Look::Flare => self.draw_flare(&pose, out),
            Look::Petal => self.draw_petal(&pose, out),
            Look::Blossom => self.draw_blossom(&pose, out),
            Look::Flake => self.draw_flake(&pose, out),
            Look::Coin { oval } => self.draw_coin(&pose, oval, out),
            Look::Heart => self.draw_heart(&pose, lead, out),
            Look::Bubble { rainbow } => self.draw_bubble(&pose, lead, rainbow, out),
            // Tape が描く。
            Look::Tape => {}
        }
    }

    fn draw_paper(&self, pose: &Pose, foil: bool, out: &mut Vec<Shape>) {
        let facing = pose.flip.cos();
        let (front, back) = self.colors;
        let side = if facing >= 0.0 { front } else { back };
        let glint = if foil {
            (pose.flip - 0.7).cos().max(0.0).powi(10)
        } else {
            0.0
        };
        // 真横を向くほど暗く、上の光を正面で受けるほど明るい。
        let color = shade(side, 0.80 + 0.24 * facing.abs());
        let (x, y) = pose.at;
        out.push(Shape::Quad {
            x,
            y,
            w: (self.size * facing.abs()).max(self.size * 0.12).max(0.7),
            h: self.size * self.aspect,
            angle: pose.angle,
            color: faded(mix(color, WHITE, glint * 0.8), pose.alpha),
        });
        if glint > 0.55 {
            let color = faded(GOLD_LIGHT, (glint - 0.55) * 1.4 * pose.alpha);
            out.push(Shape::glow(pose.at, self.size * 1.9, color));
        }
    }

    fn draw_spark(&self, pose: &Pose, tail: f32, halo: f32, out: &mut Vec<Shape>) {
        let u = pose.u;
        // 開いた瞬間は白く熱く、色が付き、後半で終わりの色に移る。
        let color = mix(self.colors.0, self.colors.1, smooth((u - 0.35) / 0.4));
        let color = mix(WHITE, color, smooth(self.age / 0.16));
        // 消え際に、それぞれ別々の間合いでまたたく。
        let flicker = 1.0 - 0.6 * smooth((u - 0.5) / 0.3) * (0.5 + 0.5 * self.flip.sin());
        let alpha = pose.alpha * flicker;
        let r = self.size * (1.0 - 0.45 * u);
        self.draw_spark_tail(pose.at, tail.min(self.age), r, color, alpha, out);
        if halo > 0.0 {
            out.push(Shape::glow(pose.at, r * halo, faded(color, alpha * 0.5)));
        }
        let core = faded(mix(color, WHITE, 0.45 * (1.0 - u)), alpha);
        out.push(Shape::circle(pose.at, r, core));
    }

    /// 火花の尾。`tail` は長さ(秒)、`r` は頭の半径。
    fn draw_spark_tail(
        &self,
        head: (f32, f32),
        tail: f32,
        r: f32,
        color: Color,
        alpha: f32,
        out: &mut Vec<Shape>,
    ) {
        if tail > 0.45 {
            // 長い尾は、曲がった軌道をなぞる。
            const PARTS: u32 = 7;
            let mut from = head;
            for i in 1..=PARTS {
                let f = i as f32 / PARTS as f32;
                let to = self.past(tail * f);
                let rest = 1.0 - (f - 0.5 / PARTS as f32);
                out.push(Shape::ribbon(
                    from,
                    to,
                    r * (0.45 + 1.0 * rest),
                    faded(color, alpha * 0.9 * rest),
                ));
                from = to;
            }
        } else if tail > 0.0 {
            // 短い尾は、頭から長さの違う線を重ねて、先細りのぼかしにする。
            for (f, w, a) in [(1.0, 0.6, 0.26), (0.65, 0.95, 0.36), (0.35, 1.5, 0.55)] {
                let color = faded(color, alpha * a);
                out.push(Shape::line(head, self.past(tail * f), r * w, color));
            }
        }
    }

    fn draw_twinkle(&self, pose: &Pose, out: &mut Vec<Shape>) {
        // 開いて閉じるあいだに、大きさも明るさも1度だけ膨らむ。
        let open = (PI * pose.u).sin().max(0.0);
        let long = self.size * open;
        let (halo, cross) = self.colors;
        out.push(Shape::glow(pose.at, long * 0.75, faded(halo, open * 0.55)));
        let (x, y) = pose.at;
        for (dx, dy, k) in [(0.0, 1.0, 1.0), (1.0, 0.0, 0.72)] {
            let (dx, dy) = (dx * long * k, dy * long * k);
            out.push(Shape::line(
                (x - dx, y - dy),
                (x + dx, y + dy),
                (self.size * 0.09 * open).max(0.6),
                faded(cross, open),
            ));
        }
        out.push(Shape::circle(
            pose.at,
            self.size * 0.17 * open,
            faded(mix(cross, WHITE, 0.7), open),
        ));
    }

    fn draw_puff(&self, pose: &Pose, out: &mut Vec<Shape>) {
        let u = pose.u;
        let r = self.size * (0.45 + 1.0 * ease_out(u));
        let thin = smooth(u / 0.08) * (1.0 - u) * (1.0 - u);
        out.push(Shape::glow(pose.at, r, faded(self.colors.0, thin)));
    }

    fn draw_flare(&self, pose: &Pose, out: &mut Vec<Shape>) {
        let u = pose.u;
        let rest = (1.0 - u) * (1.0 - u);
        let r = self.size * (0.35 + 0.65 * ease_out(u * 1.6));
        out.push(Shape::glow(pose.at, r, faded(self.colors.0, rest)));
        out.push(Shape::glow(pose.at, r * 0.45, faded(self.colors.1, rest)));
    }

    fn draw_petal(&self, pose: &Pose, out: &mut Vec<Shape>) {
        let facing = pose.flip.cos();
        let (front, base) = self.colors;
        let color = if facing >= 0.0 {
            front
        } else {
            mix(front, WHITE, 0.4)
        };
        // 真横を向いても、反りの分だけ幅が残る。
        let mut pen = Pen::new(out, pose.at, self.size, pose.alpha)
            .turned(pose.angle)
            .stretched(facing.abs().max(0.22), 1.0);
        motifs::petal(&mut pen, shade(color, 0.90 + 0.12 * facing.abs()), base);
    }

    fn draw_blossom(&self, pose: &Pose, out: &mut Vec<Shape>) {
        let mut pen = Pen::new(out, pose.at, self.size, pose.alpha)
            .turned(0.5)
            .stretched(1.0, 0.70 + 0.30 * pose.flip.cos().abs())
            .turned(pose.angle);
        motifs::blossom(&mut pen, self.colors.0, self.colors.1);
    }

    /// 雪。大きいものは結晶、小さいものは粒になる。
    fn draw_flake(&self, pose: &Pose, out: &mut Vec<Shape>) {
        /// 結晶にする大きさと、結晶の細かい枝まで描く大きさ(高さ 1080 の画面での値)。
        const CRYSTAL: f32 = 12.0;
        const FINE_CRYSTAL: f32 = 24.0;
        let (body, rim) = self.colors;
        let mut pen = Pen::new(out, pose.at, self.size, pose.alpha);
        if self.size > CRYSTAL * self.scale {
            let fine = self.size > FINE_CRYSTAL * self.scale;
            motifs::crystal(&mut pen.turned(pose.angle), body, fine);
        } else {
            // 淡い縁取りを敷いて、白い画面の上でも粒が見えるようにする。
            pen.disc((0.0, 0.0), 0.62, faded(rim, 0.45));
            pen.disc((0.0, 0.0), 0.44, mix(body, WHITE, 0.35));
        }
    }

    fn draw_coin(&self, pose: &Pose, oval: bool, out: &mut Vec<Shape>) {
        let mut pen = Pen::new(out, pose.at, self.size, pose.alpha).turned(pose.angle);
        if oval {
            motifs::koban(&mut pen, pose.flip);
        } else {
            motifs::coin(&mut pen, pose.flip);
        }
    }

    fn draw_heart(&self, pose: &Pose, lead: f32, out: &mut Vec<Shape>) {
        let grown = motifs::appearing_size(self.age + lead, 0.45);
        // 薄くすると部品の重なりが見えるので、縮めて消し、最後の一瞬だけ薄くする。
        let rest = self.life - self.age - lead;
        let left = smooth(rest / 0.35);
        let mut pen = Pen::new(out, pose.at, self.size, smooth(rest / 0.10))
            .turned(pose.angle + 0.20 * pose.flip.sin())
            .stretched(grown * left, grown * left);
        motifs::heart(&mut pen, self.colors.0);
    }

    fn draw_bubble(&self, pose: &Pose, lead: f32, rainbow: bool, out: &mut Vec<Shape>) {
        /// はじけるのにかける時間(秒)。
        const POP: f32 = 0.20;
        /// 縁に沿って変わる色相の幅(度)。虹色の玉では、ほぼ一周させる。
        const RAINBOW_SPREAD: f32 = 300.0;
        /// 金の玉では、金色と分かる範囲にとどめる。負なのは、緑でなく赤みの側へ寄せるため。
        const GOLD_SPREAD: f32 = -9.0;
        let time = self.age + lead;
        // 寿命が尽きる2刻み前に、はじけ終わる。
        let pop = (1.0 - (self.life - time - 2.0 * STEP) / POP).clamp(0.0, 1.0);
        let grown = motifs::appearing_size(time, 0.5);
        // 膜がゆれて、縦と横に交互に少し伸びる。
        let sway = 0.05 * (pose.flip * 3.1).sin();
        // はじけるしずくは自分で薄くなるので、消え際の不透明度は掛けない。
        let mut pen = Pen::new(out, pose.at, self.size, smooth(time / 0.1))
            .stretched(grown * (1.0 + sway), grown * (1.0 - sway));
        let (spread, haze) = if rainbow {
            (RAINBOW_SPREAD, hex(0xa8_b4_d8))
        } else {
            (GOLD_SPREAD, GOLD_DEEP)
        };
        let film = motifs::Film {
            hue: self.colors.0,
            spread,
            haze,
            // 大きい玉ほど、縁を細かく分ける。
            parts: match self.size / self.scale {
                s if s > 60.0 => 28,
                s if s > 24.0 => 18,
                _ => 12,
            },
        };
        motifs::bubble(&mut pen, &film, time + self.angle, pop);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::sample;
    use super::*;

    fn particle(e: &Emitter) -> Particle {
        Particle::new(e, 0, 8.0, &mut Rng::new(4))
    }

    /// 飛び出した粒子は、空気抵抗で止まるまでに、設定した距離だけ進む。
    #[test]
    fn launch_reach_is_the_distance_travelled() {
        let mut p = particle(&sample(1));
        for _ in 0..600 {
            p.fly(0.0);
        }
        assert!((p.x - 100.0 - 300.0).abs() < 1.0, "{}", p.x);
        assert!((p.y - 200.0).abs() < 1e-3);
        assert!(p.vx.abs() < 1.0);
    }

    /// 落ちる速さは、設定した速さに落ち着く。
    #[test]
    fn falling_settles_at_terminal_speed() {
        let mut p = particle(&Emitter {
            fall: 240.0,
            ..sample(1)
        });
        for _ in 0..600 {
            p.fly(0.0);
        }
        assert!((p.vy - 240.0).abs() < 0.5, "{}", p.vy);
    }

    /// 尾は、実際に通ってきた軌道の上に描く。
    #[test]
    fn past_retraces_the_path() {
        let mut p = particle(&Emitter {
            fall: 200.0,
            ..sample(1)
        });
        let mut path = vec![(p.x, p.y)];
        for _ in 0..100 {
            p.fly(0.0);
            path.push((p.x, p.y));
        }
        for back in [1, 10, 60, 100] {
            let (x, y) = p.past(back as f32 * STEP);
            let (px, py) = path[100 - back];
            assert!((x - px).hypot(y - py) < 1.0, "{back}");
        }
    }

    /// 紙は、回るにつれて幅が変わり(ひらひら)、真横を向いても消えない。
    #[test]
    fn paper_width_changes_as_it_flips() {
        let mut p = particle(&Emitter {
            look: Look::Paper { foil: false },
            size: (12.0, 12.0),
            glide: 60.0,
            fall: 200.0,
            ..sample(1)
        });
        let mut widths = Vec::new();
        for _ in 0..200 {
            p.fly(0.0);
            let mut out = Vec::new();
            p.draw(0.0, &mut out);
            if let Some(Shape::Quad { w, .. }) = out.first() {
                widths.push(*w);
            }
        }
        let (min, max) = widths
            .iter()
            .fold((f32::MAX, 0.0_f32), |(a, b), w| (a.min(*w), b.max(*w)));
        assert!((0.7..3.0).contains(&min) && max > 11.0, "{min} {max}");
    }
}

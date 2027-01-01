//! 紙テープ1本の動きと絵。[`super::Swarm`] が放出の設定から作り、刻みごとに動かし、コマごとに描く。
//!
//! 節をつないだ鎖として動かし、描くときに、ばねのような巻きぐせを付ける。揺れや巻きの係数は、見た目で決めた。

#![forbid(unsafe_code)]

use super::super::Shape;
use super::super::palette::{Pair, faded, shade};
use super::super::path::smooth;
use super::{Emitter, STEP, Zoom};
use crate::random::Rng;
use std::f32::consts::TAU;

/// 節の数。
const NODES: usize = 13;

/// 節と節の間を描くときの分割数。
const CURL_STEPS: usize = 6;

/// 節の位置と速度。
#[derive(Clone, Copy, Debug)]
struct Node {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

/// 紙テープ1本。
#[derive(Clone, Debug)]
pub(super) struct Tape {
    /// 先頭が、飛んでいく側の端。
    nodes: [Node; NODES],
    /// 節の間隔の上限(紙は伸びない)。
    link: f32,
    age: f32,
    life: f32,
    fade: f32,
    width: f32,
    drag: f32,
    decay: f32,
    fall: f32,
    glide: f32,
    /// 揺れと巻きの位相。
    phase: f32,
    /// 巻きの半径。
    curl: f32,
    /// 巻きの向きと速さ(毎秒)。
    roll: f32,
    colors: Pair,
}

impl Tape {
    /// `i` 番目の1本を作る。`left` はエフェクトの残り時間(秒)で、寿命をその中に収める。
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
        let drag = e.drag.max(0.01);
        let life = rng.range(e.life).min(left).max(STEP);
        let link = rng.range((26.0, 40.0)) * scale;
        // 勢いよく飛び出すテープは、飛びながら伸びる。勢いが弱いと丸まったままになるので、その分だけ、
        // 飛ぶ向きの後ろへ伸ばした姿で出す。
        let reach = (rx * zx).hypot(ry * zy).max(1e-3);
        let slack = (1.0 - reach / (link * NODES as f32 * 1.5)).max(0.0) * link * 0.9;
        let (ux, uy) = (rx * zx / reach, ry * zy / reach);
        let nodes = std::array::from_fn(|i| {
            // 後ろの節ほど遅く飛び出すので、まっすぐ伸びていく。
            let k = 1.0 - 0.62 * i as f32 / (NODES - 1) as f32;
            Node {
                x: x - ux * slack * i as f32,
                y: y - uy * slack * i as f32,
                vx: rx * drag * zx * k,
                vy: ry * drag * zy * k,
            }
        });
        let width = rng.range(e.size) * scale;
        let weight = rng.range((0.85, 1.2));
        let phase = rng.unit() * TAU;
        let curl = rng.range((11.0, 19.0)) * scale;
        let roll = rng.range((1.5, 3.5)) * if rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let colors = *rng.pick(&e.colors);
        Self {
            nodes,
            link,
            age: 0.0,
            life,
            fade: (life * 0.3).clamp(STEP, 0.6),
            width,
            drag,
            decay: (-drag * STEP).exp(),
            fall: e.fall * zy * weight,
            glide: e.glide * zx,
            phase,
            curl,
            roll,
            colors,
        }
    }

    /// まだ寿命があり、画面に見えているか、これから見えるか。`floor` は画面の下端。
    pub(super) fn is_alive(&self, floor: f32) -> bool {
        let in_sight = |n: &Node| n.y - self.curl * 2.0 < floor;
        self.age < self.life && self.nodes.iter().any(in_sight)
    }

    /// 1刻み進める。
    pub(super) fn step(&mut self, wind: f32) {
        let before = self.nodes;
        self.fly(wind);
        self.pull_together();
        for (n, old) in self.nodes.iter_mut().zip(&before) {
            // 縮めた分を速度に戻す。縮めなかった節では、飛んだときの速度とほぼ同じになる。速さの上限は、
            // 狭い画面で節が絡んだときに暴れるのを防ぐ。
            let limit = self.link * 60.0;
            let speed = |now: f32, was: f32| ((now - was) / STEP).clamp(-limit, limit);
            n.vx = n.vx * 0.5 + speed(n.x, old.x) * 0.5;
            n.vy = n.vy * 0.5 + speed(n.y, old.y) * 0.5;
        }
        self.age += STEP;
    }

    /// 節を1つずつ、空気の中を1刻み進める。式は粒子と同じ。
    fn fly(&mut self, wind: f32) {
        let travel = (1.0 - self.decay) / self.drag;
        for (i, n) in self.nodes.iter_mut().enumerate() {
            // 節ごとに少しずつずれて揺れ、帯が波打つ。
            let wave = self.phase + self.age * 2.6 + i as f32 * 0.55;
            let tx = self.glide * (wind + wave.sin());
            let ty = self.fall * (1.0 + 0.3 * (wave * 0.8).cos());
            let (ox, oy) = (n.vx - tx, n.vy - ty);
            n.x += tx * STEP + ox * travel;
            n.y += ty * STEP + oy * travel;
            n.vx = tx + ox * self.decay;
            n.vy = ty + oy * self.decay;
        }
    }

    /// 伸びすぎた間隔を、両側の節から縮める。1度では前の間隔がまた伸びるので、2度くり返す。
    fn pull_together(&mut self) {
        for _ in 0..2 {
            for i in 1..NODES {
                let (a, b) = (self.nodes[i - 1], self.nodes[i]);
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let d = dx.hypot(dy);
                if d > self.link {
                    let k = (d - self.link) / d * 0.5;
                    self.nodes[i - 1].x += dx * k;
                    self.nodes[i - 1].y += dy * k;
                    self.nodes[i].x -= dx * k;
                    self.nodes[i].y -= dy * k;
                }
            }
        }
    }

    /// 節 `i` の、`lead` 秒先の位置。範囲の外は端の節。
    fn node(&self, i: isize, lead: f32) -> (f32, f32) {
        let n = self.nodes[i.clamp(0, NODES as isize - 1) as usize];
        (n.x + n.vx * lead, n.y + n.vy * lead)
    }

    /// `lead` 秒先の姿を描く。
    pub(super) fn draw(&self, lead: f32, out: &mut Vec<Shape>) {
        let alpha = smooth(self.age / 0.04) * smooth((self.life - self.age) / self.fade);
        if alpha <= 0.0 {
            return;
        }
        // 張りつめて飛び出し、勢いが落ちるにつれて巻きぐせが戻る。
        let curl = self.curl * smooth((self.age - 0.12) / 0.9);
        let total = (NODES - 1) * CURL_STEPS;
        let mut last: Option<(f32, f32)> = None;
        for s in 0..=total {
            let (i, f) = ((s / CURL_STEPS) as isize, (s % CURL_STEPS) as f32);
            let f = f / CURL_STEPS as f32;
            let p = [-1, 0, 1, 2].map(|k| self.node(i + k, lead));
            let (x, tx) = spline(p.map(|p| p.0), f);
            let (y, ty) = spline(p.map(|p| p.1), f);
            let len = tx.hypot(ty).max(1e-3);
            let (tx, ty) = (tx / len, ty / len);
            let along = s as f32 / total as f32;
            // 端ほど強く巻く。
            let turn = self.phase + s as f32 * 0.58 + self.age * self.roll;
            let (sin, cos) = turn.sin_cos();
            let r = curl * (0.55 + 0.9 * along);
            let point = (
                x + r * (cos * tx * 0.55 - sin * ty),
                y + r * (cos * ty * 0.55 + sin * tx),
            );
            if let Some(from) = last {
                let (front, back) = self.colors;
                let side = if cos >= 0.0 { front } else { back };
                out.push(Shape::line(
                    from,
                    point,
                    // 裏返るところで細く見える。消えるときは、細くもして継ぎ目を目立たせない。
                    (self.width * (0.45 + 0.55 * cos.abs()) * (0.4 + 0.6 * alpha)).max(0.7),
                    faded(shade(side, 0.78 + 0.26 * cos.abs()), alpha),
                ));
            }
            last = Some(point);
        }
    }
}

/// 4点を通る曲線(Catmull-Rom)の、2点目と3点目の間 `t` での値と傾き。
fn spline(p: [f32; 4], t: f32) -> (f32, f32) {
    let a = 2.0 * p[1];
    let b = p[2] - p[0];
    let c = 2.0 * p[0] - 5.0 * p[1] + 4.0 * p[2] - p[3];
    let d = 3.0 * p[1] - p[0] - 3.0 * p[2] + p[3];
    (
        0.5 * (a + t * (b + t * (c + t * d))),
        0.5 * (b + t * (2.0 * c + t * 3.0 * d)),
    )
}

#[cfg(test)]
mod tests {
    use super::super::tests::sample;
    use super::super::{Launch, Look};
    use super::*;

    /// 紙テープは、切れたり絡んで飛び散ったりしない(節の間隔が、上限からあまり離れない)。
    #[test]
    fn tape_stays_in_one_piece() {
        for reach in [5.0, 300.0, 1200.0] {
            for zoom in [0.09, 1.0, 2.0] {
                let e = Emitter {
                    look: Look::Tape,
                    launch: Launch::Fan {
                        angle: -1.0,
                        spread: 0.0,
                        reach: (reach, reach),
                    },
                    fall: 200.0,
                    glide: 60.0,
                    zoom: Zoom {
                        size: zoom,
                        x: zoom,
                        y: zoom,
                    },
                    ..sample(1)
                };
                let mut t = Tape::new(&e, 0, 8.0, &mut Rng::new(9));
                for i in 0..900 {
                    t.step((i as f32 * 0.02).sin());
                    for pair in t.nodes.windows(2) {
                        let d = (pair[0].x - pair[1].x).hypot(pair[0].y - pair[1].y);
                        assert!(d <= t.link * 1.6, "{reach} {zoom} {i}: {d} / {}", t.link);
                    }
                }
            }
        }
    }
}

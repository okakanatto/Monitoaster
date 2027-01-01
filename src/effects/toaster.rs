//! トースターの絵。画面の下からせり上がり、震えて焼き上がり、トーストを飛ばす。presets::party が
//! 作り、props が描く。
//!
//! 時刻を渡すと姿が決まり、状態を持たない。トースターの座標は、足元の中央を原点とし、上が負。長さの
//! 単位は、高さ 1080 の画面でのピクセル。位置、大きさ、色、動きの係数は、見た目で決めた。

#![forbid(unsafe_code)]

use super::lettering::Lettering;
use super::palette::{BLACK, WHITE, faded, hex, mix, shade};
use super::path::{Period, ease_out, smooth, spring_out};
use super::pen::Pen;
use super::{Color, Shape};
use crate::random::Rng;
use std::f32::consts::{PI, TAU};

/// 本体の幅の半分。
const HALF: f32 = 212.0;
/// 本体の上端と下端。
const TOP: f32 = -286.0;
const BOTTOM: f32 = -20.0;
/// 本体の上の角の半径。
const CORNER: f32 = 118.0;
/// 焼く前のパンの幅の半分。パンの口より少し狭い。
const BREAD: f32 = 92.0;
/// パンの口の高さ。
pub(super) const SLOT: f32 = TOP - 8.0;
/// 画面の下にすっかり隠れる深さ。
const HIDDEN: f32 = 420.0;

/// 金具の色と、足やレバーの溝の黒っぽい色。
const STEEL: Color = hex(0xd9_dd_e3);
const DARK: Color = hex(0x3a_32_30);

/// トースター。
#[derive(Clone, Debug)]
pub(super) struct Toaster {
    /// 足元の中央。
    pub(super) foot: (f32, f32),
    /// 長さ 1 が何ピクセルか。
    pub(super) scale: f32,
    /// 本体の色。
    pub(super) body: Color,
    /// 帯の色。
    pub(super) band: Color,
    /// せり上がり終わる時刻(ミリ秒)。
    pub(super) up: u32,
    /// 焼き上がる時刻。2回目からは、追加で小さなトーストを飛ばす。
    pub(super) pops: Vec<u32>,
    /// 沈む間の時刻。
    pub(super) leave: Period,
    /// 主役のトースト。
    pub(super) toast: Toast,
    /// 左右へ飛んでいく小さなトースト。
    pub(super) slices: Vec<Slice>,
}

/// 主役のトースト。宙で回ってから正面を向いて止まり、文言が焼き付く。
#[derive(Clone, Debug)]
pub(super) struct Toast {
    /// 止まる位置。
    pub(super) center: (f32, f32),
    /// 幅の半分(ピクセル)。
    pub(super) half: f32,
    /// 飛び上がってから止まるまで(ミリ秒)。
    pub(super) flight: u32,
    /// 焼き印。文言が空なら押さない。幅の半分を 1 とする。
    pub(super) brand: Option<Lettering>,
    /// 焼き印の色。
    pub(super) ink: Color,
    pub(super) tones: Tones,
}

/// パンの色合い。
#[derive(Clone, Copy, Debug)]
pub(super) struct Tones {
    /// 耳。
    pub(super) crust: Color,
    /// 中。
    pub(super) crumb: Color,
}

/// 左右へ飛んでいく小さなトースト。
#[derive(Clone, Debug)]
pub(super) struct Slice {
    /// 飛び出す時刻(ミリ秒)。
    pub(super) at: u32,
    /// 飛び出す位置。
    pub(super) from: (f32, f32),
    /// 横の速さと、上がる高さ(ピクセル、毎秒)。
    pub(super) speed: f32,
    pub(super) height: f32,
    /// 上がりきるまでの時間(秒)。
    pub(super) climb: f32,
    /// 幅の半分。
    pub(super) half: f32,
    /// 回る向きと速さ(毎秒。ラジアン)。
    pub(super) spin: f32,
}

/// トーストの文字を入れる欄(幅、高さ)。幅の半分を 1 とする。
pub(super) const BRAND_AREA: (f32, f32) = (1.52, 1.16);

/// トーストの絵の、上の山の中心と半径。
const LOAF: (f32, f32) = (-0.52, 0.40);

/// 横の軸のまわりに回ったトーストの見え方。
struct Tilted {
    /// 見える高さの割合。正面を向くと 1。
    flat: f32,
    /// 手前の面が、厚みの分だけ縦にずれる量。奥の面は、逆へ同じだけずれる。
    edge: f32,
    /// 傾きの陰りを付けた色。
    crust: Color,
    crumb: Color,
}

impl Tilted {
    fn new(flip: f32, tones: Tones) -> Self {
        const THICKNESS: f32 = 0.20;
        let (sin, cos) = flip.sin_cos();
        let flat = cos.abs().max(0.05);
        // 真上から光が当たり、傾くと陰る。
        let light = 0.80 + 0.20 * flat;
        Self {
            flat,
            edge: THICKNESS * sin * cos.signum() / 2.0,
            crust: shade(tones.crust, light),
            crumb: shade(tones.crumb, light),
        }
    }

    /// パンの形を、`inset` だけ内側に縮め、`dy` だけ縦にずらして塗る。
    fn draw_loaf(&self, pen: &mut Pen, dy: f32, inset: f32, color: Color) {
        let flat = self.flat;
        let r = LOAF.1 - inset;
        let y = |v: f32| v * flat + dy;
        // 上の山。棒の端の丸みも、傾いた分だけつぶれる。
        let side = 1.0 - inset - r * flat;
        pen.bar((-side, y(LOAF.0)), (side, y(LOAF.0)), 2.0 * r * flat, color);
        pen.ellipse(
            (0.0, y(-0.64)),
            (0.80 - inset, (0.36 - inset) * flat),
            0.0,
            color,
        );
        // 胴と、角の丸い下の辺。
        let (w, low, c) = (0.90 - inset, 0.94 - inset, 0.15 - inset * 0.5);
        pen.quad(
            (0.0, y((LOAF.0 + low - c) / 2.0)),
            (2.0 * w, (low - c - LOAF.0) * flat),
            0.0,
            color,
        );
        let side = w - c * flat;
        pen.bar(
            (-side, y(low - c)),
            (side, y(low - c)),
            2.0 * c * flat,
            color,
        );
    }
}

/// トースト1枚。幅の半分が 1。`flip` は、横の軸のまわりに回った角度。
///
/// 面と、厚みの分だけずらした裏側を重ねる。金貨と同じ見せ方。
#[inline(never)]
pub(super) fn draw_toast(pen: &mut Pen, flip: f32, tones: Tones) {
    let toast = Tilted::new(flip, tones);
    let (crust, edge) = (toast.crust, toast.edge);
    if edge.abs() > 0.012 {
        let back = shade(crust, 0.66);
        toast.draw_loaf(pen, edge, 0.0, back);
        if toast.flat < 0.3 {
            // 真横に近いと、表と裏の間が空くので、間を埋める。
            pen.quad((0.0, 0.0), (1.80, 2.0 * edge.abs()), 0.0, back);
        }
        toast.draw_loaf(pen, 0.0, 0.0, shade(crust, 0.74));
    }
    toast.draw_loaf(pen, -edge, 0.0, shade(crust, 0.82));
    toast.draw_loaf(pen, -edge, 0.035, crust);
    toast.draw_loaf(pen, -edge, 0.085, mix(crust, toast.crumb, 0.55));
    toast.draw_loaf(pen, -edge, 0.125, toast.crumb);
}

/// 大きく見せるトーストの、焼き色と気泡と照り。[`draw_toast`] に続けて、同じ引数で描く。
fn draw_toast_texture(pen: &mut Pen, flip: f32, tones: Tones) {
    let Tilted {
        flat,
        edge,
        crust,
        crumb,
    } = Tilted::new(flip, tones);
    if flat < 0.35 {
        return;
    }
    let y = |v: f32| v * flat - edge;
    // 焼き色。縁に近いほど濃く、真ん中は淡い。
    for (x, v, r, a) in [
        (-0.50, -0.44, 0.50, 0.20),
        (0.52, -0.42, 0.48, 0.24),
        (-0.44, 0.46, 0.46, 0.20),
        (0.42, 0.44, 0.48, 0.26),
    ] {
        pen.glow((x, y(v)), r, faded(crust, a));
    }
    pen.glow((-0.05, y(0.0)), 0.80, faded(mix(crumb, WHITE, 0.55), 0.60));
    // 生地の気泡。
    let mut rng = Rng::new(11);
    for _ in 0..26 {
        let (x, v) = (rng.signed() * 0.78, rng.range((-0.78, 0.76)));
        let r = rng.range((0.010, 0.026));
        pen.ellipse(
            (x, y(v)),
            (r * 1.3, r * flat),
            0.4,
            faded(mix(crust, crumb, 0.35), 0.55),
        );
    }
    // 上の耳の照り。
    pen.bar(
        (-0.62, y(-0.905)),
        (-0.10, y(-0.945)),
        0.035 * flat,
        faded(WHITE, 0.35),
    );
}

impl Slice {
    /// 時刻 `t`(ミリ秒)の位置。飛び出す前と、落ちた後は `None`。
    fn at(&self, t: f32, floor: f32) -> Option<(f32, f32)> {
        let u = (t - self.at as f32) / 1000.0;
        if u < 0.0 {
            return None;
        }
        let rise = u / self.climb;
        let y = self.from.1 - self.height * (2.0 * rise - rise * rise);
        // 上がる間は、口からまっすぐ出てから広がる。
        let x = self.from.0 + self.speed * u * smooth(u / 0.25);
        (rise < 1.0 || y < floor + self.half * 1.5).then_some((x, y))
    }

    fn draw(&self, t: f32, floor: f32, tones: Tones, out: &mut Vec<Shape>) {
        let Some((x, y)) = self.at(t, floor) else {
            return;
        };
        let u = (t - self.at as f32) / 1000.0;
        let grow = 0.75 + 0.25 * ease_out(u / 0.4);
        let mut pen = Pen::new(out, (x, y), self.half * grow, 1.0).turned(self.spin * 0.45 * u);
        draw_toast(&mut pen, self.spin * 1.9 * u, tones);
    }
}

/// 主役のトーストの、ある時刻の姿。
struct Pose {
    at: (f32, f32),
    half: f32,
    roll: f32,
    flip: f32,
}

impl Toaster {
    /// 沈み始めてからの進み具合(0〜1)。
    fn leaving(&self, t: f32) -> f32 {
        self.leave.progress(t)
    }

    /// 最初に焼き上がる時刻。
    fn pop(&self) -> f32 {
        self.pops.first().copied().unwrap_or(0) as f32
    }

    /// 主役のトーストの姿。まだ口の中にあるときは `None`。
    fn pose(&self, t: f32) -> Option<Pose> {
        let toast = &self.toast;
        let since = t - self.pop();
        if since <= 0.0 {
            return None;
        }
        let u = since / toast.flight as f32;
        let from = (self.foot.0, self.foot.1 + (SLOT + BREAD) * self.scale);
        let lift = spring_out(u);
        // 正面を向いたまま、浮かんでゆっくりゆれる。
        let calm = smooth((u - 0.8) / 0.6);
        let time = since / 1000.0;
        let bob = calm * toast.half * 0.035 * (time * 2.1).sin();
        let roll =
            calm * 0.030 * (time * 1.35).sin() + 0.25 * (1.0 - ease_out(u)) * (u * 5.0).sin();
        // 沈むときは、少し浮いてから、回りながら落ちていく。
        let fall = self.leaving(t);
        let sink = (fall * fall * 2.3 - 0.9 * fall * (1.0 - fall) * (1.0 - fall))
            * (self.foot.1 - toast.center.1 + toast.half * 1.3);
        Some(Pose {
            at: (
                from.0 + (toast.center.0 - from.0) * ease_out(u),
                from.1 + (toast.center.1 - from.1) * lift + bob + sink,
            ),
            half: {
                let from = BREAD * self.scale;
                from + (toast.half - from) * ease_out(u * 0.9)
            },
            roll: roll + fall * fall * 0.5,
            // 2回転して、ちょうど正面で止まる。
            flip: -2.0 * TAU * (1.0 - ease_out(u * 0.92)) - 2.6 * fall * fall,
        })
    }

    #[inline(never)]
    pub(super) fn draw(&self, t: f32, out: &mut Vec<Shape>) {
        let floor = self.foot.1;
        let leaving = self.leaving(t);
        for s in &self.slices {
            s.draw(t, floor, self.toast.tones, out);
        }
        let pose = self.pose(t);
        // 口から出きるまでは、本体の後ろに描く。
        let emerged = pose
            .as_ref()
            .is_some_and(|p| p.at.1 + p.half * 0.94 < floor + SLOT * self.scale)
            || leaving > 0.0;
        self.draw_machine(t, leaving, pose.as_ref().filter(|_| !emerged), out);
        if emerged && let Some(pose) = pose {
            self.draw_main(t, &pose, out);
        }
    }

    fn draw_main(&self, t: f32, pose: &Pose, out: &mut Vec<Shape>) {
        let toast = &self.toast;
        if pose.at.1 - pose.half * 1.2 > self.foot.1 {
            return;
        }
        let mut pen = Pen::new(out, pose.at, pose.half, 1.0).turned(pose.roll);
        let facing = pose.flip.cos();
        if facing.abs() > 0.5 {
            // 影。背景から浮かせる。
            pen.glow((0.05, 0.16), 1.45, faded(BLACK, 0.20 * facing.abs()));
        }
        self.draw_steam(t, &mut pen);
        draw_toast(&mut pen, pose.flip, toast.tones);
        draw_toast_texture(&mut pen, pose.flip, toast.tones);
        let Some(brand) = &toast.brand else {
            return;
        };
        // 止まるころに、赤く熱した文字が焼き付いて、茶色に落ち着く。
        let burn = (t - self.pop() - toast.flight as f32 * 0.78) / 620.0;
        let shown = smooth(burn / 0.45) * smooth((facing - 0.75) / 0.2);
        if shown <= 0.0 {
            return;
        }
        let heat = 1.0 - smooth((burn - 0.25) / 0.9);
        let ink = mix(toast.ink, hex(0xff_6a_10), heat);
        for (i, line) in brand.lines.iter().enumerate() {
            let y = 0.06 + brand.offset(i);
            if heat > 0.0 {
                let glow = faded(hex(0xff_8a_20), 0.55 * heat * shown);
                pen.glow((0.0, y), brand.width * 0.62, glow);
            }
            // 焼けてへこんだ字の、下の縁の照り。
            let lip = faded(mix(toast.tones.crumb, WHITE, 0.6), 0.75 * shown);
            pen.text((0.0, y + 0.018), BRAND_AREA.0, brand.size, line, lip);
            pen.text((0.0, y), BRAND_AREA.0, brand.size, line, faded(ink, shown));
        }
    }

    /// トーストの上に立ちのぼる湯気。波打つ筋が、下から現れて上へ消える。
    fn draw_steam(&self, t: f32, pen: &mut Pen) {
        const PARTS: u32 = 14;
        let since = (t - self.pop() - self.toast.flight as f32 * 0.9) / 1000.0;
        let calm = 1.0 - smooth(self.leaving(t) / 0.25);
        if since <= 0.0 || calm <= 0.0 {
            return;
        }
        for (x, delay, height) in [(-0.46, 0.35, 0.62), (0.02, 0.0, 0.80), (0.48, 0.7, 0.58)] {
            let time = since - delay;
            if time <= 0.0 {
                continue;
            }
            // 1本ずつ、間を置いて何度も上がる。
            let u = (time / 1.9).fract();
            let point = |i: u32| {
                let v = i as f32 / PARTS as f32;
                let sway = (v * 6.5 - time * 3.2 + x * 4.0).sin();
                (x + 0.075 * sway * (0.3 + v), -1.02 - height * v)
            };
            // 灰色のにじみの上に白い光を重ねる。白い画面でも暗い画面でも見える。
            for (r, color) in [
                (0.130, faded(hex(0x7c_84_96), 0.20)),
                (0.095, faded(WHITE, 0.60)),
            ] {
                for i in 0..=PARTS {
                    let v = i as f32 / PARTS as f32;
                    // 見えている所が、筋に沿って上へ移っていく。
                    let near = smooth(1.0 - ((v - (u * 1.9 - 0.45)) / 0.5).abs());
                    let k = near * (1.0 - v * 0.5) * calm;
                    if k > 0.01 {
                        pen.glow(point(i), r * (0.6 + 0.5 * v), faded(color, k));
                    }
                }
            }
        }
    }

    /// トースターの本体。`bread` は、口から出かけている主役のトースト。
    fn draw_machine(&self, t: f32, leaving: f32, bread: Option<&Pose>, out: &mut Vec<Shape>) {
        let rise = spring_out(t / self.up as f32);
        let depth = (1.0 - rise) + leaving * leaving * 1.15 - 0.12 * leaving * (1.0 - leaving);
        if t <= 0.0 || depth >= 1.0 {
            return;
        }
        let pop = self.pop();
        // 焼いている間の熱。レバーが下りてから焼き上がりまで上がり、あとはゆっくり冷める。
        let lever_down = self.up as f32 * 0.95;
        let baking = ((t - lever_down - 120.0) / (pop - lever_down - 120.0)).clamp(0.0, 1.0);
        let cooling = (t - self.pops.last().copied().unwrap_or(0) as f32) / 1600.0;
        let heat = smooth(baking) * (1.0 - smooth(cooling));
        let shiver = if t < pop { baking * baking } else { 0.0 };
        // 飛び出す反動: 縮んでから伸び、減衰しながら揺れる。
        let kick: f32 = self
            .pops
            .iter()
            .map(|at| {
                let u = (t - *at as f32) / 1000.0;
                if u < 0.0 {
                    -0.5 * smooth((u + 0.16) / 0.16)
                } else {
                    (u * 17.0 - 0.45).sin().max(-0.8) * (-5.5 * u).exp()
                }
            })
            .sum();
        // 下から出てくるときの弾みも、伸び縮みにする。
        let squash = 1.0 + 0.085 * kick + 0.10 * (rise - 1.0).max(0.0);
        let hop = 26.0 * kick.max(0.0);
        let shake = shiver * 3.2 * (t * 0.095).sin();
        let foot = (
            self.foot.0 + shake * self.scale,
            self.foot.1 + (depth * HIDDEN - hop) * self.scale,
        );
        let mut pen = Pen::new(out, foot, self.scale, 1.0)
            .turned(shiver * 0.010 * (t * 0.071).sin())
            .stretched(1.0 / squash.sqrt(), squash);
        let pen = &mut pen;

        self.draw_back(pen, heat);
        // 焼いている間に口から見えている、パンの頭。
        if t < pop {
            let down = smooth((t - lever_down) / 170.0);
            let y = SLOT + BREAD * (0.30 + 0.62 * down);
            let mut part = pen.part((0.0, y), 1.0).stretched(BREAD, BREAD);
            // 焼ける前の中は白い。
            let tones = Tones {
                crumb: mix(self.toast.tones.crumb, WHITE, 0.45 * (1.0 - baking)),
                ..self.toast.tones
            };
            draw_toast(&mut part, 0.0, tones);
        }
        if let Some(pose) = bread {
            let mut part = Pen::new(pen.sink(), pose.at, pose.half, 1.0).turned(pose.roll);
            draw_toast(&mut part, pose.flip, self.toast.tones);
        }
        self.draw_front(pen, t);
    }

    /// 本体の輪郭を、`inset` だけ内側に縮めて塗る。上の角を大きく丸めた、ころんとした形。
    fn hull(pen: &mut Pen, inset: f32, shift: (f32, f32), color: Color) {
        let mut pen = pen.part(shift, 1.0);
        let (w, top, low) = (HALF - inset, TOP + inset, BOTTOM - inset);
        let (r, c) = (CORNER - inset, 50.0 - inset * 0.8);
        for side in [-1.0, 1.0] {
            pen.disc((side * (w - r), top + r), r, color);
        }
        pen.quad(
            (0.0, top + r / 2.0 + 0.5),
            (2.0 * (w - r), r + 1.0),
            0.0,
            color,
        );
        let (from, to) = (top + r, low - c);
        pen.quad(
            (0.0, (from + to) / 2.0),
            (2.0 * w, to - from + 1.0),
            0.0,
            color,
        );
        pen.bar((-w + c, low - c), (w - c, low - c), 2.0 * c, color);
    }

    /// 本体の後ろ側: 足と、口のまわりの金具と、熱の明かり。
    fn draw_back(&self, pen: &mut Pen, heat: f32) {
        // 足元の影と足。
        pen.ellipse((0.0, -2.0), (HALF * 0.98, 9.0), 0.0, faded(BLACK, 0.22));
        for side in [-1.0, 1.0] {
            let x = side * 138.0;
            pen.bar((x - 20.0, -12.0), (x + 20.0, -12.0), 24.0, DARK);
        }
        for (y, w, width, color) in [
            (TOP + 4.0, 128.0, 40.0, shade(STEEL, 0.66)),
            (TOP + 2.0, 128.0, 36.0, STEEL),
            (TOP - 4.0, 124.0, 18.0, mix(STEEL, WHITE, 0.7)),
        ] {
            pen.bar((-w, y), (w, y), width, color);
        }
        // 口。焼いている間は、中の電熱線が赤く光る。
        let hole = mix(hex(0x2a_20_1e), hex(0xff_6a_1c), heat * 0.9);
        pen.bar((-108.0, SLOT + 2.0), (108.0, SLOT + 2.0), 17.0, hole);
        if heat > 0.0 {
            for (x, r, a) in [
                (0.0, 150.0, 0.42),
                (-70.0, 105.0, 0.34),
                (70.0, 105.0, 0.34),
            ] {
                pen.glow((x, SLOT - 6.0), r, faded(hex(0xff_9a_3c), a * heat));
            }
        }
    }

    /// 本体の手前側。
    fn draw_front(&self, pen: &mut Pen, t: f32) {
        let body = self.body;
        // 濃い縁から明るい面へ、少しずつ縮めて重ね、左上から光の当たった丸みを出す。
        Self::hull(pen, 0.0, (0.0, 0.0), shade(body, 0.58));
        const LAYERS: u32 = 12;
        for i in 0..LAYERS {
            let u = i as f32 / (LAYERS - 1) as f32;
            let inset = 3.5 + 52.0 * u.powf(1.35);
            let color = if u < 0.5 {
                shade(body, 0.80 + 0.40 * u)
            } else {
                mix(body, WHITE, 0.24 * (u - 0.5))
            };
            Self::hull(pen, inset, (-7.0 * u, -13.0 * u), color);
        }
        // 下の帯。
        for (y, half, width, color) in [
            (-82.0, HALF - 3.0, 15.0, shade(self.band, 0.70)),
            (-83.5, HALF - 6.0, 9.0, self.band),
        ] {
            pen.quad((0.0, y), (half * 2.0, width), 0.0, color);
        }
        // 左上の照り。本体の丸みに沿わせる。
        let shine = |from: f32, to: f32, r: f32| {
            (0..=10).map(move |i| {
                let a = from + (to - from) * i as f32 / 10.0;
                (-HALF + CORNER + r * a.cos(), TOP + CORNER + r * a.sin())
            })
        };
        pen.ribbon(shine(PI * 1.02, PI * 1.40, 93.0), 15.0, faded(WHITE, 0.55));
        let end = (-HALF + CORNER + 93.0 * (PI * 1.02).cos(), TOP + CORNER);
        pen.bar(
            (end.0, end.1 + 2.0),
            (end.0, end.1 + 26.0),
            15.0,
            faded(WHITE, 0.32),
        );
        self.draw_lever(pen, t);
        self.draw_face(pen, t);
    }

    /// 横のレバー。下ろすと焼き始め、焼き上がると跳ね上がる。
    fn draw_lever(&self, pen: &mut Pen, t: f32) {
        let pop = self.pop();
        let down = smooth((t - self.up as f32 * 0.95) / 150.0);
        let back = if t > pop {
            spring_out((t - pop) / 170.0)
        } else {
            0.0
        };
        let y = -218.0 + 92.0 * (down - back);
        let x = HALF - 27.0;
        pen.bar((x, -222.0), (x, -120.0), 11.0, DARK);
        for (dy, width, color) in [
            (2.0, 30.0, shade(STEEL, 0.62)),
            (0.0, 26.0, STEEL),
            (-5.0, 9.0, mix(STEEL, WHITE, 0.8)),
        ] {
            pen.bar((x - 2.0, y + dy), (x + 47.0, y + dy), width, color);
        }
    }

    /// 小さな顔。焼いている間は目をぎゅっとつむり、焼き上がると笑う。
    fn draw_face(&self, pen: &mut Pen, t: f32) {
        let ink = hex(0x40_2a_22);
        let pop = self.pop();
        let strain = t > self.up as f32 * 1.1 && t < pop + 40.0;
        let happy = t >= pop + 40.0;
        // ときどき、まばたきする。
        let blink = (t - 250.0).rem_euclid(1900.0) < 110.0 && t > self.up as f32;
        for side in [-1.0, 1.0] {
            let x = side * 62.0;
            pen.glow((side * 104.0, -140.0), 30.0, faded(hex(0xff_5a_5a), 0.42));
            if strain {
                // >< の目。
                for dy in [-9.0, 9.0] {
                    pen.bar(
                        (x - side * 10.0, -166.0),
                        (x + side * 9.0, -166.0 + dy),
                        6.5,
                        ink,
                    );
                }
            } else if blink {
                pen.bar((x - 10.0, -164.0), (x + 10.0, -164.0), 6.0, ink);
            } else {
                pen.ellipse((x, -166.0), (11.5, 15.0), 0.0, ink);
                pen.disc((x - 3.5, -172.0), 4.4, WHITE);
                pen.disc((x + 4.0, -160.0), 2.2, faded(WHITE, 0.8));
            }
        }
        if happy {
            pen.bowl((0.0, -148.0), 21.0, ink);
            pen.ellipse((0.0, -134.5), (11.0, 6.0), 0.0, hex(0xf0_6a_62));
        } else {
            // 焼いている間は口をむずむずさせ、ふだんは小さくほほえむ。
            let point = |i: u32| {
                let u = i as f32 / 8.0;
                if strain {
                    (-15.0 + 30.0 * u, -142.0 + 3.0 * (u * TAU * 1.5).sin())
                } else {
                    let a = PI * (0.12 + 0.76 * u);
                    (-15.0 * a.cos(), -151.0 + 12.0 * a.sin())
                }
            };
            for i in 0..8 {
                pen.bar(point(i), point(i + 1), 5.5, ink);
            }
        }
    }
}

//! 粒子以外の絵(暗幕、明滅、縁を走る光、範囲の枠、クラッカーの筒)。presets が並べ、`Animation` が描く。
//! くす玉やトースターのような大きなものは、それぞれのファイルにある。
//!
//! どれも状態を持たず、時刻だけで姿が決まるので、コマの間隔や描画の遅れに影響されない。大きさや濃さの
//! 係数は、見た目で決めた。

#![forbid(unsafe_code)]

use super::balloon::Balloon;
use super::kusudama::Kusudama;
use super::meteor::Meteor;
use super::palette::{GOLD, NIGHT, WHITE, faded, mix, shade};
use super::path::{Rim, Run, Track, ease_out, smooth, spring_out};
use super::stamp::Stamp;
use super::toaster::Toaster;
use super::{Color, RectF, Shape};
use std::f32::consts::{PI, TAU};

/// 粒子以外の絵の1つ。
#[derive(Clone, Debug)]
pub(super) enum Prop {
    /// 暗幕。
    Veil(Veil),
    /// 全画面の明滅。
    Wash(Wash),
    /// 縁を走る光。
    Comet(Comet),
    /// 範囲の枠。
    Halo(Halo),
    /// クラッカーの筒。
    Tube(Tube),
    Kusudama(Box<Kusudama>),
    Toaster(Box<Toaster>),
    Stamp(Box<Stamp>),
    Balloon(Balloon),
    Meteor(Meteor),
}

/// 画面を暗くする幕。花火の夜空と、スポットライトに使う。
///
/// 暗い背景では光の色が映え、白い画面の上でも花火が見える。
#[derive(Clone, Debug)]
pub(super) struct Veil {
    /// 不透明度の時間変化。
    pub(super) alpha: Track,
    /// 照らしたままにする範囲。
    pub(super) hole: Option<Iris>,
}

/// 絞り。画面全体から監視していた範囲へ縮んで、目をそこへ導く。
#[derive(Clone, Copy, Debug)]
pub(super) struct Iris {
    /// 縮む前の矩形。
    pub(super) from: RectF,
    /// 縮んだ後の矩形。
    pub(super) to: RectF,
    /// 縮むのにかける時間(ミリ秒)。
    pub(super) close_ms: u32,
    /// 縁のぼかし。
    pub(super) feather: f32,
}

impl Iris {
    /// 時刻 `t`(ミリ秒)の矩形。
    fn at(&self, t: f32) -> RectF {
        let k = ease_out(t / (self.close_ms as f32).max(1.0));
        let f = |a: f32, b: f32| a + (b - a) * k;
        RectF {
            x: f(self.from.x, self.to.x),
            y: f(self.from.y, self.to.y),
            w: f(self.from.w, self.to.w),
            h: f(self.from.h, self.to.h),
        }
    }
}

/// 全画面の明滅。塗りつぶしに、四隅からの柔らかい光を重ねる。
#[derive(Clone, Debug)]
pub(super) struct Wash {
    pub(super) color: Color,
    /// 四隅の光の色。
    pub(super) corner: Color,
    /// 不透明度の時間変化。光過敏の人のために、山は1秒に3つまでにする(実際は1つ程度)。
    pub(super) alpha: Track,
    /// 画面の大きさ。
    pub(super) size: (f32, f32),
}

/// 縁を走る光。尾を引く。
#[derive(Clone, Debug)]
pub(super) struct Comet {
    /// 道のり。
    pub(super) run: Run,
    /// 尾の長さ(1周に対する割合)。
    pub(super) tail: f32,
    /// 太さ。
    pub(super) width: f32,
    pub(super) color: Color,
    /// 不透明度の時間変化。
    pub(super) alpha: Track,
    /// 走る光の下に、縁の全体をほのかに光らせるなら、画面の矩形(ネオンの1本目だけ)。
    pub(super) backlight: Option<RectF>,
}

/// 範囲の枠。柔らかく光って脈打ち、輪を外へ広げる。
#[derive(Clone, Debug)]
pub(super) struct Halo {
    /// 枠の動き。
    pub(super) iris: Iris,
    /// 枠の太さ。
    pub(super) width: f32,
    pub(super) color: Color,
    /// 不透明度の時間変化。
    pub(super) alpha: Track,
    /// 脈の間隔(ミリ秒)。光過敏の人のために、1秒より長くする。
    pub(super) beat_ms: u32,
    /// 外へ広がる輪の数(同時に見える数)。
    pub(super) rings: u32,
    /// 輪が広がる幅。
    pub(super) ring_reach: f32,
}

/// クラッカーの筒。画面の隅から飛び出し、破裂の反動で引っ込む。
#[derive(Clone, Debug)]
pub(super) struct Tube {
    /// とがった端。
    pub(super) tip: (f32, f32),
    /// 口の向き(ラジアン)。
    pub(super) angle: f32,
    /// 長さ。
    pub(super) length: f32,
    /// 口の半径。
    pub(super) mouth: f32,
    /// 筒の縞の2色。
    pub(super) stripes: (Color, Color),
    /// 破裂の時刻(ミリ秒)。
    pub(super) shots: Vec<u32>,
    /// 引っ込み始める時刻(ミリ秒)。
    pub(super) leave: u32,
}

/// 粒子より奥のものを描く。
///
/// 暗幕は、いくつあっても1枚にまとめ、いちばん濃いものに合わせる。重ねて真っ暗にしないためと、
/// 花火と同時に出しても、スポットライトの範囲を明るいまま残すため。
pub(super) fn draw_back(props: &[Prop], t: f32, out: &mut Vec<Shape>) {
    let mut dark = 0.0_f32;
    let mut hole = None;
    for p in props {
        if let Prop::Veil(v) = p {
            dark = dark.max(v.alpha.at(t));
            hole = hole.or(v.hole);
        }
    }
    if dark > 0.0 {
        let color = NIGHT.with_alpha(dark.min(1.0));
        out.push(match hole {
            Some(iris) => Shape::FillExcept {
                hole: iris.at(t),
                feather: iris.feather,
                color,
            },
            None => Shape::Fill { color },
        });
    }
    for p in props {
        match p {
            Prop::Wash(w) => w.draw(t, out),
            Prop::Comet(c) => c.draw(t, out),
            Prop::Halo(h) => h.draw(t, out),
            Prop::Meteor(m) => m.draw(t, out),
            _ => {}
        }
    }
}

/// 粒子より手前のものを描く。文字が紙吹雪に隠れないよう、文言の入るものを最も手前にする。
pub(super) fn draw_front(props: &[Prop], t: f32, out: &mut Vec<Shape>) {
    for p in props {
        match p {
            Prop::Tube(c) => c.draw(t, out),
            Prop::Balloon(b) => b.draw(t, out),
            _ => {}
        }
    }
    for p in props {
        match p {
            Prop::Kusudama(k) => k.draw(t, out),
            Prop::Toaster(m) => m.draw(t, out),
            Prop::Stamp(s) => s.draw(t, out),
            _ => {}
        }
    }
}

impl Wash {
    fn draw(&self, t: f32, out: &mut Vec<Shape>) {
        let a = self.alpha.at(t);
        if a <= 0.0 {
            return;
        }
        // 中央は白に近い淡い光にし、四隅を濃くする。平らな塗りつぶしより、光に包まれた感じになり、
        // 灰色の画面でも色が濁らない。
        out.push(Shape::Fill {
            color: mix(self.color, WHITE, 0.45).with_alpha((a * 0.6).min(1.0)),
        });
        let (w, h) = self.size;
        for (x, y) in [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)] {
            out.push(Shape::Glow {
                x,
                y,
                r: w.hypot(h) * 0.52,
                color: self.corner.with_alpha((a * 1.25).min(1.0)),
            });
        }
    }
}

impl Comet {
    pub(super) fn draw(&self, t: f32, out: &mut Vec<Shape>) {
        let alpha = self.alpha.at(t);
        if alpha <= 0.0 {
            return;
        }
        if let Some(room) = self.backlight {
            self.draw_backlight(room, alpha, out);
        }
        let progress = self.run.progress(t);
        // 走り出しでは、走った分しか尾がない。
        let tail = self.tail.min(self.run.laps * progress) * self.run.rim.length();
        if tail < 1.0 {
            return;
        }
        let head = self.run.distance(progress);
        self.draw_haze(head, tail, alpha, out);
        self.draw_body(head, tail, alpha, out);
        self.draw_head(head, alpha, out);
    }

    /// 帯の芯の色。白く熱い。
    fn core(&self) -> Color {
        mix(self.color, WHITE, 0.75)
    }

    /// 縁の全体の、ほのかな光。
    fn draw_backlight(&self, room: RectF, alpha: f32, out: &mut Vec<Shape>) {
        // 縁からにじむ光は、画面の中央を抜いた塗りつぶしで表す(ぼかしがなめらかになる)。
        let hem = self.width * 5.0;
        out.push(Shape::FillExcept {
            hole: grow(room, -hem),
            feather: hem,
            color: faded(self.color, alpha * 0.30),
        });
        for (a, b) in self.run.rim.outline() {
            for (k, strength) in [(1.0, 0.22), (0.4, 0.55)] {
                let color = faded(self.color, alpha * strength);
                out.push(Shape::ribbon(a, b, self.width * k, color));
            }
        }
    }

    /// 先頭から尾へ続く、柔らかい光。半径より細かい間隔で重ねて、切れ目をなくす。
    fn draw_haze(&self, head: f32, tail: f32, alpha: f32, out: &mut Vec<Shape>) {
        const GLOWS: u32 = 40;
        for i in (0..GLOWS).rev() {
            let behind = self.width * 2.4 * i as f32;
            if behind > tail {
                continue;
            }
            let rest = 1.0 - i as f32 / GLOWS as f32;
            out.push(Shape::glow(
                self.run.rim.at(head - behind),
                self.width * (3.2 + 3.4 * rest),
                faded(self.color, alpha * 0.26 * rest),
            ));
        }
    }

    /// 先細りの帯。縁取りの影、色の帯、芯の順に重ねる。影は、白い画面の上で明るい色を浮かせる。
    fn draw_body(&self, head: f32, tail: f32, alpha: f32, out: &mut Vec<Shape>) {
        const PARTS: u32 = 72;
        let point = |i: u32| self.run.rim.at(head - tail * i as f32 / PARTS as f32);
        for (k, color, a) in [
            (2.0, shade(self.color, 0.35), 0.34),
            (1.4, self.color, 1.0),
            (0.55, self.core(), 1.0),
        ] {
            for i in (0..PARTS).rev() {
                let rest = 1.0 - (i as f32 + 0.5) / PARTS as f32;
                // 細い芯は、尾の途中で早めに消す。
                let fall = if k < 1.0 { rest * rest } else { rest };
                out.push(Shape::ribbon(
                    point(i + 1),
                    point(i),
                    self.width * k * (0.35 + 0.65 * rest),
                    faded(color, alpha * a * fall),
                ));
            }
        }
    }

    /// 先頭の光。
    fn draw_head(&self, head: f32, alpha: f32, out: &mut Vec<Shape>) {
        let at = self.run.rim.at(head);
        let halo = faded(mix(self.color, WHITE, 0.35), alpha * 0.70);
        out.push(Shape::glow(at, self.width * 9.0, halo));
        let core = faded(self.core(), alpha);
        out.push(Shape::circle(at, self.width * 0.85, core));
    }
}

/// 縁の全体を、同じ太さの線で描く。
fn draw_rim(rim: &Rim, width: f32, color: Color, out: &mut Vec<Shape>) {
    out.extend(
        rim.outline()
            .map(|(a, b)| Shape::ribbon(a, b, width, color)),
    );
}

/// 矩形を四方へ `n` だけ広げる。
pub(super) fn grow(r: RectF, n: f32) -> RectF {
    RectF {
        x: r.x - n,
        y: r.y - n,
        w: r.w + n * 2.0,
        h: r.h + n * 2.0,
    }
}

impl Halo {
    fn draw(&self, t: f32, out: &mut Vec<Shape>) {
        let alpha = self.alpha.at(t);
        if alpha <= 0.0 {
            return;
        }
        let rect = self.iris.at(t);
        let beats = (t - self.iris.close_ms as f32) / (self.beat_ms as f32).max(1.0);
        // 0〜1 をゆっくり往復する。
        let pulse = 0.5 - 0.5 * (beats.max(0.0) * TAU).cos();
        // 範囲の中を照らす、淡い光。
        out.push(Shape::glow(
            (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0),
            rect.w.max(rect.h) * 0.75 + self.ring_reach,
            faded(mix(self.color, WHITE, 0.4), alpha * (0.12 + 0.08 * pulse)),
        ));
        self.draw_rings(rect, beats, alpha, out);
        let rim = Rim::new(rect, self.corner());
        self.draw_haze(&rim, pulse, alpha, out);
        for (k, color, a) in [
            (1.6, shade(self.color, 0.4), 0.5),
            (1.0, self.color, 1.0),
            (0.35, mix(self.color, WHITE, 0.8), 0.35 + 0.6 * pulse),
        ] {
            draw_rim(&rim, self.width * k, faded(color, alpha * a), out);
        }
    }

    /// 枠の角の半径。
    fn corner(&self) -> f32 {
        self.width * 3.0
    }

    /// 外へ広がる輪。`beats` は、絞り終わってから数えた脈の数(絞っている間は負)。
    fn draw_rings(&self, rect: RectF, beats: f32, alpha: f32, out: &mut Vec<Shape>) {
        if beats <= 0.0 {
            return;
        }
        for i in 0..self.rings {
            let u = beats - i as f32 / self.rings as f32;
            if u < 0.0 {
                continue;
            }
            let u = u.fract();
            let rest = (1.0 - u) * (1.0 - u) * smooth(u / 0.1);
            let spread = self.ring_reach * ease_out(u);
            // 外へ広がるほど、角を丸くする。
            let rim = Rim::new(
                grow(rect, spread + self.width),
                self.corner() + spread * 0.5,
            );
            for (k, a) in [(3.2, 0.22), (1.0, 0.75)] {
                let width = self.width * k * (1.0 - 0.6 * u);
                draw_rim(&rim, width, faded(self.color, alpha * a * rest), out);
            }
        }
    }

    /// 枠のにじみ。縁に沿って、半径より細かい間隔で光を並べ、切れ目をなくす。
    fn draw_haze(&self, rim: &Rim, pulse: f32, alpha: f32, out: &mut Vec<Shape>) {
        let length = rim.length();
        let count = (length / (self.width * 2.4).max(1.0)).clamp(24.0, 110.0) as u32;
        let gap = length / count as f32;
        let r = (self.width * (5.0 + 3.0 * pulse)).max(gap * 2.2);
        let color = faded(self.color, alpha * (0.15 + 0.10 * pulse));
        out.extend((0..count).map(|i| Shape::glow(rim.at(gap * i as f32), r, color)));
    }
}

impl Tube {
    /// 口の中心(破裂の出どころ)。
    pub(super) fn muzzle(&self) -> (f32, f32) {
        let (sin, cos) = self.angle.sin_cos();
        (
            self.tip.0 + cos * self.length,
            self.tip.1 + sin * self.length,
        )
    }

    pub(super) fn draw(&self, t: f32, out: &mut Vec<Shape>) {
        let leaving = ((t - self.leave as f32) / 420.0).clamp(0.0, 1.0);
        if leaving >= 1.0 {
            return;
        }
        // 出てくるときは弾み、去るときは加速して沈む。
        let hidden = 1.0 - spring_out(t / 90.0);
        let slide =
            -(hidden + leaving * leaving) * self.length * 1.5 - self.recoil(t) * self.length * 0.16;
        let alpha = smooth(t / 50.0) * (1.0 - smooth((leaving - 0.5) / 0.5));
        let (sin, cos) = self.angle.sin_cos();
        let (x0, y0) = (self.tip.0 + cos * slide, self.tip.1 + sin * slide);
        // 筒の中の点。とがった端から口までの割合 `f` と、中心の線からの横のずれで表す。
        let at = |f: f32, side: f32| {
            let along = f * self.length;
            (x0 + cos * along - sin * side, y0 + sin * along + cos * side)
        };
        self.draw_cone(alpha, at, out);
        // 口の縁。
        for (half, width, color) in [(1.10, 0.20, shade(GOLD, 0.72)), (1.08, 0.11, GOLD)] {
            out.push(Shape::line(
                at(1.0, -self.mouth * half),
                at(1.0, self.mouth * half),
                self.mouth * width,
                faded(color, alpha),
            ));
        }
    }

    /// 破裂の反動(0〜1)。
    fn recoil(&self, t: f32) -> f32 {
        let kick = |shot: &u32| {
            let u = (t - *shot as f32) / 260.0;
            if (0.0..1.0).contains(&u) {
                smooth(u / 0.12) * (1.0 - u) * (1.0 - u)
            } else {
                0.0
            }
        };
        self.shots.iter().map(kick).sum()
    }

    /// 円すいの表面を、とがった端から口へ伸びる細い帯で埋める。輪郭が滑らかな直線になり、帯ごとの
    /// 明るさで丸みが出る。輪郭に近い帯から描き、手前の帯を上に重ねる。
    fn draw_cone(&self, alpha: f32, at: impl Fn(f32, f32) -> (f32, f32), out: &mut Vec<Shape>) {
        const STRIPS: u32 = 16;
        let step = PI / STRIPS as f32;
        for i in (0..STRIPS / 2).rev() {
            for side in [-1.0, 1.0] {
                let a = side * (i as f32 + 0.5) * step;
                let color = if i.is_multiple_of(2) == (side > 0.0) {
                    self.stripes.0
                } else {
                    self.stripes.1
                };
                // 光は左上から当たる。
                let light = 0.70 + 0.42 * (a + 0.55).cos().max(0.0);
                out.push(Shape::ribbon(
                    at(0.0, 0.0),
                    at(1.0, self.mouth * a.sin()),
                    self.mouth * step * a.cos() * 1.3 + 1.0,
                    faded(shade(color, light), alpha),
                ));
            }
        }
    }
}

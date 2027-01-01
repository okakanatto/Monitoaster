//! エフェクトの定義と計算。注文([`Order`])から、コマごとに描く図形([`Shape`])を作る。
//!
//! 通知のたびに、app が [`choose`] で種類を選び、render がモニターごとに [`Animation`] を作って描く。
//! 中の流れは、presets が注文を種類ごとの構成(放出と絵の並び)にし、particles が粒子を、props がほかの絵を
//! 図形にする。絵を描く関数は、palette(色)、path(動きと道筋)、pen(部品を組み立てるペン)を使う。
//!
//! 絵はすべて計算で作り、画像ファイルを持たない。長さ(8秒)、全画面の明滅(1秒に3回)、粒子の数の
//! 上限はここで守り、単体テストで確かめる。OS に依存しない。
//!
//! 何度も呼ぶ小さな計算に付けた `#[inline(never)]` は、展開で exe が約 20KB 大きくなるのを防ぐ(random も同じ)。

#![forbid(unsafe_code)]

mod balloon;
mod kusudama;
mod lettering;
mod letters;
mod meteor;
mod motifs;
mod palette;
mod particles;
mod path;
mod pen;
mod presets;
mod props;
mod stamp;
mod thumbnail;
mod toaster;

use crate::random::Rng;
use crate::types::{Choice, EffectKind, Level, Rgb};
use particles::Swarm;
use presets::Script;
use props::Prop;

pub use thumbnail::thumbnail;

/// 1回のエフェクトの最長。出している間は Esc キーがほかのアプリに届かないので、短く抑える。
pub const MAX_DURATION_MS: u32 = 8_000;

/// モニター1台あたりの粒子の数の上限。
pub const MAX_PARTICLES: usize = 600;

/// 図形の色。どれも 0.0〜1.0。`a` は不透明度で、ほかの3つには掛けていない(ストレートアルファ)。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    /// 8ビットの色に不透明度を付ける。
    pub fn new(c: Rgb, a: f32) -> Self {
        let f = |v: u8| f32::from(v) / 255.0;
        Self {
            r: f(c.r),
            g: f(c.g),
            b: f(c.b),
            a,
        }
    }

    /// 不透明度だけを変えた色。
    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }
}

/// 実数の矩形。モニターの左上を原点とする物理ピクセル。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 描く図形。並び順に重ねる(後のものほど手前)。
///
/// 座標はモニターの左上を原点とする物理ピクセル。角度はラジアンで、時計回りが正。
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// 回した長方形(紙吹雪など)。`x`, `y` は中心。
    Quad {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        angle: f32,
        color: Color,
    },
    /// 円。`x`, `y` は中心。
    Circle {
        x: f32,
        y: f32,
        r: f32,
        color: Color,
    },
    /// 回した楕円。`x`, `y` は中心、`rx` と `ry` は回す前の横と縦の半径。
    Ellipse {
        x: f32,
        y: f32,
        rx: f32,
        ry: f32,
        angle: f32,
        color: Color,
    },
    /// 光。中心が `color` で、半径 `r` の縁へ向かって透明になる円。
    Glow {
        x: f32,
        y: f32,
        r: f32,
        color: Color,
    },
    /// 線分。端は丸い。
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: Color,
    },
    /// 半円(くす玉の殻など)。`x`, `y` は中心。`angle` が 0 のとき左半分で、右側の縁が平ら。
    HalfDisc {
        x: f32,
        y: f32,
        r: f32,
        angle: f32,
        color: Color,
    },
    /// 全体を1色で塗る。
    Fill {
        /// 塗る色。
        color: Color,
    },
    /// `hole` を除いた全体を塗る。`feather` は縁のぼかしの幅。
    FillExcept {
        hole: RectF,
        feather: f32,
        color: Color,
    },
    /// 文字。`rect` の中央に、1行の高さ `size` で描き、`rect` の中心のまわりに `angle` だけ回す。
    Text {
        rect: RectF,
        size: f32,
        text: String,
        /// 縦書きの字の形にするか(くす玉の垂れ幕)。そのときの `text` は、1字ごとに改行してある。
        vertical: bool,
        angle: f32,
        color: Color,
    },
}

/// よく使う図形を、点と大きさで作る。
impl Shape {
    /// 2点を結ぶ線。端は丸い。
    fn line(from: (f32, f32), to: (f32, f32), width: f32, color: Color) -> Self {
        Self::Line {
            x1: from.0,
            y1: from.1,
            x2: to.0,
            y2: to.1,
            width,
            color,
        }
    }

    /// 2点を結ぶ、端の平らな帯。半透明の帯を継ぎ足しても、継ぎ目が濃くならない(線では、丸い端の重なった
    /// ところが珠のように見えてしまう)。
    fn ribbon(from: (f32, f32), to: (f32, f32), width: f32, color: Color) -> Self {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        Self::Quad {
            x: (from.0 + to.0) / 2.0,
            y: (from.1 + to.1) / 2.0,
            w: dx.hypot(dy),
            h: width,
            angle: dy.atan2(dx),
            color,
        }
    }

    /// 円。
    fn circle((x, y): (f32, f32), r: f32, color: Color) -> Self {
        Self::Circle { x, y, r, color }
    }

    /// 光。
    fn glow((x, y): (f32, f32), r: f32, color: Color) -> Self {
        Self::Glow { x, y, r, color }
    }
}

/// どんなエフェクトを出すか。どのモニターにも同じものを出す。
#[derive(Clone, Debug, PartialEq)]
pub struct Design {
    /// 同時に出す種類。空なら何も描かずにすぐ終わる。
    pub kinds: Vec<EffectKind>,
    /// 強さ。
    pub intensity: Level,
    /// レア(たまに出る、金色中心の特別版)か。
    pub rare: bool,
    /// 「点滅を減らす」設定。花火やクラッカーが開く瞬間の閃光を出さない。
    pub reduce_flash: bool,
    /// 主役の色。どのエフェクトでも、目立つ所に使う。
    pub accent: Rgb,
    /// 垂れ幕、トースト、スタンプに入れる文言。
    pub message: String,
}

/// モニター1台分の注文。
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub design: Design,
    /// モニターの幅と高さ(物理ピクセル)。
    pub width: f32,
    pub height: f32,
    /// 監視していた範囲(このモニターの左上を原点とする)。このモニターになければ `None`。
    pub region: Option<RectF>,
    /// 乱数の種。モニターごとに変える。
    pub seed: u64,
}

/// 出すエフェクトを選ぶ。候補がなければ空。
///
/// - ふだんは1つ、強さが「強」なら違う種類を2つ。
/// - `previous`(前回の1つ目)は、外しても数が足りるなら選ばない。
/// - 点滅を減らすときは、フラッシュを候補から外す。
pub fn choose(
    selected: &[EffectKind],
    intensity: Level,
    reduce_flash: bool,
    previous: Option<EffectKind>,
    seed: u64,
) -> Vec<EffectKind> {
    // 設定ファイルは信頼しない。重複が書いてあっても、抽選を偏らせない。
    let mut candidates: Vec<EffectKind> = EffectKind::ALL
        .iter()
        .copied()
        .filter(|k| selected.contains(k) && !(reduce_flash && *k == EffectKind::Flash))
        .collect();
    let count = if intensity == Level::High { 2 } else { 1 };
    if candidates.len() > count {
        candidates.retain(|k| Some(*k) != previous);
    }
    let mut rng = Rng::new(seed ^ SALT_CHOOSE);
    let mut chosen = Vec::new();
    while chosen.len() < count && !candidates.is_empty() {
        let kind = *rng.pick(&candidates);
        candidates.retain(|k| *k != kind);
        chosen.push(kind);
    }
    chosen
}

/// 種類の抽選で種に混ぜる値。[`SALT_RARE`] と変えて、2つの抽選の当たりを連動させない。
const SALT_CHOOSE: u64 = 0x6368_6f6f_7365_0001;
/// レアの抽選で種に混ぜる値。
const SALT_RARE: u64 = 0x7261_7265_0000_0002;

/// レア(金色中心の特別版)にするか。確率は 3%。
pub fn is_rare(seed: u64) -> bool {
    Rng::new(seed ^ SALT_RARE).below(100) < 3
}

/// モニター1台分のエフェクトの進行。
#[derive(Debug)]
pub struct Animation {
    props: Vec<Prop>,
    swarm: Swarm,
    now: u32,
    end: u32,
}

impl Animation {
    /// 注文どおりのエフェクトを用意する。
    pub fn new(order: &Order) -> Self {
        let mut script = Script::default();
        for kind in EffectKind::ALL {
            if order.design.kinds.contains(kind) {
                script.append(presets::script(*kind, order));
            }
        }
        // presets で時間を書き間違えても、最長の時間はここで守る。
        let end = script.end.min(MAX_DURATION_MS);
        let (_, height) = presets::screen(order);
        Self {
            props: script.props,
            swarm: Swarm::new(
                script.emitters,
                end,
                height,
                Rng::new(order.seed.rotate_left(32)),
            ),
            now: 0,
            end,
        }
    }

    /// 時間を `dt_ms` 進める。大きな値(描画が止まっていたとき)でも壊れない。
    pub fn advance(&mut self, dt_ms: u32) {
        // 終わりで頭打ちにするので、どんなに大きな値でも、計算の量は1回のエフェクトの分まで。
        self.now = self.now.saturating_add(dt_ms).min(self.end);
        self.swarm.run_to(self.now);
    }

    /// 今のコマの図形を `out` に入れる(前の中身は消す。領域は使い回す)。
    pub fn draw(&self, out: &mut Vec<Shape>) {
        out.clear();
        if self.is_finished() {
            return;
        }
        let t = self.now as f32;
        props::draw_back(&self.props, t, out);
        self.swarm.draw(self.now, out);
        props::draw_front(&self.props, t, out);
    }

    /// 終わったか。始めてから [`MAX_DURATION_MS`] 以内に必ず真になる。
    pub fn is_finished(&self) -> bool {
        self.now >= self.end
    }

    /// 今ある粒子の数。
    #[cfg(test)]
    pub fn particle_count(&self) -> usize {
        self.swarm.len()
    }

    /// 粒子を半分にする。以後に出す数も半分になる。描画が間に合わないときに呼ぶ。
    pub fn halve_particles(&mut self) {
        self.swarm.halve();
    }
}

#[cfg(test)]
mod tests;

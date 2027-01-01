//! アイコンの絵。画像ファイルを持たず、計算で描く。ウィンドウとタスクバーのアイコンに使い、exe のアイコンも
//! 同じ絵から tools/resgen が作る。OS に依存しない。
//!
//! 状態は色だけでなく形でも区別できるようにする。16px で見分けられ、明るいタスクバーでも暗いタスクバーでも
//! 見えることが条件。
//!
//! 描き方: 1画素を細かい格子に分け、それぞれの点の色を「図形までの距離」で決めて平均する。
//! 座標は絵の中心を原点とする画素の単位で、右と下が正。まっすぐな線(縦2本線、角の枠)は、
//! 小さな絵でぼけないように画素の境目に合わせる。大きさと位置の係数は、見た目で決めた。
//!
//! draw の `Pixels` とは別に塗る。`Pixels` は塗ってある背景に重ねるもので、透けた絵を作れない。ここでは、
//! 塗らない所を透明のまま残し、縁の色は塗った点だけで平均する。

#![forbid(unsafe_code)]

use crate::types::Rgb;

/// アイコンの種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconKind {
    /// 停止中。灰色の、輪郭だけの円。
    Idle,
    /// 監視中。緑で塗りつぶした円と、中央の白い点。
    Watching,
    /// 通知した。金色の星。
    Notified,
    /// 一時停止中。橙色の円に、白い縦2本線。
    Paused,
    /// アプリのアイコン(exe、ウィンドウ)。
    App,
}

/// 描ける大きさの上限(画素)。表示の拡大率などの計算違いで、巨大なメモリを確保しないため。
pub const MAX_SIZE: u32 = 512;

/// 横と縦の組(位置、大きさの半分、向きの cos と sin)。
type Vec2 = (f32, f32);

const WHITE: Rgb = Rgb::new(0xff, 0xff, 0xff);

// 縁取りのない停止中と監視中は、1色で明るいタスクバー(#f3f3f3)とも暗いタスクバー(#202020)とも
// 3:1 以上のコントラストになる、中くらいの明るさにする。
const GRAY: Rgb = Rgb::new(0x80, 0x84, 0x88);
const GREEN: Rgb = Rgb::new(0x1a, 0x9f, 0x4b);
// 金と橙は明るいほうが目立つので、濃い縁取りで明るいタスクバーに負けないようにする。
const GOLD: Rgb = Rgb::new(0xff, 0xc4, 0x1f);
const GOLD_RIM: Rgb = Rgb::new(0x9c, 0x62, 0x00);
const ORANGE: Rgb = Rgb::new(0xf2, 0x7d, 0x16);
const ORANGE_RIM: Rgb = Rgb::new(0xb4, 0x4e, 0x00);

/// アプリの絵の地。上から下へ少しずつ濃くする。
const GROUND_TOP: Rgb = Rgb::new(0x5f, 0x63, 0xee);
const GROUND_BOTTOM: Rgb = Rgb::new(0x38, 0x33, 0xa8);
const CORAL: Rgb = Rgb::new(0xff, 0x5f, 0x6d);
const MINT: Rgb = Rgb::new(0x23, 0xcb, 0x9a);
const SKY: Rgb = Rgb::new(0x3f, 0xae, 0xff);

/// `size`×`size` 画素の絵を作る。上から下、1画素4バイト(B, G, R, A。ストレートα)。
///
/// `size` が 0 か [`MAX_SIZE`] を超えるときは、空を返す。頼んだ大きさと違う絵を返すと、
/// 呼び出し側が画素の数を取り違えるため。
pub fn render(kind: IconKind, size: u32) -> Vec<u8> {
    draw(size, |size, point| paint(kind, size, point))
}

/// アプリの絵の右下に、状態の印を重ねた絵。タスクバーのボタンに使う。形は [`render`] と同じ。
///
/// 印のまわりは少し透かして、アプリの絵と見分けられるようにする。
pub fn render_badged(badge: IconKind, size: u32) -> Vec<u8> {
    draw(size, |size, (x, y)| {
        let side = snap(size * 0.56);
        let gap = snap(size * 0.05);
        // 印の中心。絵の右下の角に寄せる。
        let middle = (size - side) / 2.0;
        let (bx, by) = (x - middle, y - middle);
        paint(badge, side, (bx, by)).or_else(|| {
            let near = length(bx, by) <= side / 2.0 + gap;
            (!near).then(|| app(size, x, y)).flatten()
        })
    })
}

/// 1点ごとの色から、絵を作る。
fn draw(size: u32, color_at: impl Fn(f32, Vec2) -> Option<Rgb>) -> Vec<u8> {
    if size == 0 || size > MAX_SIZE {
        return Vec::new();
    }
    // 1画素を縦横いくつに分けるか。小さな絵ほど縁の滑らかさが目立つので細かくする。
    let grid: u32 = if size <= 64 { 8 } else { 4 };
    let samples = grid * grid;
    // 格子の点の座標。中心を挟んで符号だけが変わるので、対称な図形は画素も完全に対称になる。
    let span = (size * grid) as i32;
    let at = |i: u32| (2 * i as i32 + 1 - span) as f32 / (2 * grid) as f32;

    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let mut sum = [0u32; 3];
            let mut hits = 0u32;
            for sy in 0..grid {
                for sx in 0..grid {
                    let point = (at(px * grid + sx), at(py * grid + sy));
                    if let Some(color) = color_at(size as f32, point) {
                        hits += 1;
                        for (s, c) in sum.iter_mut().zip([color.r, color.g, color.b]) {
                            *s += u32::from(c);
                        }
                    }
                }
            }
            // 色は塗られた点だけで平均する(ストレートα)。
            let [r, g, b] = sum.map(|s| (s + hits / 2).checked_div(hits).unwrap_or(0) as u8);
            let a = ((hits * 255 + samples / 2) / samples) as u8;
            out.extend_from_slice(&[b, g, r, a]);
        }
    }
    out
}

/// 絵の中の1点の色。塗らない所は `None`。
fn paint(kind: IconKind, size: f32, (x, y): Vec2) -> Option<Rgb> {
    // 円の縁が画素の途中に来ると、16px では細い線がにじんで消えるので、境目に合わせる。
    let radius = snap(size * 0.48);
    let rim = (size * 0.06).max(1.0);
    match kind {
        IconKind::Idle => {
            let depth = radius - length(x, y);
            (0.0..=snap(size * 0.125)).contains(&depth).then_some(GRAY)
        }
        // 塗りつぶした円のまわりに細い輪を1本離して置き、瞳のように見せる。同じく円に白い印の
        // 一時停止と、色に頼らず見分けるためでもある。
        IconKind::Watching => {
            let line = snap(size * 0.06);
            let from_center = length(x, y);
            let depth = radius - from_center;
            if from_center <= size * 0.15 {
                Some(WHITE)
            } else {
                (depth >= 0.0 && !(line..line * 2.0).contains(&depth)).then_some(GREEN)
            }
        }
        IconKind::Notified => {
            let round = size * 0.04;
            // 星は上に長いので、少し下げて見た目の中心を合わせる。
            let d = star(x, y - size * 0.03, size * 0.45) - round;
            rimmed(d, rim, GOLD, GOLD_RIM)
        }
        IconKind::Paused => {
            let gap = snap(size * 0.0625);
            let bars = gap..=gap + snap(size * 0.125);
            if bars.contains(&x.abs()) && y.abs() <= snap(size * 0.21) {
                Some(WHITE)
            } else {
                rimmed(length(x, y) - radius, rim, ORANGE, ORANGE_RIM)
            }
        }
        IconKind::App => app(size, x, y),
    }
}

/// アプリの絵に、紙吹雪を描く余裕があるか。
///
/// 40px 未満では紙吹雪が1画素ほどの点になって汚れに見えるので描かず、地を絵いっぱいに広げて
/// 枠と星を大きく見せる。
fn is_roomy(size: f32) -> bool {
    size >= 40.0
}

/// アプリの絵。監視する範囲を表す角の枠と、その右上から飛び出す星と紙吹雪。手前のものから順に見る。
fn app(size: f32, x: f32, y: f32) -> Option<Rgb> {
    app_star(size, x, y)
        .or_else(|| app_confetti(size, x, y))
        .or_else(|| app_ground(size, x, y))
}

/// 右上の、少し傾いた星。
fn app_star(size: f32, x: f32, y: f32) -> Option<Rgb> {
    // 小さな絵では縁取りが星を細らせるだけなので付けない。
    let (offset, reach, rim) = if is_roomy(size) {
        (0.09, 0.335, size * 0.024)
    } else {
        (0.06, 0.33, 0.0)
    };
    let (x, y) = turn(x - size * offset, y + size * offset, (0.97, 0.24));
    let d = star(x, y, size * reach) - size * 0.03;
    rimmed(d, rim, GOLD, GOLD_RIM)
}

/// 星のまわりの紙吹雪。
fn app_confetti(size: f32, x: f32, y: f32) -> Option<Rgb> {
    /// (中心の位置、向きの cos と sin、幅と高さの半分、色)。位置と大きさは、絵の幅に対する割合。
    const CONFETTI: [(Vec2, Vec2, Vec2, Rgb); 6] = [
        ((-0.24, -0.42), (0.87, -0.50), (0.060, 0.034), CORAL),
        ((-0.05, -0.44), (0.64, 0.77), (0.040, 0.040), MINT),
        ((0.38, -0.40), (0.77, -0.64), (0.066, 0.036), SKY),
        ((0.45, 0.09), (0.94, 0.34), (0.036, 0.036), GOLD),
        ((0.42, 0.25), (0.34, 0.94), (0.060, 0.034), CORAL),
        ((0.44, 0.42), (0.77, 0.64), (0.040, 0.040), MINT),
    ];
    if !is_roomy(size) {
        return None;
    }
    for ((cx, cy), angle, (w, h), color) in CONFETTI {
        let (dx, dy) = turn(x - size * cx, y - size * cy, angle);
        if rect(dx, dy, size * w, size * h) <= 0.0 {
            return Some(color);
        }
    }
    None
}

/// 角の丸い地と、その中の角の枠。
fn app_ground(size: f32, x: f32, y: f32) -> Option<Rgb> {
    // 地は左下に寄せ、右上に星と紙吹雪の飛び出す所を空ける。
    let half = if is_roomy(size) {
        snap(size * 0.84)
    } else {
        size
    } / 2.0;
    let (x, y) = (x + size / 2.0 - half, y - size / 2.0 + half);
    let round = half * 0.4;
    if rect(x, y, half - round, half - round) > round {
        return None;
    }

    // 角の枠。右上の角は、星が飛び出しているので描かない。
    let outer = half - snap(half * 0.26);
    let inner = outer - snap(half * 0.17);
    let corner = outer - snap(half * 0.52);
    let (ax, ay) = (x.abs(), y.abs());
    let bend = if is_roomy(size) { half * 0.12 } else { 0.0 };
    if ax.min(ay) >= corner
        && ax.max(ay) >= inner
        && rect(x, y, outer - bend, outer - bend) <= bend
        && !(x > 0.0 && y < 0.0)
    {
        return Some(WHITE);
    }
    Some(mix(GROUND_TOP, GROUND_BOTTOM, (y / half + 1.0) / 2.0))
}

/// 図形の内側を塗り、縁から `rim` までを縁の色にする。`d` は図形までの距離(内側が負)。
fn rimmed(d: f32, rim: f32, fill: Rgb, edge: Rgb) -> Option<Rgb> {
    (d <= 0.0).then_some(if d > -rim { edge } else { fill })
}

/// 画素の境目に合わせる。消えないように、1画素より細くはしない。
fn snap(v: f32) -> f32 {
    v.round().max(1.0)
}

/// 原点からの距離。
fn length(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// 点を回す。`angle` は向きの (cos, sin)。
fn turn(x: f32, y: f32, (cos, sin): Vec2) -> Vec2 {
    (x * cos + y * sin, y * cos - x * sin)
}

/// 色を混ぜる。`t` が 0 なら `a`、1 なら `b`。
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let blend = |from: u8, to: u8| {
        let (from, to) = (f32::from(from), f32::from(to));
        (from + (to - from) * t).round() as u8
    };
    Rgb::new(blend(a.r, b.r), blend(a.g, b.g), blend(a.b, b.b))
}

/// 幅と高さの半分が `w`、`h` の長方形までの距離(内側が負)。
fn rect(x: f32, y: f32, w: f32, h: f32) -> f32 {
    let (dx, dy) = (x.abs() - w, y.abs() - h);
    length(dx.max(0.0), dy.max(0.0)) + dx.max(dy).min(0.0)
}

/// 上を向いた五角の星までの距離(内側が負)。`r` は中心から先端まで。
///
/// 星は36度ごとの折り返しで重なるので、点を折り畳んで、1本の辺との距離だけを計算する。
fn star(x: f32, y: f32, r: f32) -> f32 {
    const COS_36: f32 = 0.809_017;
    const SIN_36: f32 = 0.587_785_25;
    /// くぼみの深さ。大きいほど太った星になる。小さな絵でも腕が消えない太さにする。
    const PLUMP: f32 = 0.5;

    let (mut x, mut y) = (x.abs(), -y);
    let over = 2.0 * (COS_36 * x - SIN_36 * y).max(0.0);
    (x, y) = (x - over * COS_36, y + over * SIN_36);
    let over = 2.0 * (-COS_36 * x - SIN_36 * y).max(0.0);
    (x, y) = ((x + over * COS_36).abs(), y + over * SIN_36 - r);

    // 先端から、隣のくぼみへ向かう辺。
    let (ex, ey) = (PLUMP * SIN_36, PLUMP * COS_36 - 1.0);
    let along = ((x * ex + y * ey) / (ex * ex + ey * ey)).clamp(0.0, r);
    let d = length(x - ex * along, y - ey * along);
    if y * ex > x * ey { d } else { -d }
}

#[cfg(test)]
mod tests;

//! くす玉の絵。糸で下がった玉が揺れ、割れて殻が左右に開き、垂れ幕が伸びる。presets が作り、
//! props が描く。位置、大きさ、濃さの係数は、見た目で決めた。

#![forbid(unsafe_code)]

use super::letters::letters;
use super::palette::{BLACK, WHITE, faded, mix, shade};
use super::path::{Period, ease_out, smooth, spring_out};
use super::{Color, RectF, Shape};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// くす玉。長さの単位は物理ピクセル、時刻はミリ秒。
#[derive(Clone, Debug)]
pub(super) struct Kusudama {
    /// 玉の中心(揺れていないとき)。
    pub(super) center: (f32, f32),
    /// 玉の半径。
    pub(super) radius: f32,
    /// 割れる時刻。
    pub(super) open_at: u32,
    /// 消える間の時刻。
    pub(super) leave: Period,
    /// 殻の色。
    pub(super) shell: Color,
    /// 殻の飾り(筋と縁)の色。
    pub(super) trim: Color,
    /// 殻に巻いた帯の色(主役の色)。
    pub(super) band: Color,
    /// 垂れ幕。文言が空なら出さない。
    pub(super) cloth: Option<Cloth>,
}

/// 垂れ幕。
#[derive(Clone, Debug)]
pub(super) struct Cloth {
    /// 文字の並べ方。
    pub(super) layout: Layout,
    /// 伸びるのにかける時間。
    pub(super) unroll_ms: u32,
    /// 布の色。
    pub(super) color: Color,
    /// 両側の縁の色。
    pub(super) border: Color,
    /// 文字の色。
    pub(super) ink: Color,
}

/// 垂れ幕の文字の並べ方。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Layout {
    /// 文字の大きさ。
    pub(super) size: f32,
    /// 縦の行。右から左へ読む。中身は、上からの字。
    pub(super) columns: Vec<Vec<String>>,
    /// いちばん長い行の字の数。
    pub(super) rows: usize,
}

/// 縦の行の数の上限。
const MAX_COLUMNS: usize = 3;

impl Layout {
    /// `height` に収まるように、行の数と文字の大きさを決める。`size` は (読みやすい下限, 上限)。
    ///
    /// 1行で下限より小さくなるときだけ行を増やす。入れるものがなければ `None`。
    pub(super) fn new(message: &str, height: f32, size: (f32, f32)) -> Option<Self> {
        let upright = |letter: String| letter.chars().map(upright).collect();
        let letters: Vec<String> = letters(message).into_iter().map(upright).collect();
        if letters.is_empty() || height <= 0.0 {
            return None;
        }
        let fit = |columns: usize| {
            let rows = letters.len().div_ceil(columns);
            (rows, (height / rows as f32).min(size.1))
        };
        let columns = (1..=MAX_COLUMNS)
            .find(|c| fit(*c).1 >= size.0)
            .unwrap_or(MAX_COLUMNS);
        let (rows, size) = fit(columns);
        Some(Self {
            size,
            columns: letters.chunks(rows).map(<[String]>::to_vec).collect(),
            rows,
        })
    }

    /// 文字の部分の幅と高さ。
    fn extent(&self) -> (f32, f32) {
        let columns = self.columns.len() as f32;
        (
            self.size * (1.0 + (columns - 1.0) * COLUMN_PITCH),
            self.size * self.rows as f32,
        )
    }

    /// 布の幅と高さ。文字のまわりに余白を取る。
    pub(super) fn cloth_size(&self) -> (f32, f32) {
        let (w, h) = self.extent();
        (w + self.size * 1.0, h + self.size * 1.3)
    }
}

/// 吊り元から布の上端までの長さ(玉の半径の何倍か)。開いた殻のすぐ下に布が見え始める。
pub(super) const CLOTH_DROP: f32 = 0.95;

/// 割れてから、引きひもが落ちて消えるまでの時間(ミリ秒)。
const CORD_FALL_MS: f32 = 350.0;

/// 殻が開ききった角度(ラジアン)。中から垂れ幕と紙吹雪が出たのが見え、殻の丸い表も見える角度。
const OPEN_ANGLE: f32 = 1.0;

/// 行の間隔(文字の大きさの何倍か)。
const COLUMN_PITCH: f32 = 1.25;

/// 縦に並べると向きの合わない文字を、縦書きの形に置き換える(「エンコード」の長音など)。
fn upright(c: char) -> char {
    match c {
        // 長音、ダッシュ、ハイフン、波線(半角と全角)は、縦の棒の漢字にする(文字の太さがそろう)。
        'ー' | 'ｰ' | '-' | '~' | '\u{2010}'..='\u{2015}' | '\u{301c}' | '\u{ff0d}' | '\u{ff5e}' => {
            '\u{4e28}'
        }
        '…' => '\u{fe19}',
        '(' | '\u{ff08}' => '\u{fe35}',
        ')' | '\u{ff09}' => '\u{fe36}',
        '「' | '｢' => '\u{fe41}',
        '」' | '｣' => '\u{fe42}',
        '『' => '\u{fe43}',
        '』' => '\u{fe44}',
        '【' => '\u{fe3b}',
        '】' => '\u{fe3c}',
        _ => c,
    }
}

/// 点を、原点のまわりに時計回りに回す。
fn turn((x, y): (f32, f32), angle: f32) -> (f32, f32) {
    let (sin, cos) = angle.sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

impl Kusudama {
    #[inline(never)]
    pub(super) fn draw(&self, t: f32, out: &mut Vec<Shape>) {
        let r = self.radius;
        let (cx, cy) = self.center;
        let leaving = self.leave.progress(t);
        let alpha = smooth(t / 80.0) * (1.0 - smooth(leaving));
        if alpha <= 0.0 {
            return;
        }
        let since_open = t - self.open_at as f32;
        let lift = self.lift(t, since_open, leaving);
        // 糸の付け根(画面の上端)を中心に揺れる。揺れはだんだん収まる。
        let sway = 0.085 * (-t / 1100.0).exp() * (t / 760.0 * TAU).sin();
        // 2つの殻をつなぐ蝶番。玉の上端にあり、ここを軸に揺れ、殻が開く。
        let hinge = {
            let (x, y) = turn((0.0, cy - r), sway);
            (cx + x, y - lift)
        };

        // 玉を下げる糸。
        out.push(Shape::line(
            (cx, -r * 0.2 - lift.max(0.0)),
            hinge,
            r * 0.035,
            faded(shade(self.trim, 0.85), alpha),
        ));
        self.draw_cord(hinge, sway, since_open, alpha, out);
        if let Some(cloth) = &self.cloth {
            cloth.draw(hinge, r, since_open - 90.0, alpha, out);
        }
        // 殻は勢いよく開き、何度か揺り戻してから止まる。
        let u = since_open.max(0.0) / 1000.0;
        let open = OPEN_ANGLE * (1.0 - (-4.2 * u).exp() * (8.5 * u).cos());
        for side in [1.0_f32, -1.0] {
            let half = ShellHalf {
                hinge,
                r,
                side,
                angle: sway + side * open.max(0.0),
                alpha,
            };
            self.draw_shell_half(&half, out);
        }
        // 蝶番の金具。
        out.push(Shape::circle(hinge, r * 0.11, faded(self.trim, alpha)));
        out.push(Shape::circle(
            (hinge.0 - r * 0.025, hinge.1 - r * 0.03),
            r * 0.045,
            faded(mix(self.trim, WHITE, 0.7), alpha),
        ));
    }

    /// 玉を、止まる位置から上へずらす距離。
    ///
    /// 上から下りてきて弾み、消えるときは少し引き上げられる。割れる直前に、ひもが引かれて沈む。
    fn lift(&self, t: f32, since_open: f32, leaving: f32) -> f32 {
        let r = self.radius;
        let hang = (self.center.1 + r) * 1.15;
        let pull = if since_open < 0.0 {
            smooth((since_open + 170.0) / 170.0)
        } else {
            (-since_open / 160.0).exp()
        };
        let tug = pull * r * 0.12;
        hang * (1.0 - spring_out(t / 420.0)) + leaving * leaving * r * 0.5 - tug
    }

    /// 玉の下の引きひもと、その先の玉飾り。割れると落ちて消える。
    fn draw_cord(
        &self,
        hinge: (f32, f32),
        sway: f32,
        since_open: f32,
        alpha: f32,
        out: &mut Vec<Shape>,
    ) {
        let rest = 1.0 - smooth(since_open / CORD_FALL_MS);
        if rest <= 0.0 {
            return;
        }
        let r = self.radius;
        let drop = since_open.max(0.0) / CORD_FALL_MS * r * 1.2;
        let hang = |length: f32, sway: f32| {
            let (x, y) = turn((0.0, length * r + drop), sway);
            (hinge.0 + x, hinge.1 + y)
        };
        // 先のほうが大きく揺れる。
        let (top, tip) = (hang(2.0, sway), hang(2.75, sway * 1.8));
        let band = faded(self.band, alpha * rest);
        out.push(Shape::line(top, tip, r * 0.045, band));
        out.push(Shape::circle(
            tip,
            r * 0.085,
            faded(self.trim, alpha * rest),
        ));
    }

    /// 殻の片側。
    fn draw_shell_half(&self, half: &ShellHalf, out: &mut Vec<Shape>) {
        let ShellHalf { r, side, alpha, .. } = *half;
        let (x, y) = half.place((0.0, 0.0));
        // 光は左上から当たる。右の殻は一段暗い。
        let base = shade(self.shell, if side > 0.0 { 1.0 } else { 0.86 });
        for (k, color) in [(1.0, shade(base, 0.68)), (0.96, base)] {
            out.push(Shape::HalfDisc {
                x,
                y,
                r: r * k,
                angle: half.angle + if side > 0.0 { 0.0 } else { PI },
                color: faded(color, alpha),
            });
        }
        // 丸みを出す影と照り。
        let mut blob = |at: (f32, f32), k: f32, color: Color| {
            out.push(Shape::glow(half.place(at), r * k, faded(color, alpha)));
        };
        if side > 0.0 {
            blob((-0.46, 0.44), 0.40, faded(shade(self.shell, 0.45), 0.35));
            blob((-0.42, -0.34), 0.45, faded(WHITE, 0.55));
        } else {
            blob((0.44, 0.38), 0.45, faded(shade(self.shell, 0.40), 0.50));
        }
        // 経線。球の丸みに沿って曲がる。
        for k in [0.36_f32, 0.72] {
            let mut points = (0..=10).map(|i| {
                let a = -FRAC_PI_2 + PI * i as f32 / 10.0;
                (-side * k * 0.955 * a.cos(), 0.955 * a.sin())
            });
            half.draw_arc(&mut points, 0.022, self.trim, out);
        }
        // 帯(緯線)。
        for (width, color) in [(0.20, shade(self.trim, 0.9)), (0.14, self.band)] {
            let mut points = (0..=6).map(|i| {
                let x = 0.93 * i as f32 / 6.0;
                (-side * x, 0.02 + 0.16 * (1.0 - x * x).sqrt())
            });
            half.draw_arc(&mut points, width, color, out);
        }
        // 割れ口の縁。
        let mut edge = [(0.0, -0.95), (0.0, 0.95)].into_iter();
        half.draw_arc(&mut edge, 0.035, shade(self.trim, 0.8), out);
    }
}

/// 殻の片側の、あるコマでの姿。殻の中の点は、玉の中心を原点、玉の半径を 1 とする座標で表す。
struct ShellHalf {
    /// 殻が回る軸の位置。
    hinge: (f32, f32),
    /// 玉の半径。
    r: f32,
    /// 左の殻なら 1、右なら -1。
    side: f32,
    /// 揺れと開きで、閉じて下がった姿から回った角度。
    angle: f32,
    alpha: f32,
}

impl ShellHalf {
    /// 殻の中の点の、画面での位置。
    fn place(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let r = self.r;
        let (dx, dy) = turn((x * r, y * r + r), self.angle);
        (self.hinge.0 + dx, self.hinge.1 + dy)
    }

    /// 殻の上の筋。点を順に結ぶ。
    fn draw_arc(
        &self,
        points: &mut dyn Iterator<Item = (f32, f32)>,
        width: f32,
        color: Color,
        out: &mut Vec<Shape>,
    ) {
        let mut last: Option<(f32, f32)> = None;
        for point in points {
            let to = self.place(point);
            if let Some(from) = last {
                let color = faded(color, self.alpha);
                out.push(Shape::line(from, to, self.r * width, color));
            }
            last = Some(to);
        }
    }
}

/// 伸びている途中の布の、画面での位置と大きさ。
#[derive(Clone, Copy)]
struct Sheet {
    /// 横の中心。
    cx: f32,
    /// 上端。
    top: f32,
    w: f32,
    h: f32,
}

impl Cloth {
    /// 布を描く。`hinge` は吊り元(玉の蝶番)、`r` は玉の半径、`t` は伸び始めてからの時間。
    fn draw(&self, hinge: (f32, f32), r: f32, t: f32, alpha: f32, out: &mut Vec<Shape>) {
        if t <= 0.0 {
            return;
        }
        let (w, full) = self.layout.cloth_size();
        let sheet = Sheet {
            cx: hinge.0,
            // 割れた玉の中から、するりと下りてくる。
            top: hinge.1 + r * CLOTH_DROP * ease_out(t / 260.0),
            w,
            h: full * ease_out(t / (self.unroll_ms as f32).max(1.0)),
        };
        // 吊り糸。
        for side in [-1.0, 1.0] {
            out.push(Shape::line(
                hinge,
                (sheet.cx + side * w * 0.42, sheet.top),
                r * 0.03,
                faded(shade(self.border, 0.75), alpha),
            ));
        }
        draw_shadow(sheet, (r * 0.05).max(1.0), alpha, out);
        self.draw_fabric(sheet, t, alpha, out);
        self.draw_text(sheet, alpha, out);
        self.draw_rolls(sheet, 1.0 - sheet.h / full, alpha, out);
    }

    /// 布の面と、両側の縁。
    fn draw_fabric(&self, sheet: Sheet, t: f32, alpha: f32, out: &mut Vec<Shape>) {
        let Sheet { cx, top, w, h } = sheet;
        let middle = top + h / 2.0;
        out.push(board((cx, middle), (w, h), faded(self.color, alpha)));
        // 布のゆらぎ。淡い影の筋が、ゆっくり横切る。
        for i in 0..3 {
            let u = (t / 5200.0 + i as f32 / 3.0).fract();
            let k = (u * PI).sin();
            out.push(board(
                (cx + (u - 0.5) * w * 0.86, middle),
                (w * 0.12, h),
                faded(shade(self.color, 0.6), 0.10 * k * alpha),
            ));
        }
        let edge = self.layout.size * 0.13;
        for side in [-1.0, 1.0] {
            out.push(board(
                (cx + side * (w / 2.0 - edge * 1.7), middle),
                (edge, h),
                faded(self.border, alpha),
            ));
        }
    }

    /// 下の巻き残りと、上下の軸。`rest` はまだ伸びていない割合で、伸びるほど巻き残りが細くなる。
    fn draw_rolls(&self, sheet: Sheet, rest: f32, alpha: f32, out: &mut Vec<Shape>) {
        let Sheet { cx, top, w, h } = sheet;
        let size = self.layout.size;
        let roll = size * (0.16 + 0.75 * rest);
        out.push(board(
            (cx, top + h),
            (w * 1.02, roll),
            faded(shade(self.color, 0.82), alpha),
        ));
        for y in [top, top + h + roll / 2.0] {
            for (dy, width, color) in [
                (0.0, 0.20, shade(self.border, 0.55)),
                (-0.03, 0.10, self.border),
            ] {
                out.push(Shape::line(
                    (cx - w * 0.55, y + size * dy),
                    (cx + w * 0.55, y + size * dy),
                    size * width,
                    faded(color, alpha),
                ));
            }
        }
    }

    /// 伸びたところまでの字を描く。1字分が見えてから、その字を足す。
    fn draw_text(&self, sheet: Sheet, alpha: f32, out: &mut Vec<Shape>) {
        let size = self.layout.size;
        let (text_w, _) = self.layout.extent();
        // 布の上端から1文字目までの余白。
        let margin = size * 0.55;
        let visible = ((sheet.h - margin) / size).floor();
        if visible < 1.0 {
            return;
        }
        let visible = (visible as usize).min(self.layout.rows);
        for (i, column) in self.layout.columns.iter().enumerate() {
            let shown = &column[..visible.min(column.len())];
            // 右の行から読む。
            let x = sheet.cx + text_w / 2.0 - size * (0.5 + i as f32 * COLUMN_PITCH);
            out.push(Shape::Text {
                rect: RectF {
                    x: x - size * 0.6,
                    y: sheet.top + margin,
                    w: size * 1.2,
                    h: size * shown.len() as f32,
                },
                size,
                text: shown.join("\n"),
                vertical: true,
                angle: 0.0,
                color: faded(self.ink, alpha),
            });
        }
    }
}

/// 布の影。白い画面の上でも布が浮いて見える。`soft` は、ずれとぼかしの幅。
fn draw_shadow(sheet: Sheet, soft: f32, alpha: f32, out: &mut Vec<Shape>) {
    let Sheet { cx, top, w, h } = sheet;
    for (k, a) in [(2.2, 0.06), (1.2, 0.10)] {
        out.push(board(
            (cx + soft * 0.6, top + h / 2.0 + soft * 0.8),
            (w + soft * k, h + soft * k),
            BLACK.with_alpha(a * alpha),
        ));
    }
}

/// 傾いていない長方形。中心と大きさ。
fn board((x, y): (f32, f32), (w, h): (f32, f32), color: Color) -> Shape {
    Shape::Quad {
        x,
        y,
        w,
        h,
        angle: 0.0,
        color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::letters::MAX_PRINTED_CHARS;

    fn layout(message: &str) -> Option<Layout> {
        Layout::new(message, 700.0, (42.0, 80.0))
    }

    /// 短い文言は1行で、上限の大きさ。長くなると、まず文字を小さくし、読みにくくなったら行を増やす。
    #[test]
    fn long_messages_shrink_then_wrap() {
        let columns = |n: usize| layout(&"あ".repeat(n)).map(|l| (l.columns.len(), l.size));
        assert_eq!(columns(5), Some((1, 80.0)));
        assert_eq!(columns(10), Some((1, 70.0)));
        assert_eq!(columns(16), Some((1, 43.75)));
        assert_eq!(columns(17), Some((2, 700.0 / 9.0)));
        assert_eq!(columns(40), Some((3, 50.0)));
    }

    /// どんな長さでも、与えた高さに収まり、文字は欠けない(上限の60文字まで)。
    #[test]
    fn any_length_fits_the_height() {
        for n in 1..200 {
            for height in [1.0, 60.0, 700.0] {
                let l = Layout::new(&"字".repeat(n), height, (42.0, 80.0)).expect("空ではない");
                assert!(l.size * l.rows as f32 <= height * 1.0001 && l.size > 0.0);
                assert!(l.columns.len() <= MAX_COLUMNS);
                let total: usize = l.columns.iter().map(Vec::len).sum();
                assert_eq!(total, n.min(MAX_PRINTED_CHARS));
                assert!(l.columns.iter().all(|c| c.len() <= l.rows));
            }
        }
    }

    /// 空、空白だけ、制御文字だけの文言と、高さのない画面では、垂れ幕を出さない。
    #[test]
    fn nothing_to_show_means_no_cloth() {
        for message in ["", " \t\n", "\u{7}\u{1b}"] {
            assert_eq!(layout(message), None, "{message:?}");
        }
        assert_eq!(Layout::new("完了", 0.0, (42.0, 80.0)), None);
        assert_eq!(Layout::new("完了", -5.0, (42.0, 80.0)), None);
    }

    /// 改行や続く空白は1つの空白にまとめる(1文字ずつ縦に並べるので、改行は使えない)。
    #[test]
    fn line_breaks_become_single_spaces() {
        let l = layout("集計\r\n 完了\u{0}").expect("空ではない");
        assert_eq!(l.columns, [["集", "計", " ", "完", "了"]]);
    }

    /// 長音やかっこは、縦書きの向きの文字に置き換える。
    #[test]
    fn horizontal_marks_turn_upright() {
        let l = layout("エラー(A-1)").expect("空ではない");
        assert_eq!(l.columns, [["エ", "ラ", "丨", "︵", "A", "丨", "1", "︶"]]);
        let l = layout("ｻｰﾊﾞｰ｢A｣").expect("空ではない");
        assert_eq!(l.columns, [["ｻ", "丨", "ﾊﾞ", "丨", "﹁", "A", "﹂"]]);
    }

    /// 2文字以上でできた絵文字も、1字と数える。数え違えると、下に空きができ、字の列が上下にずれる。
    #[test]
    fn joined_letters_take_one_row() {
        let rows = |message| layout(message).map(|l| l.rows);
        assert_eq!(rows("完了✔\u{FE0F}"), Some(3));
        assert_eq!(rows("終了👨\u{200D}💻"), Some(3));
    }
}

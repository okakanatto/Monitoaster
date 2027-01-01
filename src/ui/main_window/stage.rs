//! メインウィンドウの上半分: 監視している範囲の絵と、直近1分の変化のグラフ。
//!
//! 監視が効いていることを、ここだけで分かるようにする。地の色は状態、グラフの棒は変化の大きさ、
//! 点線は通知する境目、下の端に伸びる線は「条件を満たした状態が続くか」を確かめる進み具合。
//! 絵には画面の中身が写っているので、見せている間だけ持ち、[`Stage::clear`] で捨てる。
//! 長さ(96 DPI)と濃さは、見た目で決めた。

#![forbid(unsafe_code)]

use super::pages::STAGE;
use crate::draw::{Dot, Pixels};
use crate::face::Tone;
use crate::graph::{BARS, Bar, BarKind};
use crate::platform::{Align, Dc};
use crate::sample::{Image, Sample};
use crate::text::{self, label};
use crate::types::{Point, Rect, Rgb};
use crate::ui::parts::theme::{StageColors, Style, mix};

// 上から、絵、グラフ、グラフの下の文字の順に積む。下の端は、進み具合の線(FILLING_H)のために空ける。

/// 絵を収める所。どの状態でも動かさない。
const PICTURE: Rect = Rect::new(16, 10, STAGE.w - 32, 134);

/// グラフを描く所。点線([`LINE_H`])より上に余りを取り、大きく超えたことも分かるようにする。
const GRAPH: Rect = Rect::new(PICTURE.x, PICTURE.y + PICTURE.h + 7, PICTURE.w, 41);

/// グラフの下の端から、通知する線までの高さ。
const LINE_H: i32 = 25;

/// グラフの下の文字。
const FOOT: Rect = Rect::new(PICTURE.x, GRAPH.y + GRAPH.h + 1, PICTURE.w, 16);

/// 下の端に伸びる、進み具合の線の太さ。
const FILLING_H: i32 = 4;

/// 一時停止中の絵の濃さ(255 で元の濃さ)。監視が止まっていることが分かるように、薄くする。
const PAUSED_STRENGTH: u8 = 90;

/// 隠れている所に重ねる色(地に文字の色を混ぜる割合、%)と濃さ。下の絵が、かすかに透ける。
const HIDDEN_PERCENT: i32 = 18;
const HIDDEN_OPACITY: u8 = 235;

/// 変わった所の囲みの色と、その中を塗る濃さ。囲みは、白い画面の上でも見える色にする。
const MARK: Rgb = Rgb::new(0xe0, 0x8a, 0x00);
const MARK_OPACITY: u8 = 60;

/// 上半分に描く、監視の結果。`marks`(変わった所)と `hidden`(隠れている所)は、絵の画素の座標。
#[derive(Debug, Default)]
pub struct Stage {
    /// 見せている絵。
    image: Option<Image>,
    marks: Vec<Rect>,
    hidden: Vec<Rect>,
    graph: Vec<Bar>,
}

/// 結果のほかに、監視の状態で決まるもの。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    /// 色。
    pub tone: Tone,
    /// 範囲の大きさ。範囲を選んでもらうときは `None`。
    pub size: Option<(i32, i32)>,
    /// グラフの下に書く、点線の説明。
    pub graph: &'static str,
    /// 条件を満たした状態が続くかを確かめている進み具合(0〜1)。確かめていなければ `None`。
    pub filling: Option<f32>,
}

impl Stage {
    /// 結果を映す。絵が付いていなければ、前の絵のままにする。
    pub fn show(&mut self, sample: Sample) {
        if sample.image.is_some() {
            self.image = sample.image;
        }
        self.marks = sample.marks;
        self.hidden = sample.hidden;
        self.graph = sample.graph;
    }

    /// 絵もグラフも捨てる。
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// 絵を持っているか。
    pub fn has_image(&self) -> bool {
        self.image.is_some()
    }

    /// 点に見えている画素の色。絵の外なら `None`。
    pub fn color_at(&self, style: &Style, at: Point) -> Option<Rgb> {
        let image = self.image.as_ref()?;
        let dest = fit(image.width, image.height, style.rect(PICTURE));
        if !dest.contains(at) {
            return None;
        }
        let pixel = |offset: i32, size: i32, shown: i32| {
            i64::from(offset) * i64::from(size) / i64::from(shown)
        };
        let x = pixel(at.x - dest.x, image.width, dest.w);
        let y = pixel(at.y - dest.y, image.height, dest.h);
        let start = usize::try_from((y * i64::from(image.width) + x) * 4).ok()?;
        match image.pixels.get(start..)? {
            [b, g, r, _, ..] => Some(Rgb::new(*r, *g, *b)),
            _ => None,
        }
    }

    /// 上半分を描く。範囲を選んでもらうときは、代わりに選び方の絵を出す。
    pub fn paint(&self, dc: &mut Dc, client: Rect, style: &Style, scene: &Scene) {
        let colors = style.theme.stage_colors(scene.tone);
        dc.fill(client, colors.back);
        let Some((width, height)) = scene.size else {
            dc.shapes(|p| paint_guide(p, style, &colors));
            return;
        };
        let stopped = scene.tone == Tone::Stopped;
        let shows_graph = !stopped && !self.graph.is_empty();
        dc.shapes(|p| {
            self.paint_picture(p, style, &colors, scene.tone);
            if shows_graph {
                self.paint_graph(p, style, &colors);
            }
        });
        if shows_graph {
            paint_graph_labels(dc, style, &colors, scene);
        } else if stopped {
            // 始める前は、選んだ範囲の大きさを見せる。
            let size = text::size_label(width, height);
            let at = style.rect(GRAPH);
            dc.text(&size, at, &style.small, colors.muted, Align::Center);
        }
        if let Some(filling) = scene.filling {
            let h = style.px(FILLING_H);
            let bar = Rect::new(client.x, client.bottom() - h, client.w, h);
            dc.fill(bar, mix(colors.back, colors.peak, 25));
            let done = (client.w as f32 * filling) as i32;
            dc.fill(Rect { w: done, ..bar }, colors.peak);
        }
    }

    fn paint_picture(&self, p: &mut Pixels<'_>, style: &Style, colors: &StageColors, tone: Tone) {
        let area = style.rect(PICTURE);
        let Some(image) = &self.image else {
            return;
        };
        let dest = fit(image.width, image.height, area);
        let paused = tone == Tone::Paused;
        let strength = if paused { PAUSED_STRENGTH } else { 255 };
        p.image(dest, (image.width, image.height), &image.pixels, strength);
        let place = |r: &Rect| scaled(*r, (image.width, image.height), dest);
        let cover = mix(colors.back, colors.ink, HIDDEN_PERCENT);
        for rect in &self.hidden {
            p.rounded(place(rect), 0.0, cover, HIDDEN_OPACITY);
        }
        if !paused {
            for rect in &self.marks {
                let rect = place(rect).inflate(style.px(2));
                let rect = rect.intersect(&dest.inflate(style.px(2))).unwrap_or(rect);
                p.rounded(rect, style.fine(3.0), style.theme.gold, MARK_OPACITY);
                p.rounded_frame(rect, style.fine(3.0), style.fine(2.0), MARK);
            }
        }
        let edge = mix(colors.back, colors.ink, 25);
        p.rounded_frame(dest.inflate(1), 0.0, 1.0, edge);
        if paused {
            let (w, h) = (style.px(10), style.px(38));
            let middle = area.center();
            for x in [middle.x - w - w / 2, middle.x + w / 2] {
                let bar = Rect::new(x, middle.y - h / 2, w, h);
                p.rounded(bar, style.fine(2.0), colors.ink, 255);
            }
        }
    }

    fn paint_graph(&self, p: &mut Pixels<'_>, style: &Style, colors: &StageColors) {
        let area = style.rect(GRAPH);
        let line = style.px(LINE_H);
        let count = i32::try_from(self.graph.len().min(BARS)).unwrap_or(0);
        let bars = i32::try_from(BARS).unwrap_or(1);
        let least = style.fine(1.5);
        // 棒の高さを先に決め、縁の滑らかな1つの形として塗る。
        let bar_at = |x: i32| {
            // 右端が今。まだ溜まっていない左側は空ける。
            let index = x * bars / area.w.max(1) - (bars - count);
            usize::try_from(index)
                .ok()
                .and_then(|i| self.graph.get(self.graph.len() - count as usize + i))
        };
        let heights = |over: bool| -> Vec<f32> {
            (0..area.w)
                .map(|x| match bar_at(x) {
                    // 監視していない間は、何も描かない。途切れて見える。
                    Some(bar) if bar.kind != BarKind::Paused => {
                        let hit = bar.kind == BarKind::Fired || bar.level >= 1.0;
                        if hit == over {
                            (bar.level * line as f32).max(least)
                        } else {
                            0.0
                        }
                    }
                    _ => 0.0,
                })
                .collect()
        };
        p.area(area, &heights(false), colors.bar, 255);
        p.area(area, &heights(true), colors.peak, 255);
        // 通知する境目の点線。
        let y = area.bottom() - line;
        let (dash, thick) = (style.px(3).max(1), style.px(1).max(1));
        let mut x = area.x;
        while x < area.right() {
            let w = dash.min(area.right() - x);
            p.fill(Rect::new(x, y, w, thick), colors.line);
            x += dash * 2;
        }
    }
}

/// グラフの下の文字。中央に点線の説明、両端に時刻を書く。
fn paint_graph_labels(dc: &Dc, style: &Style, colors: &StageColors, scene: &Scene) {
    let (foot, small) = (style.rect(FOOT), &style.small);
    dc.text(scene.graph, foot, small, colors.muted, Align::Center);
    // 止まったグラフの右端は「現在」ではない。
    if scene.tone != Tone::Notified {
        dc.text(label::MINUTE_AGO, foot, small, colors.muted, Align::Left);
        dc.text(label::NOW, foot, small, colors.muted, Align::Right);
    }
}

/// 範囲を選ぶ前の絵: 画面の中の一部を、ドラッグして囲んでいるところ。
fn paint_guide(p: &mut Pixels<'_>, style: &Style, colors: &StageColors) {
    /// モニターの絵の大きさと、上端。左右の中央に置く。下の座標は、モニターの左上から。
    const MONITOR: (i32, i32) = (176, 120);
    const LEFT: i32 = (STAGE.w - MONITOR.0) / 2;
    const TOP: i32 = 30;
    let theme = &style.theme;
    let at = |x: i32, y: i32, w: i32, h: i32| style.rect(Rect::new(LEFT + x, TOP + y, w, h));
    let dot = |x: f32, y: f32| -> Dot { (style.fine(LEFT as f32 + x), style.fine(TOP as f32 + y)) };
    let round = style.fine(8.0);

    // モニターと、その台。
    p.rounded(
        at(68, 116, 40, 22),
        0.0,
        mix(colors.back, colors.line, 45),
        255,
    );
    p.rounded(at(44, 136, 88, 5), style.fine(2.5), colors.line, 255);
    let monitor = at(0, 0, MONITOR.0, MONITOR.1);
    p.rounded(monitor, round, theme.card, 255);
    p.rounded_frame(monitor, round, style.fine(2.0), colors.line);

    // アプリのウィンドウ。
    let pale = mix(theme.card, colors.line, 35);
    p.rounded_frame(at(14, 14, 112, 74), style.fine(4.0), style.fine(1.5), pale);
    p.rounded(at(14, 14, 112, 11), style.fine(4.0), pale, 255);
    p.rounded(at(28, 36, 54, 6), style.fine(3.0), pale, 255);
    p.rounded(at(28, 76, 34, 5), style.fine(2.5), pale, 255);
    for (i, w) in (0..).zip([32, 32, 22]) {
        p.rounded(at(134, 18 + i * 12, w, 5), style.fine(2.5), pale, 255);
    }

    // 囲んでいる範囲。中の線は、処理の進み具合を表す棒。
    let chosen = at(24, 46, 92, 26);
    p.rounded(chosen, 0.0, theme.accent, 28);
    p.rounded(at(32, 56, 76, 7), style.fine(3.5), pale, 255);
    p.rounded(at(32, 56, 50, 7), style.fine(3.5), theme.accent, 255);
    dashed_frame(p, chosen, style.fine(4.0), style.fine(1.8), theme.accent);

    // カーソル。少し大きい白い形を下に敷いて、縁にする。
    let arrow = [
        (0.0, 0.0),
        (0.0, 20.0),
        (4.7, 15.6),
        (8.0, 23.0),
        (12.0, 21.2),
        (8.8, 14.0),
        (15.2, 13.6),
    ];
    let tip = (114.0, 70.0);
    let shape = |grow: f32| {
        arrow.map(|(x, y)| {
            let (cx, cy) = (6.0, 12.0);
            dot(tip.0 + cx + (x - cx) * grow, tip.1 + cy + (y - cy) * grow)
        })
    };
    p.polygon(&shape(1.28), theme.card);
    p.polygon(&shape(1.0), theme.text);
}

/// 点線の枠。
fn dashed_frame(p: &mut Pixels<'_>, rect: Rect, dash: f32, width: f32, color: Rgb) {
    let (x0, y0) = (rect.x as f32, rect.y as f32);
    let (x1, y1) = (rect.right() as f32, rect.bottom() as f32);
    for (from, to) in [
        ((x0, y0), (x1, y0)),
        ((x1, y0), (x1, y1)),
        ((x1, y1), (x0, y1)),
        ((x0, y1), (x0, y0)),
    ] {
        let length = (to.0 - from.0).abs() + (to.1 - from.1).abs();
        // 角に必ず線が来るように、区切りの数を奇数にする。
        let pieces = ((length / dash) as i32 | 1).max(1);
        let point = |i: i32| {
            let t = i as f32 / pieces as f32;
            (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
        };
        for i in (0..pieces).step_by(2) {
            p.stroke(&[point(i), point(i + 1)], width, color);
        }
    }
}

/// 絵の座標の矩形を、描いた所の座標に直す。小さくても、1画素は残す。
fn scaled(r: Rect, (width, height): (i32, i32), dest: Rect) -> Rect {
    let x = |v: i32| dest.x + (i64::from(v) * i64::from(dest.w) / i64::from(width.max(1))) as i32;
    let y = |v: i32| dest.y + (i64::from(v) * i64::from(dest.h) / i64::from(height.max(1))) as i32;
    let (left, top) = (x(r.x), y(r.y));
    Rect::new(
        left,
        top,
        (x(r.right()) - left).max(1),
        (y(r.bottom()) - top).max(1),
    )
}

/// 縦横比を保って `area` に収め、中央に置いた矩形。
fn fit(width: i32, height: i32, area: Rect) -> Rect {
    if width <= 0 || height <= 0 || area.is_empty() {
        return Rect::default();
    }
    let [w, h, aw, ah] = [width, height, area.w, area.h].map(i64::from);
    // 幅いっぱいにしたときに高さがはみ出すなら、高さに合わせる。
    let (fw, fh) = if h * aw <= ah * w {
        (aw, h * aw / w)
    } else {
        (w * ah / h, ah)
    };
    let size = |v: i64| i32::try_from(v).unwrap_or(1).max(1);
    let (fw, fh) = (size(fw), size(fh));
    Rect::new(
        area.x + (area.w - fw) / 2,
        area.y + (area.h - fh) / 2,
        fw,
        fh,
    )
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::detect::Progress;

    fn style() -> Style {
        Style::new(96, (756, 427), Rect::new(0, 0, 3840, 2080)).expect("フォント")
    }

    /// 絵のほかは空の結果。メインウィンドウの試験も使う。
    pub fn sample(image: Option<Image>) -> Sample {
        Sample {
            generation: Some(1),
            value: 0.0,
            progress: Progress::default(),
            hit: false,
            image,
            marks: Vec::new(),
            hidden: Vec::new(),
            graph: Vec::new(),
        }
    }

    /// 2×1 の画像。左が赤、右が青。
    fn two_pixels() -> Image {
        Image {
            width: 2,
            height: 1,
            pixels: vec![0, 0, 255, 0, 255, 0, 0, 0],
        }
    }

    /// 縦横比を保って、はみ出さず、中央に置く。
    #[test]
    fn fit_keeps_aspect_ratio() {
        let area = Rect::new(0, 0, 300, 170);
        assert_eq!(fit(220, 48, area), Rect::new(0, 52, 300, 65));
        assert_eq!(fit(100, 100, area), Rect::new(65, 0, 170, 170));
        assert_eq!(fit(1280, 10, area), Rect::new(0, 84, 300, 2));
        assert_eq!(fit(10_000, 1, area).h, 1);
        assert_eq!(fit(0, 10, area), Rect::default());
    }

    /// 囲みは絵と同じだけ縮み、細くても消えない。
    #[test]
    fn marks_follow_the_picture() {
        let dest = Rect::new(10, 20, 100, 50);
        let at = |r| scaled(r, (200, 100), dest);
        assert_eq!(at(Rect::new(0, 0, 200, 100)), dest);
        assert_eq!(at(Rect::new(100, 50, 20, 10)), Rect::new(60, 45, 10, 5));
        assert_eq!(at(Rect::new(0, 0, 1, 1)), Rect::new(10, 20, 1, 1));
    }

    /// 見えている画素の色を拾う。端の画素も拾え、余白では拾わない。
    #[test]
    fn color_comes_from_the_picture() {
        let style = style();
        let mut stage = Stage::default();
        let dest = fit(2, 1, style.rect(PICTURE));
        let middle = Point {
            x: dest.center().x,
            y: dest.y,
        };
        assert_eq!(stage.color_at(&style, middle), None);
        stage.show(sample(Some(two_pixels())));
        let at = |x, y| stage.color_at(&style, Point { x, y });
        assert_eq!(at(dest.x, dest.y), Some(Rgb::new(255, 0, 0)));
        assert_eq!(at(middle.x - 1, dest.y), Some(Rgb::new(255, 0, 0)));
        assert_eq!(at(middle.x, dest.y), Some(Rgb::new(0, 0, 255)));
        let last = Rgb::new(0, 0, 255);
        assert_eq!(at(dest.right() - 1, dest.bottom() - 1), Some(last));
        assert_eq!(at(dest.x - 1, dest.y), None);
        assert_eq!(at(dest.right(), dest.y), None);
    }

    /// 絵の付いていない結果では前の絵を残し、捨てたら残らない。
    #[test]
    fn the_picture_stays_until_cleared() {
        let mut stage = Stage::default();
        stage.show(sample(Some(two_pixels())));
        stage.show(sample(None));
        assert!(stage.has_image());
        stage.clear();
        assert!(!stage.has_image());
    }
}

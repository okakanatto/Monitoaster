//! 操作する部品の見た目: ボタン、値を選ぶ欄、設定の行、スイッチ、スライダー、切り替え、タブ、入力欄の縁。
//! メインウィンドウが使う。ボタンは、バナーも使う。

#![forbid(unsafe_code)]

use super::glyph::{Glyph, draw_glyph};
use super::theme::{
    BUTTON_RADIUS, DISABLED_PERCENT, FIELD_RADIUS, Style, Theme, fade, mix, touched,
};
use crate::draw::Pixels;
use crate::platform::{Align, Dc, Look, SliderPlaces};
use crate::types::{Rect, Rgb};

/// ボタンの役割。見た目の強さが決まる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    /// いちばん押してほしいもの。画面に1つだけ。
    Filled,
    /// 縁だけ。
    Outline,
    /// 地も縁もない(下端の「設定」など)。
    Bare,
    /// 開いている間の「設定」。[`Self::Bare`] に、薄い地を付ける。
    Open,
    /// 下線の付いた、文の中の操作。
    Link,
}

/// ボタンの中身。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    /// 文字の左に置く印。
    pub glyph: Option<Glyph>,
    /// 文字。印だけのボタンでは空。
    pub text: &'static str,
    /// 役割。
    pub weight: Weight,
    /// 直した方がよい問題があることを、赤い点で示す。
    pub alarm: bool,
}

/// ボタンの地、縁、文字の色。縁のないボタンでは、`edge` が `None`。
struct ButtonColors {
    fill: Rgb,
    edge: Option<Rgb>,
    ink: Rgb,
}

impl ButtonColors {
    /// `back` は、ボタンのまわりの色。
    fn of(weight: Weight, theme: &Theme, back: Rgb, look: Look) -> Self {
        let (fill, edge, ink) = match weight {
            Weight::Filled => (theme.accent, None, theme.on_accent),
            Weight::Outline => (theme.card, Some(theme.edge), theme.text),
            Weight::Bare => (back, None, theme.muted),
            Weight::Open => (mix(back, theme.text, 9), None, theme.text),
            Weight::Link => (back, None, theme.accent),
        };
        let (fill, ink) = match (look.enabled, weight) {
            (true, Weight::Link) => (fill, touched(ink, theme, look)),
            (true, _) => (touched(fill, theme, look), ink),
            (false, Weight::Filled) => (mix(theme.track, back, 30), theme.card),
            (false, _) => (fill, mix(ink, back, DISABLED_PERCENT)),
        };
        Self { fill, edge, ink }
    }
}

/// ボタンを描く。`back` は、ボタンのまわりの色。
pub fn button(dc: &mut Dc, area: Rect, style: &Style, button: &Button, back: Rgb, look: Look) {
    let theme = &style.theme;
    let &Button {
        glyph,
        text,
        weight,
        alarm,
    } = button;
    let radius = style.fine(BUTTON_RADIUS);
    let ButtonColors { fill, edge, ink } = ButtonColors::of(weight, theme, back, look);
    let font = match weight {
        Weight::Filled | Weight::Outline => &style.bold,
        Weight::Bare | Weight::Open => &style.base,
        Weight::Link => &style.small,
    };
    dc.fill(area, back);

    // 印と文字を、合わせて中央に置く。
    let (width, height) = font.measure(text);
    let size = if glyph.is_some() { style.px(16) } else { 0 };
    let gap = if text.is_empty() { 0 } else { size / 2 };
    let left = area.x + (area.w - width - size - gap) / 2;
    dc.shapes(|pixels| {
        if weight != Weight::Link {
            pixels.rounded(area, radius, fill, 255);
        }
        if let Some(edge) = edge {
            pixels.rounded_frame(area, radius, style.fine(1.0), edge);
        }
        if let Some(glyph) = glyph {
            let middle = (
                left as f32 + size as f32 / 2.0,
                area.y as f32 + area.h as f32 / 2.0,
            );
            draw_glyph(pixels, glyph, middle, size as f32, ink);
        }
    });
    let label = Rect::new(left + size + gap, area.y, width + style.px(2), area.h);
    dc.text(text, label, font, ink, Align::Left);
    if weight == Weight::Link {
        let y = area.y + (area.h + height) / 2;
        dc.fill(Rect::new(left, y, width, style.px(1).max(1)), ink);
    }

    let ring = if weight == Weight::Filled {
        theme.on_accent
    } else {
        theme.accent
    };
    focus_ring(dc, area, style, ring, look);
    if alarm {
        alarm_dot(dc, area, style);
    }
}

/// キーボードで選んでいる印。
pub fn focus_ring(dc: &mut Dc, area: Rect, style: &Style, color: Rgb, look: Look) {
    if look.focus {
        let inset = style.px(2);
        dc.shapes(|pixels| {
            pixels.rounded_frame(
                area.inflate(-inset),
                style.fine(BUTTON_RADIUS - 3.0),
                style.fine(2.0),
                color,
            );
        });
    }
}

/// 値を選ぶ欄の中身。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Select {
    /// 何を選ぶか。
    pub name: &'static str,
    /// 今の値。
    pub value: String,
    /// 値の前に置く、色の見本。
    pub color: Option<Rgb>,
}

/// 値を選ぶ欄を描く。押すと一覧が開く。
pub fn select(dc: &mut Dc, area: Rect, style: &Style, select: &Select, look: Look) {
    let theme = &style.theme;
    let Select { name, value, color } = select;
    let radius = style.fine(FIELD_RADIUS);
    dc.fill(area, theme.back);
    let fill = touched(
        theme.card,
        theme,
        Look {
            pressed: false,
            ..look
        },
    );
    let arrow = (
        (area.right() - style.px(16)) as f32,
        area.y as f32 + area.h as f32 / 2.0,
    );
    dc.shapes(|pixels| {
        pixels.rounded(area, radius, fill, 255);
        pixels.rounded_frame(area, radius, style.fine(1.0), theme.edge);
        draw_glyph(pixels, Glyph::Down, arrow, style.fine(12.0), theme.muted);
    });
    let pad = style.px(12);
    let inner = Rect::new(
        area.x + pad,
        area.y,
        area.w - pad * 2 - style.px(16),
        area.h,
    );
    let (width, _) = style.small.measure(name);
    dc.text(name, inner, &style.small, theme.muted, Align::Left);
    let value_at = Rect::new(
        inner.x + width + style.px(8),
        inner.y,
        inner.w - width - style.px(8),
        inner.h,
    );
    dc.text(value, value_at, &style.base, theme.text, Align::Right);
    if let Some(color) = color {
        let (width, _) = style.base.measure(value);
        let right = value_at.right() - width - style.px(6);
        swatch(dc, right - style.px(SWATCH), value_at, style, *color);
    }
    focus_ring(dc, area, style, theme.accent, look);
}

/// 文の中に置く、色の見本の大きさ。
pub const SWATCH: i32 = 14;

/// 文の中に置く、色の見本。`x` は左端。
pub(super) fn swatch(dc: &mut Dc, x: i32, line: Rect, style: &Style, color: Rgb) {
    let size = style.px(SWATCH);
    let at = Rect::new(x, line.y + (line.h - size) / 2, size, size);
    dc.shapes(|p| {
        p.rounded(at, style.fine(3.0), color, 255);
        p.rounded_frame(at, style.fine(3.0), style.fine(1.0), style.theme.edge);
    });
}

/// 設定の1行の、右側に出すもの。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trailing {
    /// スイッチ。
    Switch(bool),
    /// 選ばれている値。押すと一覧が開く。
    Choice(String),
    /// 選ばれている色。押すと一覧が開く。
    Color(Rgb),
    /// 何も出さない(右側に別の部品を置く)。
    None,
}

/// 設定の1行。行全体が1つのボタンになる。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// 項目の名前。
    pub title: &'static str,
    /// 名前の下の補足。2行まで(`\n` で分ける)。なければ空。
    pub note: &'static str,
    /// 補足を、問題を伝える赤い字で描く。
    pub alarm: bool,
    /// 右側。
    pub trailing: Trailing,
}

impl Row {
    /// 補足のない行。
    pub fn new(title: &'static str, trailing: Trailing) -> Self {
        Self {
            title,
            note: "",
            alarm: false,
            trailing,
        }
    }

    /// 補足を付ける。
    pub fn note(self, note: &'static str) -> Self {
        Self { note, ..self }
    }
}

/// 行の左右の余白。
pub const ROW_PAD: i32 = 8;

/// カーソルが載っているか、押しているときに、行の地に混ぜる文字の色の割合(%)。面が広いので、
/// ボタンより薄くする。
const ROW_HOT_PERCENT: i32 = 3;
const ROW_PRESSED_PERCENT: i32 = 7;

/// 設定の1行を描く。
pub fn row(dc: &mut Dc, area: Rect, style: &Style, row: &Row, look: Look) {
    let theme = &style.theme;
    dc.fill(area, theme.card);
    let active = look.enabled && (look.hot || look.pressed) && !theme.plain;
    if active && row.trailing != Trailing::None {
        let percent = if look.pressed {
            ROW_PRESSED_PERCENT
        } else {
            ROW_HOT_PERCENT
        };
        let color = mix(theme.card, theme.text, percent);
        dc.shapes(|p| p.rounded(area, style.fine(FIELD_RADIUS), color, 255));
    }
    let ink = |color| fade(color, theme, look.enabled);
    let pad = style.px(ROW_PAD);
    let inner = Rect::new(area.x + pad, area.y, area.w - 2 * pad, area.h);
    let middle = area.y as f32 + area.h as f32 / 2.0;
    // 一覧が開くことを示す印と、そのための幅。
    let arrow = ((inner.right() - style.px(6)) as f32, middle);
    let arrow_w = style.px(18);
    let taken = match &row.trailing {
        Trailing::Switch(on) => {
            let (w, h) = (style.px(40), style.px(20));
            let switch = Rect::new(inner.right() - w, area.y + (area.h - h) / 2, w, h);
            toggle(dc, switch, style, *on, look.enabled);
            w
        }
        Trailing::Choice(value) => {
            dc.shapes(|p| draw_glyph(p, Glyph::Down, arrow, style.fine(12.0), ink(theme.muted)));
            let width = style.base.measure(value).0.min(inner.w * 3 / 5);
            let at = Rect::new(inner.right() - arrow_w - width, inner.y, width, inner.h);
            dc.text(value, at, &style.base, ink(theme.text), Align::Right);
            arrow_w + width
        }
        Trailing::Color(color) => {
            let (w, h) = (style.px(44), style.px(22));
            let swatch = Rect::new(inner.right() - arrow_w - w, area.y + (area.h - h) / 2, w, h);
            dc.shapes(|p| {
                draw_glyph(p, Glyph::Down, arrow, style.fine(12.0), ink(theme.muted));
                p.rounded(swatch, style.fine(4.0), *color, 255);
                p.rounded_frame(swatch, style.fine(4.0), style.fine(1.0), theme.edge);
            });
            arrow_w + w
        }
        Trailing::None => 0,
    };
    let text = Rect::new(inner.x, inner.y, inner.w - taken - style.px(8), inner.h);
    row_text(dc, text, style, row, look.enabled);
    focus_ring(dc, area, style, theme.accent, look);
}

/// 行の名前と補足。
fn row_text(dc: &Dc, area: Rect, style: &Style, row: &Row, enabled: bool) {
    let theme = &style.theme;
    let text = fade(theme.text, theme, enabled);
    if row.note.is_empty() {
        dc.text(row.title, area, &style.base, text, Align::Left);
        return;
    }
    let (top, step) = (style.px(20), style.px(16));
    let count = i32::try_from(row.note.lines().count()).unwrap_or(1);
    let mut y = area.y + (area.h - top - step * count) / 2;
    dc.text(
        row.title,
        Rect::new(area.x, y, area.w, top),
        &style.base,
        text,
        Align::Left,
    );
    y += top;
    let color = if row.alarm {
        theme.error
    } else {
        fade(theme.muted, theme, enabled)
    };
    for line in row.note.lines() {
        dc.text(
            line,
            Rect::new(area.x, y, area.w, step),
            &style.small,
            color,
            Align::Left,
        );
        y += step;
    }
}

/// スイッチを描く。
fn toggle(dc: &mut Dc, area: Rect, style: &Style, on: bool, enabled: bool) {
    let theme = &style.theme;
    let radius = area.h as f32 / 2.0;
    let y = area.y as f32 + radius;
    let knob = style.fine(6.0);
    dc.shapes(|p| {
        if on {
            p.rounded(area, radius, fade(theme.accent, theme, enabled), 255);
            p.circle(
                (area.right() as f32 - radius, y),
                knob,
                theme.on_accent,
                255,
            );
        } else {
            let color = fade(theme.muted, theme, enabled);
            p.rounded_frame(area, radius, style.fine(1.0), color);
            p.circle((area.x as f32 + radius, y), knob, color, 255);
        }
    });
}

/// スライダーを描く。
pub fn slider(dc: &mut Dc, area: Rect, style: &Style, places: SliderPlaces, look: Look) {
    let SliderPlaces {
        groove: (left, right),
        thumb,
    } = places;
    let theme = &style.theme;
    dc.fill(area, theme.card);
    let accent = fade(theme.accent, theme, look.enabled);
    let thick = style.px(4).max(2);
    let y = area.y + (area.h - thick) / 2;
    let radius = thick as f32 / 2.0;
    let center = (thumb as f32, y as f32 + radius);
    let size = style.fine(8.5);
    dc.shapes(|p| {
        let whole = Rect::new(left, y, right - left, thick);
        p.rounded(whole, radius, theme.track, 255);
        let filled = Rect::new(left, y, thumb - left, thick);
        p.rounded(filled, radius, accent, 255);
        if look.focus {
            p.circle(center, size + style.fine(3.5), accent, 70);
        }
        p.circle(center, size + style.fine(1.0), theme.edge, 255);
        p.circle(center, size, theme.card, 255);
        p.circle(
            center,
            style.fine(if look.hot { 6.0 } else { 5.0 }),
            accent,
            255,
        );
    });
}

/// 横に並んだ切り替えの1つを描く。まわりの台([`segment_base`])は、親のウィンドウが先に描く。
pub fn segment(dc: &mut Dc, area: Rect, style: &Style, text: &str, on: bool, look: Look) {
    let theme = &style.theme;
    let radius = style.fine(FIELD_RADIUS);
    dc.fill(area, theme.quiet);
    dc.shapes(|p| {
        if on {
            p.rounded(area, radius, theme.card, 255);
            let width = if theme.plain { 2.0 } else { 1.0 };
            p.rounded_frame(area, radius, style.fine(width), theme.edge);
        } else if look.hot {
            p.rounded(area, radius, mix(theme.quiet, theme.text, 5), 255);
        }
    });
    let font = if on { &style.bold } else { &style.base };
    let color = if on { theme.text } else { theme.muted };
    dc.text(text, area, font, color, Align::Center);
    focus_ring(dc, area, style, theme.accent, look);
}

/// 入力欄の様子。縁の色と太さで見せる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldState {
    Normal,
    /// 入力中。
    Focused,
    /// 入っている値を使えない。
    Wrong,
}

/// 入力欄の地と縁。入力欄の下に、親のウィンドウが描く。
pub fn field(pixels: &mut Pixels<'_>, area: Rect, style: &Style, state: FieldState) {
    let theme = &style.theme;
    let (edge, width) = match state {
        FieldState::Normal => (theme.edge, 1.0),
        FieldState::Focused => (theme.accent, 2.0),
        FieldState::Wrong => (theme.error, 1.0),
    };
    let radius = style.fine(FIELD_RADIUS);
    pixels.rounded(area, radius, theme.card, 255);
    pixels.rounded_frame(area, radius, style.fine(width), edge);
}

/// 横に並んだ切り替え([`segment`])の、まわりの台。
pub fn segment_base(pixels: &mut Pixels<'_>, area: Rect, style: &Style) {
    pixels.rounded(area, style.fine(FIELD_RADIUS + 1.0), style.theme.quiet, 255);
}

/// タブの見出しを描く。
pub fn tab(dc: &mut Dc, area: Rect, style: &Style, text: &str, on: bool, look: Look) {
    let theme = &style.theme;
    dc.fill(area, theme.card);
    let font = if on { &style.bold } else { &style.base };
    let color = if on || look.hot {
        theme.text
    } else {
        theme.muted
    };
    dc.text(text, area, font, color, Align::Center);
    if on {
        let (width, _) = font.measure(text);
        let thick = style.px(3);
        let x = area.x + (area.w - width) / 2;
        let bar = Rect::new(x, area.bottom() - thick, width, thick);
        dc.shapes(|p| p.rounded(bar, thick as f32 / 2.0, theme.accent, 255));
    }
    focus_ring(dc, area, style, theme.accent, look);
}

/// 直した方がよい問題があることを示す赤い点。右上の角に置く。
pub fn alarm_dot(dc: &mut Dc, area: Rect, style: &Style) {
    let at = (
        area.right() as f32 - style.fine(7.0),
        area.y as f32 + style.fine(7.0),
    );
    dc.shapes(|p| p.circle(at, style.fine(3.5), style.theme.error, 255));
}

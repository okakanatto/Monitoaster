//! 読むだけの部品の見た目: 見出し、文、問題、履歴。メインウィンドウが使う。

#![forbid(unsafe_code)]

use super::controls::{SWATCH, swatch};
use super::glyph::draw_tone_mark;
use super::theme::Style;
use crate::face::Tone;
use crate::history::{CAPACITY, Entry, What};
use crate::platform::{Align, Dc};
use crate::text;
use crate::types::{Rect, Rgb};

/// 見出しの中身。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Headline {
    /// 左に置く、状態の印。範囲を選ぶ前は出さない。
    pub mark: Option<Tone>,
    /// 見出し。
    pub text: String,
    /// 右端に置く、監視した時間。なければ空。
    pub clock: String,
}

/// 見出しを描く。
pub fn headline(dc: &mut Dc, area: Rect, style: &Style, headline: &Headline) {
    let theme = &style.theme;
    let Headline { mark, text, clock } = headline;
    dc.fill(area, theme.back);
    let mut text_at = area;
    if let Some(tone) = *mark {
        let size = style.px(20);
        let middle = (
            area.x as f32 + size as f32 / 2.0,
            area.y as f32 + area.h as f32 / 2.0,
        );
        dc.shapes(|p| draw_tone_mark(p, tone, middle, size as f32, theme));
        let gap = size + style.px(8);
        text_at = Rect::new(area.x + gap, area.y, area.w - gap, area.h);
    }
    if !clock.is_empty() {
        let (width, _) = style.clock.measure(clock);
        dc.text(clock, text_at, &style.clock, theme.muted, Align::Right);
        text_at.w -= width + style.px(8);
    }
    // 最初の画面の見出しは長いので、少し小さい太字にする。
    let font = if mark.is_some() || style.title.measure(text).0 <= text_at.w {
        &style.title
    } else {
        &style.bold
    };
    dc.text(text, text_at, font, theme.text, Align::Left);
}

/// 1行の文の調子。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineTone {
    /// ふつう。
    Plain,
    /// 小さな、補足の文字。
    Small,
    /// 問題。
    Error,
}

/// 見出しの下の、1行の文。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// 文。
    pub text: String,
    /// 調子。
    pub tone: LineTone,
    /// 文の後ろに置く、色の見本。入らなければ省く。
    pub color: Option<Rgb>,
}

/// 1行の文を描く。
pub fn line(dc: &mut Dc, area: Rect, style: &Style, line: &Line) {
    let theme = &style.theme;
    let Line { text, tone, color } = line;
    dc.fill(area, theme.back);
    let (font, ink) = match tone {
        LineTone::Plain => (&style.base, theme.text),
        LineTone::Small => (&style.small, theme.muted),
        LineTone::Error => (&style.base, theme.error),
    };
    dc.text(text, area, font, ink, Align::Left);
    if let Some(color) = color {
        let x = area.x + font.measure(text).0 + style.px(6);
        if x + style.px(SWATCH) <= area.right() {
            swatch(dc, x, area, style, *color);
        }
    }
}

/// 直した方がよい問題を、赤い字で書く。
pub fn remark(dc: &mut Dc, area: Rect, style: &Style, text: &str) {
    let theme = &style.theme;
    dc.fill(area, theme.card);
    let count = i32::try_from(text.lines().count()).unwrap_or(1).max(1);
    for (i, line) in (0..).zip(text.lines()) {
        let row = Rect::new(area.x, area.y + area.h * i / count, area.w, area.h / count);
        dc.text(line, row, &style.small, theme.error, Align::Left);
    }
}

/// 履歴の一覧。新しいものが上。
pub fn history(dc: &mut Dc, area: Rect, style: &Style, entries: &[Entry]) {
    let theme = &style.theme;
    dc.fill(area, theme.card);
    let step = area.h / i32::try_from(CAPACITY).unwrap_or(1).max(1);
    for (i, entry) in (0..).zip(entries) {
        let row = Rect::new(area.x, area.y + i * step, area.w, step);
        if i > 0 {
            dc.fill(
                Rect::new(row.x, row.y, row.w, style.px(1).max(1)),
                theme.line,
            );
        }
        let time = Rect::new(row.x, row.y, style.px(64), row.h);
        let clock = text::clock(entry.at);
        dc.text(&clock, time, &style.small, theme.muted, Align::Left);
        let tone = match entry.what {
            What::Started | What::Resumed => Tone::Watching,
            What::Stopped => Tone::Stopped,
            What::Paused(_) => Tone::Paused,
            What::Notified(..) => Tone::Notified,
        };
        let middle = (
            (time.right() + style.px(8)) as f32,
            row.y as f32 + row.h as f32 / 2.0,
        );
        dc.shapes(|p| draw_tone_mark(p, tone, middle, style.fine(14.0), theme));
        let x = time.right() + style.px(24);
        let (title, note) = text::history_entry(entry.what);
        let whole = Rect::new(x, row.y, row.right() - x, row.h);
        if note.is_empty() {
            dc.text(title, whole, &style.base, theme.text, Align::Left);
        } else {
            let (top, low) = (style.px(18), style.px(15));
            let y = row.y + (row.h - top - low) / 2;
            let upper = Rect::new(x, y, whole.w, top);
            let lower = Rect::new(x, y + top, whole.w, low);
            dc.text(title, upper, &style.base, theme.text, Align::Left);
            dc.text(&note, lower, &style.small, theme.muted, Align::Left);
        }
    }
}

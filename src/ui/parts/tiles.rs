//! 選ぶための札の見た目: 通知する条件と、エフェクト。メインウィンドウの設定が使う。

#![forbid(unsafe_code)]

use super::controls::focus_ring;
use super::glyph::{Glyph, draw_glyph};
use super::theme::{BUTTON_RADIUS, Style, touched};
use crate::draw::Pixels;
use crate::effects::thumbnail;
use crate::platform::{Align, Dc, Look};
use crate::text;
use crate::types::{EffectKind, Rect, Rgb, Trigger};

/// 選べる札(条件、エフェクト)の地と縁。
fn tile_base(dc: &mut Dc, area: Rect, style: &Style, on: bool, look: Look) {
    let theme = &style.theme;
    let radius = style.fine(BUTTON_RADIUS);
    dc.fill(area, theme.card);
    let fill = if on { theme.tint } else { theme.card };
    let (edge, width) = if on {
        (theme.accent, 2.0)
    } else {
        (theme.edge, 1.0)
    };
    dc.shapes(|p| {
        p.rounded(area, radius, touched(fill, theme, look), 255);
        p.rounded_frame(area, radius, style.fine(width), edge);
    });
}

/// 通知する条件を選ぶ札。`color` は利用者が指定した色で、色の条件の絵に使う。
pub fn trigger_tile(
    dc: &mut Dc,
    area: Rect,
    style: &Style,
    trigger: Trigger,
    color: Rgb,
    on: bool,
    look: Look,
) {
    let theme = &style.theme;
    tile_base(dc, area, style, on, look);
    let side = style.px(30);
    let picture = Rect::new(
        area.x + style.px(10),
        area.y + (area.h - side) / 2,
        side,
        side,
    );
    let ink = if on { theme.accent } else { theme.muted };
    dc.shapes(|p| trigger_picture(p, picture, style, trigger, color, ink));
    let x = picture.right() + style.px(10);
    let inner = Rect::new(x, area.y, area.right() - x - style.px(6), area.h);
    let font = if on { &style.bold } else { &style.base };
    let name = text::trigger_name(trigger);
    // 「指定した色が」で始まる長い名前だけ、2行に分ける。
    match name.split_once('が') {
        Some((head, tail)) if font.measure(name).0 > inner.w => {
            let h = style.px(18);
            let y = area.y + (area.h - h * 2) / 2;
            let head = format!("{head}が");
            dc.text(
                &head,
                Rect::new(x, y, inner.w, h),
                font,
                theme.text,
                Align::Left,
            );
            dc.text(
                tail,
                Rect::new(x, y + h, inner.w, h),
                font,
                theme.text,
                Align::Left,
            );
        }
        _ => dc.text(name, inner, font, theme.text, Align::Left),
    }
    focus_ring(dc, area, style, theme.accent, look);
}

/// 条件の札の絵。30×30 の升目の上の形。
fn trigger_picture(
    p: &mut Pixels<'_>,
    area: Rect,
    style: &Style,
    trigger: Trigger,
    color: Rgb,
    ink: Rgb,
) {
    let unit = area.w as f32 / 30.0;
    let at = |x: f32, y: f32| (area.x as f32 + x * unit, area.y as f32 + y * unit);
    let box_at = |x: f32, y: f32, side: f32| {
        let (left, top) = at(x, y);
        let side = (side * unit).round() as i32;
        Rect::new(left.round() as i32, top.round() as i32, side, side)
    };
    match trigger {
        // 平らな線が、跳ね上がる。
        Trigger::Change => {
            let line = [
                (1.0, 21.0),
                (13.0, 21.0),
                (18.0, 6.0),
                (23.0, 21.0),
                (29.0, 21.0),
            ];
            p.stroke(&line.map(|(x, y)| at(x, y)), 2.2 * unit, ink);
        }
        // 揺れていた線が、平らになる。
        Trigger::Still => {
            let line = [
                (1.0, 15.0),
                (4.5, 7.0),
                (9.0, 23.0),
                (13.0, 9.0),
                (16.0, 15.0),
                (29.0, 15.0),
            ];
            p.stroke(&line.map(|(x, y)| at(x, y)), 2.2 * unit, ink);
        }
        // 空の枠から、色の付いた四角へ(消えるときは逆)。
        Trigger::ColorIn | Trigger::ColorOut => {
            let (empty, full) = if trigger == Trigger::ColorIn {
                (0.0, 18.0)
            } else {
                (18.0, 0.0)
            };
            let round = 2.5 * unit;
            p.rounded_frame(box_at(empty, 9.0, 12.0), round, 1.4 * unit, ink);
            p.rounded(box_at(full, 9.0, 12.0), round, color, 255);
            p.rounded_frame(
                box_at(full, 9.0, 12.0),
                round,
                style.fine(1.0),
                style.theme.edge,
            );
            let arrow = [at(13.6, 12.0), at(16.4, 15.0), at(13.6, 18.0)];
            p.stroke(&arrow, 1.5 * unit, ink);
        }
    }
}

/// エフェクトの絵の地。エフェクトの色が映える、濃い紺。
const NIGHT: Rgb = Rgb::new(0x16, 0x20, 0x2b);

/// [`NIGHT`] の上の印。ハイコントラストでも変えない(OS の色では、地に沈むことがある)。
const ON_NIGHT: Rgb = Rgb::new(0xff, 0xff, 0xff);

/// エフェクトの札の、絵の高さ(96 DPI)。下の残りは名前。
const PICTURE_H: i32 = 40;

/// エフェクトの札の、縁の内側の絵の場所。
fn effect_picture(tile: Rect, style: &Style) -> Rect {
    let edge = style.px(2);
    Rect::new(
        tile.x + edge,
        tile.y + edge,
        tile.w - edge * 2,
        style.px(PICTURE_H) - edge,
    )
}

/// エフェクトを選ぶ札。上に小さな絵、下に名前。
pub fn effect_tile(dc: &mut Dc, area: Rect, style: &Style, kind: EffectKind, on: bool, look: Look) {
    let theme = &style.theme;
    tile_base(dc, area, style, on, look);
    let picture = effect_picture(area, style);
    dc.shapes(|p| {
        paint_effect(p, picture, style, kind);
        // 選んであれば塗った丸にチェック、なければ輪だけ。
        let radius = style.fine(8.0);
        let at = (
            picture.right() as f32 - radius - style.fine(3.0),
            picture.y as f32 + radius + style.fine(3.0),
        );
        if on {
            p.circle(at, radius, ON_NIGHT, 255);
            p.circle(at, radius - style.fine(1.2), theme.accent, 255);
            draw_glyph(p, Glyph::Check, at, style.fine(11.0), theme.on_accent);
        } else {
            let ring = Rect::new(
                (at.0 - radius).round() as i32,
                (at.1 - radius).round() as i32,
                style.px(16),
                style.px(16),
            );
            p.circle(at, radius, NIGHT, 110);
            p.rounded_frame(ring, radius, style.fine(1.4), ON_NIGHT);
        }
    });
    let name = Rect::new(
        area.x + style.px(1),
        picture.bottom(),
        area.w - style.px(2),
        area.bottom() - picture.bottom() - style.px(1),
    );
    let color = if on { theme.text } else { theme.muted };
    dc.text(
        text::effect_name(kind),
        name,
        &style.small,
        color,
        Align::Center,
    );
    focus_ring(dc, area, style, theme.accent, look);
}

fn paint_effect(p: &mut Pixels<'_>, picture: Rect, style: &Style, kind: EffectKind) {
    p.rounded(picture, style.fine(BUTTON_RADIUS - 2.0), NIGHT, 255);
    // 下の角は丸めない(名前とつながる)。
    let half = picture.h / 2;
    let lower = Rect::new(picture.x, picture.bottom() - half, picture.w, half);
    p.fill(lower, NIGHT);
    thumbnail(kind, p, picture);
}

/// エフェクトの札の左上に重ねる「再生」。`tile` は札の場所(この部品の座標)。
pub fn play_badge(
    dc: &mut Dc,
    area: Rect,
    tile: Rect,
    style: &Style,
    kind: EffectKind,
    look: Look,
) {
    let theme = &style.theme;
    dc.fill(area, NIGHT);
    dc.shapes(|p| {
        // 重ねた部品の下は透けないので、札と同じ絵を、この部品の座標にずらして描く。
        paint_effect(p, effect_picture(tile, style), style, kind);
        let radius = area.w as f32 / 2.0;
        let middle = (area.x as f32 + radius, area.y as f32 + area.h as f32 / 2.0);
        let (back, ink) = if look.hot || look.pressed || look.focus {
            (theme.accent, theme.on_accent)
        } else {
            (ON_NIGHT, NIGHT)
        };
        p.circle(middle, radius - style.fine(1.0), back, 235);
        draw_glyph(p, Glyph::Play, middle, style.fine(9.0), ink);
    });
}

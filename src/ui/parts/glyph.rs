//! 小さな印の形: ボタンなどに添える印([`Glyph`])と、状態の印([`draw_tone_mark`])。
//! 部品を描く関数と、バナーが使う。

#![forbid(unsafe_code)]

use super::theme::{Theme, mix};
use crate::draw::{Dot, Pixels, star};
use crate::face::{Primary, Tone};
use crate::types::{Rect, Rgb};

/// 小さな印。どれも 16×16 の升目の上の形。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// 範囲(四隅の枠)。
    Range,
    /// 始める、再生。
    Play,
    /// 止める。
    Stop,
    /// 通知(ベル)。
    Bell,
    /// 設定(2本のつまみ)。
    Settings,
    /// 閉じる。
    Close,
    /// 選んである。
    Check,
    /// 下に開く。
    Down,
}

impl Glyph {
    /// 始める、止めるなどのボタンに添える印。
    pub fn of_primary(primary: Primary) -> Self {
        match primary {
            Primary::Pick => Self::Range,
            Primary::Start | Primary::Again => Self::Play,
            Primary::Stop => Self::Stop,
        }
    }
}

/// 印を描く。`middle` は中心、`size` は1辺の長さ。
pub fn draw_glyph(pixels: &mut Pixels<'_>, glyph: Glyph, middle: Dot, size: f32, color: Rgb) {
    let unit = size / 16.0;
    let at = |x: f32, y: f32| (middle.0 + (x - 8.0) * unit, middle.1 + (y - 8.0) * unit);
    let mut line = |points: &[Dot], width: f32| {
        let points: Vec<Dot> = points.iter().map(|&(x, y)| at(x, y)).collect();
        pixels.stroke(&points, width * unit, color);
    };
    match glyph {
        Glyph::Range => {
            for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
                let p = |x: f32, y: f32| (8.0 + (x - 8.0) * sx, 8.0 + (y - 8.0) * sy);
                line(&[p(1.5, 5.0), p(1.5, 2.2), p(2.2, 1.5), p(5.0, 1.5)], 1.7);
            }
        }
        Glyph::Play => {
            let points = [at(4.2, 2.4), at(13.6, 8.0), at(4.2, 13.6)];
            pixels.polygon(&points, color);
        }
        Glyph::Stop => {
            let (x, y) = at(3.0, 3.0);
            let side = (10.0 * unit).round() as i32;
            let area = Rect::new(x.round() as i32, y.round() as i32, side, side);
            pixels.rounded(area, 1.6 * unit, color, 255);
        }
        Glyph::Bell => {
            line(
                &[
                    (2.4, 11.4),
                    (3.5, 9.6),
                    (4.0, 5.8),
                    (5.3, 2.9),
                    (8.0, 1.8),
                    (10.7, 2.9),
                    (12.0, 5.8),
                    (12.5, 9.6),
                    (13.6, 11.4),
                    (2.4, 11.4),
                ],
                1.4,
            );
            line(&[(6.5, 13.8), (8.0, 14.6), (9.5, 13.8)], 1.4);
        }
        Glyph::Settings => {
            line(&[(1.5, 4.5), (14.5, 4.5)], 1.4);
            line(&[(1.5, 11.5), (14.5, 11.5)], 1.4);
            pixels.circle(at(10.5, 4.5), 2.5 * unit, color, 255);
            pixels.circle(at(5.5, 11.5), 2.5 * unit, color, 255);
        }
        Glyph::Close => {
            line(&[(3.5, 3.5), (12.5, 12.5)], 1.3);
            line(&[(12.5, 3.5), (3.5, 12.5)], 1.3);
        }
        Glyph::Check => line(&[(3.2, 8.4), (6.6, 11.8), (12.8, 4.8)], 1.9),
        Glyph::Down => line(&[(3.5, 5.8), (8.0, 10.3), (12.5, 5.8)], 1.5),
    }
}

/// 状態の印。`size` は1辺の長さ。
pub fn draw_tone_mark(pixels: &mut Pixels<'_>, tone: Tone, middle: Dot, size: f32, theme: &Theme) {
    let radius = size / 2.0;
    let white = theme.on_accent;
    let block = |w: f32, h: f32, dx: f32| {
        Rect::new(
            (middle.0 + dx - w / 2.0).round() as i32,
            (middle.1 - h / 2.0).round() as i32,
            w.round().max(1.0) as i32,
            h.round().max(1.0) as i32,
        )
    };
    match tone {
        Tone::Stopped => {
            pixels.circle(middle, radius, mix(theme.muted, theme.back, 25), 255);
            pixels.rounded(
                block(size * 0.36, size * 0.36, 0.0),
                size * 0.05,
                white,
                255,
            );
        }
        Tone::Watching => {
            pixels.circle(middle, radius, theme.accent, 60);
            pixels.circle(middle, radius * 0.58, theme.accent, 255);
        }
        Tone::Paused => {
            pixels.circle(middle, radius, theme.pause, 255);
            for side in [-1.0, 1.0] {
                let bar = block(size * 0.14, size * 0.42, side * size * 0.13);
                pixels.rounded(bar, size * 0.04, white, 255);
            }
        }
        Tone::Notified => {
            // 明るい地の上でも星の形が分かるよう、濃い縁を付ける。
            let rim = if theme.plain {
                theme.text
            } else {
                Rgb::new(0xb8, 0x7c, 0x00)
            };
            pixels.polygon(&star(middle, radius * 1.08), rim);
            pixels.polygon(
                &star((middle.0, middle.1 + size * 0.01), radius * 0.86),
                theme.gold,
            );
        }
    }
}

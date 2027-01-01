//! 部品の色と寸法: 画面の色の組([`Theme`])と、拡大率に合わせた寸法とフォント([`Style`])。
//! 部品を描く関数と、メインウィンドウ、バナーが使う。
//!
//! 寸法は 96 DPI での長さで書き、[`Style::px`] で今の拡大率に直す。

#![forbid(unsafe_code)]

use windows::Win32::Graphics::Gdi::{
    COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
};

use crate::face::Tone;
use crate::platform::{self, BASE_DPI, Font, FontWeight, Look, Result};
use crate::types::{Rect, Rgb};

/// メッセージフォントの標準の大きさ(9ポイント)での、漢字1文字の幅。寸法はこの大きさに合わせて決めた。
const STANDARD_EM: u32 = 12;

/// ボタンの角の半径と、入力欄などの小さな部品の角の半径。
pub(super) const BUTTON_RADIUS: f32 = 8.0;
pub(super) const FIELD_RADIUS: f32 = 5.0;

/// カーソルが載っているか、押しているときに混ぜる、文字の色の割合(%)。
const HOT_PERCENT: i32 = 7;
const PRESSED_PERCENT: i32 = 16;

/// 使えない部品の文字と印に混ぜる、地の色の割合(%)。
pub(super) const DISABLED_PERCENT: i32 = 55;

/// 画面の色。「地」は背景のこと。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    /// ウィンドウの下半分の地。
    pub back: Rgb,
    /// 設定の面、入力欄の地。
    pub card: Rgb,
    /// 縁と区切り。
    pub line: Rgb,
    /// 入力欄の縁。
    pub edge: Rgb,
    /// 文字。
    pub text: Rgb,
    /// 補足の文字。
    pub muted: Rgb,
    /// 目立たせる色(「監視を開始」などのボタン、オンのスイッチ、スライダー)。
    pub accent: Rgb,
    /// `accent` の上の文字。
    pub on_accent: Rgb,
    /// 選んである部品の地。
    pub tint: Rgb,
    /// 横に並んだ切り替えの、まわりの台の地。
    pub quiet: Rgb,
    /// スライダーの溝のうち、つまみより右。使えないボタンの地にも混ぜる。
    pub track: Rgb,
    /// 一時停止。
    pub pause: Rgb,
    /// 通知した印。
    pub gold: Rgb,
    /// 問題を知らせる文字。
    pub error: Rgb,
    /// ハイコントラスト。濃淡を付けず、OS の色だけを使う。
    pub plain: bool,
}

/// ウィンドウの上半分の色。状態ごとに変わる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageColors {
    /// 地。タイトルバーも同じ色にする。
    pub back: Rgb,
    /// タイトルバーの文字と、一時停止の印。
    pub ink: Rgb,
    /// 補足の文字。
    pub muted: Rgb,
    /// グラフの棒。
    pub bar: Rgb,
    /// グラフの棒(線を超えた所)。
    pub peak: Rgb,
    /// グラフの線。
    pub line: Rgb,
}

impl Theme {
    /// ふだんの色。
    const LIGHT: Self = Self {
        back: Rgb::new(0xf8, 0xf8, 0xf6),
        card: Rgb::new(0xff, 0xff, 0xff),
        line: Rgb::new(0xe2, 0xe4, 0xe1),
        edge: Rgb::new(0xbf, 0xc5, 0xc1),
        text: Rgb::new(0x1e, 0x24, 0x22),
        muted: Rgb::new(0x5b, 0x65, 0x61),
        accent: Rgb::new(0x0e, 0x7a, 0x59),
        on_accent: Rgb::new(0xff, 0xff, 0xff),
        tint: Rgb::new(0xee, 0xf7, 0xf2),
        quiet: Rgb::new(0xec, 0xee, 0xeb),
        track: Rgb::new(0xd3, 0xd8, 0xd4),
        pause: Rgb::new(0xb4, 0x4c, 0x06),
        gold: Rgb::new(0xff, 0xc9, 0x3f),
        error: Rgb::new(0xb3, 0x26, 0x1e),
        plain: false,
    };

    /// 今の色。ハイコントラストでは、利用者が選んだ配色になるよう、すべてシステム色を使う。
    pub fn current() -> Self {
        if !platform::is_high_contrast() {
            return Self::LIGHT;
        }
        let back = platform::system_color(COLOR_WINDOW);
        let text = platform::system_color(COLOR_WINDOWTEXT);
        let accent = platform::system_color(COLOR_HIGHLIGHT);
        Self {
            back,
            card: back,
            line: text,
            edge: text,
            text,
            muted: text,
            accent,
            on_accent: platform::system_color(COLOR_HIGHLIGHTTEXT),
            tint: back,
            quiet: back,
            track: platform::system_color(COLOR_GRAYTEXT),
            pause: text,
            gold: text,
            error: text,
            plain: true,
        }
    }

    /// 上半分の色。
    pub fn stage_colors(&self, tone: Tone) -> StageColors {
        if self.plain {
            return StageColors {
                back: self.back,
                ink: self.text,
                muted: self.text,
                bar: self.track,
                peak: self.accent,
                line: self.text,
            };
        }
        match tone {
            Tone::Stopped => StageColors {
                back: Rgb::new(0xe7, 0xe8, 0xe2),
                ink: self.text,
                muted: Rgb::new(0x52, 0x5c, 0x58),
                bar: Rgb::new(0xa8, 0xae, 0xa8),
                peak: Rgb::new(0x8a, 0x93, 0x8f),
                line: Rgb::new(0x8a, 0x93, 0x8f),
            },
            Tone::Watching => StageColors {
                back: Rgb::new(0x0b, 0x63, 0x48),
                ink: Rgb::new(0xff, 0xff, 0xff),
                muted: Rgb::new(0xcf, 0xe8, 0xdd),
                bar: Rgb::new(0x5f, 0xbc, 0x96),
                peak: self.gold,
                line: Rgb::new(0x9d, 0xc8, 0xb8),
            },
            Tone::Paused => StageColors {
                back: self.pause,
                ink: Rgb::new(0xff, 0xff, 0xff),
                muted: Rgb::new(0xff, 0xec, 0xdd),
                bar: Rgb::new(0xe8, 0xa6, 0x78),
                peak: self.gold,
                line: Rgb::new(0xee, 0xbf, 0x9c),
            },
            Tone::Notified => StageColors {
                back: self.gold,
                ink: Rgb::new(0x2a, 0x1f, 0x00),
                muted: Rgb::new(0x5a, 0x43, 0x00),
                bar: Rgb::new(0xb0, 0x85, 0x0e),
                peak: Rgb::new(0x2a, 0x1f, 0x00),
                line: Rgb::new(0x8a, 0x66, 0x00),
            },
        }
    }
}

/// 今の拡大率での寸法、フォント、色。部品を描く関数のほとんどが受け取る。
#[derive(Debug)]
pub struct Style {
    /// 寸法の拡大率(96 で100%)。
    unit: u32,
    /// 色。
    pub theme: Theme,
    /// 補足の文字(12px)。
    pub small: Font,
    /// ふつうの文字(14px)。
    pub base: Font,
    /// ボタンの文字。
    pub bold: Font,
    /// 監視した時間(20px)。
    pub clock: Font,
    /// 状態の見出し(20px)。
    pub title: Font,
}

impl Style {
    /// `dpi` のモニターでの寸法を決める。`outer` は枠を含めたウィンドウの大きさ(96 DPI)、`work` は
    /// 置く先の作業領域。
    ///
    /// Windows の「テキストのサイズ」で文字だけを大きくしていると、DPI だけに合わせた寸法では文字が
    /// 入りきらない。文字の大きさにも合わせて広げ、作業領域に収まらない分は文字ごと縮める。
    pub fn new(dpi: u32, outer: (i32, i32), work: Rect) -> Result<Self> {
        // 漢字の幅は、フォントの大きさと同じ。
        let (width, _) = Font::message_font(dpi)?.measure("監視範囲");
        let em = u32::try_from(width / 4).unwrap_or(0);
        let (unit, percent) = scale(dpi, em, outer, work);
        let font = |size: i32, weight| Font::scaled(dpi, percent * 100 * size / 12, weight);
        Ok(Self {
            unit,
            theme: Theme::current(),
            small: font(12, FontWeight::Normal)?,
            base: font(14, FontWeight::Normal)?,
            bold: font(14, FontWeight::Bold)?,
            clock: font(20, FontWeight::Normal)?,
            title: font(20, FontWeight::Bold)?,
        })
    }

    /// 96 DPI での長さを、今の拡大率に直す。
    pub fn px(&self, length: i32) -> i32 {
        platform::scale_for_dpi(length, self.unit)
    }

    /// [`Self::px`] の小数版。線の太さや、形の細かな位置に使う。
    pub fn fine(&self, length: f32) -> f32 {
        length * self.unit as f32 / BASE_DPI as f32
    }

    /// 96 DPI での矩形を、今の拡大率に直す。
    ///
    /// 四辺を別々に直すので、96 DPI で揃っている辺は、どの拡大率でも揃う。
    pub fn rect(&self, r: Rect) -> Rect {
        let (x, y) = (self.px(r.x), self.px(r.y));
        Rect::new(x, y, self.px(r.right()) - x, self.px(r.bottom()) - y)
    }
}

/// 寸法の拡大率(96 で100%)と、文字を何%に縮めるか。`em` は `dpi` でのメッセージフォントの漢字の幅。
fn scale(dpi: u32, em: u32, outer: (i32, i32), work: Rect) -> (u32, i32) {
    let wanted = dpi.max(em * BASE_DPI / STANDARD_EM).max(1);
    let fits = |space: i32, size: i32| {
        let limit = i64::from(space.max(1)) * i64::from(BASE_DPI) / i64::from(size.max(1));
        u32::try_from(limit).unwrap_or(u32::MAX)
    };
    let unit = wanted
        .min(fits(work.w, outer.0))
        .min(fits(work.h, outer.1))
        // これより小さくしても読めないだけなので、はみ出す方を選ぶ。
        .max(BASE_DPI / 2);
    let percent = u64::from(unit) * 100 / u64::from(wanted);
    (unit, i32::try_from(percent).unwrap_or(100).clamp(1, 100))
}

/// 2色を混ぜる。`percent` は `to` の割合。
pub fn mix(from: Rgb, to: Rgb, percent: i32) -> Rgb {
    let at = |a: u8, b: u8| {
        let (a, b) = (i32::from(a), i32::from(b));
        (a + (b - a) * percent / 100).clamp(0, 255) as u8
    };
    Rgb::new(at(from.r, to.r), at(from.g, to.g), at(from.b, to.b))
}

/// カーソルが載っているか、押しているときの色。
pub(super) fn touched(color: Rgb, theme: &Theme, look: Look) -> Rgb {
    let percent = match (theme.plain, look.pressed, look.hot) {
        (true, ..) => 0,
        (_, true, _) => PRESSED_PERCENT,
        (_, _, true) => HOT_PERCENT,
        _ => 0,
    };
    mix(color, theme.text, percent)
}

/// 使えないときは薄くする。
pub(super) fn fade(color: Rgb, theme: &Theme, enabled: bool) -> Rgb {
    if enabled {
        color
    } else {
        mix(color, theme.card, DISABLED_PERCENT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTER: (i32, i32) = (396, 540);
    const WORK: Rect = Rect::new(0, 0, 3840, 2080);

    /// 標準の文字の大きさなら、寸法は DPI だけで決まる。
    #[test]
    fn scale_follows_dpi() {
        for (dpi, em) in [(96, 12), (120, 15), (144, 18), (192, 24)] {
            assert_eq!(scale(dpi, em, OUTER, WORK), (dpi, 100));
        }
        // 別の書体で字が小さめでも、寸法は縮めない。
        assert_eq!(scale(96, 11, OUTER, WORK), (96, 100));
    }

    /// 文字だけを大きくしていれば、その分だけ広げる。
    #[test]
    fn scale_grows_with_text_size() {
        assert_eq!(scale(96, 18, OUTER, WORK), (144, 100));
    }

    /// 作業領域に収まらなければ、文字ごと縮める。1366x768 の125%なら、そのまま収まる。
    #[test]
    fn scale_shrinks_to_fit_the_work_area() {
        let small = Rect::new(0, 0, 1366, 768 - 60);
        assert_eq!(scale(120, 15, OUTER, small), (120, 100));
        let (unit, percent) = scale(192, 24, OUTER, small);
        assert!(unit * 540 / 96 <= 708, "{unit}");
        assert_eq!(percent, i32::try_from(unit * 100 / 192).expect("%"));
        // 空の作業領域でも 0 で割らない。
        assert_eq!(scale(96, 0, (0, 0), Rect::default()).0, 96);
    }

    /// 揃えた辺は、どの拡大率でも揃う。
    #[test]
    fn scaled_edges_stay_aligned() {
        for dpi in [96, 120, 144, 168, 192] {
            let style = Style::new(dpi, OUTER, WORK).expect("フォント");
            let left = style.rect(Rect::new(3, 5, 101, 23));
            let right = style.rect(Rect::new(104, 5, 57, 23));
            assert_eq!(left.right(), right.x);
            assert_eq!(left.bottom(), right.bottom());
        }
    }

    /// 文字の色と地の色の明るさの比は、読みやすい 4.5:1 以上にする。
    #[test]
    fn text_colors_have_enough_contrast() {
        let light = |c: Rgb| {
            let channel = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
        };
        let contrast = |a: Rgb, b: Rgb| {
            let (a, b) = (light(a), light(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        let t = Theme::LIGHT;
        let mut pairs = vec![
            (t.text, t.back),
            (t.muted, t.back),
            (t.muted, t.card),
            (t.muted, t.quiet),
            (t.text, t.tint),
            (t.on_accent, t.accent),
            (t.accent, t.back),
            (t.error, t.card),
            (t.error, t.back),
        ];
        for tone in [Tone::Stopped, Tone::Watching, Tone::Paused, Tone::Notified] {
            let stage = t.stage_colors(tone);
            pairs.extend([(stage.ink, stage.back), (stage.muted, stage.back)]);
        }
        for (ink, ground) in pairs {
            assert!(contrast(ink, ground) >= 4.5, "{ink:?} {ground:?}");
        }
    }
}

//! GDI での描画: 二重バッファー、図形、文字、フォント。画素を読み書きできる画像([`DibSurface`])も作る。
//!
//! メインウィンドウ、範囲の選択、範囲の枠、バナーが使う。エフェクトの描画(Direct2D)とは別にしておき、
//! Direct2D を使えない環境でもバナーを出せるようにする。座標は物理ピクセルのクライアント座標。

use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Win32::Foundation::{COLORREF, E_FAIL, E_INVALIDARG, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection,
    CreateFontIndirectW, CreateSolidBrush, DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, FW_BOLD, FillRect, GdiFlush, GetDC, GetStockObject,
    GetSysColor, GetTextExtentPoint32W, HBITMAP, HDC, HFONT, HGDIOBJ, NULL_PEN, PAINTSTRUCT,
    ReleaseDC, RoundRect, SRCCOPY, SYS_COLOR_INDEX, SelectObject, SetBkMode, SetTextColor,
    TRANSPARENT,
};
use windows::Win32::UI::HiDpi::SystemParametersInfoForDpi;
use windows::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS};
use windows::core::{Error, Result};

use super::{Window, to_win_rect};
use crate::draw::Pixels;
use crate::types::{Rect, Rgb};

/// GDI の色の値(0x00BBGGRR)。
pub(super) fn colorref(color: Rgb) -> COLORREF {
    COLORREF(u32::from(color.r) | (u32::from(color.g) << 8) | (u32::from(color.b) << 16))
}

/// システム色(`COLOR_WINDOW` など)。ハイコントラストにも従う。
pub fn system_color(index: SYS_COLOR_INDEX) -> Rgb {
    // SAFETY: 値を渡すだけ。
    let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
    Rgb::new(r, g, b)
}

/// 文字の置き方。どれも1行で、上下は中央。入りきらなければ末尾を「…」にする。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// 描く先。[`paint`] が渡す。
pub struct Dc {
    hdc: HDC,
    /// 裏の画像。`hdc` はこれに描く。画面に直接描いているときは `None`。
    surface: Option<DibSurface>,
}

impl Dc {
    /// 裏の画像の画素に直接塗る(縁の滑らかな形。[`crate::draw`])。メモリが足りず、画面に直接描いている
    /// ときは、何もしない。
    pub fn shapes(&mut self, draw: impl FnOnce(&mut Pixels<'_>)) {
        let Some(surface) = &mut self.surface else {
            return;
        };
        let (width, height) = (surface.width(), surface.height());
        if let Some(mut pixels) = Pixels::new(surface.pixels(), width, height) {
            draw(&mut pixels);
        }
    }

    /// 矩形を塗る。
    pub fn fill(&self, rect: Rect, color: Rgb) {
        if rect.is_empty() {
            return;
        }
        // SAFETY: 値を渡すだけ。作ったブラシは下で消す。
        let brush = unsafe { CreateSolidBrush(colorref(color)) };
        if brush.is_invalid() {
            return;
        }
        let rect = to_win_rect(rect);
        // SAFETY: hdc は描画中の DC。rect は呼び出しの間生きている。brush はどの DC にも選択して
        // いないので、使い終わったら消せる。
        unsafe {
            FillRect(self.hdc, &rect, brush);
            let _ = DeleteObject(brush.into());
        }
    }

    /// 矩形の内側に、太さ `width` の枠を描く。
    pub fn frame(&self, rect: Rect, width: i32, color: Rgb) {
        let w = width.min(rect.w).min(rect.h).max(0);
        let inner_h = rect.h.saturating_sub(w.saturating_mul(2));
        self.fill(Rect::new(rect.x, rect.y, rect.w, w), color);
        self.fill(Rect::new(rect.x, rect.bottom() - w, rect.w, w), color);
        self.fill(Rect::new(rect.x, rect.y + w, w, inner_h), color);
        self.fill(Rect::new(rect.right() - w, rect.y + w, w, inner_h), color);
    }

    /// 角の丸い矩形を塗る。`radius` は角の半径。
    pub fn fill_rounded(&self, rect: Rect, radius: i32, color: Rgb) {
        let d = radius.saturating_mul(2);
        // 縁を描かない(NULL_PEN)と右と下が1ピクセル小さくなるので、その分を足す。
        let (right, bottom) = (rect.right() + 1, rect.bottom() + 1);
        // SAFETY: hdc は描画中の DC。作ったブラシは、選択を戻してから消す。ペンは共有のもので消さない。
        unsafe {
            let brush = CreateSolidBrush(colorref(color));
            let old_brush = SelectObject(self.hdc, brush.into());
            let old_pen = SelectObject(self.hdc, GetStockObject(NULL_PEN));
            let _ = RoundRect(self.hdc, rect.x, rect.y, right, bottom, d, d);
            SelectObject(self.hdc, old_pen);
            SelectObject(self.hdc, old_brush);
            let _ = DeleteObject(brush.into());
        }
    }

    /// 文字を1行で描く。背景は塗らない。
    pub fn text(&self, text: &str, rect: Rect, font: &Font, color: Rgb, align: Align) {
        let mut text: Vec<u16> = text.encode_utf16().collect();
        if text.is_empty() {
            return;
        }
        let align = match align {
            Align::Left => DT_LEFT,
            Align::Center => DT_CENTER,
            Align::Right => DT_RIGHT,
        };
        let format: DRAW_TEXT_FORMAT =
            align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
        let mut rect = to_win_rect(rect);
        // SAFETY: hdc は描画中の DC。font は呼び出しの間生きていて、描いた後で元に戻す。
        // text と rect は呼び出しの間生きている(DT_MODIFYSTRING は使わないので長さは変わらない)。
        unsafe {
            let previous = SelectObject(self.hdc, font.0.into());
            SetBkMode(self.hdc, TRANSPARENT);
            SetTextColor(self.hdc, colorref(color));
            DrawTextW(self.hdc, &mut text, &mut rect, format);
            SelectObject(self.hdc, previous);
        }
    }
}

/// `WM_PAINT` の処理。裏の画像に描いてから一度に写し、ちらつきを防ぐ。
///
/// `draw` にはクライアント領域の矩形を渡す。裏の画像は黒で始まるので、背景から塗ること。
/// 画像を作れなければ、画面に直接描く。
pub fn paint(window: Window, draw: impl FnOnce(&mut Dc, Rect)) {
    let mut info = PAINTSTRUCT::default();
    // SAFETY: info は書き込める PAINTSTRUCT。下の EndPaint と対にする。
    let hdc = unsafe { BeginPaint(window.hwnd(), &mut info) };
    if !hdc.is_invalid() {
        let client = window.client_rect().unwrap_or_default();
        if let Ok(surface) = DibSurface::new(Some(hdc), client.w, client.h) {
            let mut dc = Dc {
                hdc: surface.dc(),
                surface: Some(surface),
            };
            draw(&mut dc, client);
            // SAFETY: 転送元は裏の画像のメモリ DC(dc が持っている)、転送先は描画中の DC。大きさは画像と同じ。
            let _ = unsafe { BitBlt(hdc, 0, 0, client.w, client.h, Some(dc.hdc), 0, 0, SRCCOPY) };
        } else if !client.is_empty() {
            draw(&mut Dc { hdc, surface: None }, client);
        }
    }
    // SAFETY: 上の BeginPaint と対になる。
    let _ = unsafe { EndPaint(window.hwnd(), &info) };
}

/// 画素を直接読み書きできる画像(DIB セクション)と、それに描くためのメモリ DC。捨てると消す。
///
/// 画素は上から下、1画素4バイト(B, G, R, X)、1行は `幅 * 4` バイトで詰め物なし。X(4バイト目)は不定。
/// 二重バッファー([`paint`])と、画面の取り込み(capture)が使う。
pub(super) struct DibSurface {
    dc: HDC,
    bitmap: HBITMAP,
    /// bitmap を選択する前に dc に入っていたビットマップ。消す前に戻す。
    previous: HGDIOBJ,
    /// 画素の先頭。len バイトある。bitmap を消すまで有効。
    bits: *mut u8,
    len: usize,
    width: i32,
    height: i32,
}

impl DibSurface {
    /// 幅 `width`、高さ `height` の画像を作る。`screen` は、写し合う相手の DC(`None` なら画面)。
    pub(super) fn new(screen: Option<HDC>, width: i32, height: i32) -> Result<Self> {
        let len = buffer_len(width, height).ok_or_else(|| Error::from_hresult(E_INVALIDARG))?;
        // SAFETY: screen は生きている DC か None(画面)。作った DC は、下で失敗したときか Drop で消す。
        let dc = unsafe { CreateCompatibleDC(screen) };
        if dc.is_invalid() {
            return Err(Error::from_thread());
        }
        let (bitmap, bits) = create_dib(width, height).inspect_err(|_| {
            // SAFETY: 上で作った DC を消す。ほかでは使っていない。
            let _ = unsafe { DeleteDC(dc) };
        })?;
        // SAFETY: dc と bitmap は上で作ったもの。前に入っていたものは Drop で戻す。
        let previous = unsafe { SelectObject(dc, bitmap.into()) };
        Ok(Self {
            dc,
            bitmap,
            previous,
            bits,
            len,
            width,
            height,
        })
    }

    /// 画像に描くためのメモリ DC。この画像を捨てるまで使える。
    pub(super) fn dc(&self) -> HDC {
        self.dc
    }

    pub(super) fn width(&self) -> i32 {
        self.width
    }

    pub(super) fn height(&self) -> i32 {
        self.height
    }

    /// 画素。上から下、1画素4バイト。
    pub(super) fn pixels(&mut self) -> &mut [u8] {
        // SAFETY: GDI はまとめて後で描くことがあるので、先に書き終えさせる。bits は new で作った DIB の
        // 画素で、len バイトある。bitmap は self が消すまで生きていて、&mut self を借りている間は、
        // ほかから読み書きされない。
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, self.len)
        }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        // SAFETY: new で作ったもの。選択を戻してから、ビットマップ、DC の順に消す。
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// 32 ビットの DIB セクションを作り、画素の先頭と一緒に返す。画素は0(黒)で始まる。
fn create_dib(width: i32, height: i32) -> Result<(HBITMAP, *mut u8)> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // 負の高さで、上から下の並びにする。
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = null_mut();
    // SAFETY: info は初期化済みで、呼び出しの間生きている。bits は書き込めるポインター。
    // DIB_RGB_COLORS なので DC は使われない(None)。
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }?;
    if bits.is_null() {
        // SAFETY: 上で作ったビットマップを消す。どの DC にも選択していない。
        let _ = unsafe { DeleteObject(bitmap.into()) };
        return Err(Error::from_hresult(E_INVALIDARG));
    }
    Ok((bitmap, bits.cast()))
}

/// 画素のバイト数(幅 × 高さ × 4)。幅と高さが正で、i32 と usize に収まるときだけ。
fn buffer_len(width: i32, height: i32) -> Option<usize> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let len = width.checked_mul(height)?.checked_mul(4)?;
    usize::try_from(len).ok()
}

/// 文字の太さ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontWeight {
    Normal,
    Bold,
}

/// GDI のフォント。捨てると消す。
#[derive(Debug)]
pub struct Font(HFONT);

impl Font {
    /// Windows が画面の文字に使うフォント(メッセージフォント)を、`dpi` に合わせた大きさで作る。
    ///
    /// DPI が変わったら作り直して設定し直す。
    pub fn message_font(dpi: u32) -> Result<Self> {
        Self::scaled(dpi, Self::FULL, FontWeight::Normal)
    }

    /// [`Self::scaled`] の `scale` で、1倍を表す値。
    pub const FULL: i32 = 10_000;

    /// メッセージフォントの `scale` 倍([`Self::FULL`] で1倍)の大きさのフォント。
    pub fn scaled(dpi: u32, scale: i32, weight: FontWeight) -> Result<Self> {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        // SAFETY: metrics は cbSize を設定した NONCLIENTMETRICSW で、呼び出しの間生きている。
        // uiparam にはその大きさを渡す。
        unsafe {
            SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS.0,
                metrics.cbSize,
                Some((&raw mut metrics).cast::<c_void>()),
                0,
                dpi,
            )
        }?;
        let mut font = metrics.lfMessageFont;
        // 途中で丸めると1画素小さくなることがあるので、掛けてから1回だけ丸める。
        let height = i64::from(font.lfHeight) * i64::from(scale);
        let half = i64::from(Self::FULL / 2) * height.signum();
        font.lfHeight =
            i32::try_from((height + half) / i64::from(Self::FULL)).unwrap_or(font.lfHeight);
        if weight == FontWeight::Bold {
            font.lfWeight = FW_BOLD.0 as i32;
        }
        // SAFETY: font は OS が埋めた LOGFONTW の大きさと太さだけを変えたもの。
        let handle = unsafe { CreateFontIndirectW(&font) };
        if handle.is_invalid() {
            // CreateFontIndirectW は最後のエラーを設定しない。
            return Err(Error::from_hresult(E_FAIL));
        }
        Ok(Self(handle))
    }

    /// GDI のハンドルの値(WM_SETFONT に渡す)。
    pub(super) fn handle_value(&self) -> usize {
        self.0.0.addr()
    }

    /// 文字を1行で描いたときの幅と高さ(ピクセル)。測れなければ 0。
    pub fn measure(&self, text: &str) -> (i32, i32) {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        // SAFETY: 画面の DC を借り、フォントの選択を戻してから返す。text と size は呼び出しの間生きている。
        unsafe {
            let hdc = GetDC(None);
            if hdc.is_invalid() {
                return (0, 0);
            }
            let previous = SelectObject(hdc, self.0.into());
            let _ = GetTextExtentPoint32W(hdc, &text, &mut size);
            SelectObject(hdc, previous);
            ReleaseDC(None, hdc);
        }
        (size.cx, size.cy)
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: self.0 は CreateFontIndirectW が返したフォントで、ここでだけ消す。
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 画素のバイト数は、幅か高さが 0 以下のときと、桁があふれるときは求めない。
    #[test]
    fn buffer_len_rejects_empty_and_overflow() {
        assert_eq!(buffer_len(200, 100), Some(80_000));
        assert_eq!(buffer_len(0, 100), None);
        assert_eq!(buffer_len(100, -1), None);
        assert_eq!(buffer_len(i32::MAX, 2), None);
        assert_eq!(buffer_len(40_000, 20_000), None);
    }

    /// 色の並びは 0x00BBGGRR。
    #[test]
    fn colorref_is_bgr() {
        assert_eq!(colorref(Rgb::new(0x11, 0x22, 0x33)).0, 0x0033_2211);
    }

    /// 長い文字ほど幅が広く、大きいフォントほど高い。
    #[test]
    fn measure_grows_with_text_and_size() {
        let small = Font::message_font(96).expect("フォント");
        let large = Font::scaled(96, 2 * Font::FULL, FontWeight::Bold).expect("フォント");
        let (short, height) = small.measure("監視");
        let (long, _) = small.measure("監視を開始");
        assert!(short > 0 && long > short);
        assert!(large.measure("監視").1 > height);
        assert_eq!(small.measure("").0, 0);
    }
}

//! 作業中の画面に重ねて出すウィンドウ(バナー、範囲の枠、範囲の選択)の、クラスと見た目。
//!
//! エフェクトを描くオーバーレイは effect_overlay にある。

use std::sync::LazyLock;

use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, PAINTSTRUCT,
};
use windows::core::Result;

use super::gdi::colorref;
use super::{Window, WindowClass};
use crate::types::Rgb;

/// 重ねて出すウィンドウのクラス。背景は塗らない(ウィンドウの側が全面を描く)。
///
/// 同じ名前は1回しか登録できず、ウィンドウは何度も作り直すので、登録した結果を覚えておく。
pub fn popup_class() -> Result<WindowClass> {
    static CLASS: LazyLock<Result<WindowClass>> =
        LazyLock::new(|| WindowClass::register("Monitoaster.Popup"));
    CLASS.clone()
}

/// `WM_PAINT` の処理。描き直す部分だけを1色で塗る。
///
/// 範囲の選択で、画面いっぱいのウィンドウを描くのに使う。[`super::paint`] は、ウィンドウと同じ大きさの
/// ビットマップを毎回作るので、ドラッグ中に何度も呼ぶには重い。
pub fn paint_solid(window: Window, color: Rgb) {
    let mut info = PAINTSTRUCT::default();
    // SAFETY: info は書き込める PAINTSTRUCT で、BeginPaint と EndPaint は対になっている。ブラシは
    // どの DC にも選択していないので、塗り終えたら消せる。
    unsafe {
        let hdc = BeginPaint(window.hwnd(), &mut info);
        if !hdc.is_invalid() {
            let brush = CreateSolidBrush(colorref(color));
            FillRect(hdc, &info.rcPaint, brush);
            let _ = DeleteObject(brush.into());
        }
        let _ = EndPaint(window.hwnd(), &info);
    }
}

/// ウィンドウの角を丸くし、影を付けるよう DWM に頼む。Windows 10 では効かず、四角いまま。
pub fn round_corners(window: Window) {
    let preference = DWMWCP_ROUND;
    // SAFETY: preference は呼び出しの間生きていて、大きさも渡している。
    let _ = unsafe {
        DwmSetWindowAttribute(
            window.hwnd(),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const preference).cast(),
            size_of_val(&preference) as u32,
        )
    };
}

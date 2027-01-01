//! メインウィンドウのタイトルバーと、タスクバーのボタンの見た目。

use windows::Win32::Foundation::{COLORREF, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    FLASHW_STOP, FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FLASHWINFO_FLAGS, FlashWindowEx,
    ICON_BIG, ICON_SMALL, SendMessageW, WM_SETICON,
};

use super::gdi::colorref;
use super::{Icon, Window};
use crate::types::Rgb;

/// 通知のときに、タスクバーのボタンを光らせる回数(見た目で決めた)。光り終わっても、前面に来るまで色は残る。
const FLASH_COUNT: u32 = 3;

/// タイトルバーの背景と文字の色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptionColors {
    pub back: Rgb,
    pub text: Rgb,
}

/// タイトルバーの色を変える。`None` なら OS の色に戻す。Windows 10 では効かず、色は変わらない。
pub fn set_caption_colors(window: Window, colors: Option<CaptionColors>) {
    /// OS の色に戻す値(dwmapi.h の DWMWA_COLOR_DEFAULT)。
    const DEFAULT: COLORREF = COLORREF(0xFFFF_FFFF);
    let (back, text) = colors.map_or((DEFAULT, DEFAULT), |colors| {
        (colorref(colors.back), colorref(colors.text))
    });
    for (attribute, color) in [(DWMWA_CAPTION_COLOR, back), (DWMWA_TEXT_COLOR, text)] {
        // SAFETY: color は呼び出しの間生きていて、大きさも渡している。
        let _ = unsafe {
            DwmSetWindowAttribute(
                window.hwnd(),
                attribute,
                (&raw const color).cast(),
                size_of_val(&color) as u32,
            )
        };
    }
}

/// タスクバーのボタンを光らせ、前面に来るまで色を付けておく。前面にあれば何も起きない。
pub fn flash_taskbar(window: Window) {
    flash(window, FLASHW_TRAY | FLASHW_TIMERNOFG, FLASH_COUNT);
}

/// [`flash_taskbar`] をやめ、元の色に戻す。
pub fn stop_flashing_taskbar(window: Window) {
    flash(window, FLASHW_STOP, 0);
}

fn flash(window: Window, flags: FLASHWINFO_FLAGS, count: u32) {
    let info = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd: window.hwnd(),
        dwFlags: flags,
        uCount: count,
        // 光る間隔は、OS の既定(カーソルの点滅と同じ)にする。
        dwTimeout: 0,
    };
    // SAFETY: info は cbSize を設定した FLASHWINFO で、呼び出しの間生きている。
    let _ = unsafe { FlashWindowEx(&info) };
}

/// タイトルバーの左端と、タスクバーのアイコンを変える。`window` がある間、アイコンを生かしておくこと。
pub fn set_window_icons(window: Window, small: &Icon, large: &Icon) {
    for (kind, icon) in [(ICON_SMALL, small), (ICON_BIG, large)] {
        // SAFETY: WM_SETICON の引数は種類とアイコンのハンドルで、ポインターとしては読まれない。
        unsafe {
            SendMessageW(
                window.hwnd(),
                WM_SETICON,
                Some(WPARAM(kind as usize)),
                Some(LPARAM(icon.handle().0.addr() as isize)),
            )
        };
    }
}

//! モニターの一覧と DPI(拡大率)。
//!
//! オーバーレイをモニターごとに作るときや、ウィンドウの置き場所を決めるときに使う。座標は物理ピクセル
//! (Per-Monitor V2)。

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromRect,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

use super::{from_win_rect, to_win_rect};
use crate::types::{MonitorInfo, Rect};

/// 基準の DPI(拡大率100%)。
pub const BASE_DPI: u32 = 96;

/// 96 DPI 基準の長さを `dpi` に合わせて拡大縮小する。
///
/// 端数は四捨五入する(0.5 は 0 から遠い方へ。Win32 の MulDiv と同じ)。i32 に収まらなければ
/// 端の値にする。
pub fn scale_for_dpi(value: i32, dpi: u32) -> i32 {
    let base = i64::from(BASE_DPI);
    let product = i64::from(value) * i64::from(dpi);
    let half = base / 2;
    let rounded = if product >= 0 {
        (product + half) / base
    } else {
        (product - half) / base
    };
    i32::try_from(rounded).unwrap_or(if rounded < 0 { i32::MIN } else { i32::MAX })
}

/// つながっているモニターの一覧。順番は OS が返した順。調べられなければ空。
pub fn monitors() -> Vec<MonitorInfo> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: コールバックには handles を指すポインターを渡し、呼び出しの間 handles は生きている。
    // EnumDisplayMonitors は同期で列挙し、戻った後はコールバックを呼ばない。
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM((&raw mut handles) as isize),
        )
    };
    if !ok.as_bool() {
        return Vec::new();
    }
    let mut list = Vec::with_capacity(handles.len());
    for handle in handles {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: info は cbSize を設定した MONITORINFO で、呼び出しの間生きている。
        // 列挙の後で外されたモニターなら失敗するだけ。
        if unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
            list.push(MonitorInfo {
                rect: from_win_rect(info.rcMonitor),
                work: from_win_rect(info.rcWork),
                primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
                dpi: monitor_dpi(handle),
            });
        }
    }
    list
}

/// つながっているモニターの矩形。
pub fn screens() -> Vec<Rect> {
    monitors().iter().map(|monitor| monitor.rect).collect()
}

/// モニターの DPI。取れなければ拡大率100%とみなす。
fn monitor_dpi(monitor: HMONITOR) -> u32 {
    let (mut x, mut y) = (0u32, 0u32);
    // SAFETY: x と y は書き込める u32 で、呼び出しの間生きている。無効なハンドルなら失敗するだけ。
    match unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) } {
        Ok(()) if x > 0 => x,
        _ => BASE_DPI,
    }
}

/// 矩形のいちばん広い部分があるモニターの DPI。どこにもかかっていなければ、近いモニターのもの。
pub(super) fn dpi_near(rect: Rect) -> u32 {
    let rect = to_win_rect(rect);
    // SAFETY: rect は読まれるだけで、呼び出しの間生きている。
    monitor_dpi(unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) })
}

/// EnumDisplayMonitors のコールバック。モニターのハンドルを集める。
///
/// # Safety
///
/// `data` は `Vec<HMONITOR>` を指し、列挙の間ほかから使われないこと。
unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: monitors() が渡した、生きている Vec<HMONITOR> へのポインター。
    let handles = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
    handles.push(monitor);
    true.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 96 DPI 基準の長さを、MulDiv と同じ四捨五入で拡大縮小する(i32 に収まらなければ端の値)。
    #[test]
    fn scale_for_dpi_rounds_like_muldiv() {
        assert_eq!(scale_for_dpi(640, 96), 640);
        assert_eq!(scale_for_dpi(640, 144), 960);
        assert_eq!(scale_for_dpi(400, 120), 500);
        // 1 × 144 / 96 = 1.5 → 2、-1.5 → -2(0 から遠い方へ)
        assert_eq!(scale_for_dpi(1, 144), 2);
        assert_eq!(scale_for_dpi(-1, 144), -2);
        // 1 × 120 / 96 = 1.25 → 1
        assert_eq!(scale_for_dpi(1, 120), 1);
        assert_eq!(scale_for_dpi(i32::MAX, 192), i32::MAX);
        assert_eq!(scale_for_dpi(i32::MIN, 192), i32::MIN);
    }

    /// 一覧を取れて、主モニターは多くても1台。どのモニターも幅と高さがある。
    /// 仮想マシンでは画面がないこともあるので、台数は問わない。
    #[test]
    fn lists_monitors_with_at_most_one_primary() {
        let list = monitors();
        assert!(list.iter().filter(|m| m.primary).count() <= 1);
        for monitor in &list {
            assert!(!monitor.rect.is_empty());
            assert!(monitor.dpi > 0);
        }
    }
}

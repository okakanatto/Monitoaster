//! Win32 と COM の安全なラッパー。このアプリで unsafe を書けるのは、このモジュールの中だけ。
//!
//! - 公開する関数と型はすべて安全(unsafe でない)にする。前提が崩れたときも、OS が失敗を返す
//!   だけで済む形にする。
//! - unsafe ブロックには、その前提を `// SAFETY:` コメントで書く(lint で強制)。
//! - 薄く保つ。判定や計算などのロジックは、OS に依存しないモジュールに置く。
//!
//! エラーは windows クレートの [`Error`](HRESULT を持つ)で返す。
//!
//! # どのファイルが何を受け持つか
//!
//! | ファイル | 受け持つもの | 主に呼ぶ API |
//! |---|---|---|
//! | window | ウィンドウの作成と操作、届いたメッセージの型(message)、メッセージループ(message_loop) | CreateWindowExW、SetWindowPos、GetMessageW、DragQueryFileW |
//! | controls | メインウィンドウの部品と、部品に届くメッセージを先に見る仕組み(hook) | SendMessageW、SetWindowLongPtrW |
//! | menu | トレイのメニューと、部品のすぐ下に開く一覧 | TrackPopupMenuEx |
//! | input | マウス、カーソル、キーの今の状態 | GetCursorPos、SetCursor、GetKeyState |
//! | title_bar | メインウィンドウのタイトルバーと、タスクバーのボタン | DwmSetWindowAttribute、FlashWindowEx |
//! | popup | 重ねて出すウィンドウ(バナー、範囲の枠、範囲の選択)のクラスと見た目 | DwmSetWindowAttribute |
//! | tray | トレイのアイコンと Windows の通知、アイコンの絵 | Shell_NotifyIconW、CreateIconIndirect |
//! | gdi | ウィンドウの中の描画と、画素を読み書きできる画像 | BeginPaint、DrawTextW、CreateDIBSection |
//! | graphics、canvas | エフェクトの描画。デバイスと描画面(graphics)、図形と文字(canvas) | Direct3D 11、DirectComposition、Direct2D、DirectWrite |
//! | effect_overlay | エフェクトを描くウィンドウの設定 | SetPropW、SetWindowPos |
//! | capture | 画面の取り込み | GetDC、BitBlt |
//! | target_window | 監視するウィンドウと、その上に重なっているもの。ほかのアプリのウィンドウから読む関数は inspect だけに置く | WindowFromPoint、GetWindow、DwmGetWindowAttribute |
//! | monitor | モニターの一覧と DPI | EnumDisplayMonitors、GetDpiForMonitor |
//! | system | ホットキー、画面ロック、時刻など、OS の状態と通知 | RegisterHotKey、SHQueryUserNotificationState |
//! | instance | 多重起動の検出と、動いている方とのやり取り | CreateMutexW、SendMessageTimeoutW |
//! | sound | 音の再生 | PlaySoundW |
//! | testing | 単体試験だけで使う道具 | |

#![allow(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

mod canvas;
mod capture;
mod controls;
mod effect_overlay;
mod gdi;
mod graphics;
mod input;
mod instance;
mod menu;
mod monitor;
mod popup;
mod sound;
mod system;
mod target_window;
#[cfg(test)]
mod testing;
mod title_bar;
mod tray;
mod window;

use windows::Win32::Foundation::RECT;
use windows::Win32::System::ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerSetFlags};
use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};

use crate::types::Rect;

pub use canvas::Canvas;
pub use capture::ScreenCapture;
pub use controls::{
    CommonControl, Control, ControlClass, DoubleClick, KeyHook, Keys, Look, SliderPlaces,
    WM_SWITCH_TAB, control_color, create_common_control, create_control, hide_focus_until_keyboard,
    init_common_controls,
};
pub use effect_overlay::{end_full_screen_exemption, exempt_from_full_screen, place_behind};
pub use gdi::{Align, Dc, Font, FontWeight, paint, system_color};
pub use graphics::{CompositionSurface, GraphicsDevice, Pacing};
pub use input::{
    cursor_pos, discard_press, double_click_ms, hide_cursor, is_shift_down, notify_mouse_leave,
    release_mouse, set_cross_cursor, set_hand_cursor,
};
pub use instance::{
    Instance, InstanceLock, Reply, accept_requests_from_lower_privilege, acquire_instance,
    request_show, show_request_message, version,
};
pub use menu::{MenuItem, show_dropdown, show_menu};
pub use monitor::{BASE_DPI, monitors, scale_for_dpi, screens};
pub use popup::{paint_solid, popup_class, round_corners};
pub use sound::MemorySound;
pub use system::{
    is_high_contrast, is_own_desktop_active, is_presenting_or_full_screen, is_remote_drive,
    last_input, local_time, register_escape, register_hotkey, register_session_notification,
    taskbar_created_message, unregister_hotkey, unregister_session_notification,
};
pub use target_window::{TargetWindow, app_windows, own_covers, working_window};
#[cfg(test)]
pub(crate) use testing::{
    assert_no_leak, draw_offscreen, play_other_app, send_for_test, text_picture,
};
pub use title_bar::{
    CaptionColors, flash_taskbar, set_caption_colors, set_window_icons, stop_flashing_taskbar,
};
pub use tray::{Icon, IconSizes, TrayAction, TrayIcon, icon_sizes, tray_action};
pub use window::{
    Command, Message, PostTarget, Window, WindowClass, WindowId, WindowSpec, adjust_window_rect,
    create_window, foreground_window, is_minimized, post_quit, pump_pending, redraw_all,
    run_message_loop,
};
pub use windows::core::{Error, Result};

/// 動的に読み込む DLL の検索先を System32 に限る。起動直後、ほかの処理より先に呼ぶ。
///
/// exe と同じフォルダーに置かれた偽の DLL を読み込まないため。静的にインポートする DLL は起動前に
/// 読み込まれ、この設定が効かないので、リンクのときに同じように限る(build.rs)。
pub fn restrict_dll_search() -> Result<()> {
    // SAFETY: 定数のフラグを渡すだけで、ポインターを渡さない。
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) }
}

/// 異常終了したときの Windows のエラー報告に、ヒープの中身を含めない。起動直後に呼ぶ。
///
/// 取り込んだ画面はヒープにあるので、含めると画面の内容がファイルに残り、利用者の設定によっては
/// Microsoft に送られる。報告そのもの(落ちた場所など)は、OS の設定に任せる。
pub fn exclude_heap_from_error_reports() -> Result<()> {
    // SAFETY: 定数のフラグを渡すだけで、ポインターを渡さない。
    unsafe { WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP) }
}

/// Win32 に渡す、NUL 終端の UTF-16 文字列に変換する。
///
/// 途中に NUL があれば、Win32 はそこまでを文字列とみなす(メモリの安全には影響しない)。
fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Win32 から受け取った UTF-16 を文字列に変換する。
///
/// 最初の NUL の手前までを使う(NUL がなければ全体)。不正なサロゲートは U+FFFD に置き換える。
fn from_wide(wide: &[u16]) -> String {
    let len = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..len])
}

/// Win32 の RECT に変換する。
fn to_win_rect(rect: Rect) -> RECT {
    RECT {
        left: rect.x,
        top: rect.y,
        right: rect.right(),
        bottom: rect.bottom(),
    }
}

/// Win32 の RECT から変換する。
fn from_win_rect(rect: RECT) -> Rect {
    Rect {
        x: rect.left,
        y: rect.top,
        w: rect.right.saturating_sub(rect.left),
        h: rect.bottom.saturating_sub(rect.top),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 日本語の文字列は、UTF-16 との往復で変わらない(NUL で終わる)。
    #[test]
    fn wide_round_trip_keeps_japanese() {
        let wide = to_wide("監視を開始");
        assert_eq!(wide.last(), Some(&0));
        assert_eq!(from_wide(&wide), "監視を開始");
    }

    /// 最初の NUL の手前までを文字列にする(NUL がなければ全体)。
    #[test]
    fn from_wide_stops_at_first_nul() {
        let wide = [0x41, 0x42, 0, 0x43];
        assert_eq!(from_wide(&wide), "AB");
        assert_eq!(from_wide(&[0x41, 0x42]), "AB");
    }

    /// 検索先の限定が通る(Windows 10 以降は必ずある API)。
    #[test]
    fn restrict_dll_search_succeeds() {
        assert!(restrict_dll_search().is_ok());
    }
}

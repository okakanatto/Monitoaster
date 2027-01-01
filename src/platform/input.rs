//! マウスとカーソル、キーボードの今の状態。ui の各ウィンドウと controls が使う。
//!
//! キーとボタンは、このアプリのウィンドウに届いたものだけを見る。ほかのアプリへの入力は読まない。

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetKeyState, ReleaseCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VIRTUAL_KEY, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, IDC_CROSS, IDC_HAND, LoadCursorW, MSG, PM_REMOVE, PeekMessageW, SetCursor,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
};
use windows::core::PCWSTR;

use super::Window;
use crate::types::Point;

/// ダブルクリックの時間を読めないときの値(ミリ秒)。Windows の既定値。
const DEFAULT_DOUBLE_CLICK_MS: u32 = 500;

/// カーソルの位置(画面座標)。取れなければ原点。
pub fn cursor_pos() -> Point {
    let mut point = POINT::default();
    // SAFETY: point は書き込める POINT で、呼び出しの間生きている。
    let _ = unsafe { GetCursorPos(&mut point) };
    Point {
        x: point.x,
        y: point.y,
    }
}

/// カーソルを、押せることを示す手の形にする。`WM_SETCURSOR` の処理の中で呼ぶ。
pub fn set_hand_cursor() {
    set_system_cursor(IDC_HAND);
}

/// カーソルを十字にする(範囲の選択、色を拾うとき)。`WM_SETCURSOR` の処理の中で呼び、`Some(1)` を返す。
pub fn set_cross_cursor() {
    set_system_cursor(IDC_CROSS);
}

/// `id` は、システム定義のカーソルの番号(`IDC_HAND` など)。
fn set_system_cursor(id: PCWSTR) {
    // SAFETY: id はシステム定義のカーソルの番号で、ポインターとしては読まれない。共有のカーソルなので
    // 解放しない。
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, id) {
            SetCursor(Some(cursor));
        }
    }
}

/// カーソルを消す。次に [`set_cross_cursor`] などで形を決めるまで見えない。
pub fn hide_cursor() {
    // SAFETY: None を渡すとカーソルを消す。戻り値は前のカーソルで、共有なので解放しない。
    unsafe { SetCursor(None) };
}

/// カーソルがウィンドウから出たら `WM_MOUSELEAVE` を1回届けるよう頼む。
pub fn notify_mouse_leave(window: Window) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: window.hwnd(),
        dwHoverTime: 0,
    };
    // SAFETY: track は cbSize を設定した TRACKMOUSEEVENT で、呼び出しの間生きている。
    let _ = unsafe { TrackMouseEvent(&mut track) };
}

/// マウスの捕捉をやめる([`Window::capture_mouse`] と対)。
pub fn release_mouse() {
    // SAFETY: 引数なし。捕捉していなければ何も起きない。
    let _ = unsafe { ReleaseCapture() };
}

/// 届いているが、まだ処理していない、左ボタンのメッセージ(押した、離した、ダブルクリック)を捨てる。
///
/// [`super::show_dropdown`] の一覧は、外を押すと閉じ、そのクリックは下の部品にも届く。一覧を開いた部品を
/// もう一度押して閉じたときに捨てないと、また開いてしまう。
pub fn discard_press() {
    let mut msg = MSG::default();
    let (first, last) = (WM_LBUTTONDOWN, WM_LBUTTONDBLCLK);
    // SAFETY: msg は書き込める MSG で、呼び出しの間生きている。自分のスレッドに届いたものだけを取り出す。
    while unsafe { PeekMessageW(&mut msg, None, first, last, PM_REMOVE) }.as_bool() {}
}

/// ダブルクリックの2回目とみなす、1回目からの時間(ミリ秒)。Windows の設定に従う。
pub fn double_click_ms() -> u32 {
    // SAFETY: 引数なし。
    match unsafe { GetDoubleClickTime() } {
        0 => DEFAULT_DOUBLE_CLICK_MS,
        ms => ms,
    }
}

/// 処理中のキーのメッセージが届いた時点で、Shift が押されていたか。
pub fn is_shift_down() -> bool {
    is_key_down(VK_SHIFT)
}

/// 今のメッセージが届いた時点で、キーが押されていたか。
pub(super) fn is_key_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: 値を渡すだけ。最上位のビット(符号)が、押されていることを示す。
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

//! エフェクトを描くオーバーレイ(モニターを覆うウィンドウ)の設定。render が使う。

use std::ptr::without_provenance_mut;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::UI::WindowsAndMessaging::{
    RemovePropW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SetPropW, SetWindowPos,
};
use windows::core::{PCWSTR, w};

use super::{Window, WindowId};

/// 画面いっぱいのウィンドウに付けると、シェルが全画面のアプリとみなさなくなるプロパティの名前
/// (ITaskbarList2::MarkFullscreenWindow の文書にある)。
const NON_RUDE: PCWSTR = w!("NonRudeHWND");

/// 画面いっぱいに広がる `window` を、シェルに全画面のアプリとして扱わせない。
///
/// 扱われると、エフェクトの間、タスクバーが後ろに回り、Windows の通知が抑えられる。全画面表示中は
/// 音とエフェクトを控える設定も、自分のエフェクトで働いてしまう。ウィンドウを破棄する前に
/// [`end_full_screen_exemption`] を呼ぶこと。
pub fn exempt_from_full_screen(window: Window) {
    let mark = HANDLE(without_provenance_mut(1));
    // 付けられなくても、エフェクトは出せる。
    // SAFETY: 名前は NUL 終端の定数。値は印になるだけで、ハンドルやポインターとしては使われない。
    let _ = unsafe { SetPropW(window.hwnd(), NON_RUDE, Some(mark)) };
}

/// [`exempt_from_full_screen`] の印を外す。付けたプロパティは、ウィンドウの破棄までに外す決まり。
pub fn end_full_screen_exemption(window: Window) {
    // SAFETY: 名前は NUL 終端の定数。返るのは印の値で、解放するものはない。
    let _ = unsafe { RemovePropW(window.hwnd(), NON_RUDE) };
}

/// `window` を、重なり順で `front` のすぐ後ろに置く。`front` がもうなければ、何もしない。
pub fn place_behind(window: Window, front: WindowId) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    // SAFETY: ハンドルと値を渡すだけ。front は重なり順の目印になるだけで、変わらない。
    let _ = unsafe { SetWindowPos(window.hwnd(), Some(front.hwnd()), 0, 0, 0, 0, flags) };
}

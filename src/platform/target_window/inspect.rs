//! ウィンドウの様子を読む関数。ほかのアプリのウィンドウから読むものは、ここに全部ある。
//!
//! 読むのは、位置、重なり順、所有関係、スタイル、状態だけ。タイトルや中身は読まず、メッセージも送らない。
//! どれもハンドルと値を渡すだけの API で、どのスレッドから呼んでもよい。もうないウィンドウなら、失敗の値
//! (偽、0、空の矩形など)が返る。

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GA_ROOTOWNER, GET_ANCESTOR_FLAGS, GET_WINDOW_CMD, GW_HWNDNEXT, GW_HWNDPREV, GW_OWNER,
    GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetShellWindow, GetTopWindow, GetWindow,
    GetWindowDisplayAffinity, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, WDA_EXCLUDEFROMCAPTURE, WINDOW_LONG_PTR_INDEX, WindowFromPoint,
};

use crate::platform::from_win_rect;
use crate::types::{Point, Rect};

/// 重なり順や持ち主をたどる回数の上限。たどる途中でウィンドウが動くと、同じ所を回り続けることがある。
/// トップレベルのウィンドウは、見えないものを含めてもふつうは数百なので、途中で切れない。
const MAX_STEPS: usize = 1_000;

// ---- 1つのウィンドウの様子 ---------------------------------------------------------------

pub(super) fn exists(hwnd: HWND) -> bool {
    // SAFETY: ハンドルを渡すだけの、読むだけの API。
    unsafe { IsWindow(Some(hwnd)) }.as_bool()
}

/// 非表示でないか。最小化されていても、ほかのウィンドウに隠れていても真。
pub(super) fn is_visible(hwnd: HWND) -> bool {
    // SAFETY: ハンドルを渡すだけの、読むだけの API。
    unsafe { IsWindowVisible(hwnd) }.as_bool()
}

pub(super) fn is_minimized(hwnd: HWND) -> bool {
    // SAFETY: ハンドルを渡すだけの、読むだけの API。
    unsafe { IsIconic(hwnd) }.as_bool()
}

/// 別の仮想デスクトップにあるなど、DWM が見えなくしているか。
pub(super) fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: cloaked は書き込める u32 で、大きさを渡している。読むだけの API。
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    ok.is_ok() && cloaked != 0
}

/// ウィンドウの矩形(画面座標)。見えないサイズ変更の枠を含む。
pub(super) fn window_rect(hwnd: HWND) -> Rect {
    let mut rect = RECT::default();
    // SAFETY: rect は書き込める RECT で、呼び出しの間生きている。読むだけの API。
    match unsafe { GetWindowRect(hwnd, &mut rect) } {
        Ok(()) => from_win_rect(rect),
        Err(_) => Rect::default(),
    }
}

/// 見えている範囲(画面座標)。見えないサイズ変更の枠を除く。取れなければ、ウィンドウの矩形。
pub(super) fn visible_rect(hwnd: HWND) -> Rect {
    let mut rect = RECT::default();
    // SAFETY: rect は書き込める RECT で、大きさを渡している。読むだけの API。
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if ok.is_ok() {
        from_win_rect(rect)
    } else {
        window_rect(hwnd)
    }
}

/// クライアント領域の上端(画面座標)。
pub(super) fn client_top(hwnd: HWND) -> i32 {
    let mut client = POINT::default();
    // SAFETY: client は書き込める POINT で、呼び出しの間生きている。読むだけの API。
    let _ = unsafe { ClientToScreen(hwnd, &mut client) };
    client.y
}

/// ウィンドウの DPI。もうないウィンドウなら 0。
pub(super) fn dpi(hwnd: HWND) -> u32 {
    // SAFETY: ハンドルを渡すだけの、読むだけの API。
    unsafe { GetDpiForWindow(hwnd) }
}

/// スタイル(`WS_DISABLED` など)。
pub(super) fn style(hwnd: HWND) -> u32 {
    long(hwnd, GWL_STYLE)
}

/// 拡張スタイル(`WS_EX_TRANSPARENT` など)。
pub(super) fn ex_style(hwnd: HWND) -> u32 {
    long(hwnd, GWL_EXSTYLE)
}

fn long(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX) -> u32 {
    // SAFETY: ハンドルと値を渡すだけの、読むだけの API。
    unsafe { GetWindowLongPtrW(hwnd, index) as u32 }
}

// ---- だれのウィンドウか ------------------------------------------------------------------

/// ウィンドウを作ったスレッドの番号。もうないウィンドウなら 0。
pub(super) fn owner_thread(hwnd: HWND) -> u32 {
    // SAFETY: ハンドルを渡すだけ。プロセスの番号は受け取らない(None)。
    unsafe { GetWindowThreadProcessId(hwnd, None) }
}

/// このアプリのウィンドウか。
pub(super) fn is_own(hwnd: HWND) -> bool {
    // 単体試験では、自分で出したウィンドウを、ほかのアプリのものの代わりに使う。
    #[cfg(test)]
    if crate::platform::testing::plays_other_app(hwnd) {
        return false;
    }
    let mut process = 0u32;
    // SAFETY: process は書き込める u32 で、呼び出しの間生きている。
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        process == GetCurrentProcessId()
    }
}

/// 自分のウィンドウで、画面の取り込みに写らない設定(WDA_EXCLUDEFROMCAPTURE)か。
pub(super) fn is_own_and_uncaptured(hwnd: HWND) -> bool {
    if !is_own(hwnd) {
        return false;
    }
    let mut affinity = 0u32;
    // SAFETY: affinity は書き込める u32 で、呼び出しの間生きている。
    let ok = unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) };
    ok.is_ok() && affinity == WDA_EXCLUDEFROMCAPTURE.0
}

/// いちばん元の持ち主。ダイアログなら、それを出したアプリの本体。
pub(super) fn root_owner(hwnd: HWND) -> HWND {
    ancestor(hwnd, GA_ROOTOWNER)
}

fn ancestor(hwnd: HWND, flags: GET_ANCESTOR_FLAGS) -> HWND {
    // SAFETY: ハンドルと値を渡すだけの、読むだけの API。
    unsafe { GetAncestor(hwnd, flags) }
}

// ---- ウィンドウを探す --------------------------------------------------------------------

/// 点にあるトップレベルのウィンドウ。クリックを素通しするウィンドウは飛ばされる。
pub(super) fn root_at(point: Point) -> Option<HWND> {
    let point = POINT {
        x: point.x,
        y: point.y,
    };
    // SAFETY: 値を渡すだけの、読むだけの API。
    let hwnd = unsafe { WindowFromPoint(point) };
    if hwnd.is_invalid() {
        return None;
    }
    let root = ancestor(hwnd, GA_ROOT);
    (!root.is_invalid()).then_some(root)
}

/// デスクトップのウィンドウ。なければ無効なハンドル。
pub(super) fn desktop() -> HWND {
    // SAFETY: 引数なし。
    unsafe { GetShellWindow() }
}

/// すべてのトップレベルのウィンドウ。手前から順に。
pub(super) fn from_top() -> impl Iterator<Item = HWND> {
    // SAFETY: 引数なし。いちばん上のウィンドウを返すだけの、読むだけの API。
    let top = unsafe { GetTopWindow(None) }.ok();
    top.into_iter()
        .flat_map(|top| std::iter::once(top).chain(below(top)))
}

/// 重なり順で `hwnd` より上にあるウィンドウ(すぐ上から順に)。
pub(super) fn above(hwnd: HWND) -> impl Iterator<Item = HWND> {
    walk(hwnd, GW_HWNDPREV)
}

/// 重なり順で `hwnd` より下にあるウィンドウ(すぐ下から順に)。
pub(super) fn below(hwnd: HWND) -> impl Iterator<Item = HWND> {
    walk(hwnd, GW_HWNDNEXT)
}

/// `hwnd` の持ち主、その持ち主、と順に。
pub(super) fn owners(hwnd: HWND) -> impl Iterator<Item = HWND> {
    walk(hwnd, GW_OWNER)
}

/// `hwnd` の次から、`direction` の向きにたどる。
fn walk(hwnd: HWND, direction: GET_WINDOW_CMD) -> impl Iterator<Item = HWND> {
    // SAFETY: ハンドルと値を渡すだけの、読むだけの API。端まで来たら失敗する。
    let next = move |hwnd: &HWND| unsafe { GetWindow(*hwnd, direction) }.ok();
    std::iter::successors(next(&hwnd), next).take(MAX_STEPS)
}

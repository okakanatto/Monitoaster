//! メッセージループと、そこに割り込む合図。UI スレッド(app)とエフェクトのスレッド(render)が回す。

use std::ptr::without_provenance_mut;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_RETURN, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::{
    DLGC_HASSETSEL, DispatchMessageW, GetMessageW, IsDialogMessageW, MSG, PM_REMOVE, PeekMessageW,
    PostMessageW, PostQuitMessage, SendMessageW, TranslateMessage, WM_DPICHANGED, WM_GETDLGCODE,
    WM_KEYDOWN, WM_QUIT,
};

use super::Window;

/// メッセージループを回す。`WM_QUIT` が来たら、[`post_quit`] に渡した終了コードを返す。
///
/// `dialog` には、キーボードで操作するコントロールを並べたウィンドウを渡す。Tab、矢印、Enter、Esc を OS が
/// 扱う(IsDialogMessage)。Enter は `WM_COMMAND` の IDOK(1)、Esc は IDCANCEL(2)として、そのウィンドウに
/// 届く。
/// メッセージを取れなかったときは -1 を返す。
pub fn run_message_loop(dialog: Option<Window>) -> i32 {
    let mut msg = MSG::default();
    loop {
        // SAFETY: msg は書き込める MSG で、呼び出しの間生きている。
        let status = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        match status.0 {
            0 => return msg.wParam.0 as i32,
            -1 => return -1,
            _ => dispatch(&msg, dialog),
        }
    }
}

/// 届いているメッセージをすべて処理する。待たない。WM_QUIT が来ていたら偽。
///
/// エフェクトのスレッドのように、コマごとに描くループで使う。
pub fn pump_pending() -> bool {
    let mut msg = MSG::default();
    // SAFETY: msg は書き込める MSG で、呼び出しの間生きている。
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        if msg.message == WM_QUIT {
            return false;
        }
        dispatch(&msg, None);
    }
    true
}

fn dispatch(msg: &MSG, dialog: Option<Window>) {
    if msg.message == WM_DPICHANGED {
        // 本物は OS から直接送られ、ここには来ない。ここに来るのは、ほかのプロセスが投げたもので、
        // 引数のポインターは信用できない。
        return;
    }
    if is_repeated_press(msg) {
        return;
    }
    // SAFETY: msg は GetMessageW か PeekMessageW が埋めたもの。
    unsafe {
        if dialog.is_some_and(|d| IsDialogMessageW(d.0, msg).as_bool()) {
            return;
        }
        let _ = TranslateMessage(msg);
        DispatchMessageW(msg);
    }
}

/// Enter か Space を押し続けたときに、繰り返し届いたものか。1回押したつもりで、次に出た画面の操作まで
/// 決めてしまうので捨てる(「範囲を選択」を少し長く押すと、カーソルの下のウィンドウが選ばれるなど)。
/// 文字を入れる欄の空白は残す。
fn is_repeated_press(msg: &MSG) -> bool {
    const WAS_DOWN: isize = 1 << 30;
    if msg.message != WM_KEYDOWN || msg.lParam.0 & WAS_DOWN == 0 {
        return false;
    }
    let is = |key: VIRTUAL_KEY| msg.wParam.0 == usize::from(key.0);
    // SAFETY: 数だけを渡し、数が返る問い合わせ。hwnd はこのスレッドのウィンドウか NULL。
    let takes_text = || unsafe { SendMessageW(msg.hwnd, WM_GETDLGCODE, None, None) };
    is(VK_RETURN) || is(VK_SPACE) && takes_text().0 & DLGC_HASSETSEL as isize == 0
}

/// メッセージループを終わらせる(このスレッドに WM_QUIT を送る)。
pub fn post_quit(exit_code: i32) {
    // SAFETY: 値を渡すだけ。
    unsafe { PostQuitMessage(exit_code) };
}

/// ほかのスレッドからウィンドウを起こすための宛先。
///
/// ハンドルの値だけを持つので、スレッドをまたいで渡せる。できるのは [`PostTarget::post`] だけ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PostTarget(usize);

impl PostTarget {
    /// メッセージを送って、待たずに戻る(PostMessage)。ウィンドウがもうなければ何も起きない。
    ///
    /// `id` は `WM_APP` 以降の、値だけで意味の決まるものに限る(ポインターを載せないこと)。
    pub fn post(self, id: u32) {
        let hwnd = HWND(without_provenance_mut(self.0));
        // SAFETY: ハンドルと値を渡すだけ。引数は 0 で、ポインターを含まない。
        let _ = unsafe { PostMessageW(Some(hwnd), id, WPARAM(0), LPARAM(0)) };
    }
}

impl From<Window> for PostTarget {
    fn from(window: Window) -> Self {
        Self(window.0.0.addr())
    }
}

//! 部品に届くメッセージを、OS の部品より先に見る仕組み。キーの扱いを変えるのと、見た目を自前で描くのに使う。
//!
//! # キーの扱い
//!
//! Ctrl+Tab は設定のタブの切り替えに使うが、メッセージループの IsDialogMessage は、ただの Tab として
//! 扱う。そこで [`Control::hook_keys`] を呼んだコントロールは、自分宛てのキーを先に見て、親に
//! [`WM_SWITCH_TAB`] を送る。ほかのアプリのキーも見える仕組み(SetWindowsHookEx)は使わない。
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_CONTROL, VK_DELETE, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETSTATE, BM_SETSTATE, BST_PUSHED, CallWindowProcW, DLGC_HASSETSEL, DLGC_WANTALLKEYS,
    DLGC_WANTMESSAGE, DLGC_WANTTAB, DefWindowProcW, EN_KILLFOCUS, EN_SETFOCUS, EN_UPDATE,
    GWLP_WNDPROC, GetDlgCtrlID, GetParent, GetWindowLongPtrW, MSG, PM_REMOVE, PeekMessageW,
    PostMessageW, SetWindowLongPtrW, UISF_HIDEFOCUS, WM_APP, WM_CAPTURECHANGED, WM_CHAR,
    WM_COMMAND, WM_ENABLE, WM_ERASEBKGND, WM_GETDLGCODE, WM_KEYDOWN, WM_KILLFOCUS,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT, WM_QUERYUISTATE,
    WM_SETFOCUS, WM_SETTEXT, WM_SYSCHAR, WM_SYSKEYDOWN, WM_UPDATEUISTATE, WNDPROC,
};
use windows::core::{Error, Result};

use super::Control;
use crate::platform::input::{is_key_down, is_shift_down, notify_mouse_leave};
use crate::platform::window::WindowData;
use crate::platform::{Dc, Window, paint};
use crate::types::Rect;

/// Ctrl+Tab(wParam が 0)か Ctrl+Shift+Tab(1)が押された。[`Control::hook_keys`] を呼んだ
/// コントロールが、親のウィンドウに送る。
pub const WM_SWITCH_TAB: u32 = WM_APP + 0x10;

/// [`Control::hook_keys`] で先に扱うもの。どれも Ctrl+Tab で親に [`WM_SWITCH_TAB`] を送る。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyHook {
    /// Ctrl+Tab だけ。
    TabOnly,
    /// 読み取り専用の複数行の欄。既定では Tab、Enter、Esc を自分で受け取り、Esc では親に `WM_CLOSE` を
    /// 送るので、ほかの欄と同じ扱い(IsDialogMessage に任せる)に戻す。
    ReadOnlyText,
    /// ホットキーの入力欄。この部品が知らせないことを、入力欄(`EDIT`)の通知の番号を借りて、親に知らせる。
    ///
    /// - `EN_SETFOCUS`、`EN_KILLFOCUS`: フォーカスが入った、出た。
    /// - `EN_UPDATE`: BackSpace か Delete で空にした。この部品の `EN_CHANGE` は、次のキーを押し始めて空になった
    ///   ときにも届き、見分けられない。
    ///
    /// Alt+文字を打ったときに、ウィンドウのメニューを開こうとして警告音が鳴るのも防ぐ。
    HotKey,
}

/// [`Control::skin`] で描く部品を、続けて2回押したとき(ダブルクリック)の扱い。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoubleClick {
    /// 2回押したことにする。オンとオフの切り替えが1回抜けないように。
    PressesTwice,
    /// 1回だけ押したことにする。2回目は、OS の部品の既定の処理に任せる。
    PressesOnce,
}

/// [`Control::skin`] で描く部品の、今の状態。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// 操作を受け付ける。偽なら灰色で描く。
    pub enabled: bool,
    /// カーソルが載っている。
    pub hot: bool,
    /// 押されている。
    pub pressed: bool,
    /// フォーカスの印を見せる(キーボードで操作しているときだけ)。
    pub focus: bool,
}

impl Control {
    /// このコントロールに届くキーのうち、[`KeyHook`] のものを先に扱う。1つのコントロールに1回だけ呼べる。
    pub fn hook_keys(self, kind: KeyHook) -> Result<()> {
        self.hook(kind, None)
    }

    /// 見た目を `draw` で描くようにする。`BS_OWNERDRAW` のボタンかスライダーに、[`Self::hook_keys`] の
    /// 代わりに1回だけ呼ぶ。押す、キーで動かす、読み上げるといった働きは、OS の部品のまま。
    pub fn skin(
        self,
        double_click: DoubleClick,
        draw: impl FnMut(&mut Dc, Rect, Look) + 'static,
    ) -> Result<()> {
        let skin = Skin {
            double_click,
            hot: Cell::new(false),
            draw: RefCell::new(Box::new(draw)),
        };
        self.hook(KeyHook::TabOnly, Some(skin))
    }

    fn hook(self, kind: KeyHook, skin: Option<Skin>) -> Result<()> {
        let hwnd = self.hwnd();
        // 2回呼ぶと、差し替える前の処理が自分自身になり、呼び出しが終わらなくなる。
        if WindowData::get(&HOOKS, hwnd).is_some() {
            return Err(ERROR_ALREADY_EXISTS.into());
        }
        // SAFETY: ハンドルと番号を渡すだけ。GWLP_WNDPROC で読めるのは、ウィンドウプロシージャか 0(失敗)。WNDPROC は、
        // 関数ポインターの Option なので、0 なら None になる。
        let previous =
            unsafe { std::mem::transmute::<isize, WNDPROC>(GetWindowLongPtrW(hwnd, GWLP_WNDPROC)) };
        if previous.is_none() {
            return Err(Error::from_thread());
        }
        let hook = Rc::new(Hook {
            kind,
            previous,
            skin,
        });
        WindowData::insert(&HOOKS, hwnd, hook);
        // SAFETY: control_proc は WNDPROC の形をしている。使うデータは、上で HOOKS に入れてある。
        let replaced =
            unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, control_proc as *const () as isize) };
        if replaced == 0 {
            let error = Error::from_thread();
            WindowData::remove(&HOOKS, hwnd);
            return Err(error);
        }
        Ok(())
    }
}

/// コントロールに結び付けるデータ。[`control_proc`] が読む。
struct Hook {
    kind: KeyHook,
    /// 差し替える前の処理。
    previous: WNDPROC,
    /// 見た目も自前で描くなら、そのデータ。
    skin: Option<Skin>,
}

thread_local! {
    /// このスレッドのコントロールの [`Hook`]。
    static HOOKS: WindowData<Hook> = WindowData::default();
}

/// [`Hook`] を結び付けたままのコントロールの数。
#[cfg(test)]
pub(super) fn hooked_controls() -> usize {
    WindowData::count(&HOOKS)
}

/// [`Control::hook_keys`] か [`Control::skin`] を呼んだコントロールのプロシージャ。
///
/// # Safety
///
/// OS がメッセージとともに呼ぶ。
unsafe extern "system" fn control_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // この呼び出しの間は Hook を生かしておく。途中でコントロールが破棄されても、借りているものは消えない。
    let Some(hook) = WindowData::get(&HOOKS, hwnd) else {
        // SAFETY: OS から受け取った引数をそのまま渡す。
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    };
    // SAFETY: 差し替える前の処理に、OS から受け取った引数を渡す。番号を変えるのは、引数の形が同じ
    // マウスのメッセージだけ。
    let forward_as =
        |message| unsafe { CallWindowProcW(hook.previous, hwnd, message, wparam, lparam) };

    if let Some(skin) = &hook.skin
        && let Some(result) = skin.handle(hwnd, message, forward_as)
    {
        return result;
    }
    if message == WM_NCDESTROY {
        let result = forward_as(message);
        WindowData::remove(&HOOKS, hwnd);
        return result;
    }
    hook.kind
        .handle(hwnd, message, wparam, || forward_as(message))
}

impl KeyHook {
    /// キーとフォーカスのメッセージを扱う。ほかは `forward`(差し替える前の処理)に回す。
    fn handle(
        self,
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        forward: impl Fn() -> LRESULT,
    ) -> LRESULT {
        match message {
            WM_GETDLGCODE if switches_tab(wparam) => LRESULT(DLGC_WANTMESSAGE as isize),
            WM_KEYDOWN if switches_tab(wparam) => {
                discard_char(hwnd, WM_CHAR);
                post_to_parent(hwnd, WM_SWITCH_TAB, usize::from(is_shift_down()), 0);
                LRESULT(0)
            }
            WM_GETDLGCODE if self == Self::ReadOnlyText => {
                let claimed = DLGC_WANTALLKEYS | DLGC_WANTTAB | DLGC_HASSETSEL;
                LRESULT(forward().0 & !(claimed as isize))
            }
            WM_SYSKEYDOWN if self == Self::HotKey => {
                discard_char(hwnd, WM_SYSCHAR);
                forward()
            }
            WM_KEYDOWN if self == Self::HotKey && clears(wparam) => {
                let result = forward();
                if Control::from_hwnd(hwnd).keys().vk == 0 {
                    notify_parent(hwnd, EN_UPDATE);
                }
                result
            }
            WM_SETFOCUS | WM_KILLFOCUS if self == Self::HotKey => {
                let result = forward();
                let code = if message == WM_SETFOCUS {
                    EN_SETFOCUS
                } else {
                    EN_KILLFOCUS
                };
                notify_parent(hwnd, code);
                result
            }
            _ => forward(),
        }
    }
}

/// `WM_KEYDOWN` か `WM_GETDLGCODE` の wParam が、タブを切り替えるキー(Ctrl+Tab)か。
fn switches_tab(wparam: WPARAM) -> bool {
    wparam.0 == usize::from(VK_TAB.0) && is_key_down(VK_CONTROL)
}

/// ホットキーの欄を空にするキー(BackSpace か Delete)か。
fn clears(wparam: WPARAM) -> bool {
    [VK_BACK, VK_DELETE]
        .iter()
        .any(|k| usize::from(k.0) == wparam.0)
}

/// 今のキーから作られて届くはずの文字(`WM_CHAR` か `WM_SYSCHAR`)を捨てる。
fn discard_char(hwnd: HWND, message: u32) {
    let mut msg = MSG::default();
    // SAFETY: msg は書き込める MSG で、呼び出しの間生きている。自分のスレッドのウィンドウに届いた
    // ものだけを取り出す。
    let _ = unsafe { PeekMessageW(&mut msg, Some(hwnd), message, message, PM_REMOVE) };
}

/// 入力欄(`EDIT`)と同じ形の通知(`WM_COMMAND`)を、親に送る。
fn notify_parent(hwnd: HWND, code: u32) {
    // SAFETY: ハンドルを渡すだけ。
    let id = unsafe { GetDlgCtrlID(hwnd) } as usize & 0xFFFF;
    let wparam = id | ((code as usize) << 16);
    post_to_parent(hwnd, WM_COMMAND, wparam, hwnd.0.addr() as isize);
}

/// 親に、待たずに送る。処理の途中で送っても入れ子にならない。
fn post_to_parent(hwnd: HWND, message: u32, wparam: usize, lparam: isize) {
    // SAFETY: ハンドルと値を渡すだけ。親は、子が生きている間は生きている。
    unsafe {
        if let Ok(parent) = GetParent(hwnd) {
            let _ = PostMessageW(Some(parent), message, WPARAM(wparam), LPARAM(lparam));
        }
    }
}

/// 見た目を自前で描くためのデータ。
struct Skin {
    double_click: DoubleClick,
    /// カーソルが載っているか。
    hot: Cell<bool>,
    draw: RefCell<Box<Draw>>,
}

type Draw = dyn FnMut(&mut Dc, Rect, Look);

impl Skin {
    /// 描画と、見た目が変わるときのメッセージを扱う。`None` を返したら、元の処理に回す。
    fn handle(
        &self,
        hwnd: HWND,
        message: u32,
        forward: impl Fn(u32) -> LRESULT,
    ) -> Option<LRESULT> {
        let control = Control::from_hwnd(hwnd);
        // 元の処理に回したあとで描き直すもの。
        let message = match message {
            WM_PAINT => {
                self.paint(control);
                return Some(LRESULT(0));
            }
            // 背景も WM_PAINT で塗るので、ここでは塗らない。
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_MOUSEMOVE if !self.hot.replace(true) => {
                notify_mouse_leave(Window::from_hwnd(hwnd));
                message
            }
            WM_MOUSELEAVE => {
                self.hot.set(false);
                message
            }
            WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE | WM_SETTEXT | BM_SETSTATE
            | WM_CAPTURECHANGED | WM_UPDATEUISTATE => message,
            // BS_OWNERDRAW のボタンでは、続けて押した2回目がダブルクリックとして届く。ふつうに押した
            // ことにする。
            WM_LBUTTONDBLCLK if self.double_click == DoubleClick::PressesTwice => WM_LBUTTONDOWN,
            _ => return None,
        };
        let result = forward(message);
        control.invalidate();
        Some(result)
    }

    fn paint(&self, control: Control) {
        let state = control.send(BM_GETSTATE, 0, 0);
        let ui = control.send(WM_QUERYUISTATE, 0, 0);
        let has = |value: isize, flag: u32| value & flag as isize != 0;
        let look = Look {
            enabled: control.is_enabled(),
            hot: self.hot.get(),
            pressed: has(state, BST_PUSHED),
            focus: control.has_focus() && !has(ui, UISF_HIDEFOCUS),
        };
        paint(Window::from_hwnd(control.hwnd()), |dc, client| {
            // 描いている間に入れ子で描くことはないはずだが、あっても二重に借りずに飛ばす。
            if let Ok(mut draw) = self.draw.try_borrow_mut() {
                draw(dc, client, look);
            }
        });
    }
}

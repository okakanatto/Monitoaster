//! メニュー。トレイのアイコンのメニューと、部品のすぐ下に開く一覧。どちらも、選ぶか閉じるまで戻らない。

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    PostMessageW, SetForegroundWindow, SetMenuDefaultItem, TPM_CENTERALIGN, TPM_LEFTALIGN,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TPM_VERTICAL, TPMPARAMS,
    TRACK_POPUP_MENU_FLAGS, TrackPopupMenuEx, WM_NULL,
};
use windows::core::PCWSTR;

use super::{Align, Window, to_wide, to_win_rect};
use crate::types::{Point, Rect};

/// メニューの1行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    /// 選べる項目。
    Command {
        /// 選ばれたときに返す番号(1 以上)。
        id: u16,
        /// 文字。`\t` のあとは右端に寄せる。
        text: String,
        /// 今選んであるものの印を付けるか。
        checked: bool,
    },
    Separator,
}

/// 一覧を `anchor`(画面座標)のすぐ下(入らなければ上)に開き、選ばれた項目の番号を返す。選ばずに
/// 閉じたら `None`。閉じるまで戻らない。
///
/// `align` は、`anchor` のどちらの端に揃えるか。`window` は前面にあるウィンドウの子でもよい。前面は変えない。
pub fn show_dropdown(
    window: Window,
    items: &[MenuItem],
    anchor: Rect,
    align: Align,
) -> Option<u16> {
    let (side, x) = match align {
        Align::Left => (TPM_LEFTALIGN, anchor.x),
        Align::Center => (TPM_CENTERALIGN, anchor.center().x),
        Align::Right => (TPM_RIGHTALIGN, anchor.right()),
    };
    let below = Point {
        x,
        y: anchor.bottom(),
    };
    let limits = TPMPARAMS {
        cbSize: size_of::<TPMPARAMS>() as u32,
        rcExclude: to_win_rect(anchor),
    };
    Menu::new(items)?.choose(window, side | TPM_VERTICAL, below, Some(&limits))
}

/// トレイのメニューを `at`(画面座標)に出し、選ばれた項目の番号を返す。選ばずに閉じたら `None`。
///
/// 閉じるまで戻らない(その間も、ほかのウィンドウのメッセージは処理される)。`default` の項目を太字にする。
pub fn show_menu(window: Window, items: &[MenuItem], default: u16, at: Point) -> Option<u16> {
    let menu = Menu::new(items)?;
    // 前面に出してから表示し、閉じたら WM_NULL を送るのは、メニューの外を押したときに閉じるように
    // するための決まり(TrackPopupMenu の文書)。
    // SAFETY: ハンドルと値を渡すだけ。メニューは menu が持っている。
    unsafe {
        let _ = SetMenuDefaultItem(menu.0, u32::from(default), 0);
        let _ = SetForegroundWindow(window.hwnd());
    }
    let chosen = menu.choose(window, TPM_RIGHTBUTTON, at, None);
    // SAFETY: ハンドルと値を渡すだけ。引数は 0 で、ポインターを含まない。
    let _ = unsafe { PostMessageW(Some(window.hwnd()), WM_NULL, WPARAM(0), LPARAM(0)) };
    chosen
}

/// 作ったメニュー。捨てると消す。
struct Menu(HMENU);

impl Menu {
    fn new(items: &[MenuItem]) -> Option<Self> {
        // SAFETY: 引数なし。作ったメニューは Drop で消す。
        let menu = Self(unsafe { CreatePopupMenu() }.ok()?);
        for item in items {
            menu.add(item);
        }
        Some(menu)
    }

    fn add(&self, item: &MenuItem) {
        let (flags, id, text) = match item {
            MenuItem::Separator => (MF_SEPARATOR, 0, None),
            MenuItem::Command { id, text, checked } => {
                let flags = if *checked {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                (flags, usize::from(*id), Some(to_wide(text)))
            }
        };
        let text = text
            .as_ref()
            .map_or(PCWSTR::null(), |text| PCWSTR(text.as_ptr()));
        // SAFETY: text は NUL 終端の UTF-16 か NULL で、呼び出しの間生きている(OS が複製する)。
        let _ = unsafe { AppendMenuW(self.0, flags, id, text) };
    }

    /// 出して、選ばれた項目の番号を返す。選ばずに閉じたら `None`。
    fn choose(
        &self,
        window: Window,
        flags: TRACK_POPUP_MENU_FLAGS,
        at: Point,
        limits: Option<&TPMPARAMS>,
    ) -> Option<u16> {
        // 選ばれた番号を、ウィンドウに通知する代わりに、戻り値で受け取る。
        let flags = flags | TPM_RETURNCMD | TPM_NONOTIFY;
        // SAFETY: limits は cbSize を設定した構造体で、呼び出しの間生きている。
        let chosen = unsafe {
            TrackPopupMenuEx(
                self.0,
                flags.0,
                at.x,
                at.y,
                window.hwnd(),
                limits.map(std::ptr::from_ref),
            )
        };
        u16::try_from(chosen.0).ok().filter(|id| *id != 0)
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: CreatePopupMenu で作ったもので、ここでだけ消す。表示は終わっている。
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

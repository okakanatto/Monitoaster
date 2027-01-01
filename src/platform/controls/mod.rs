//! メインウィンドウに並べる部品(子コントロール): 作成と操作、部品を並べたウィンドウに届くメッセージの読み取り。
//!
//! キーの扱いを変えるのと、見た目を自前で描くのは、hook にある。
//!
//! `WM_COMMAND` と同じく、ここで読むメッセージもほかのプロセスから任意の値で送れる。コントロールの
//! 状態は、メッセージの中身ではなくコントロールから読む。

mod hook;

use std::ptr::without_provenance_mut;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetSysColor, GetSysColorBrush, HDC, InvalidateRect, SYS_COLOR_INDEX, SetBkColor, SetTextColor,
};
use windows::Win32::UI::Controls::{
    EM_LIMITTEXT, EM_SETCUEBANNER, EM_SETSEL, HKM_GETHOTKEY, HKM_SETHOTKEY, HOTKEY_CLASSW,
    HOTKEYF_ALT, HOTKEYF_CONTROL, HOTKEYF_EXT, HOTKEYF_SHIFT, ICC_BAR_CLASSES, ICC_HOTKEY_CLASS,
    INITCOMMONCONTROLSEX, InitCommonControlsEx, TBM_GETCHANNELRECT, TBM_GETTHUMBRECT,
    TBM_SETPAGESIZE, TBM_SETPOS, TBM_SETRANGE, TRACKBAR_CLASSW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, IsWindowEnabled, VIRTUAL_KEY, VK_DELETE, VK_DOWN, VK_END, VK_HOME,
    VK_INSERT, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RIGHT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GWL_EXSTYLE, GetWindowLongPtrW, HMENU, SW_HIDE, SW_SHOWNA, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowLongPtrW, UIS_SET,
    UISF_HIDEFOCUS, WM_CHANGEUISTATE, WM_SETFONT, WM_SYSCOLORCHANGE, WM_USER, WS_CHILD,
    WS_EX_CLIENTEDGE,
};
use windows::core::{Error, PCWSTR, Result, w};

pub use self::hook::{DoubleClick, KeyHook, Look, WM_SWITCH_TAB};
use super::gdi::colorref;
use super::window::module_instance;
use super::{Font, Message, Window, WindowSpec, from_win_rect, to_wide};
use crate::types::{Rect, Rgb};

/// スライダーの位置を読むメッセージ。commctrl.h の `WM_USER`。windows クレートにはない。
const TBM_GETPOS: u32 = WM_USER;

/// 子コントロールにできるシステムのクラス。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlClass {
    /// ボタン、チェックボックス、ラジオボタン(`BUTTON`)。
    Button,
    /// 入力欄(`EDIT`)。
    Edit,
    /// 文字や枠の表示(`STATIC`)。
    Static,
}

impl ControlClass {
    fn name(self) -> PCWSTR {
        match self {
            Self::Button => w!("BUTTON"),
            Self::Edit => w!("EDIT"),
            Self::Static => w!("STATIC"),
        }
    }
}

/// 子コントロールを作る。`spec.parent` が要る。
///
/// `spec.style` に `WS_CHILD` を足して作る(表示するなら `WS_VISIBLE` も指定する)。
/// 通知は親の `WM_COMMAND` に、`id` を付けて届く([`Message::command`])。
pub fn create_control(class: ControlClass, id: u16, spec: &WindowSpec<'_>) -> Result<Window> {
    create_child(class.name(), id, spec)
}

/// コモンコントロールの種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommonControl {
    /// スライダー(`msctls_trackbar32`)。
    Trackbar,
    /// ホットキーの入力欄(`msctls_hotkey32`)。
    HotKey,
}

/// コモンコントロールのクラスを使えるようにする。[`create_common_control`] の前に1回呼ぶ。
pub fn init_common_controls() -> Result<()> {
    let init = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_BAR_CLASSES | ICC_HOTKEY_CLASS,
    };
    // SAFETY: init は大きさを設定した構造体で、呼び出しの間生きている。
    if unsafe { InitCommonControlsEx(&init) }.as_bool() {
        Ok(())
    } else {
        Err(Error::from_thread())
    }
}

/// コモンコントロールを作る。`spec.parent` が要る。スタイルと `id` の扱いは [`create_control`] と同じ。
pub fn create_common_control(
    kind: CommonControl,
    id: u16,
    spec: &WindowSpec<'_>,
) -> Result<Control> {
    let class = match kind {
        CommonControl::Trackbar => TRACKBAR_CLASSW,
        CommonControl::HotKey => HOTKEY_CLASSW,
    };
    create_child(class, id, spec).map(Control)
}

/// 子ウィンドウを作る。`class` には、作るときに追加のデータ(lpParam)が要らない、システムのクラスの名前だけを渡す。
fn create_child(class: PCWSTR, id: u16, spec: &WindowSpec<'_>) -> Result<Window> {
    let instance = module_instance()?;
    let title = to_wide(spec.title);
    // SAFETY: class は NUL 終端の定数、title は呼び出しの間生きている。WS_CHILD のとき hMenu は
    // 子ウィンドウの番号として扱われ、ポインターとしては読まれない。これらのクラスは lpParam を使わない。
    unsafe {
        CreateWindowExW(
            spec.ex_style,
            class,
            PCWSTR(title.as_ptr()),
            spec.style | WS_CHILD,
            spec.x,
            spec.y,
            spec.width,
            spec.height,
            spec.parent.map(Window::hwnd),
            Some(HMENU(without_provenance_mut(usize::from(id)))),
            Some(instance),
            None,
        )
    }
    .map(Window::from_hwnd)
}

/// 子コントロール(または自前で描く子ウィンドウ)のハンドル。所有しない。
///
/// [`Window`] と同じく、もう破棄されたものを指していても、各操作は OS が失敗を返すだけで安全。
/// 種類ごとの操作(スライダーの位置など)を違う種類に使うと、意味のない値が返るだけ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control(Window);

impl From<Window> for Control {
    fn from(window: Window) -> Self {
        Self(window)
    }
}

impl Control {
    fn from_hwnd(hwnd: HWND) -> Self {
        Self(Window::from_hwnd(hwnd))
    }

    fn hwnd(self) -> HWND {
        self.0.hwnd()
    }

    /// ハンドルの値。`WM_CTLCOLORSTATIC` などの lParam と比べるために使う。
    pub fn value(self) -> usize {
        self.hwnd().0.addr()
    }

    /// 値だけで意味の決まるメッセージ(ポインターを含まないもの)を送る。
    fn send(self, message: u32, wparam: usize, lparam: isize) -> isize {
        let (wparam, lparam) = (Some(WPARAM(wparam)), Some(LPARAM(lparam)));
        // SAFETY: controls の中からだけ呼び、ポインターを渡すメッセージには使わない。
        unsafe { SendMessageW(self.hwnd(), message, wparam, lparam) }.0
    }

    // ---- どのコントロールにも使う操作 ----------------------------------------------------

    /// 位置と大きさを変える。
    pub fn move_to(self, rect: Rect) {
        let _ = self.0.move_to(rect);
    }

    /// 画面での場所。もうなければ `None`。
    pub fn screen_rect(self) -> Option<Rect> {
        self.0.window_rect().ok()
    }

    /// 表示する、隠す。
    pub fn set_visible(self, visible: bool) {
        self.0.show(if visible { SW_SHOWNA } else { SW_HIDE });
    }

    /// 操作を受け付けるか(受け付けなければ灰色)。
    pub fn is_enabled(self) -> bool {
        // SAFETY: ハンドルを渡すだけ。
        unsafe { IsWindowEnabled(self.hwnd()) }.as_bool()
    }

    pub fn set_enabled(self, enabled: bool) {
        // SAFETY: ハンドルと値を渡すだけ。戻り値は前の状態で、失敗ではない。
        let _ = unsafe { EnableWindow(self.hwnd(), enabled) };
    }

    /// キーボードの入力先になっているか。
    pub fn has_focus(self) -> bool {
        // SAFETY: 引数なし。
        unsafe { GetFocus() == self.hwnd() }
    }

    pub fn set_focus(self) {
        self.0.set_focus();
    }

    /// フォントを変える。`font` は、このコントロールが使っている間は生かしておくこと。
    pub fn set_font(self, font: &Font) {
        self.send(WM_SETFONT, font.handle_value(), 1);
    }

    pub fn set_text(self, text: &str) {
        let _ = self.0.set_text(text);
    }

    /// 文字。取れなければ空。
    pub fn text(self) -> String {
        self.0.text()
    }

    /// 背景も含めて、描き直す対象にする。
    pub fn invalidate(self) {
        // SAFETY: ハンドルだけを渡す。矩形は None(全体)。
        let _ = unsafe { InvalidateRect(Some(self.hwnd()), None, true) };
    }

    /// システム色が変わったことを伝える(コモンコントロールは、親から伝える決まり)。
    pub fn refresh_system_colors(self) {
        self.send(WM_SYSCOLORCHANGE, 0, 0);
        self.invalidate();
    }

    // ---- 入力欄 --------------------------------------------------------------------------

    /// 打ち込める長さの上限(UTF-16 の単位)。[`Self::set_text`] には効かない。
    pub fn limit_text(self, units: usize) {
        self.send(EM_LIMITTEXT, units, 0);
    }

    /// 空のときに薄く出しておく文字(EM_SETCUEBANNER)。
    pub fn set_hint(self, text: &str) {
        let text = to_wide(text);
        // フォーカスがあっても、空なら出しておく。
        let while_focused = Some(WPARAM(1));
        // SAFETY: text は NUL 終端の UTF-16 で、呼び出しの間生きている(部品が複製する)。
        unsafe {
            SendMessageW(
                self.hwnd(),
                EM_SETCUEBANNER,
                while_focused,
                Some(LPARAM(text.as_ptr() as isize)),
            )
        };
    }

    /// OS の付けた縁をなくす。縁は親が描く。
    pub fn remove_edge(self) {
        // SAFETY: ハンドルと値を渡すだけ。
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE);
            let without_edge = style & !(WS_EX_CLIENTEDGE.0 as isize);
            SetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE, without_edge);
        }
        // 変えたスタイルは、SWP_FRAMECHANGED で枠を計算し直すまで効かない。
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        let _ = self.0.set_pos(None, 0, 0, 0, 0, flags);
    }

    /// 文字をすべて選択する。
    pub fn select_all(self) {
        self.send(EM_SETSEL, 0, -1);
    }

    // ---- スライダー ----------------------------------------------------------------------

    /// 範囲(0 から `max` まで)と、PageUp / PageDown での動きを決める。
    pub fn set_slider_range(self, max: u16, page: u16) {
        self.send(
            TBM_SETRANGE,
            1,
            isize::try_from(u32::from(max) << 16).unwrap_or(0),
        );
        self.send(TBM_SETPAGESIZE, 0, isize::try_from(page).unwrap_or(1));
    }

    pub fn slider(self) -> i32 {
        i32::try_from(self.send(TBM_GETPOS, 0, 0)).unwrap_or(0)
    }

    pub fn set_slider(self, position: i32) {
        self.send(TBM_SETPOS, 1, position as isize);
    }

    /// 描くための位置。[`Self::skin`] で見た目を描くときに使う。
    pub fn slider_places(self) -> SliderPlaces {
        let groove = self.slider_part(TBM_GETCHANNELRECT);
        let thumb = self.slider_part(TBM_GETTHUMBRECT);
        SliderPlaces {
            groove: (groove.x, groove.right()),
            thumb: thumb.x + thumb.w / 2,
        }
    }

    /// `message` は、矩形を返すもの(TBM_GETCHANNELRECT か TBM_GETTHUMBRECT)。
    fn slider_part(self, message: u32) -> Rect {
        let mut rect = RECT::default();
        let out = LPARAM((&raw mut rect) as isize);
        // SAFETY: どちらのメッセージも、lparam の指す RECT に書く。rect は書き込めて、呼び出しの間生きている。
        unsafe { SendMessageW(self.hwnd(), message, None, Some(out)) };
        from_win_rect(rect)
    }

    // ---- ホットキーの入力欄 --------------------------------------------------------------

    /// 入力されている組み合わせ。
    pub fn keys(self) -> Keys {
        Keys::from_word(self.send(HKM_GETHOTKEY, 0, 0) as u16)
    }

    pub fn set_keys(self, keys: Keys) {
        self.send(HKM_SETHOTKEY, usize::from(keys.to_word()), 0);
    }
}

/// スライダーの溝とつまみの、横の位置(クライアント座標)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliderPlaces {
    /// 溝の左端と右端。
    pub groove: (i32, i32),
    /// つまみの中心。
    pub thumb: i32,
}

/// ホットキーの入力欄に入っている組み合わせ。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// 仮想キーコード。空欄か、まだ修飾キーしか押していなければ 0。
    pub vk: u8,
}

impl Keys {
    /// HKM_GETHOTKEY の戻り値(下位が仮想キーコード、上位が修飾キー)から読む。
    fn from_word(word: u16) -> Self {
        let [vk, modifiers] = word.to_le_bytes();
        let has = |flag: u32| u32::from(modifiers) & flag != 0;
        Self {
            ctrl: has(HOTKEYF_CONTROL),
            alt: has(HOTKEYF_ALT),
            shift: has(HOTKEYF_SHIFT),
            vk,
        }
    }

    /// HKM_SETHOTKEY に渡す値にする。
    fn to_word(self) -> u16 {
        let modifiers = [
            (self.ctrl, HOTKEYF_CONTROL),
            (self.alt, HOTKEYF_ALT),
            (self.shift, HOTKEYF_SHIFT),
            (is_extended_key(self.vk), HOTKEYF_EXT),
        ]
        .into_iter()
        .filter(|(on, _)| *on)
        .fold(0, |all, (_, flag)| all | flag);
        u16::from(self.vk) | ((modifiers as u16) << 8)
    }
}

/// 矢印や Home など、テンキーにも同じ働きのキーがあるものか。「拡張キー」の印を付けないと、テンキーの
/// 名前で表示される。
fn is_extended_key(vk: u8) -> bool {
    matches!(
        VIRTUAL_KEY(u16::from(vk)),
        VK_PRIOR
            | VK_NEXT
            | VK_END
            | VK_HOME
            | VK_LEFT
            | VK_UP
            | VK_RIGHT
            | VK_DOWN
            | VK_INSERT
            | VK_DELETE
    )
}

/// `WM_CTLCOLORSTATIC` などに返す値。コントロールの文字と背景の色を決める。
pub fn control_color(message: &Message, text: Rgb, background: SYS_COLOR_INDEX) -> isize {
    let hdc = HDC(without_provenance_mut(message.wparam()));
    // SAFETY: wparam は描く先の DC。ほかのプロセスが送った偽の値なら、GDI が失敗を返すだけ。
    // システム色のブラシは共有のもので、消さない。
    unsafe {
        SetTextColor(hdc, colorref(text));
        SetBkColor(hdc, COLORREF(GetSysColor(background)));
        GetSysColorBrush(background).0.addr() as isize
    }
}

/// キーボードで操作し始めるまで、フォーカスの印を出さないようにする。子のコントロールを作ったあとに呼ぶ。
///
/// Tab や矢印キーを押すと、IsDialogMessage が元に戻す。「常に表示する」設定では、OS が聞き入れない。
pub fn hide_focus_until_keyboard(window: Window) {
    let wparam = UIS_SET as usize | ((UISF_HIDEFOCUS as usize) << 16);
    // SAFETY: 値を渡すだけ。
    unsafe { SendMessageW(window.hwnd(), WM_CHANGEUISTATE, Some(WPARAM(wparam)), None) };
}

#[cfg(test)]
mod tests;

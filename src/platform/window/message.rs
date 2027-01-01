//! ウィンドウに届いたメッセージの型。ウィンドウプロシージャ(親の `window_proc`)が作り、ui と hub が読む。
//!
//! メッセージの引数は、ほかのプロセスが偽の値を入れて送ってくることがある。ポインターやハンドルを含む
//! 引数は、ここで確かめるか値として読み取ってから渡す。

use std::ptr::without_provenance_mut;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsChild, WM_COMMAND, WM_DPICHANGED, WM_DROPFILES, WM_HSCROLL,
    WM_TIMER,
};

use super::Window;
use crate::platform::{from_wide, from_win_rect};
use crate::types::{Point, Rect};

/// ウィンドウに届いたメッセージ。platform のウィンドウプロシージャだけが作る。
///
/// ポインターを含む引数は、作るときに値として読み取っておく(処理が終わったあとに読まないため)。
#[derive(Debug)]
pub struct Message {
    id: u32,
    wparam: usize,
    lparam: isize,
    /// WM_DPICHANGED のときだけ、lparam が指す提案の矩形。
    suggested_rect: Option<Rect>,
    /// WM_DROPFILES のときだけ、ドロップされた1つ目のファイルのパス。
    dropped_file: Option<String>,
    /// WM_COMMAND と WM_HSCROLL のときだけ、lparam が自分の子のコントロールなら、そのハンドル([`own_child`])。
    control: Option<HWND>,
}

impl Message {
    /// # Safety
    ///
    /// ウィンドウプロシージャが受け取った引数そのものであること(`hwnd` はメッセージを受け取った
    /// 自分のウィンドウ)で、1つのメッセージに1回だけ呼ぶこと。`WM_DPICHANGED` の `lparam` は RECT を、
    /// `WM_DROPFILES` の `wparam` は OS が渡した一覧を指していること。
    pub(super) unsafe fn from_raw(hwnd: HWND, id: u32, wparam: WPARAM, lparam: LPARAM) -> Self {
        let suggested_rect = if id == WM_DPICHANGED && lparam.0 != 0 {
            // SAFETY: WM_DPICHANGED の lparam は、OS が用意した RECT を指す(呼び出し側の前提)。
            Some(from_win_rect(unsafe {
                (lparam.0 as *const RECT).read_unaligned()
            }))
        } else {
            None
        };
        let dropped_file = if id == WM_DROPFILES {
            // SAFETY: wparam は、OS がこのメッセージのために渡した一覧で、まだ解放していない(呼び出し側の前提)。
            unsafe { take_dropped_file(HDROP(without_provenance_mut(wparam.0))) }
        } else {
            None
        };
        // どちらのメッセージも、ほかのプロセスから任意の lparam で送れるので、自分の子だけを受け取る。
        let control = if matches!(id, WM_COMMAND | WM_HSCROLL) && lparam.0 != 0 {
            own_child(hwnd, lparam.0.cast_unsigned())
        } else {
            None
        };
        Self {
            id,
            wparam: wparam.0,
            lparam: lparam.0,
            suggested_rect,
            dropped_file,
            control,
        }
    }

    /// メッセージの番号(`WM_COMMAND` など)。
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn wparam(&self) -> usize {
        self.wparam
    }

    /// lParam。ポインターやハンドルを含むメッセージでも、platform の外には、その先を読む手段や
    /// [`Window`] を作る手段を用意しない(偽の値かもしれないため)。`WM_COMMAND` のコントロールは、
    /// 確かめたものだけを [`Message::command`] で受け取る。
    pub fn lparam(&self) -> isize {
        self.lparam
    }

    /// `WM_COMMAND` なら、その中身。
    pub fn command(&self) -> Option<Command> {
        if self.id != WM_COMMAND {
            return None;
        }
        Some(Command {
            id: low_word(self.wparam),
            code: high_word(self.wparam),
            control: self.control.map(Window),
        })
    }

    /// `WM_HSCROLL` なら、動かされた子コントロール(トラックバー)。
    pub fn scrolled_control(&self) -> Option<Window> {
        if self.id != WM_HSCROLL {
            return None;
        }
        self.control.map(Window)
    }

    /// マウスのメッセージの座標(クライアント座標)。lParam の下位と上位を符号付きで読む。
    ///
    /// マウスのメッセージ以外では意味のない値になる。
    pub fn mouse_pos(&self) -> Point {
        let bits = self.lparam as usize;
        Point {
            x: i32::from(low_word(bits) as i16),
            y: i32::from(high_word(bits) as i16),
        }
    }

    /// `WM_TIMER` なら、タイマーの番号([`Window::set_timer`] に渡したもの)。
    pub fn timer_id(&self) -> Option<usize> {
        (self.id == WM_TIMER).then_some(self.wparam)
    }

    /// `WM_DPICHANGED` なら、OS が提案するウィンドウの矩形(画面座標、物理ピクセル)。この矩形に合わせる決まり。
    pub fn suggested_rect(&self) -> Option<Rect> {
        self.suggested_rect
    }

    /// `WM_DROPFILES` なら、ドロップされた1つ目のファイルのパス。残りは無視する。
    ///
    /// パスを読むだけで、ファイルには触れない。使えるパスかは wavfile が確かめる。
    pub fn dropped_file(&self) -> Option<&str> {
        self.dropped_file.as_deref()
    }
}

/// `WM_COMMAND` の中身。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    /// コントロールの番号([`crate::platform::create_control`] に渡したもの)、またはメニューの番号。
    pub id: u16,
    /// 通知コード(`BN_CLICKED`、`EN_CHANGE` など)。メニューなら 0。
    pub code: u16,
    /// 送ってきたコントロール。メニューやアクセラレーターなら `None`。
    ///
    /// ほかのプロセスが偽の lParam で送ってきたときなど、自分の子(子孫を含む)でなければ `None`。
    pub control: Option<Window>,
}

/// `candidate`(メッセージで受け取ったハンドルの値)が `parent` の子(子孫を含む)で、このスレッドのウィンドウなら、
/// そのハンドル。そうでなければ `None`。
///
/// IsChild だけでは、ほかのプロセスが自分のウィンドウを SetParent で `parent` の子にした場合を
/// 除けないので、ウィンドウを作ったスレッドも比べる(子コントロールは [`crate::platform::create_control`] が
/// 親と同じスレッドで作る)。
fn own_child(parent: HWND, candidate: usize) -> Option<HWND> {
    let child = HWND(without_provenance_mut(candidate));
    // SAFETY: ハンドルを2つ渡すだけで、ポインターとしては読まれない。無効なハンドルなら偽が返る。
    if !unsafe { IsChild(parent, child) }.as_bool() {
        return None;
    }
    // SAFETY: ハンドルを渡すだけ。プロセス ID は受け取らない(None)。無効なハンドルなら 0 が返る。
    let owner = unsafe { GetWindowThreadProcessId(child, None) };
    // SAFETY: 引数なし。
    let current = unsafe { GetCurrentThreadId() };
    (owner != 0 && owner == current).then_some(child)
}

/// ドロップされたファイルの一覧から、1つ目のパスを読み、一覧を解放する。
///
/// # Safety
///
/// `drop` は、OS が `WM_DROPFILES` で渡した、まだ解放していない一覧であること。
unsafe fn take_dropped_file(drop: HDROP) -> Option<String> {
    // SAFETY: drop は生きている一覧(呼び出し側の前提)。読み終えたら解放するのは、受け取った側の決まり。
    unsafe {
        let len = DragQueryFileW(drop, 0, None);
        let mut path = vec![0u16; len as usize + 1];
        let copied = DragQueryFileW(drop, 0, Some(&mut path));
        DragFinish(drop);
        (copied > 0).then(|| from_wide(&path))
    }
}

pub(super) fn low_word(value: usize) -> u16 {
    (value & 0xFFFF) as u16
}

pub(super) fn high_word(value: usize) -> u16 {
    ((value >> 16) & 0xFFFF) as u16
}

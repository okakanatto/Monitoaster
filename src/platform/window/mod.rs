//! ウィンドウの作成と操作。どのウィンドウも [`create_window`] で作り、[`Window`] で動かす。
//!
//! 届いたメッセージの型は message、メッセージループは message_loop にある。
//!
//! # メッセージ処理の決まり
//!
//! - [`create_window`] に渡したクロージャ(以下、処理)はウィンドウが持ち、`WM_NCDESTROY` で手放す。処理が
//!   `None` を返したメッセージは `DefWindowProcW` に回す。
//! - 処理の中から同じウィンドウに入れ子でメッセージが届いたとき(処理の中で [`Window::destroy`]
//!   や [`Window::set_pos`] を呼んだときなど)は、処理を二重に呼ばず `DefWindowProcW` に回す。
//!   `&mut` の二重借用を避けるため。入れ子で届いたメッセージは処理からは見えない。
//! - `WM_NCCREATE` より前に届くメッセージ(`WM_GETMINMAXINFO` など)は、処理がまだ結び付いて
//!   いないので `DefWindowProcW` に回す。処理が最初に受け取るのは `WM_NCCREATE`。
//! - 処理が持つ値は、ウィンドウが破棄され、処理の呼び出しがすべて終わったときに解放する。
//!   処理の中で自分のウィンドウを破棄してもよい。
//! - ただし、処理の中で自分のウィンドウを破棄すると、入れ子で届く `WM_DESTROY` と `WM_NCDESTROY`
//!   は処理からは見えない(`DefWindowProcW` に回る)。`WM_DESTROY` で [`post_quit`] などを呼んでいる
//!   ウィンドウは、処理の外で破棄するか、処理の中で破棄したあとに自分で呼ぶこと。
//! - `WM_COMMAND` の lParam(送ってきたコントロール)は、自分の子であることを確かめてから
//!   [`Command::control`] にする。`WM_COMMAND` はほかのプロセスからも任意の lParam で送れるため。
//!   ほかのプロセスのウィンドウは、できることの少ない [`WindowId`] でしか渡さない。
//! - 複数のウィンドウの処理が値を共有する場合(`Rc<RefCell<_>>` など)、入れ子の呼び出しで
//!   借用が重なりうる。共有する側でも `try_borrow_mut` などで守ること。
//!
//! 座標と大きさは物理ピクセル(Per-Monitor V2)。
//!
//! # ほかのプロセスが送る偽のメッセージ
//!
//! `WM_DPICHANGED` の lParam と `WM_DROPFILES` の wParam は、OS が用意したポインターとして読む。同じ権限で動く
//! ほかのプロセスが送る偽物は、すべては見分けられない。ただ、そのプロセスは、もともとこのアプリのメモリを直接書き換えられる。権限の低い
//! プロセスからのものは、OS が止める(UIPI)。

mod data;
mod message;
mod message_loop;

use std::cell::RefCell;
use std::ptr::without_provenance;
use std::rc::Rc;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, InvalidateRect, RDW_ALLCHILDREN, RDW_ERASE,
    RDW_INVALIDATE, RGN_DIFF, RedrawWindow, SetWindowRgn, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect,
    GetForegroundWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IDC_ARROW, IsIconic,
    IsWindowVisible, KillTimer, LWA_ALPHA, LWA_COLORKEY, LoadCursorW, RegisterClassExW,
    SET_WINDOW_POS_FLAGS, SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOZORDER, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer,
    SetWindowDisplayAffinity, SetWindowPos, SetWindowTextW, ShowWindow, WINDOW_DISPLAY_AFFINITY,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_NCCREATE, WM_NCDESTROY, WNDCLASSEXW,
};
use windows::core::{Error, PCWSTR, Result};

pub(super) use self::data::WindowData;
pub use self::message::{Command, Message};
pub use self::message_loop::{PostTarget, post_quit, pump_pending, run_message_loop};
use super::{BASE_DPI, from_wide, from_win_rect, to_wide, to_win_rect};
use crate::types::{Rect, Rgb};

/// クライアント領域の矩形から、枠を含めたウィンドウの矩形を求める。
///
/// 枠の太さは `dpi` に合わせる(AdjustWindowRectExForDpi)。メニューなしのウィンドウ向け。
pub fn adjust_window_rect(
    client: Rect,
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
    dpi: u32,
) -> Result<Rect> {
    let mut rect = to_win_rect(client);
    // SAFETY: rect は書き込める RECT で、呼び出しの間生きている。
    unsafe { AdjustWindowRectExForDpi(&mut rect, style, false, ex_style, dpi) }?;
    Ok(from_win_rect(rect))
}

/// この exe のモジュールハンドル。
pub(super) fn module_instance() -> Result<HINSTANCE> {
    // SAFETY: None を渡すと、呼び出したプロセスの exe のハンドルを返す。参照カウントは増えない。
    unsafe { GetModuleHandleW(None) }.map(HINSTANCE::from)
}

/// 登録済みのウィンドウクラス。プロセスが終わるまで登録したままにする。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowClass {
    atom: u16,
}

impl WindowClass {
    /// ウィンドウクラスを登録する。メッセージは [`create_window`] に渡した処理に届く。
    ///
    /// 背景は塗らない。どのウィンドウも、全面を自分で描くため。カーソルは矢印。
    /// 同じ名前は1つのプロセスで1回だけ登録できる。2回目はエラーになる。
    pub fn register(name: &str) -> Result<Self> {
        let instance = module_instance()?;
        let name = to_wide(name);
        // SAFETY: IDC_ARROW はシステム定義のカーソルの番号。hinstance に None を渡すと
        // システムのカーソルを読み込む。共有のカーソルなので解放しない。
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: PCWSTR(name.as_ptr()),
            ..Default::default()
        };
        // SAFETY: class は初期化済みで、クラス名は呼び出しの間生きている(OS が複製する)。
        // window_proc は WNDPROC の形をしている。
        let atom = unsafe { RegisterClassExW(&class) };
        if atom == 0 {
            return Err(Error::from_thread());
        }
        Ok(Self { atom })
    }
}

/// ウィンドウを作るときの指定。座標と大きさは物理ピクセル。
///
/// トップレベルのウィンドウでは `x`、`y`、`width`、`height` に `CW_USEDEFAULT` も使える。
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowSpec<'a> {
    /// 拡張スタイル(`WS_EX_NOACTIVATE`、`WS_EX_TOPMOST` など)。
    pub ex_style: WINDOW_EX_STYLE,
    /// スタイル(`WS_OVERLAPPED`、`WS_POPUP`、`WS_VISIBLE` など)。
    pub style: WINDOW_STYLE,
    /// タイトル。ボタンやエディットでは表示する文字。
    pub title: &'a str,
    /// 左上の位置(x と y)。子ウィンドウでは親のクライアント座標。
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// 子ウィンドウなら親、トップレベルのウィンドウなら持ち主(なくてよい)。
    pub parent: Option<Window>,
}

/// ウィンドウのメッセージを処理するクロージャ。`None` を返すと `DefWindowProcW` に回す。
type Handler = dyn FnMut(Window, Message) -> Option<isize>;

/// ウィンドウが持つ状態。`Rc` で数え、ウィンドウと処理中の呼び出しがそれぞれ1つずつ持つ。
struct WindowState {
    handler: RefCell<Box<Handler>>,
}

thread_local! {
    /// このスレッドのウィンドウの状態。
    static WINDOWS: WindowData<WindowState> = WindowData::default();
    /// 作っている途中のウィンドウに結び付ける状態。[`create_window`] が置き、`WM_NCCREATE` で受け取る。
    static CREATING: RefCell<Option<Rc<WindowState>>> = RefCell::default();
}

/// [`WindowClass`] のウィンドウを作る。`handler` がこのウィンドウのメッセージを処理する。
///
/// メッセージ処理の決まりはモジュールの説明を参照。`WS_VISIBLE` を付けなければ非表示で作る。
pub fn create_window(
    class: WindowClass,
    spec: &WindowSpec<'_>,
    handler: impl FnMut(Window, Message) -> Option<isize> + 'static,
) -> Result<Window> {
    let instance = module_instance()?;
    let title = to_wide(spec.title);
    CREATING.replace(Some(Rc::new(WindowState {
        handler: RefCell::new(Box::new(handler)),
    })));
    // SAFETY: クラスは登録で得た atom で指定する(MAKEINTATOM)。title は呼び出しの間生きている。
    let created = unsafe {
        CreateWindowExW(
            spec.ex_style,
            PCWSTR(without_provenance::<u16>(usize::from(class.atom))),
            PCWSTR(title.as_ptr()),
            spec.style,
            spec.x,
            spec.y,
            spec.width,
            spec.height,
            spec.parent.map(Window::hwnd),
            None,
            Some(instance),
            None,
        )
    };
    // WM_NCCREATE まで進まずに失敗したなら、まだ残っている。進んでいれば、WM_NCDESTROY で手放している。
    drop(CREATING.take());
    created.map(Window)
}

/// [`WindowClass`] のウィンドウのプロシージャ。
///
/// # Safety
///
/// OS がメッセージとともに呼ぶ。
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let mut state = WindowData::get(&WINDOWS, hwnd);
    if msg == WM_NCCREATE && state.is_none() {
        state = CREATING.take();
        if let Some(state) = &state {
            WindowData::insert(&WINDOWS, hwnd, Rc::clone(state));
        }
    }
    // ないのは、WM_NCCREATE より前(WM_GETMINMAXINFO など)か、WM_NCDESTROY の後。あれば、この呼び出しが終わるまで
    // 持っておく。途中でウィンドウが破棄されても、処理が持つ値はそれまで残る。
    let Some(state) = state else {
        // SAFETY: OS から受け取った引数をそのまま渡す。
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };

    // SAFETY: OS から受け取ったメッセージの引数そのもので、ここで1回だけ読む。ほかのプロセスが送る偽の
    // WM_DPICHANGED と WM_DROPFILES は、モジュールの説明を参照(投げられた WM_DPICHANGED は、message_loop が
    // 捨てる)。
    let message = unsafe { Message::from_raw(hwnd, msg, wparam, lparam) };
    // 処理を呼ぶのは借用できたときだけ。入れ子で届いたメッセージ(借用中)は既定の処理に回す。
    let result = match state.handler.try_borrow_mut() {
        Ok(mut handler) => handler(Window(hwnd), message),
        Err(_) => None,
    };
    if msg == WM_NCDESTROY {
        // 以降このウィンドウのメッセージは既定の処理に回る。
        WindowData::remove(&WINDOWS, hwnd);
    }
    match result {
        Some(value) => LRESULT(value),
        // SAFETY: OS から受け取った引数をそのまま渡す。
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// ウィンドウのハンドル。所有しない(コピーしても、捨てても、ウィンドウは閉じない)。
///
/// すでに破棄されたウィンドウを指していても、各操作は OS が失敗を返すだけで安全。
/// 操作はウィンドウを作ったスレッドから行う(タイマーや破棄は、ほかのスレッドからは失敗する)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window(HWND);

impl Window {
    /// Win32 のハンドル。platform の中で、ほかの API に渡すために使う。
    pub(super) fn hwnd(self) -> HWND {
        self.0
    }

    /// `hwnd` は、自分のウィンドウか、その子であること。ほかのプロセスのものかもしれなければ [`WindowId`] を使う。
    pub(super) fn from_hwnd(hwnd: HWND) -> Self {
        Self(hwnd)
    }

    /// 識別子(ハンドルの値)。[`foreground_window`] と比べるときに使う。
    pub fn id(self) -> WindowId {
        WindowId(self.0)
    }

    /// ウィンドウが置かれたモニターの DPI。取れなければ [`BASE_DPI`]。
    pub fn dpi(self) -> u32 {
        // SAFETY: HWND を渡すだけ。無効なら 0 が返る。
        match unsafe { GetDpiForWindow(self.0) } {
            0 => BASE_DPI,
            dpi => dpi,
        }
    }

    /// クライアント領域の矩形(クライアント座標。左上は 0, 0)。
    pub fn client_rect(self) -> Result<Rect> {
        let mut rect = RECT::default();
        // SAFETY: rect は書き込める RECT で、呼び出しの間生きている。
        unsafe { GetClientRect(self.0, &mut rect) }?;
        Ok(from_win_rect(rect))
    }

    /// 枠を含めたウィンドウの矩形(画面座標)。
    pub fn window_rect(self) -> Result<Rect> {
        let mut rect = RECT::default();
        // SAFETY: rect は書き込める RECT で、呼び出しの間生きている。
        unsafe { GetWindowRect(self.0, &mut rect) }?;
        Ok(from_win_rect(rect))
    }

    /// 位置、大きさ、重なり順を変える(SetWindowPos)。
    ///
    /// `insert_after` には `HWND_TOPMOST` なども使える。変えない項目は `flags`
    /// (`SWP_NOMOVE`、`SWP_NOSIZE`、`SWP_NOZORDER` など)で指定する。
    pub fn set_pos(
        self,
        insert_after: Option<HWND>,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: SET_WINDOW_POS_FLAGS,
    ) -> Result<()> {
        // SAFETY: ハンドルと値を渡すだけで、ポインターを渡さない。
        unsafe { SetWindowPos(self.0, insert_after, x, y, width, height, flags) }
    }

    /// 表示の状態を変える(ShowWindow)。前に表示されていたら true。
    pub fn show(self, command: SHOW_WINDOW_CMD) -> bool {
        // SAFETY: ハンドルと値を渡すだけ。
        unsafe { ShowWindow(self.0, command) }.as_bool()
    }

    /// 位置と大きさを変える。重なり順と前面のウィンドウは変えない。
    pub fn move_to(self, rect: Rect) -> Result<()> {
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        self.set_pos(None, rect.x, rect.y, rect.w, rect.h, flags)
    }

    /// フォーカスを奪わずに表示する。
    pub fn show_no_activate(self) {
        self.show(SW_SHOWNOACTIVATE);
    }

    pub fn hide(self) {
        self.show(SW_HIDE);
    }

    /// 表示されているか(ほかのウィンドウに隠れていても真)。
    pub fn is_visible(self) -> bool {
        // SAFETY: ハンドルを渡すだけ。
        unsafe { IsWindowVisible(self.0) }.as_bool()
    }

    /// 前面に出して入力先にする(SetForegroundWindow)。OS が許さなければ偽。
    pub fn set_foreground(self) -> bool {
        // SAFETY: ハンドルを渡すだけ。
        unsafe { SetForegroundWindow(self.0) }.as_bool()
    }

    /// マウスを捕捉する。ウィンドウの外に出ても、マウスのメッセージが届く(ドラッグ用)。
    /// やめるときは [`super::release_mouse`]。
    pub fn capture_mouse(self) {
        // SAFETY: ハンドルを渡すだけ。戻り値は前に捕捉していたウィンドウ。
        unsafe { SetCapture(self.0) };
    }

    /// ウィンドウを破棄する(DestroyWindow)。子ウィンドウもまとめて破棄される。
    ///
    /// 自分のウィンドウの処理の中から呼んでもよい。ただしそのとき、このウィンドウの `WM_DESTROY` と
    /// `WM_NCDESTROY` は処理に届かない(モジュールの説明を参照)。
    pub fn destroy(self) -> Result<()> {
        // SAFETY: ハンドルを渡すだけ。処理の再入はウィンドウプロシージャが守る。
        unsafe { DestroyWindow(self.0) }
    }

    /// タイトル(ボタンやエディットでは表示する文字)を変える。
    pub fn set_text(self, text: &str) -> Result<()> {
        let text = to_wide(text);
        // SAFETY: text は NUL 終端の UTF-16 で、呼び出しの間生きている。
        unsafe { SetWindowTextW(self.0, PCWSTR(text.as_ptr())) }
    }

    /// タイトル(ボタンやエディットでは表示している文字)。取れなければ空。
    pub fn text(self) -> String {
        // SAFETY: ハンドルを渡すだけ。
        let len = unsafe { GetWindowTextLengthW(self.0) };
        let mut buffer = vec![0u16; usize::try_from(len).unwrap_or(0) + 1];
        // SAFETY: buffer は書き込める領域で、長さは呼び出しに渡る。
        let copied = unsafe { GetWindowTextW(self.0, &mut buffer) };
        let copied = usize::try_from(copied).unwrap_or(0).min(buffer.len());
        from_wide(&buffer[..copied])
    }

    /// クライアント領域全体を描き直す対象にする(InvalidateRect)。WM_PAINT が後で届く。
    pub fn invalidate(self) {
        // SAFETY: ハンドルだけを渡す。矩形は None(全体)。
        let _ = unsafe { InvalidateRect(Some(self.0), None, false) };
    }

    /// 描き直す対象があれば、今すぐ WM_PAINT を届ける(UpdateWindow)。
    pub fn update_now(self) {
        // SAFETY: ハンドルを渡すだけ。
        let _ = unsafe { UpdateWindow(self.0) };
    }

    /// ウィンドウの形から矩形を抜く(SetWindowRgn)。`None` なら抜くのをやめる。
    ///
    /// 抜いた部分は描かれず、クリックは下のウィンドウに届く(マウスを捕捉している間を除く)。
    /// `size` はウィンドウの大きさ、`hole` はウィンドウの左上を原点とする矩形。
    pub fn set_hole(self, size: (i32, i32), hole: Option<Rect>) {
        // SAFETY: 値を渡すだけ。作ったリージョンは、下で OS に渡すか、消す。
        unsafe {
            let Some(hole) = hole else {
                SetWindowRgn(self.0, None, true);
                return;
            };
            let outer = CreateRectRgn(0, 0, size.0, size.1);
            let inner = CreateRectRgn(hole.x, hole.y, hole.right(), hole.bottom());
            CombineRgn(Some(outer), Some(outer), Some(inner), RGN_DIFF);
            let _ = DeleteObject(inner.into());
            // 成功すると outer は OS の持ち物になる。失敗したら自分で消す。
            if SetWindowRgn(self.0, Some(outer), true) == 0 {
                let _ = DeleteObject(outer.into());
            }
        }
    }

    /// タイマーを設定する。`interval_ms` ごとに `WM_TIMER` が `id` 付きで届く。
    ///
    /// 同じ `id` のタイマーがあれば置き換える。
    pub fn set_timer(self, id: usize, interval_ms: u32) -> Result<()> {
        // SAFETY: ハンドルと値を渡すだけ。コールバックは使わない(WM_TIMER で受ける)。
        match unsafe { SetTimer(Some(self.0), id, interval_ms, None) } {
            0 => Err(Error::from_thread()),
            _ => Ok(()),
        }
    }

    /// タイマーを止める。
    pub fn kill_timer(self, id: usize) -> Result<()> {
        // SAFETY: ハンドルと値を渡すだけ。
        unsafe { KillTimer(Some(self.0), id) }
    }

    /// キーボードの入力先にする(SetFocus)。自分のスレッドのウィンドウにだけ効く。
    pub fn set_focus(self) {
        // 戻り値は前の入力先。前に入力先がなかったときも Err になるので見ない。
        // SAFETY: ハンドルを渡すだけ。
        let _ = unsafe { SetFocus(Some(self.0)) };
    }

    /// レイヤードウィンドウ(`WS_EX_LAYERED`)の不透明度を設定する
    /// (SetLayeredWindowAttributes、LWA_ALPHA)。255 で不透明。
    ///
    /// レイヤードウィンドウは、これか UpdateLayeredWindow を呼ぶまで画面に出ない。
    /// `WS_EX_LAYERED` でないウィンドウでは失敗する。
    pub fn set_layered_alpha(self, alpha: u8) -> Result<()> {
        // SAFETY: ハンドルと値を渡すだけ。
        unsafe { SetLayeredWindowAttributes(self.0, COLORREF(0), alpha, LWA_ALPHA) }
    }

    /// レイヤードウィンドウの中で、`key` の色の画素を透明にする(LWA_COLORKEY)。
    /// 透明な画素は、クリックも素通しする。
    pub fn set_layered_color_key(self, key: Rgb) -> Result<()> {
        // SAFETY: ハンドルと値を渡すだけ。
        unsafe { SetLayeredWindowAttributes(self.0, super::gdi::colorref(key), 0, LWA_COLORKEY) }
    }

    /// 画面の取り込みでの扱いを設定する(SetWindowDisplayAffinity)。
    ///
    /// `WDA_EXCLUDEFROMCAPTURE` で、BitBlt や画面共有に写らなくなる(Windows 10 2004 以降)。自分の
    /// 出したものを変化と取り違えず、画面共有の相手にも見せないために使う。`WDA_NONE` で元に戻す。
    /// トップレベルの自分のウィンドウにだけ設定できる。DWM が合成していないときは失敗する。
    pub fn set_display_affinity(self, affinity: WINDOW_DISPLAY_AFFINITY) -> Result<()> {
        // SAFETY: ハンドルと値を渡すだけ。
        unsafe { SetWindowDisplayAffinity(self.0, affinity) }
    }
}

/// ウィンドウの識別子(ハンドルの値)。ほかのプロセスのウィンドウかもしれない。
///
/// ほかのアプリに触れないよう、できることは、比べる、前面に戻す、重なり順の目印にする、だけにする。
/// タイトルや中身を読む手段は用意しない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowId(HWND);

// SAFETY: ハンドルの値を持つだけ。使うのは、どのスレッドから呼んでもよい API(前面に戻す、重なり順の目印に
// する、target_window の読むだけのもの)に限る。
unsafe impl Send for WindowId {}

impl WindowId {
    pub(super) fn from_hwnd(hwnd: HWND) -> Self {
        Self(hwnd)
    }

    pub(super) fn hwnd(self) -> HWND {
        self.0
    }

    /// 前面に戻す(SetForegroundWindow)。範囲の選択などのあと、利用者が使っていたアプリに入力先を返すため。
    pub fn restore_foreground(self) -> bool {
        // SAFETY: ハンドルを渡すだけ。もうないウィンドウなら失敗するだけ。
        unsafe { SetForegroundWindow(self.0) }.as_bool()
    }
}

/// 最小化されているか。
pub fn is_minimized(window: Window) -> bool {
    // SAFETY: ハンドルを渡すだけ。
    unsafe { IsIconic(window.hwnd()) }.as_bool()
}

/// 子ウィンドウも含めて、全体を描き直す対象にする。
pub fn redraw_all(window: Window) {
    let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
    // SAFETY: ハンドルと値を渡すだけ。矩形とリージョンは None(全体)。
    let _ = unsafe { RedrawWindow(Some(window.hwnd()), None, None, flags) };
}

/// 前面のウィンドウ(GetForegroundWindow)。切り替えの途中などで、ないときは `None`。
pub fn foreground_window() -> Option<WindowId> {
    // SAFETY: 引数なし。
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_invalid()).then_some(WindowId(hwnd))
}

#[cfg(test)]
mod tests;

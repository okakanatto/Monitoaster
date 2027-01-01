//! platform/window の単体試験。

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::without_provenance_mut;

use super::message::{high_word, low_word};
use super::*;
use crate::platform::{ControlClass, create_control};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_LEFT, VK_RETURN, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CREATESTRUCTW, IsWindow, PostMessageW, SendMessageW, WM_CLOSE, WM_COMMAND,
    WM_CREATE, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN, WS_OVERLAPPEDWINDOW,
};

/// wParam を下位と上位の16ビット(WM_COMMAND の番号と通知コード)に分ける。
#[test]
fn message_words_split_wparam() {
    assert_eq!(low_word(0x1234_5678), 0x5678);
    assert_eq!(high_word(0x1234_5678), 0x1234);
}

/// 解放されたら立つ旗。処理(クロージャ)に持たせ、解放の時期を調べる。
struct DropFlag(Rc<Cell<bool>>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

fn hidden_spec() -> WindowSpec<'static> {
    WindowSpec {
        style: WS_OVERLAPPEDWINDOW,
        title: "test",
        width: 200,
        height: 100,
        ..Default::default()
    }
}

fn is_window(window: Window) -> bool {
    // SAFETY: ハンドルを渡すだけ。
    unsafe { IsWindow(Some(window.hwnd())) }.as_bool()
}

fn send(window: Window, msg: u32) -> LRESULT {
    // SAFETY: 引数を持たないメッセージを自分のスレッドのウィンドウに送るだけ。
    unsafe { SendMessageW(window.hwnd(), msg, None, None) }
}

/// 処理が最初に受け取るのは WM_NCCREATE。それより前のメッセージは既定の処理に回る。
/// 外から破棄すると、処理は WM_DESTROY と WM_NCDESTROY を受け取り、その後で解放される。
#[test]
fn handler_sees_nccreate_first_and_is_freed_after_ncdestroy() {
    let class = WindowClass::register("Monitoaster.Test.Lifecycle").expect("登録");
    let log = Rc::new(RefCell::new(Vec::new()));
    let dropped = Rc::new(Cell::new(false));
    let flag = DropFlag(Rc::clone(&dropped));
    let seen = Rc::clone(&log);
    let window = create_window(class, &hidden_spec(), move |_, message| {
        let _ = &flag;
        seen.borrow_mut().push(message.id());
        None
    })
    .expect("作成");
    assert_eq!(log.borrow().first(), Some(&WM_NCCREATE));
    assert!(log.borrow().contains(&WM_CREATE));
    assert!(!dropped.get());

    window.destroy().expect("破棄");
    assert!(!is_window(window));
    assert!(log.borrow().contains(&WM_DESTROY));
    assert_eq!(log.borrow().last(), Some(&WM_NCDESTROY));
    assert!(dropped.get());
}

/// 記録用の印。破棄が通り、その時点で処理が持つ値が生きていたこと。
const AFTER_DESTROY: u32 = u32::MAX;

/// 処理の中で自分を破棄しても、入れ子の WM_DESTROY / WM_NCDESTROY は処理に入らず、
/// 処理(クロージャ)は外側の呼び出しが終わってから解放される。
#[test]
fn destroying_self_inside_handler_is_safe() {
    let class = WindowClass::register("Monitoaster.Test.Reentry").expect("登録");
    let log = Rc::new(RefCell::new(Vec::new()));
    let dropped = Rc::new(Cell::new(false));
    let flag = DropFlag(Rc::clone(&dropped));
    let seen = Rc::clone(&log);
    let window = create_window(class, &hidden_spec(), move |window, message| {
        seen.borrow_mut().push(message.id());
        if message.id() == WM_CLOSE {
            // ここで panic すると呼び出し元(OS)を越えられずに止まるので、結果は記録して外で確かめる。
            let destroyed = window.destroy().is_ok();
            // 破棄の後も、処理が持つ値はまだ生きている。
            let alive = !flag.0.get();
            seen.borrow_mut()
                .push(if destroyed && alive { AFTER_DESTROY } else { 0 });
            return Some(0);
        }
        None
    })
    .expect("作成");

    assert_eq!(send(window, WM_CLOSE), LRESULT(0));
    assert!(!is_window(window));
    let log = log.borrow();
    let close = log.iter().position(|&m| m == WM_CLOSE).expect("WM_CLOSE");
    assert_eq!(&log[close..], &[WM_CLOSE, AFTER_DESTROY]);
    assert!(!log.contains(&WM_NCDESTROY));
    assert!(dropped.get());
}

/// ほかのプロセスが投げた WM_DPICHANGED は処理に渡さない(引数のポインターを読まない)。
#[test]
fn posted_dpi_change_is_dropped() {
    let class = WindowClass::register("Monitoaster.Test.PostedDpi").expect("登録");
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&log);
    let window = create_window(class, &hidden_spec(), move |_, message| {
        seen.borrow_mut().push(message.id());
        None
    })
    .expect("作成");
    // SAFETY: 値を渡すだけ。Windows では、ポインターを含むとして断られることがある。それでもよい。
    let _ = unsafe { PostMessageW(Some(window.hwnd()), WM_DPICHANGED, WPARAM(0), LPARAM(1)) };
    PostTarget::from(window).post(WM_CLOSE + 0x7000);
    assert!(pump_pending());
    assert!(log.borrow().contains(&(WM_CLOSE + 0x7000)));
    assert!(!log.borrow().contains(&WM_DPICHANGED));
    window.destroy().expect("破棄");
}

/// できあがったウィンドウに、ほかのプロセスが WM_NCCREATE を送ってきても、処理は結び直さない。中のポインターも
/// 読まない。
#[test]
fn a_forged_nccreate_changes_nothing() {
    let class = WindowClass::register("Monitoaster.Test.ForgedCreate").expect("登録");
    let count = Rc::new(Cell::new(0));
    let seen = Rc::clone(&count);
    let window = create_window(class, &hidden_spec(), move |_, message| {
        seen.set(seen.get() + usize::from(message.id() == WM_NCCREATE));
        None
    })
    .expect("作成");
    let forged = CREATESTRUCTW {
        lpCreateParams: without_provenance_mut::<c_void>(1),
        ..Default::default()
    };
    let lparam = LPARAM((&raw const forged).addr().cast_signed());
    // SAFETY: lparam の指す forged は、呼び出しの間生きている。
    unsafe { SendMessageW(window.hwnd(), WM_NCCREATE, None, Some(lparam)) };
    assert_eq!(count.get(), 2);
    window.destroy().expect("破棄");
    assert_eq!(Rc::strong_count(&count), 1);
}

/// Enter と Space は、押し続けても1回だけ届く。矢印は繰り返し届く。文字を入れる欄の空白も、続けて入る。
#[test]
fn held_enter_and_space_count_once() {
    let class = WindowClass::register("Monitoaster.Test.Held").expect("登録");
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&log);
    let window = create_window(class, &hidden_spec(), move |_, message| {
        if message.id() == WM_KEYDOWN {
            seen.borrow_mut().push(message.wparam());
        }
        None
    })
    .expect("作成");
    let spec = WindowSpec {
        parent: Some(window),
        ..hidden_spec()
    };
    let edit = create_control(
        ControlClass::Edit,
        1,
        &WindowSpec {
            style: WINDOW_STYLE(0),
            title: "",
            ..spec
        },
    )
    .expect("エディット");
    let press = |to: Window, key: VIRTUAL_KEY, lparam: isize| {
        let key = WPARAM(usize::from(key.0));
        // SAFETY: 値を渡すだけ。
        unsafe { PostMessageW(Some(to.hwnd()), WM_KEYDOWN, key, LPARAM(lparam)) }.expect("送る");
    };
    for key in [VK_RETURN, VK_SPACE, VK_LEFT] {
        for lparam in [1, 1 | 1 << 30, 1 | 1 << 30] {
            press(window, key, lparam);
        }
    }
    for lparam in [1, 1 | 1 << 30, 1 | 1 << 30] {
        press(edit, VK_SPACE, lparam);
    }
    // 2回目は、キーから作られた WM_CHAR の分。
    assert!(pump_pending() && pump_pending());
    let keys = [VK_RETURN, VK_SPACE, VK_LEFT, VK_LEFT, VK_LEFT];
    assert_eq!(*log.borrow(), keys.map(|key| usize::from(key.0)));
    assert_eq!(edit.text(), "   ");
    window.destroy().expect("破棄");
}

/// WM_CREATE で -1 を返すと作成は失敗し、処理は解放される。
#[test]
fn failing_wm_create_frees_handler() {
    let class = WindowClass::register("Monitoaster.Test.CreateFails").expect("登録");
    let dropped = Rc::new(Cell::new(false));
    let flag = DropFlag(Rc::clone(&dropped));
    let result = create_window(class, &hidden_spec(), move |_, message| {
        let _ = &flag;
        (message.id() == WM_CREATE).then_some(-1)
    });
    assert!(result.is_err());
    assert!(dropped.get());
}

/// WM_NCCREATE で 0 を返すと作成は失敗する。続けて届く WM_NCDESTROY で処理は解放される。
#[test]
fn failing_wm_nccreate_frees_handler() {
    let class = WindowClass::register("Monitoaster.Test.NcCreateFails").expect("登録");
    let dropped = Rc::new(Cell::new(false));
    let flag = DropFlag(Rc::clone(&dropped));
    let result = create_window(class, &hidden_spec(), move |_, message| {
        let _ = &flag;
        (message.id() == WM_NCCREATE).then_some(0)
    });
    assert!(result.is_err());
    assert!(dropped.get());
}

/// 子コントロールを作り、文字の読み書きとタイマーが使える。
#[test]
fn control_text_and_timer() {
    let class = WindowClass::register("Monitoaster.Test.Controls").expect("登録");
    let parent = create_window(class, &hidden_spec(), |_, _| None).expect("親");
    let edit = create_control(
        ControlClass::Edit,
        101,
        &WindowSpec {
            title: "範囲 220 × 48 px",
            width: 150,
            height: 24,
            parent: Some(parent),
            ..Default::default()
        },
    )
    .expect("エディット");
    assert_eq!(edit.text(), "範囲 220 × 48 px");
    edit.set_text("監視中").expect("文字の設定");
    assert_eq!(edit.text(), "監視中");

    parent.set_timer(7, 1000).expect("タイマー");
    parent.kill_timer(7).expect("タイマーの停止");
    parent.destroy().expect("破棄");
    assert!(!is_window(edit));
}

/// WM_COMMAND の lParam は、自分の子のコントロールのときだけ Command::control になる。
/// 別のトップレベルウィンドウを指す lParam や、0(メニュー)では None。
#[test]
fn command_control_requires_own_child() {
    let class = WindowClass::register("Monitoaster.Test.CommandControl").expect("登録");
    let commands = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&commands);
    let parent = create_window(class, &hidden_spec(), move |_, message| {
        let command = message.command()?;
        seen.borrow_mut().push(command);
        Some(0)
    })
    .expect("親");
    let button = create_control(
        ControlClass::Button,
        42,
        &WindowSpec {
            title: "ボタン",
            width: 80,
            height: 24,
            parent: Some(parent),
            ..Default::default()
        },
    )
    .expect("ボタン");
    let other = create_window(class, &hidden_spec(), |_, _| None).expect("別のウィンドウ");
    // 作成のときに届いたものは見ない。
    commands.borrow_mut().clear();

    let clicked = BN_CLICKED as u16;
    let send_command = |control: HWND| {
        let wparam = (usize::from(clicked) << 16) | 42;
        // SAFETY: WM_COMMAND の引数は数値とハンドルで、ポインターとしては読まれない。
        // 送り先は自分のスレッドのウィンドウ。
        unsafe {
            SendMessageW(
                parent.hwnd(),
                WM_COMMAND,
                Some(WPARAM(wparam)),
                Some(LPARAM(control.0.addr() as isize)),
            )
        };
    };
    send_command(button.hwnd());
    send_command(other.hwnd());
    send_command(HWND::default());

    let expected = |control| Command {
        id: 42,
        code: clicked,
        control,
    };
    assert_eq!(
        *commands.borrow(),
        [expected(Some(button)), expected(None), expected(None)]
    );
    other.destroy().expect("別のウィンドウの破棄");
    parent.destroy().expect("破棄");
}

/// 同じ名前のクラスは2回登録できない。
#[test]
fn registering_same_class_twice_fails() {
    WindowClass::register("Monitoaster.Test.Twice").expect("1回目");
    assert!(WindowClass::register("Monitoaster.Test.Twice").is_err());
}

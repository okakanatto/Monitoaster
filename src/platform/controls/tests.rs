//! platform/controls の単体試験。

use std::cell::Cell;
use std::rc::Rc;

use super::hook::hooked_controls;
use super::*;
use crate::platform::{WindowClass, create_window};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_OWNERDRAW, DLGC_HASSETSEL, DLGC_WANTALLKEYS, DLGC_WANTTAB, ES_MULTILINE, WINDOW_STYLE,
    WM_GETDLGCODE, WS_POPUP, WS_VISIBLE,
};

fn parent(class: &str) -> Window {
    let class = WindowClass::register(class).expect("登録");
    let spec = WindowSpec {
        style: WS_POPUP,
        width: 400,
        height: 300,
        ..Default::default()
    };
    create_window(class, &spec, |_, _| None).expect("親")
}

fn spec(parent: Window, style: u32) -> WindowSpec<'static> {
    WindowSpec {
        style: WINDOW_STYLE(style),
        width: 120,
        height: 100,
        parent: Some(parent),
        ..Default::default()
    }
}

/// キーの組み合わせは、HKM_GETHOTKEY と HKM_SETHOTKEY の形と往復できる。矢印などには拡張キーの印を付ける。
#[test]
fn keys_round_trip_through_hotkey_word() {
    let keys = Keys {
        ctrl: true,
        alt: true,
        shift: false,
        vk: b'R',
    };
    assert_eq!(keys.to_word(), 0x0652);
    assert_eq!(Keys::from_word(0x0652), keys);
    let left = Keys {
        ctrl: true,
        vk: 0x25,
        ..Default::default()
    };
    assert_eq!(left.to_word(), 0x0A25);
    assert_eq!(Keys::from_word(left.to_word()), left);
    assert_eq!(Keys::from_word(0), Keys::default());
}

/// 拡張キーの印を付けるのは、PageUp から下矢印までの8つと、Insert と Delete だけ。
#[test]
fn only_navigation_keys_are_extended() {
    let extended: Vec<u8> = (0..=u8::MAX).filter(|vk| is_extended_key(*vk)).collect();
    let expected: Vec<u8> = (0x21..=0x28).chain([0x2D, 0x2E]).collect();
    assert_eq!(extended, expected);
}

/// スライダーの位置とホットキーの組み合わせを、書いて読める。
#[test]
fn common_controls_hold_values() {
    init_common_controls().expect("初期化");
    let parent = parent("Monitoaster.Test.CommonControls");
    let make = |kind, style| create_common_control(kind, 1, &spec(parent, style)).expect("作成");

    let slider = make(CommonControl::Trackbar, 0);
    slider.set_slider_range(120, 10);
    slider.set_slider(24);
    assert_eq!(slider.slider(), 24);
    slider.set_slider(500);
    assert_eq!(slider.slider(), 120);

    let hotkey = make(CommonControl::HotKey, 0);
    let keys = Keys {
        ctrl: true,
        alt: true,
        shift: false,
        vk: b'W',
    };
    hotkey.set_keys(keys);
    assert_eq!(hotkey.keys(), keys);

    parent.destroy().expect("破棄");
    // 破棄したあとに触っても、失敗するだけ。
    assert_eq!(slider.slider(), 0);
    assert_eq!(slider.text(), "");
}

/// 読み取り専用の複数行の欄は、Tab、Enter、Esc を IsDialogMessage に任せる。
#[test]
fn read_only_text_leaves_dialog_keys_alone() {
    let parent = parent("Monitoaster.Test.ReadOnlyText");
    let edit = |hook| {
        let spec = spec(parent, ES_MULTILINE.cast_unsigned());
        let edit = Control::from(create_control(ControlClass::Edit, 1, &spec).expect("欄"));
        edit.hook_keys(hook).expect("キー");
        edit.send(WM_GETDLGCODE, 0, 0) as u32
    };
    assert_ne!(edit(KeyHook::TabOnly) & DLGC_WANTALLKEYS, 0);
    let code = edit(KeyHook::ReadOnlyText);
    assert_eq!(code & (DLGC_WANTALLKEYS | DLGC_WANTTAB | DLGC_HASSETSEL), 0);
    assert_ne!(code, 0);
    parent.destroy().expect("破棄");
}

/// キーを先に扱うようにしても、破棄で後始末され、元の処理は最後まで働く。
#[test]
fn hooks_are_released_with_the_control() {
    let parent = parent("Monitoaster.Test.Hooks");
    for _ in 0..100 {
        let spec = spec(parent, 0);
        let window = create_control(ControlClass::Edit, 1, &spec).expect("欄");
        let control = Control::from(window);
        control.hook_keys(KeyHook::TabOnly).expect("キー");
        control.set_text("文字");
        assert_eq!(control.text(), "文字");
        assert_eq!(hooked_controls(), 1);
        window.destroy().expect("破棄");
        assert_eq!(hooked_controls(), 0);
    }
    parent.destroy().expect("破棄");
}

/// 2回呼んでも、前の処理を自分自身に差し替えない(差し替えると、呼び出しが終わらない)。もうないコントロールにも
/// 結び付けない。
#[test]
fn a_control_is_hooked_only_once() {
    let parent = parent("Monitoaster.Test.HookedOnce");
    let window = create_control(ControlClass::Edit, 1, &spec(parent, 0)).expect("欄");
    let control = Control::from(window);
    control.hook_keys(KeyHook::TabOnly).expect("キー");
    assert!(control.hook_keys(KeyHook::ReadOnlyText).is_err());
    control.set_text("文字");
    assert_eq!(control.text(), "文字");
    parent.destroy().expect("破棄");
    assert!(control.hook_keys(KeyHook::TabOnly).is_err());
    assert_eq!(hooked_controls(), 0);
}

/// 描いている途中でコントロールを破棄しても、描くための処理は、描き終えるまで残る。
#[test]
fn destroying_while_drawing_is_safe() {
    let parent = parent("Monitoaster.Test.DestroyedWhileDrawing");
    let style = WS_VISIBLE.0 | BS_OWNERDRAW.cast_unsigned();
    let window = create_control(ControlClass::Button, 1, &spec(parent, style)).expect("ボタン");
    let held = Rc::new(Cell::new(0));
    let drawn = Rc::clone(&held);
    Control::from(window)
        .skin(DoubleClick::PressesOnce, move |_, _, _| {
            window.destroy().expect("破棄");
            drawn.set(drawn.get() + 1);
        })
        .expect("見た目");
    parent.show_no_activate();
    Control::from(window).invalidate();
    window.update_now();
    assert_eq!(held.get(), 1);
    // 描き終えたあとで、処理も手放している。
    assert_eq!((Rc::strong_count(&held), hooked_controls()), (1, 0));
    parent.destroy().expect("破棄");
}

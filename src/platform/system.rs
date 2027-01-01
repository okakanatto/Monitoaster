//! OS の状態と通知: ホットキー、画面ロック、時刻、発表中かどうかなど。
//!
//! どれも、OS の状態を読むか、自分のウィンドウに登録するだけ。ほかのアプリには触れない。hub と app が
//! 主に使う。

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetThreadDesktop,
    GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetLastInputInfo, HOT_KEY_MODIFIERS, LASTINPUTINFO, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    RegisterWindowMessageW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW,
};
use windows::core::{PCWSTR, Result};

use super::{Window, from_wide, to_wide};
use crate::hotkey::HotKey;
use crate::types::ClockTime;

/// GetDriveType の「ネットワークドライブ」(DRIVE_REMOTE)。この定数のためだけに feature を増やさない。
const DRIVE_REMOTE: u32 = 4;

/// 現地の日付と時刻。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    /// 年、月、日。日付が変わったかを見るため。
    pub date: (u16, u16, u16),
    /// 時、分、秒。
    pub clock: ClockTime,
}

/// 今の現地の日付と時刻。
pub fn local_time() -> LocalTime {
    // SAFETY: 引数なし。値を返すだけ。
    let t = unsafe { GetLocalTime() };
    let byte = |v: u16| u8::try_from(v).unwrap_or(0);
    LocalTime {
        date: (t.wYear, t.wMonth, t.wDay),
        clock: ClockTime {
            hour: byte(t.wHour),
            minute: byte(t.wMinute),
            second: byte(t.wSecond),
        },
    }
}

/// ホットキーを登録する。`WM_HOTKEY` が `id` 付きで `window` に届く。
///
/// ほかのアプリへの入力を見ないよう、フックではなく RegisterHotKey を使う。ほかのアプリが使っている
/// 組み合わせなら失敗する。押し続けても1回だけ届く(MOD_NOREPEAT)。
pub fn register_hotkey(window: Window, id: i32, key: HotKey) -> Result<()> {
    let mut modifiers = HOT_KEY_MODIFIERS(0);
    for (pressed, flag) in [
        (key.ctrl, MOD_CONTROL),
        (key.alt, MOD_ALT),
        (key.shift, MOD_SHIFT),
    ] {
        if pressed {
            modifiers |= flag;
        }
    }
    register(window, id, modifiers, u32::from(key.vk()))
}

/// 修飾なしの Esc を登録する。その間はほかのアプリに Esc が届かないので、エフェクトの間だけ使う。
pub fn register_escape(window: Window, id: i32) -> Result<()> {
    register(window, id, HOT_KEY_MODIFIERS(0), u32::from(VK_ESCAPE.0))
}

fn register(window: Window, id: i32, modifiers: HOT_KEY_MODIFIERS, vk: u32) -> Result<()> {
    // SAFETY: ハンドルと値を渡すだけ。
    unsafe { RegisterHotKey(Some(window.hwnd()), id, modifiers | MOD_NOREPEAT, vk) }
}

/// ホットキーの登録を外す。登録していなければ何も起きない。
pub fn unregister_hotkey(window: Window, id: i32) {
    // SAFETY: ハンドルと値を渡すだけ。
    let _ = unsafe { UnregisterHotKey(Some(window.hwnd()), id) };
}

/// 画面ロックや切断の通知(`WM_WTSSESSION_CHANGE`)を `window` に届けてもらう。その間、監視を一時停止するため。
pub fn register_session_notification(window: Window) -> Result<()> {
    // SAFETY: ハンドルと値を渡すだけ。
    unsafe { WTSRegisterSessionNotification(window.hwnd(), NOTIFY_FOR_THIS_SESSION) }
}

/// [`register_session_notification`] をやめる。ウィンドウを破棄する前に呼ぶ。
pub fn unregister_session_notification(window: Window) {
    // SAFETY: ハンドルを渡すだけ。
    let _ = unsafe { WTSUnRegisterSessionNotification(window.hwnd()) };
}

/// 発表中か、全画面のアプリを使っているか(SHQueryUserNotificationState)。その間は、音とエフェクトを控える。
pub fn is_presenting_or_full_screen() -> bool {
    // SAFETY: 引数なし。値を返すだけ。
    let state = unsafe { SHQueryUserNotificationState() };
    state.is_ok_and(|s| {
        matches!(
            s,
            QUNS_BUSY | QUNS_PRESENTATION_MODE | QUNS_RUNNING_D3D_FULL_SCREEN
        )
    })
}

/// ハイコントラスト(Windows 11 の「コントラスト テーマ」)を使っているか。
pub fn is_high_contrast() -> bool {
    let mut info = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: info は大きさを設定した構造体で、呼び出しの間生きている。
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&raw mut info).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && info.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// 利用者が最後にキーボードかマウスを操作した時刻(システムが起動してからのミリ秒)。
///
/// 何を操作したかは分からない、読むだけの API。前に読んだ値と違えば、その間に操作があった。
pub fn last_input() -> Option<u32> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: info は大きさを設定した構造体で、呼び出しの間生きている。
    unsafe { GetLastInputInfo(&mut info) }
        .as_bool()
        .then_some(info.dwTime)
}

/// ドライブ文字がネットワークドライブか。WAV ファイルを読むために、サーバーへ接続しないよう調べる。
pub fn is_remote_drive(letter: char) -> bool {
    let root = to_wide(&format!("{letter}:\\"));
    // SAFETY: root は NUL 終端の UTF-16 で、呼び出しの間生きている。
    unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_REMOTE }
}

/// 入力を受けているデスクトップが、このアプリのいるデスクトップか。
///
/// UAC の確認画面や画面ロックの間は、別のデスクトップに切り替わっていて、取り込んでも黒くなるなど
/// 当てにならない。
pub fn is_own_desktop_active() -> bool {
    // SAFETY: 値を渡すだけ。開けたら下で閉じる。
    let input = unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) };
    // 保護されたデスクトップ(UAC、ロック画面)は、開くこと自体が拒まれる。
    let Ok(input) = input else {
        return false;
    };
    // SAFETY: 今のスレッドの番号を渡すだけ。返るハンドルは閉じない(所有しない)。
    let own = unsafe { GetThreadDesktop(GetCurrentThreadId()) };
    let same = match own.and_then(|own| desktop_name(HANDLE(own.0))) {
        Ok(own) => desktop_name(HANDLE(input.0)).is_ok_and(|input| input == own),
        // 自分の名前は、ふつう必ず取れる。取れなければ比べられないが、開けたので、保護されたものではない。
        Err(_) => true,
    };
    // SAFETY: 上で開いたもの。
    let _ = unsafe { CloseDesktop(input) };
    same
}

/// デスクトップの名前(`Default` など)。
fn desktop_name(desktop: HANDLE) -> Result<String> {
    let mut name = [0u16; 64];
    // SAFETY: name は書き込める領域で、大きさ(バイト)を渡している。
    unsafe {
        GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        )
    }?;
    Ok(from_wide(&name))
}

/// 名前で登録したメッセージの番号(RegisterWindowMessage)。同じ名前なら、どのプロセスでも同じ番号になる。
/// 登録できなければ 0(どのメッセージとも一致しない)。
pub(super) fn registered_message(name: &str) -> u32 {
    let name = to_wide(name);
    // SAFETY: name は NUL 終端の UTF-16 で、呼び出しの間生きている。
    unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) }
}

/// エクスプローラーがタスクバーを作り直したときに、全部のトップレベルウィンドウへ届くメッセージ。
pub fn taskbar_created_message() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    *ID.get_or_init(|| registered_message("TaskbarCreated"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::show_request_message;

    /// 時刻は 0:00:00〜23:59:59 に収まる。
    #[test]
    fn local_time_is_in_range() {
        let now = local_time();
        assert!(now.clock.hour < 24 && now.clock.minute < 60 && now.clock.second < 60);
        assert!((1..=12).contains(&now.date.1) && (1..=31).contains(&now.date.2));
    }

    /// 試験はふつうのデスクトップで動くので、自分のデスクトップが入力を受けている。
    #[test]
    fn own_desktop_is_active_in_tests() {
        assert!(is_own_desktop_active());
    }

    /// 登録したメッセージの番号は、別の名前なら違い、何度聞いても同じ。
    #[test]
    fn registered_messages_are_distinct_and_stable() {
        let (a, b) = (taskbar_created_message(), show_request_message());
        assert!(a != 0 && b != 0 && a != b);
        assert_eq!((a, b), (taskbar_created_message(), show_request_message()));
    }

    /// 起動ドライブはネットワークドライブではない。
    #[test]
    fn system_drive_is_not_remote() {
        assert!(!is_remote_drive('C'));
    }
}

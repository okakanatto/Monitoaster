//! 多重起動したときの動き。すでに動いているかを名前付きミューテックスで調べ([`acquire_instance`])、
//! 動いていれば、前面に出すよう頼む([`request_show`])。
//!
//! 頼む方は app が起動時に、頼まれる方は hub が使う。触れるのは、もう1つの Monitoaster だけ。

use std::sync::OnceLock;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM,
    SetLastError, WIN32_ERROR, WPARAM,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ChangeWindowMessageFilterEx, FindWindowW, GetWindowThreadProcessId,
    MSGFLT_ALLOW, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
};
use windows::core::{PCWSTR, Result};

use super::system::registered_message;
use super::{Window, taskbar_created_message, to_wide};

/// [`request_show`] で、返事を待つ上限(ミリ秒)。相手が固まっていれば、これより早く諦める(SMTO_ABORTIFHUNG)。
const REPLY_LIMIT_MS: u32 = 2_000;

/// 多重起動の検出結果。
#[must_use]
pub enum Instance {
    /// 最初の1つ。[`InstanceLock`] を持っている間、ほかの起動からは [`Instance::AlreadyRunning`] に見える。
    First(InstanceLock),
    /// 同じ名前で、すでに別の起動が動いている。
    AlreadyRunning,
}

/// 多重起動の検出に使うミューテックスのハンドル。捨てると閉じる。
///
/// アプリが動いている間は持ち続けること(`let _ = ...` で受けると、すぐに閉じてしまう)。
#[must_use = "持っている間だけ多重起動を検出できる"]
pub struct InstanceLock(HANDLE);

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // SAFETY: self.0 は CreateMutexW が返した有効なハンドルで、ここでだけ閉じる。
        // 閉じられなくても、プロセスの終了時に OS が閉じるので結果は見ない。
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// 名前付きミューテックスで、同じ名前の起動がすでに動いているかを調べる。
///
/// `name` は `Local\` で始まる、アプリに固有の名前にする(ログオンセッションの中だけで見える)。
/// 管理者権限で動いている方が作ったなどで、同じ名前のミューテックスを開けない場合も、すでに動いて
/// いるとみなす。
pub fn acquire_instance(name: &str) -> Result<Instance> {
    let name = to_wide(name);
    // CreateMutexW は既存のミューテックスを開いたときに ERROR_ALREADY_EXISTS を設定する。
    // 新しく作ったときに最後のエラーを消すとは文書に書かれていないので、先に消しておく。
    // SAFETY: スレッドの最後のエラーを設定するだけ。
    unsafe { SetLastError(WIN32_ERROR(0)) };
    // SAFETY: name は NUL 終端の UTF-16 で、呼び出しの間生きている。セキュリティ属性は既定(None)。
    let created = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) };
    // windows クレートの CreateMutexW は、成功時は Ok(handle) を返すだけで最後のエラーに触れない
    // (失敗時にだけ Error::from_thread で読む)。ここで読む値は CreateMutexW が設定したもの。
    // 間に最後のエラーを変える呼び出し(メモリ確保など)を挟まないこと。
    // SAFETY: スレッドの最後のエラーを読むだけ。
    let last_error = unsafe { GetLastError() };
    match created {
        Ok(handle) => {
            let lock = InstanceLock(handle);
            if last_error == ERROR_ALREADY_EXISTS {
                // 開いただけのハンドルは要らない。lock の Drop で閉じる。
                Ok(Instance::AlreadyRunning)
            } else {
                Ok(Instance::First(lock))
            }
        }
        Err(error) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => {
            Ok(Instance::AlreadyRunning)
        }
        Err(error) => Err(error),
    }
}

/// もう1つの起動から「前面に出して」と頼まれたときに届くメッセージ。wParam は、頼んだ方の版([`version`])。
pub fn show_request_message() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    *ID.get_or_init(|| registered_message("Monitoaster.Show-24E6DD02-4A51-4532-8102-0437BDC2448E"))
}

/// 管理者として動いているときも、ふつうの権限のプロセスから届く [`show_request_message`] と
/// [`taskbar_created_message`] を受け取れるようにする。
///
/// 許すのはこの2つのメッセージだけ。引数は、版を表す数として比べるほかには使わない。管理者として
/// 動いていなければ、何も変わらない。
pub fn accept_requests_from_lower_privilege(window: Window) {
    for message in [show_request_message(), taskbar_created_message()] {
        if message != 0 {
            // SAFETY: 自分のウィンドウのハンドルと値を渡すだけ。結果の詳しい情報は受け取らない(None)。
            let _ =
                unsafe { ChangeWindowMessageFilterEx(window.hwnd(), message, MSGFLT_ALLOW, None) };
        }
    }
}

/// この exe の版を表す数。新しいほど大きい。
pub fn version() -> usize {
    let parts = env!("CARGO_PKG_VERSION").split('.');
    parts.fold(0, |sum, part| sum * 1_000 + part.parse().unwrap_or(0))
}

/// [`request_show`] への、動いている方の返事。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(isize)]
pub enum Reply {
    /// 前面に出る。頼んだ方は起動をやめる。
    Shown = 1,
    /// 頼んだ方が新しいので、自分は終わる。
    Leaving = 2,
}

/// 動いている方の中継ウィンドウ(hub。クラス名 `class_name`)に、自分の版 `version` を伝え、前面に出すよう頼む。
///
/// 前面に出す権利は、利用者に起動されたばかりのこちらが持っているので、先に譲る。
/// 見つからない、または送れない(管理者権限で動いているなど)なら `None`。
pub fn request_show(class_name: &str, version: usize) -> Option<Reply> {
    let class_name = to_wide(class_name);
    // SAFETY: class_name は NUL 終端の UTF-16 で、呼び出しの間生きている。
    let hwnd = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) }.ok()?;
    let mut process = 0u32;
    // SAFETY: process は書き込める u32 で、呼び出しの間生きている。
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        // 譲れなくても、タスクバーのボタンが点滅するだけなので続ける。
        let _ = AllowSetForegroundWindow(process);
    }
    let message = Some(show_request_message()).filter(|&message| message != 0)?;
    let mut reply = 0usize;
    // SAFETY: ハンドルと値を渡すだけで、引数はポインターを含まない。reply は書き込める usize で、呼び出しの間
    // 生きている。
    let answered = unsafe {
        SendMessageTimeoutW(
            hwnd,
            message,
            WPARAM(version),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            REPLY_LIMIT_MS,
            Some(&mut reply),
        )
    };
    if answered.0 != 0 && reply == Reply::Leaving as usize {
        return Some(Reply::Leaving);
    }
    if answered.0 != 0 && reply == Reply::Shown as usize {
        return Some(Reply::Shown);
    }
    // 時間内に答えられなかった。版は伝えず、前面に出すことだけを頼んでおく。
    // SAFETY: ハンドルと値を渡すだけ。引数は 0 で、ポインターを含まない。
    unsafe { PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0)) }.ok()?;
    Some(Reply::Shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2つ目は「動いている」になる。1つ目を手放したら、また最初の1つになれる。
    #[test]
    fn second_acquire_sees_first_until_released() {
        let name = "Local\\Monitoaster-test-6F1C2B7E-instance";
        let first = acquire_instance(name).expect("1つ目");
        assert!(matches!(first, Instance::First(_)));
        let second = acquire_instance(name).expect("2つ目");
        assert!(matches!(second, Instance::AlreadyRunning));
        drop(first);
        let third = acquire_instance(name).expect("手放したあと");
        assert!(matches!(third, Instance::First(_)));
    }

    /// 動いている方がなければ、頼めなかったことが分かる。
    #[test]
    fn request_show_without_running_instance_is_false() {
        assert_eq!(
            request_show("Monitoaster.Test.NoSuchClass", version()),
            None
        );
    }

    /// 版を表す数は、桁をそろえてつないだもの。
    #[test]
    fn version_grows() {
        let parts = env!("CARGO_PKG_VERSION")
            .split('.')
            .map(str::parse::<usize>);
        let parts: Vec<usize> = parts.map(|part| part.expect("数だけの版")).collect();
        assert!(parts.len() == 3 && parts.iter().all(|&part| part < 1_000));
        assert_eq!(version(), (parts[0] * 1_000 + parts[1]) * 1_000 + parts[2]);
    }
}

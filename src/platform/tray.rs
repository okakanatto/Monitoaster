//! 通知領域(トレイ。タスクバーの右端)のアイコンと Windows の通知。実行時に作るアイコンの絵([`Icon`])も
//! ここで作る。
//!
//! 通知には、Shell_NotifyIcon のバルーン通知を使う。Windows 10 以降ではトーストの見た目で出る。
//! トースト通知の API は、スタートメニューへのショートカット作成などの登録が要るので使わない。
//!
//! アイコンは [`TrayIcon`] を捨てると消す(NIM_DELETE)。消さずにプロセスが終わると、マウスを
//! 重ねるまでアイコンが残るため、終了の前に必ず捨てる。

use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_LARGE_ICON, NIIF_NOSOUND,
    NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT,
    NOTIFY_ICON_MESSAGE, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, HICON, ICONINFO, SM_CXICON, SM_CXSMICON, WM_CONTEXTMENU,
};
use windows::core::{Error, Result};

use super::{Message, Window};
use crate::types::Point;

/// キーボード(Space、Enter)での決定。shellapi.h の `NIN_SELECT | NINF_KEY`。windows クレートにはない。
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// 実行時に作ったアイコン。捨てると消す。
#[derive(Debug)]
pub struct Icon(HICON);

impl Icon {
    /// `size`×`size` の絵から作る。`pixels` は上から下、1画素4バイト(B, G, R, A。ストレートα)。
    pub fn from_bgra(size: u32, pixels: &[u8]) -> Result<Self> {
        let side = i32::try_from(size).unwrap_or(0);
        if side <= 0 || pixels.len() != size as usize * size as usize * 4 {
            return Err(Error::from_hresult(E_FAIL));
        }
        // 1ビットのマスク。αのあるアイコンでは使われないが、省けない。1行は2バイトの倍数。
        let mask = vec![0u8; size.div_ceil(16) as usize * 2 * size as usize];
        // SAFETY: どちらのビットマップも、渡す領域の大きさは上で確かめたとおり。ビットマップは
        // CreateIconIndirect が複製するので、すぐ消してよい。
        unsafe {
            let color = CreateBitmap(side, side, 1, 32, Some(pixels.as_ptr().cast()));
            let mask = CreateBitmap(side, side, 1, 1, Some(mask.as_ptr().cast()));
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: color,
            });
            let _ = DeleteObject(color.into());
            let _ = DeleteObject(mask.into());
            icon.map(Self)
        }
    }

    pub(super) fn handle(&self) -> HICON {
        self.0
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: CreateIconIndirect で作ったもので、ここでだけ消す。
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// Windows が使うアイコンの大きさ(一辺。ピクセル)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconSizes {
    /// タイトルバーとトレイ。
    pub small: u32,
    /// タスクバーと Windows の通知。
    pub large: u32,
}

/// `dpi` のモニターでのアイコンの大きさ。取れなければ、拡大率100%のときの大きさ。
pub fn icon_sizes(dpi: u32) -> IconSizes {
    let size = |index, default| {
        // SAFETY: 値を渡すだけ。
        let size = unsafe { GetSystemMetricsForDpi(index, dpi) };
        u32::try_from(size)
            .ok()
            .filter(|s| *s > 0)
            .unwrap_or(default)
    };
    IconSizes {
        small: size(SM_CXSMICON, 16),
        large: size(SM_CXICON, 32),
    }
}

/// トレイアイコンの操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    /// 左クリック、キーボードでの決定、通知のクリック。
    Select,
    /// 右クリック、メニューキー。メニューを出す位置(画面座標)。
    Menu(Point),
}

/// トレイアイコンからのメッセージ([`TrayIcon::add`] の `callback_message`)を読む。関係のないものなら `None`。
pub fn tray_action(message: &Message) -> Option<TrayAction> {
    // NOTIFYICON_VERSION_4: 下位16ビットが出来事、wParam が位置。
    match (message.lparam() & 0xFFFF) as u32 {
        NIN_SELECT | NIN_KEYSELECT | NIN_BALLOONUSERCLICK => Some(TrayAction::Select),
        WM_CONTEXTMENU => {
            let word = |shift: u32| i32::from((message.wparam() >> shift) as u16 as i16);
            Some(TrayAction::Menu(Point {
                x: word(0),
                y: word(16),
            }))
        }
        _ => None,
    }
}

/// 通知領域のアイコン。捨てると消す。
#[derive(Debug)]
pub struct TrayIcon {
    hwnd: HWND,
    id: u32,
}

impl TrayIcon {
    /// 通知領域にアイコンを足す(NIM_ADD、NIM_SETVERSION で NOTIFYICON_VERSION_4)。
    ///
    /// アイコンの操作は `callback_message`(`WM_APP` 以降)で `window` に届く([`tray_action`] で読む)。
    /// `id` は `window` の中でアイコンを区別する番号。`tip` はマウスを重ねたときの文字(127文字まで)。
    /// エクスプローラーが動いていないと失敗する。
    pub fn add(
        window: Window,
        id: u32,
        callback_message: u32,
        tip: &str,
        icon: &Icon,
    ) -> Result<Self> {
        let mut data = base_data(window.hwnd(), id);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = callback_message;
        data.hIcon = icon.0;
        copy_wide(&mut data.szTip, tip);
        notify_icon(NIM_ADD, &data)?;
        let tray = Self {
            hwnd: window.hwnd(),
            id,
        };
        let mut version = base_data(tray.hwnd, id);
        version.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // 失敗したら tray の Drop でアイコンを消す。
        notify_icon(NIM_SETVERSION, &version)?;
        Ok(tray)
    }

    /// アイコンの絵と、マウスを重ねたときの文字を変える。絵は OS が複製する。
    pub fn set(&self, tip: &str, icon: &Icon) -> Result<()> {
        let mut data = base_data(self.hwnd, self.id);
        data.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.hIcon = icon.0;
        copy_wide(&mut data.szTip, tip);
        notify_icon(NIM_MODIFY, &data)
    }

    /// バルーン通知を1件出す(NIM_MODIFY、NIF_INFO)。題は63文字まで、本文は255文字まで。
    ///
    /// 音は鳴らさない(効果音は audio が鳴らし、音を切る設定にも従うため)。
    /// 「応答不可」(集中モード)のときは出ないことがある。
    pub fn notify(&self, title: &str, body: &str, icon: &Icon) -> Result<()> {
        let mut data = base_data(self.hwnd, self.id);
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND;
        data.hBalloonIcon = icon.0;
        copy_wide(&mut data.szInfoTitle, title);
        copy_wide(&mut data.szInfo, body);
        notify_icon(NIM_MODIFY, &data)
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        // 消せなくても、ほかにできることはない。
        let _ = notify_icon(NIM_DELETE, &base_data(self.hwnd, self.id));
    }
}

/// どの操作でも要る部分(大きさ、ウィンドウ、番号)だけを埋めた NOTIFYICONDATAW。
fn base_data(hwnd: HWND, id: u32) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: id,
        ..Default::default()
    }
}

fn notify_icon(message: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> Result<()> {
    // SAFETY: data は cbSize を設定した NOTIFYICONDATAW で、呼び出しの間生きている。
    // 文字列はすべて固定長の配列の中にあり、NUL 終端している(copy_wide)。
    if unsafe { Shell_NotifyIconW(message, data) }.as_bool() {
        Ok(())
    } else {
        // Shell_NotifyIconW は最後のエラーを設定しないことがある。
        Err(Error::from_hresult(E_FAIL))
    }
}

/// `text` を UTF-16 にして `dest` に写す。入らない分は切り捨て、必ず NUL で終える。
///
/// サロゲートペアの途中では切らない。
fn copy_wide(dest: &mut [u16], text: &str) {
    let Some(capacity) = dest.len().checked_sub(1) else {
        return;
    };
    let mut len = 0;
    for unit in text.encode_utf16().take(capacity) {
        dest[len] = unit;
        len += 1;
    }
    // 最後が上位サロゲートなら、対になる下位サロゲートが入らなかった。
    if len > 0 && (0xD800..0xDC00).contains(&dest[len - 1]) {
        len -= 1;
    }
    dest[len] = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// アイコンは、大きさと画素の数が合うときだけ作れる。
    #[test]
    fn icon_requires_matching_pixels() {
        assert!(Icon::from_bgra(16, &[0x80; 16 * 16 * 4]).is_ok());
        assert!(Icon::from_bgra(16, &[0; 16]).is_err());
        assert!(Icon::from_bgra(0, &[]).is_err());
    }

    /// アイコンは、モニターの拡大率に合わせて大きくする。
    #[test]
    fn icons_grow_with_the_scale() {
        let sizes = |small, large| IconSizes { small, large };
        assert_eq!(icon_sizes(96), sizes(16, 32));
        assert_eq!(icon_sizes(192), sizes(32, 64));
    }

    /// 入らない分は切り捨て、必ず NUL で終える。
    #[test]
    fn copy_wide_terminates_and_truncates() {
        let mut dest = [0xFFFFu16; 4];
        copy_wide(&mut dest, "ab");
        assert_eq!(&dest[..3], &[0x61, 0x62, 0]);

        let mut dest = [0xFFFFu16; 4];
        copy_wide(&mut dest, "通知しました");
        assert_eq!(super::super::from_wide(&dest), "通知し");
        assert_eq!(dest[3], 0);
    }

    /// サロゲートペアの途中では切らない。
    #[test]
    fn copy_wide_does_not_split_surrogate_pair() {
        // 🍞 は UTF-16 で2単位。NUL を除いて2単位の枠には「a」しか入らない。
        let mut dest = [0xFFFFu16; 3];
        copy_wide(&mut dest, "a🍞");
        assert_eq!(super::super::from_wide(&dest), "a");
        assert_eq!(dest[1], 0);

        // 3単位の枠なら丸ごと入る。
        let mut dest = [0xFFFFu16; 4];
        copy_wide(&mut dest, "a🍞");
        assert_eq!(super::super::from_wide(&dest), "a🍞");
    }

    /// 写し先が空なら何もしない(添字の範囲外に書かない)。
    #[test]
    fn copy_wide_ignores_empty_destination() {
        let mut dest: [u16; 0] = [];
        copy_wide(&mut dest, "a");
    }
}

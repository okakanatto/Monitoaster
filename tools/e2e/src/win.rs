//! 台本が使う Win32 の小さな道具: 入力の送出、ほかのプロセスのウィンドウの一覧と操作、画面の写し。
//!
//! 試験の道具なので、失敗したら panic して台本を止める。

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, w};

/// 座標を物理ピクセルにする(製品と同じ Per-Monitor V2)。
pub fn init() {
    // Wine など、使えない環境では拡大率 100% とみなせばよい。
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

// ---- 入力の送出 ------------------------------------------------------------------------------

fn send(inputs: &[INPUT]) {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, inputs.len(), "SendInput");
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    let flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

/// 修飾キーを押しながら `vk` を1回押す。
pub fn press(modifiers: &[VIRTUAL_KEY], vk: VIRTUAL_KEY) {
    for m in modifiers {
        send(&[key(*m, false)]);
    }
    send(&[key(vk, false)]);
    thread::sleep(Duration::from_millis(30));
    send(&[key(vk, true)]);
    for m in modifiers.iter().rev() {
        send(&[key(*m, true)]);
    }
    thread::sleep(Duration::from_millis(50));
}

pub fn ctrl_alt(letter: u8) {
    press(&[VK_CONTROL, VK_MENU], VIRTUAL_KEY(u16::from(letter)));
}

fn mouse(flags: MOUSE_EVENT_FLAGS) {
    send(&[INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    }]);
}

pub fn mouse_to(x: i32, y: i32) {
    unsafe { SetCursorPos(x, y) }.unwrap();
    // 動いたことを知らせる(SetCursorPos だけでは WM_MOUSEMOVE が届かないことがある)。
    mouse(MOUSEEVENTF_MOVE);
    thread::sleep(Duration::from_millis(20));
}

pub fn click(x: i32, y: i32) {
    mouse_to(x, y);
    mouse(MOUSEEVENTF_LEFTDOWN);
    thread::sleep(Duration::from_millis(40));
    mouse(MOUSEEVENTF_LEFTUP);
    thread::sleep(Duration::from_millis(80));
}

/// (x0, y0) から (x1, y1) までドラッグする。途中で `during` を呼ぶ(写しを撮るため)。
pub fn drag(from: (i32, i32), to: (i32, i32), during: impl FnOnce()) {
    mouse_to(from.0, from.1);
    mouse(MOUSEEVENTF_LEFTDOWN);
    for i in 1..=10 {
        mouse_to(
            from.0 + (to.0 - from.0) * i / 10,
            from.1 + (to.1 - from.1) * i / 10,
        );
    }
    thread::sleep(Duration::from_millis(100));
    during();
    mouse(MOUSEEVENTF_LEFTUP);
    thread::sleep(Duration::from_millis(100));
}

// ---- ほかのプロセスのウィンドウを読む ------------------------------------------------------

/// 見つけたウィンドウ、またはその中の部品(ボタンなど)。
#[derive(Clone, Debug)]
pub struct Found {
    pub hwnd: HWND,
    pub class: String,
    /// タイトルバーの文字。部品なら、書いてある文字。
    pub text: String,
    pub visible: bool,
}

impl Found {
    fn new(hwnd: HWND, text: String) -> Self {
        Self {
            hwnd,
            class: class_name(hwnd),
            text,
            visible: unsafe { IsWindowVisible(hwnd) }.as_bool(),
        }
    }

    pub fn is_button(&self) -> bool {
        self.class.eq_ignore_ascii_case("Button")
    }
}

pub fn window_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.unwrap();
    rect
}

/// 見えている範囲。見えないサイズ変更の枠(左右と下)を除く。
pub fn visible_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    let size = size_of::<RECT>() as u32;
    let out = (&raw mut rect).cast();
    match unsafe { DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, out, size) } {
        Ok(()) => rect,
        Err(_) => window_rect(hwnd),
    }
}

pub fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    unsafe { (*(data.0 as *mut Vec<HWND>)).push(hwnd) };
    true.into()
}

fn window_title(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

/// プロセスのトップレベルのウィンドウ。
pub fn windows_of(process: u32) -> Vec<Found> {
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) };
    all.into_iter()
        .filter(|h| {
            let mut owner = 0;
            unsafe { GetWindowThreadProcessId(*h, Some(&mut owner)) };
            owner == process
        })
        .map(|h| Found::new(h, window_title(h)))
        .collect()
}

/// ほかのプロセスの部品の文字。製品が固まったら、いつまでも待たずに台本を止める。
fn part_text(part: HWND) -> String {
    let mut text = vec![0u16; 512];
    let mut len = 0;
    let answered = unsafe {
        SendMessageTimeoutW(
            part,
            WM_GETTEXT,
            WPARAM(text.len()),
            LPARAM(text.as_mut_ptr() as isize),
            SMTO_ABORTIFHUNG,
            3_000,
            Some(&mut len),
        )
    };
    let gone = !unsafe { IsWindow(Some(part)) }.as_bool();
    assert!(answered.0 != 0 || gone, "製品が応答しない");
    String::from_utf16_lossy(&text[..len.min(text.len())])
}

/// ウィンドウの中の部品のうち、見えているもの。
pub fn visible_children(parent: HWND) -> Vec<Found> {
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumChildWindows(Some(parent), Some(collect), LPARAM(&raw mut all as isize)) };
    all.into_iter()
        .map(|h| Found::new(h, part_text(h)))
        .filter(|part| part.visible)
        .collect()
}

/// ウィンドウの種類、題、位置。結果に残す手がかり。
pub fn describe(hwnd: HWND) -> String {
    if hwnd.is_invalid() {
        return "なし".to_owned();
    }
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
    let (class, title) = (class_name(hwnd), window_title(hwnd));
    let RECT {
        left,
        top,
        right,
        bottom,
    } = r;
    format!("{class}「{title}」({left},{top})-({right},{bottom})")
}

/// 見えているウィンドウのうち、このプロセスのものでも、デスクトップやタスクバーでもないもの。
pub fn others() -> Vec<HWND> {
    const SHELL: [&str; 4] = [
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "Progman",
        "WorkerW",
    ];
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) };
    all.retain(|h| {
        let (mut owner, mut cloaked) = (0, 0u32);
        let out = (&raw mut cloaked).cast();
        unsafe {
            GetWindowThreadProcessId(*h, Some(&mut owner));
            let _ = DwmGetWindowAttribute(*h, DWMWA_CLOAKED, out, size_of::<u32>() as u32);
        }
        unsafe { IsWindowVisible(*h) }.as_bool()
            && !unsafe { IsIconic(*h) }.as_bool()
            && cloaked == 0
            && owner != std::process::id()
            && !SHELL.contains(&class_name(*h).as_str())
    });
    all
}

/// 監視先を隠すほかのウィンドウを、最小化する。本物の Windows の試験機では、端末が前面に開いている。
pub fn clear_desktop() {
    let others = others();
    for hwnd in &others {
        println!("最小化する: {}", describe(*hwnd));
        let _ = unsafe { ShowWindowAsync(*hwnd, SW_SHOWMINNOACTIVE) };
    }
    if !others.is_empty() {
        thread::sleep(Duration::from_millis(500));
    }
}

/// 左上を (`x`, `y`) に置く。
pub fn move_to(window: HWND, x: i32, y: i32) {
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    unsafe { SetWindowPos(window, None, x, y, 0, 0, flags) }.unwrap();
}

/// ほかのプロセスのウィンドウを、最小化したり戻したりする。
pub fn show(window: HWND, command: SHOW_WINDOW_CMD) {
    let _ = unsafe { ShowWindow(window, command) };
}

/// ウィンドウの題名。
pub fn title(window: HWND) -> String {
    window_title(window)
}

/// 閉じるボタンを押す。
pub fn close(window: HWND) {
    unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
}

/// 動いている製品に、版 `version` が起動されたと知らせ、返事を返す。
pub fn announce_version(version: usize) -> usize {
    let name = w!("Monitoaster.Show-24E6DD02-4A51-4532-8102-0437BDC2448E");
    let mut reply = 0;
    unsafe {
        let hub = FindWindowW(w!("Monitoaster.Hub"), None).unwrap();
        let message = RegisterWindowMessageW(name);
        let (version, flags) = (WPARAM(version), SMTO_ABORTIFHUNG);
        SendMessageTimeoutW(
            hub,
            message,
            version,
            LPARAM(0),
            flags,
            5_000,
            Some(&mut reply),
        );
    }
    reply
}

/// 画面の拡大率。
pub fn scale() -> f64 {
    f64::from(unsafe { GetDpiForSystem() }) / 96.0
}

pub fn push_button(button: HWND) {
    unsafe { PostMessageW(Some(button), BM_CLICK, WPARAM(0), LPARAM(0)) }.unwrap();
}

/// `window` に、キーを押して離したメッセージを送る(前面にしなくてよい)。
pub fn post_key(window: HWND, vk: VIRTUAL_KEY) {
    let key = WPARAM(usize::from(vk.0));
    unsafe {
        PostMessageW(Some(window), WM_KEYDOWN, key, LPARAM(1)).unwrap();
        PostMessageW(Some(window), WM_KEYUP, key, LPARAM(0xC000_0001)).unwrap();
    }
}

pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// 前面のウィンドウの中で、フォーカスのある部品の文字。
pub fn focused_text() -> String {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let found = unsafe { GetGUIThreadInfo(0, &mut info) };
    found
        .map(|()| part_text(info.hwndFocus))
        .unwrap_or_default()
}

/// (作業セット、プライベート、CPU 時間の合計)。
pub fn usage(process: u32) -> (usize, usize, Duration) {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).unwrap();
        let mut memory = PROCESS_MEMORY_COUNTERS::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        K32GetProcessMemoryInfo(handle, &mut memory, size).unwrap();
        let mut times = [Default::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        GetProcessTimes(handle, created, exited, kernel, user).unwrap();
        let _ = CloseHandle(handle);
        let ticks = |t: &windows::Win32::Foundation::FILETIME| {
            (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
        };
        let cpu = Duration::from_nanos((ticks(&times[2]) + ticks(&times[3])) * 100);
        (memory.WorkingSetSize, memory.PagefileUsage, cpu)
    }
}

// ---- 画面の写し ------------------------------------------------------------------------------

/// 画面の一部の画素(BGRX、上から下)。
pub struct Shot {
    pub w: i32,
    pub h: i32,
    pub pixels: Vec<u8>,
}

pub fn screen_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

pub fn capture(x: i32, y: i32, w: i32, h: i32) -> Shot {
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bitmap.into());
        let copied = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT);
        SelectObject(dc, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let out = Some(pixels.as_mut_ptr().cast());
        GetDIBits(dc, bitmap, 0, h as u32, out, &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        copied.unwrap();
        Shot { w, h, pixels }
    }
}

impl Shot {
    /// BMP で書く(24ビット、下から上)。
    pub fn save(&self, path: &Path) {
        let row = (self.w as usize * 3).div_ceil(4) * 4;
        let size = 54 + row * self.h as usize;
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(size as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&self.w.to_le_bytes());
        out.extend_from_slice(&self.h.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&[0; 24]);
        for line in self.pixels.chunks_exact(self.w as usize * 4).rev() {
            let start = out.len();
            for p in line.as_chunks::<4>().0 {
                out.extend_from_slice(&p[..3]);
            }
            out.resize(start + row, 0);
        }
        std::fs::write(path, out).unwrap();
    }

    /// 違う画素の割合(どれかの成分の差が 16 を超える)。
    pub fn difference(&self, other: &Self) -> f64 {
        assert_eq!((self.w, self.h), (other.w, other.h));
        let changed = self
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.pixels.as_chunks::<4>().0)
            .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 16))
            .count();
        changed as f64 / f64::from(self.w * self.h)
    }
}

/// `check` が真になるまで待つ。`limit` を過ぎたら `None`、間に合えばかかった時間。
pub fn wait_until(limit: Duration, mut check: impl FnMut() -> bool) -> Option<Duration> {
    let start = Instant::now();
    loop {
        if check() {
            return Some(start.elapsed());
        }
        if start.elapsed() > limit {
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

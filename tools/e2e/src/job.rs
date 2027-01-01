//! 監視先の代わりのウィンドウ。見た目を変えたり、動かしたり、隠したりして、製品の動きを確かめる。

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use crate::win::{click, foreground, wait_until, window_rect};

/// 長い作業をしているアプリの代わり。中央に「実行中」か「完了」と書く。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Job {
    hwnd: usize,
}

/// 状態を変えるメッセージ。WPARAM が状態。
const WM_JOB_STATE: u32 = WM_APP + 1;
const RUNNING: isize = 0;
const DONE: isize = 1;

/// 受け取ったクリックと文字の数。エフェクトの間も操作が届くことを確かめる。
static CLICKS: AtomicU32 = AtomicU32::new(0);
static KEYS: AtomicU32 = AtomicU32::new(0);

/// 状態の文字を、中央に書く。色は 0x00BBGGRR。
fn paint(h: HWND) {
    unsafe {
        let state = GetWindowLongPtrW(h, GWLP_USERDATA);
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(h, &mut rc);
        let (text, back, fore) = match state {
            RUNNING => ("実行中".to_owned(), 0x00FF_FFFF, 0x0000_0000),
            DONE => ("完了".to_owned(), 0x0044_AA22, 0x00FF_FFFF),
            // 番号ごとに必ず違う絵にする。2種類を交互に出すと、製品が確かめる間隔と周期が合って、
            // 止まって見えることがある。
            n => (
                format!("処理中 {n}"),
                0x00F0_F0F0 - (n as u32 % 8) * 0x0010_1010,
                0x0000_00C0,
            ),
        };
        let brush = CreateSolidBrush(COLORREF(back));
        FillRect(dc, &rc, brush);
        let _ = DeleteObject(brush.into());
        let font = CreateFontW(
            36,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            DEFAULT_QUALITY,
            0,
            w!("Yu Gothic UI"),
        );
        let old = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(fore));
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(
            dc,
            &mut wide,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = EndPaint(h, &ps);
    }
}

unsafe extern "system" fn job_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_JOB_STATE => {
                SetWindowLongPtrW(h, GWLP_USERDATA, w.0 as isize);
                let _ = InvalidateRect(Some(h), None, true);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                CLICKS.fetch_add(1, Ordering::SeqCst);
                LRESULT(0)
            }
            WM_CHAR => {
                KEYS.fetch_add(1, Ordering::SeqCst);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                paint(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

impl Job {
    /// 別のスレッドで作り、前面に出す。
    pub fn open(title: &str, x: i32, y: i32, w: i32, h: i32) -> Self {
        let (tx, rx) = channel();
        let title = HSTRING::from(title);
        thread::spawn(move || unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = WNDCLASSW {
                lpfnWndProc: Some(job_proc),
                hInstance: instance.into(),
                lpszClassName: w!("E2E.Job"),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&class); // 2回目からは失敗してよい。
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("E2E.Job"),
                &title,
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .unwrap();
            let _ = SetForegroundWindow(hwnd);
            tx.send(hwnd.0 as usize).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        });
        let job = Self {
            hwnd: rx.recv().unwrap(),
        };
        thread::sleep(Duration::from_millis(400));
        job
    }

    pub fn hwnd(self) -> HWND {
        HWND(self.hwnd as *mut c_void)
    }

    /// 「実行中」と書く。出したときの見た目。
    pub fn restart(self) {
        self.set_state(RUNNING);
    }

    /// 「完了」と書き、地の色を緑に変える。
    pub fn finish(self) {
        self.set_state(DONE);
    }

    /// 「処理中」と番号を書く。呼ぶたびに番号を変えると、動き続けて見える。
    pub fn progress(self, step: usize) {
        self.set_state(DONE + 1 + step as isize);
    }

    fn set_state(self, state: isize) {
        unsafe {
            SendMessageW(
                self.hwnd(),
                WM_JOB_STATE,
                Some(WPARAM(state as usize)),
                None,
            );
            let _ = UpdateWindow(self.hwnd());
        }
    }

    pub fn show(self, command: SHOW_WINDOW_CMD) {
        let _ = unsafe { ShowWindow(self.hwnd(), command) };
    }

    /// 操作を受けるかを切り替える。ダイアログを出しているアプリの本体は、無効になる。
    pub fn enable(self, on: bool) {
        let _ = unsafe { EnableWindow(self.hwnd(), on) };
    }

    pub fn move_by(self, dx: i32, dy: i32) {
        let r = window_rect(self.hwnd());
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        unsafe { SetWindowPos(self.hwnd(), None, r.left + dx, r.top + dy, 0, 0, flags) }.unwrap();
    }

    pub fn resize(self, w: i32, h: i32) {
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        unsafe { SetWindowPos(self.hwnd(), None, 0, 0, w, h, flags) }.unwrap();
    }

    /// 前面にする。ほかのプロセスからは前面を取れないことがあるので、利用者と同じように、左上の隅
    /// (監視する文字のない所)をクリックする。
    pub fn activate(self) {
        let mut origin = POINT::default();
        let _ = unsafe { ClientToScreen(self.hwnd(), &mut origin) };
        // 遅い環境では、クリックが効くまで時間がかかることがある。
        for _ in 0..5 {
            click(origin.x + 8, origin.y + 8);
            let limit = Duration::from_millis(500);
            if wait_until(limit, || foreground() == self.hwnd()).is_some() {
                break;
            }
        }
        thread::sleep(Duration::from_millis(150));
    }

    pub fn close(self) {
        unsafe { PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        thread::sleep(Duration::from_millis(200));
    }

    /// 文字の書いてある部分(画面座標。x、y、幅、高さ)。監視する範囲にする。
    pub fn text_region(self) -> (i32, i32, i32, i32) {
        let mut rc = RECT::default();
        let mut origin = POINT::default();
        unsafe {
            GetClientRect(self.hwnd(), &mut rc).unwrap();
            let _ = ClientToScreen(self.hwnd(), &mut origin);
        }
        let (w, h) = (160, 48);
        (
            origin.x + (rc.right - w) / 2,
            origin.y + (rc.bottom - h) / 2,
            w,
            h,
        )
    }
}

/// 監視先のウィンドウが受け取ったクリックと文字の数。
pub fn input_counts() -> (u32, u32) {
    (CLICKS.load(Ordering::SeqCst), KEYS.load(Ordering::SeqCst))
}

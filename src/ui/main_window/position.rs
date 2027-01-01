//! メインウィンドウの位置と大きさ。

#![forbid(unsafe_code)]

use std::cell::Cell;

use windows::Win32::UI::WindowsAndMessaging::WS_EX_ACCEPTFILES;

use super::pages::{CLIENT, PANE_W};
use super::{OUTER, STYLE, Ui};
use crate::place::{self, Room};
use crate::platform::{self, Result, Window};
use crate::types::{MonitorInfo, Rect};
use crate::ui::parts::theme::Style;

/// 範囲からウィンドウを離す長さ(96 DPI)。範囲の枠が隠れないように。
const REGION_GAP: i32 = 8;

/// 作業領域の右端からはみ出してよい長さ(96 DPI)。ウィンドウの見えない枠の分。
const INVISIBLE_EDGE: i32 = 8;

/// タイトルバーの高さ(96 DPI)。
const TITLE_BAR_H: i32 = 32;

/// タイトルバーがこれ(96 DPI の幅と高さ)より少ししか画面に残っていなければ、つかんで戻せないとみなす。高さは半分なので、
/// 上下に並べたモニターの境目にかかっていても、どちらかで足りる。
const GRIP: (i32, i32) = (80, TITLE_BAR_H / 2);

/// ウィンドウの位置について覚えておくこと。
#[derive(Debug, Default)]
pub(super) struct Position {
    /// 最初に出す位置を決めたか。
    decided: Cell<bool>,
    /// 設定を開くときに左へずらしたか。閉じたら戻す。
    shifted: Cell<Option<Shift>>,
}

/// ずらす前と後の、ウィンドウの左端。
#[derive(Clone, Copy, Debug)]
struct Shift {
    before: i32,
    after: i32,
}

impl Ui {
    /// 最初に出す位置を決める。決めてあれば何もしない。
    pub(super) fn decide_position(&self) {
        if !self.position.decided.replace(true) {
            self.center();
        }
    }

    /// タイトルバーがどの画面にも残っていなければ、置き直す。隠している間にモニターを外すと、そうなる(見えている
    /// ウィンドウは、OS が動かす)。最小化から戻る位置は、出してみないと分からないので、出したあとに呼ぶ。
    pub(super) fn return_to_screen(&self) {
        let Ok(now) = self.window.window_rect() else {
            return;
        };
        let (grip, h) = {
            let style = self.style.borrow();
            ((style.px(GRIP.0), style.px(GRIP.1)), style.px(TITLE_BAR_H))
        };
        let title_bar = Rect { h, ..now };
        let can_grip = |monitor: &MonitorInfo| {
            let seen = title_bar.intersect(&monitor.work);
            seen.is_some_and(|seen| seen.w >= grip.0 && seen.h >= grip.1)
        };
        if !platform::monitors().iter().any(can_grip) {
            self.center();
        }
    }

    /// カーソルのあるモニターの、作業領域の中央に置く。
    fn center(&self) {
        let monitors = platform::monitors();
        let Some(monitor) = MonitorInfo::at(&monitors, platform::cursor_pos()) else {
            return;
        };
        let work = monitor.work;
        if let Ok((w, h)) = self.size_on(monitor) {
            let x = work.x + (work.w - w) / 2;
            let y = work.y + (work.h - h) / 2;
            self.put(Rect::new(x, y.max(work.y), w, h));
        }
    }

    /// `region` に重ならない、いちばん近い所へ動かす。重なっていないか、空いている所がなければ動かない。
    pub(super) fn move_beside(&self, region: Rect) {
        let Ok(now) = self.window.window_rect() else {
            return;
        };
        let monitors = platform::monitors();
        let rooms = monitors.iter().filter_map(|monitor| {
            Some(Room {
                work: monitor.work,
                size: self.size_on(monitor).ok()?,
            })
        });
        let rooms: Vec<Room> = rooms.collect();
        let gap = self.style.borrow().px(REGION_GAP);
        if let Some(to) = place::beside(now, region, gap, &rooms) {
            self.put(to);
        }
    }

    /// `to` に置く。拡大率の違うモニターへ移ると、OS が大きさを変え、部品の寸法も変わる。決め直してから、もう一度
    /// 置く。
    fn put(&self, to: Rect) {
        let _ = self.window.move_to(to);
        self.pending.restyle.set(true);
        self.refresh();
        let _ = self.window.move_to(to);
        self.position.shifted.set(None);
    }

    /// `monitor` に置いたときの、枠を含めた大きさ。
    fn size_on(&self, monitor: &MonitorInfo) -> Result<(i32, i32)> {
        let style = Style::new(monitor.dpi, OUTER, monitor.work)?;
        outer_size(&style, monitor.dpi, self.model.borrow().page.is_some())
    }

    /// ウィンドウの大きさを合わせる。`open` は、設定を開いているか。
    pub(super) fn resize(&self, open: bool) {
        let size = outer_size(&self.style.borrow(), self.window.dpi(), open);
        let (Ok((w, h)), Ok(now)) = (size, self.window.window_rect()) else {
            return;
        };
        if (w, h) == (now.w, now.h) {
            return;
        }
        let x = if open {
            self.shift_into_view(now.x, w)
        } else {
            self.shift_back(now.x)
        };
        let _ = self.window.move_to(Rect::new(x, now.y, w, h));
        self.window.invalidate();
    }

    /// 幅を `width` に広げると右にはみ出すなら、左へずらす。新しい左端を返す。
    fn shift_into_view(&self, x: i32, width: i32) -> i32 {
        let work = work_area(self.window);
        let slack = platform::scale_for_dpi(INVISIBLE_EDGE, self.window.dpi());
        let fits = x.saturating_add(width) <= work.right().saturating_add(slack);
        let after = if fits {
            x
        } else {
            (work.right() - width).max(work.x).min(x)
        };
        let shift = Shift { before: x, after };
        self.position.shifted.set((after != x).then_some(shift));
        after
    }

    /// [`Self::shift_into_view`] でずらした所から動いていなければ、元の左端を返す。
    fn shift_back(&self, x: i32) -> i32 {
        match self.position.shifted.take() {
            Some(shift) if shift.after == x => shift.before,
            _ => x,
        }
    }
}

/// `style` の寸法で、DPI が `dpi` の画面に置いたときの、枠を含めた大きさ。`open` は、設定を開いているか。
fn outer_size(style: &Style, dpi: u32, open: bool) -> Result<(i32, i32)> {
    let width = CLIENT.0 + if open { PANE_W } else { 0 };
    let client = style.rect(Rect::new(0, 0, width, CLIENT.1));
    let outer = platform::adjust_window_rect(client, STYLE, WS_EX_ACCEPTFILES, dpi)?;
    Ok((outer.w, outer.h))
}

/// ウィンドウのあるモニターの作業領域。
pub(super) fn work_area(window: Window) -> Rect {
    let center = window.window_rect().unwrap_or_default().center();
    MonitorInfo::at(&platform::monitors(), center)
        .map_or(Rect::new(0, 0, i32::MAX, i32::MAX), |m| m.work)
}

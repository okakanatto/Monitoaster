//! 監視するウィンドウを探し、その様子と、範囲を隠しているウィンドウを調べる。監視ワーカー(watch)と範囲の選択
//! (picker)が使う。
//!
//! ほかのアプリのウィンドウから読む関数は inspect に、何を「隠している」と数えるかの判断は
//! [`crate::occlusion`] にある。

mod inspect;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::{
    SM_CXPADDEDBORDER, SM_CYCAPTION, SM_CYSIZEFRAME, WS_CAPTION, WS_DISABLED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

use self::inspect::{is_own, is_own_and_uncaptured, visible_rect, window_rect};
use super::monitor::dpi_near;
use super::{WindowId, foreground_window, scale_for_dpi};
use crate::health::{OWN_TITLE, Snapshot};
use crate::occlusion::{self, COVER_SHADOW, WindowAbove, WindowKind};
use crate::pick::WindowChoice;
use crate::types::{Point, Rect};

/// 道具のウィンドウ(タスクバー、フローティングのパレット、画面に重ねる透明なものなど)の拡張スタイル。
/// どれか1つでもあれば、利用者が作業しているアプリのウィンドウとはみなさない。
const TOOL_STYLES: u32 = WS_EX_TRANSPARENT.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0;

/// 監視するウィンドウ。動きを追うために、[`Self::snapshot`] を繰り返し呼ぶ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetWindow {
    hwnd: HWND,
    /// ウィンドウの持ち主のスレッド。閉じたあとにハンドルの値が使い回されたことに気付くため。
    thread: u32,
    /// 最後に見たときの矩形。
    rect: Rect,
}

// SAFETY: ハンドルの値を持つだけで、使うのは inspect の、読むだけの API(どのスレッドから呼んでもよい)に限る。
unsafe impl Send for TargetWindow {}

impl TargetWindow {
    /// 範囲の中心にあるウィンドウ。何もなければ `None`。
    ///
    /// 自分のウィンドウ(範囲に重なっているメインウィンドウなど)は飛ばして、その下を探す。
    pub fn at(region: Rect) -> Option<Self> {
        let center = region.center();
        let top = inspect::root_at(center)?;
        // ダイアログを出して無効になっているウィンドウは、WindowFromPoint が飛ばすことがある。
        let top = disabled_above(top)
            .filter(|hwnd| visible_rect(*hwnd).contains(center))
            .last()
            .unwrap_or(top);
        // 隣のウィンドウの、見えないサイズ変更の枠に当たったのなら、見えているのはその下。
        let top = if visible_rect(top).contains(center) {
            top
        } else {
            other_app_below(top, center).unwrap_or(top)
        };
        let hwnd = if is_own(top) {
            other_app_below(top, center)?
        } else {
            top
        };
        Self::new(hwnd)
    }

    fn new(hwnd: HWND) -> Option<Self> {
        let thread = inspect::owner_thread(hwnd);
        (thread != 0).then(|| Self {
            hwnd,
            thread,
            rect: window_rect(hwnd),
        })
    }

    /// 今の状態。
    ///
    /// 従来のコンソールは、初めのプロセスが終わると、同じウィンドウのまま持ち主が残りのプロセスに替わる。
    /// 持ち主のスレッドだけが変わり、位置と大きさが前に見たときのままなら、同じウィンドウとみなして覚え直す。
    /// 閉じたあとに使い回されたハンドルが、同じ位置と大きさになることは、まずない。
    pub fn snapshot(&mut self) -> Snapshot {
        let (thread, rect) = (inspect::owner_thread(self.hwnd), window_rect(self.hwnd));
        let is_same = thread == self.thread || (thread != 0 && rect == self.rect);
        let exists = inspect::exists(self.hwnd) && is_same;
        let minimized = inspect::is_minimized(self.hwnd) || !inspect::is_visible(self.hwnd);
        let dpi = inspect::dpi(self.hwnd);
        if exists {
            (self.thread, self.rect) = (thread, rect);
        }
        let (monitor_dpi, visible) = (dpi_near(rect), visible_rect(self.hwnd));
        let front = foreground_window().map(WindowId::hwnd);
        Snapshot {
            exists,
            front: front == Some(self.hwnd),
            popup: front
                .is_some_and(|front| inspect::owners(front).any(|owner| owner == self.hwnd)),
            minimized,
            cloaked: inspect::is_cloaked(self.hwnd),
            rect,
            visible,
            title: match title_of(self.hwnd, monitor_dpi) {
                Title::None => 0,
                Title::Standard { bottom } => bottom.saturating_sub(visible.y).max(0),
                Title::Own { .. } => scale_for_dpi(OWN_TITLE, monitor_dpi),
            },
            dpi,
            monitor_dpi,
        }
    }

    /// 非表示か。閉じるボタンで隠れただけのことが多く、最小化と違って、いつ戻るか分からない。
    pub fn is_hidden(&self) -> bool {
        !inspect::is_visible(self.hwnd)
    }

    /// 範囲を隠しているほかのウィンドウの矩形(影の分だけ広げ、範囲の中に収めたもの)。自分の出したものを
    /// 変化と取り違えないよう、取り込みに写る自分のバナーや枠も含む。何を数えるかは [`occlusion::covers`] が
    /// 決める。
    pub fn covers(&self, region: Rect) -> Vec<Rect> {
        let windows = overlapping(inspect::above(self.hwnd), region);
        let target_root = inspect::root_owner(self.hwnd);
        let above: Vec<WindowAbove> = windows
            .iter()
            .map(|&(hwnd, rect)| WindowAbove {
                kind: kind_of(hwnd),
                rect,
                visible: visible_rect(hwnd),
                from_target: inspect::root_owner(hwnd) == target_root,
                cloaked: inspect::is_cloaked(hwnd),
                click_through: inspect::ex_style(hwnd) & WS_EX_TRANSPARENT.0 != 0,
                disabled: inspect::style(hwnd) & WS_DISABLED.0 != 0,
            })
            .collect();
        let top_at = |point| {
            let top = captured_at(point)?;
            windows.iter().position(|&(hwnd, _)| hwnd == top)
        };
        let covers = occlusion::covers(&above, visible_rect(self.hwnd), region, top_at);
        with_shadow(covers, region)
    }
}

/// 範囲に重なっている、取り込みに写る自分のバナーや枠の矩形。監視するウィンドウを追わず、画面の同じ位置を
/// 監視するときに、[`TargetWindow::covers`] の代わりに使う。
pub fn own_covers(region: Rect) -> Vec<Rect> {
    let covers = overlapping(inspect::from_top(), region)
        .into_iter()
        .filter(|(hwnd, _)| kind_of(*hwnd).hides_by_rect())
        .map(|(_, rect)| rect)
        .collect();
    with_shadow(covers, region)
}

/// `windows` のうち、見えていて、矩形が範囲に重なっているものと、その矩形。
fn overlapping(windows: impl Iterator<Item = HWND>, region: Rect) -> Vec<(HWND, Rect)> {
    windows
        .filter(|hwnd| is_shown(*hwnd))
        .map(|hwnd| (hwnd, window_rect(hwnd)))
        .filter(|(_, rect)| rect.intersect(&region).is_some())
        .collect()
}

/// だれの、どんなウィンドウか。
fn kind_of(hwnd: HWND) -> WindowKind {
    if !is_own(hwnd) {
        return WindowKind::OtherApp;
    }
    if is_own_and_uncaptured(hwnd) {
        return WindowKind::OwnUncaptured;
    }
    // エフェクトのオーバーレイ(NOREDIRECTIONBITMAP)は、画面いっぱいなので、バナーや枠とは別に扱う。同じに
    // すると、どの範囲も隠れていることになる。エフェクトの間は、app が判定を休ませている。
    let styles = inspect::ex_style(hwnd) & (WS_EX_NOACTIVATE.0 | WS_EX_NOREDIRECTIONBITMAP.0);
    if styles == WS_EX_NOACTIVATE.0 {
        WindowKind::OwnPopup
    } else {
        WindowKind::OwnWindow
    }
}

/// `covers` を影の分だけ広げ、範囲の中に収める。
fn with_shadow(covers: Vec<Rect>, region: Rect) -> Vec<Rect> {
    // 何も重なっていないのがふつうなので、そのときは DPI を調べない。
    if covers.is_empty() {
        return covers;
    }
    let shadow = scale_for_dpi(COVER_SHADOW, dpi_near(region));
    occlusion::with_shadow(&covers, shadow, region)
}

/// 見えていて、最小化されていないか。
fn is_shown(hwnd: HWND) -> bool {
    inspect::is_visible(hwnd) && !inspect::is_minimized(hwnd)
}

/// 利用者が作業しているウィンドウ。範囲の選択などのあとに、前面を戻す先。
///
/// トレイのメニューを出している間は、Windows の決まりで、自分の見えないウィンドウが前面にある。そのときは、
/// 重なり順でその下にある、見えているほかのアプリのウィンドウを返す。
pub fn working_window() -> Option<WindowId> {
    let front = foreground_window()?;
    let hwnd = front.hwnd();
    if !is_own(hwnd) || inspect::is_visible(hwnd) {
        return Some(front);
    }
    next_below(hwnd, TOOL_STYLES, |hwnd| !is_own(hwnd)).map(WindowId::from_hwnd)
}

/// 見えているほかのアプリのウィンドウ。手前から順に。範囲の選択で、クリックしたウィンドウを選ぶのに使う。
///
/// デスクトップ、タスクバー、道具のウィンドウは入れない。
pub fn app_windows() -> Vec<(TargetWindow, WindowChoice)> {
    let desktop = inspect::desktop();
    inspect::from_top()
        .filter(|&hwnd| {
            is_shown(hwnd)
                && inspect::ex_style(hwnd) & TOOL_STYLES == 0
                && hwnd != desktop
                && !is_own(hwnd)
                && !inspect::is_cloaked(hwnd)
        })
        .filter_map(|hwnd| {
            let visible = visible_rect(hwnd);
            let window = TargetWindow::new(hwnd).filter(|_| !visible.is_empty())?;
            let body = without_title(hwnd, visible);
            Some((window, WindowChoice { visible, body }))
        })
        .collect()
}

/// 見えている範囲から、タイトルバーを除いた残り。タイトルバーのないウィンドウ(全画面など)なら、そのまま。
///
/// 除くのは、ウィンドウを切り替えただけで色が変わるため。タイトルバーを自分で描くアプリ(ブラウザーなど)でも、
/// 標準の高さは必ず除く。
fn without_title(hwnd: HWND, visible: Rect) -> Rect {
    let top = match title_of(hwnd, dpi_near(visible)) {
        Title::None => visible.y,
        Title::Standard { bottom } | Title::Own { bottom } => bottom.max(visible.y),
    };
    Rect {
        y: top,
        h: visible.bottom().saturating_sub(top),
        ..visible
    }
}

/// タイトルバーの描き方と、下の端(画面座標)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Title {
    /// タイトルバーのないウィンドウ(全画面など)。
    None,
    /// OS が描く。メニューの行も含む。
    Standard { bottom: i32 },
    /// アプリが自分で描く。下の端は、標準の高さのときのもの。
    Own { bottom: i32 },
}

/// タイトルバーを調べる。`dpi` は、ウィンドウのあるモニターのもの。拡大率の違いに対応していないアプリも、
/// Windows が引き伸ばすか縮めるので、画面に出る大きさはモニターの DPI で決まる。
fn title_of(hwnd: HWND, dpi: u32) -> Title {
    if inspect::style(hwnd) & WS_CAPTION.0 != WS_CAPTION.0 {
        return Title::None;
    }
    let [caption, frame, padding] = [SM_CYCAPTION, SM_CYSIZEFRAME, SM_CXPADDEDBORDER].map(|part| {
        // SAFETY: 値を渡すだけ。
        unsafe { GetSystemMetricsForDpi(part, dpi) }
    });
    let client_top = inspect::client_top(hwnd);
    let top = window_rect(hwnd).y;
    if client_top >= top.saturating_add(caption) {
        return Title::Standard { bottom: client_top };
    }
    let heights = [caption, frame, padding];
    Title::Own {
        bottom: heights.into_iter().fold(top, i32::saturating_add),
    }
}

/// `above` より下にあって `point` を含む、見えているほかのアプリのウィンドウ。
fn other_app_below(above: HWND, point: Point) -> Option<HWND> {
    next_below(above, WS_EX_TRANSPARENT.0, |hwnd| {
        visible_rect(hwnd).contains(point) && !is_own(hwnd)
    })
}

/// 点に写るトップレベルのウィンドウ。取り込みに写らない自分のウィンドウ(バナーなど)は、その下を見る。
/// 自分のものでも、メインウィンドウのように写るものは返す。
fn captured_at(point: Point) -> Option<HWND> {
    let top = inspect::root_at(point)?;
    if !is_own_and_uncaptured(top) {
        return Some(top);
    }
    next_below(top, WS_EX_TRANSPARENT.0, |hwnd| {
        visible_rect(hwnd).contains(point) && !is_own_and_uncaptured(hwnd)
    })
}

/// `above` より下にある、見えているウィンドウのうち、`wanted` を満たす最初のもの。
/// `skip` の拡張スタイルのどれかを持つものは飛ばす。
fn next_below(above: HWND, skip: u32, wanted: impl Fn(HWND) -> bool) -> Option<HWND> {
    inspect::below(above).find(|&hwnd| {
        is_shown(hwnd)
            && inspect::ex_style(hwnd) & skip == 0
            && wanted(hwnd)
            && !inspect::is_cloaked(hwnd)
    })
}

/// `hwnd` より上にある、見えているのに無効なほかのアプリのウィンドウ(下から順に)。
///
/// `WindowFromPoint` の公式の説明には、無効なウィンドウは返さないとある。ダイアログを出している
/// アプリの本体は無効になるので、点から探すのとは別に集める。
fn disabled_above(hwnd: HWND) -> impl Iterator<Item = HWND> {
    inspect::above(hwnd).filter(|&above| {
        inspect::style(above) & WS_DISABLED.0 != 0
            && inspect::ex_style(above) & WS_EX_TRANSPARENT.0 == 0
            && is_shown(above)
            && !is_own(above)
            && !inspect::is_cloaked(above)
    })
}

#[cfg(test)]
mod tests;

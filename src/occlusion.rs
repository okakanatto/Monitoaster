//! 監視する範囲を、何が隠しているかを決める。platform の target_window が、OS から読んだウィンドウの様子を渡す。
//!
//! 矩形の重なりだけでは決めない。ほかのアプリが出す、画面いっぱいの透明なウィンドウを数えないよう、重なりの
//! 中の点で「そこでクリックを受けるウィンドウ」を確かめる。OS に依存しない。

#![forbid(unsafe_code)]

use crate::types::{Point, Rect};

/// 重なったウィンドウの影が、範囲に写り込む幅(拡大率100%のとき)。この分だけ、隠れている所を広げる。
pub const COVER_SHADOW: i32 = 24;

/// 重なりを調べる格子の、点の間隔の目安(横、縦。物理ピクセル)。Windows の通知(およそ 360×100)を
/// 見落とさない細かさにする。
const GRID_STEP: (i32, i32) = (96, 64);

/// 格子の点の数の下限と上限(横、縦)。少なくとも、範囲の四隅と中央を含める。
const GRID_COUNT: [(i32, i32); 2] = [(5, 12), (3, 9)];

/// だれの、どんなウィンドウか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowKind {
    /// ほかのアプリ。
    OtherApp,
    /// このアプリの、取り込みに写らない設定のもの。
    OwnUncaptured,
    /// このアプリの、前面に出ない小さなもの(バナー、範囲の枠など)。
    OwnPopup,
    /// このアプリの、ほかのもの(メインウィンドウ、エフェクトのオーバーレイなど)。
    OwnWindow,
}

impl WindowKind {
    /// 点で確かめずに、矩形だけで、隠しているとみなすか。
    ///
    /// 自分のバナーや枠を、画面の変化と取り違えないため。枠のようにクリックを素通しするものもあり、監視する
    /// ウィンドウからはみ出した部分にかかることもあるので、点では見つけられない。
    pub fn hides_by_rect(self) -> bool {
        self == Self::OwnPopup
    }
}

/// 監視するウィンドウより手前にあり、矩形が範囲に重なっているウィンドウ。表示されていて、最小化されて
/// いないものに限る。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowAbove {
    pub kind: WindowKind,
    /// ウィンドウの矩形。見えないサイズ変更の枠を含む。
    pub rect: Rect,
    /// 見えている範囲。見えないサイズ変更の枠を除く。
    pub visible: Rect,
    /// 監視するウィンドウと、いちばん元の持ち主が同じか(監視するウィンドウが出したダイアログなど)。
    pub from_target: bool,
    /// 別の仮想デスクトップにあるなど、見えなくされているか。
    pub cloaked: bool,
    /// クリックを素通しするか。
    pub click_through: bool,
    /// 操作を受け付けなくなっているか(ダイアログを出している間の、アプリの本体など)。
    pub disabled: bool,
}

impl WindowAbove {
    /// 手前にあっても、隠しているとは数えないものか。
    fn is_ignored(&self) -> bool {
        self.from_target
            || self.cloaked
            || self.click_through
            || self.kind == WindowKind::OwnUncaptured
    }
}

/// 透明かもしれないので、点で確かめるもの。
struct Candidate {
    /// 渡された並びでの番号。
    index: usize,
    visible: Rect,
    /// `visible` のうち、調べる範囲に入っている部分。
    part: Rect,
}

/// 範囲を隠しているウィンドウの矩形。影の分は含まない([`with_shadow`] で広げる)。
///
/// `target` は監視するウィンドウの見えている範囲。範囲がここからはみ出しているとき、はみ出した先に見えている
/// 隣のウィンドウは、数えない。
///
/// `top_at` は、点に写っているウィンドウの `windows` での番号。`windows` にないものなら `None`。上に何も重なって
/// いなければ、呼ばない。
pub fn covers(
    windows: &[WindowAbove],
    target: Rect,
    region: Rect,
    top_at: impl Fn(Point) -> Option<usize>,
) -> Vec<Rect> {
    let by_rect = windows.iter().filter(|window| window.kind.hides_by_rect());
    let mut covers: Vec<Rect> = by_rect.map(|window| window.rect).collect();
    let Some(shared) = target.intersect(&region) else {
        return covers;
    };
    let mut candidates = Vec::new();
    for (index, window) in windows.iter().enumerate() {
        let visible = window.visible;
        let Some(part) = visible.intersect(&shared) else {
            continue;
        };
        if window.is_ignored() {
            continue;
        }
        if window.disabled && window.kind == WindowKind::OtherApp {
            // 無効になっているウィンドウは、点から探しても見つからないことがある。
            covers.push(visible);
        } else {
            candidates.push(Candidate {
                index,
                visible,
                part,
            });
        }
    }
    // 小さなものは、格子の点の間に入ることがあるので、重なりの中心も調べる。
    let centers = candidates.iter().map(|c| c.part.center());
    let in_candidate = |p: &Point| candidates.iter().any(|c| c.part.contains(*p));
    for point in centers.chain(grid(shared).filter(in_candidate)) {
        if covers.iter().any(|rect| rect.contains(point)) {
            continue;
        }
        // 監視するウィンドウが無効になっている間は、その下のウィンドウが返ることがある。それは候補にないので、
        // 数えない。見えないサイズ変更の枠は、クリックを受けても、下が見えている。
        let hit = top_at(point).and_then(|top| candidates.iter().find(|c| c.index == top));
        covers.extend(hit.map(|c| c.visible).filter(|v| v.contains(point)));
    }
    covers
}

/// `covers` を影の幅 `shadow` だけ広げ、範囲の中に収める。
pub fn with_shadow(covers: &[Rect], shadow: i32, region: Rect) -> Vec<Rect> {
    covers
        .iter()
        .filter_map(|rect| rect.inflate(shadow).intersect(&region))
        .collect()
}

/// 矩形の中の、格子の点。四隅を含む。
fn grid(rect: Rect) -> impl Iterator<Item = Point> {
    let count = |len: i32, step: i32, (least, most): (i32, i32)| {
        len.div_euclid(step).saturating_add(2).clamp(least, most)
    };
    let columns = count(rect.w, GRID_STEP.0, GRID_COUNT[0]);
    let rows = count(rect.h, GRID_STEP.1, GRID_COUNT[1]);
    let at = |start: i32, len: i32, i: i32, n: i32| {
        let last = i64::from(len.max(1) - 1);
        start.saturating_add((last * i64::from(i) / i64::from(n - 1)) as i32)
    };
    (0..rows).flat_map(move |j| {
        (0..columns).map(move |i| Point {
            x: at(rect.x, rect.w, i, columns),
            y: at(rect.y, rect.h, j, rows),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: Rect = Rect::new(200, 200, 300, 100);

    /// 下の5画素が、監視するウィンドウからはみ出す。
    const REGION: Rect = Rect::new(250, 260, 100, 45);

    fn window(rect: Rect) -> WindowAbove {
        WindowAbove {
            kind: WindowKind::OtherApp,
            rect,
            visible: rect,
            from_target: false,
            cloaked: false,
            click_through: false,
            disabled: false,
        }
    }

    /// `windows`(奥から手前の順)を本当の画面に見立てて、点に写っているものを答える。
    fn top_at(windows: &[WindowAbove]) -> impl Fn(Point) -> Option<usize> {
        let windows = windows.to_vec();
        move |point| {
            let takes_click = |w: &WindowAbove| !w.click_through && !w.disabled && !w.cloaked;
            windows
                .iter()
                .rposition(|w| takes_click(w) && w.rect.contains(point))
        }
    }

    fn hidden_by(windows: &[WindowAbove]) -> Vec<Rect> {
        covers(windows, TARGET, REGION, top_at(windows))
    }

    /// 上に重なったものを数える。小さくて格子の点(260、282、304 の行)の間に入るものも見落とさない。
    #[test]
    fn windows_on_top_hide_the_region() {
        for rect in [Rect::new(240, 250, 40, 40), Rect::new(300, 288, 20, 8)] {
            assert_eq!(hidden_by(&[window(rect)]), [rect]);
        }
        assert_eq!(hidden_by(&[]), []);
    }

    /// 範囲がはみ出した先に見えている、隣のウィンドウは数えない。
    #[test]
    fn neighbours_do_not_hide() {
        assert_eq!(hidden_by(&[window(Rect::new(200, 300, 300, 100))]), []);
    }

    /// 透明なもの(重なっているのに、点に写っているのは別のウィンドウ)は数えない。その上に見えているものは数える。
    #[test]
    fn transparent_windows_are_seen_through() {
        let glass = window(Rect::new(0, 0, 1_920, 1_080));
        assert_eq!(covers(&[glass], TARGET, REGION, |_| None), []);
        let note = Rect::new(300, 270, 40, 20);
        let on_note = |p| note.contains(p).then_some(1);
        let windows = [glass, window(note)];
        assert_eq!(covers(&windows, TARGET, REGION, on_note), [note]);
    }

    /// 監視するウィンドウのダイアログ、見えなくされたもの、クリックを素通しするもの、取り込みに写らないものは
    /// 数えない。
    #[test]
    fn harmless_windows_are_ignored() {
        let plain = window(REGION);
        for ignored in [
            WindowAbove {
                from_target: true,
                ..plain
            },
            WindowAbove {
                cloaked: true,
                ..plain
            },
            WindowAbove {
                click_through: true,
                ..plain
            },
            WindowAbove {
                kind: WindowKind::OwnUncaptured,
                ..plain
            },
        ] {
            assert_eq!(covers(&[ignored], TARGET, REGION, |_| Some(0)), []);
        }
    }

    /// 自分のバナーや枠は、クリックを素通ししていても、監視するウィンドウからはみ出した所だけにかかっていても数える。
    #[test]
    fn own_popups_hide_by_their_rects() {
        for rect in [REGION, Rect::new(250, 301, 100, 10)] {
            let popup = WindowAbove {
                kind: WindowKind::OwnPopup,
                click_through: true,
                ..window(rect)
            };
            assert_eq!(hidden_by(&[popup]), [rect]);
            let elsewhere = Rect::new(900, 900, 10, 10);
            assert_eq!(covers(&[popup], elsewhere, REGION, |_| None), [rect]);
        }
    }

    /// ダイアログを出して無効になっているほかのアプリは、点から見つからなくても数える。自分のものは、点で確かめる。
    #[test]
    fn disabled_apps_hide_without_a_hit() {
        let disabled = WindowAbove {
            disabled: true,
            ..window(REGION)
        };
        assert_eq!(hidden_by(&[disabled]), [REGION]);
        let own = WindowAbove {
            kind: WindowKind::OwnWindow,
            ..disabled
        };
        assert_eq!(hidden_by(&[own]), []);
    }

    /// 見えないサイズ変更の枠だけが範囲にかかっているものは、数えない。
    #[test]
    fn invisible_borders_do_not_hide() {
        let bordered = |visible: Rect| WindowAbove {
            visible,
            ..window(visible.inflate(8))
        };
        // 範囲は 349 の列まで。見えている所が 348 の列からなら、範囲を隠している。
        let touching = Rect::new(348, 200, 200, 200);
        assert_eq!(hidden_by(&[bordered(touching)]), [touching]);
        let beside = touching.offset(4, 0);
        assert_eq!(hidden_by(&[bordered(beside)]), []);
        // 見えている所がすべてほかのウィンドウの下にあれば、はみ出した枠の下に見えているのは、そのまた下。
        let note = Rect::new(300, 270, 20, 10);
        let over_note = note.inflate(2);
        let windows = [window(REGION), bordered(note), window(over_note)];
        assert_eq!(hidden_by(&windows), [over_note, REGION]);
    }

    /// 影の分だけ広げ、範囲の中に収める。
    #[test]
    fn shadow_spreads_within_the_region() {
        let cover = Rect::new(240, 250, 40, 40);
        let spread = with_shadow(&[cover], 24, REGION);
        assert_eq!(spread, [Rect::new(250, 260, 54, 45)]);
        assert_eq!(with_shadow(&[], 24, REGION), []);
    }

    /// 格子の点は、範囲の四隅を含み、範囲からはみ出さない。広い範囲ほど増え、上限で止まる。
    #[test]
    fn grid_covers_corners_and_stays_inside() {
        for (size, count) in [
            ((101, 51), 15),
            ((400, 200), 6 * 5),
            ((1_094, 517), 12 * 9),
            ((7_680, 4_320), 12 * 9),
        ] {
            let region = Rect::new(10, 20, size.0, size.1);
            let points: Vec<Point> = grid(region).collect();
            assert_eq!(points.len(), count, "{size:?}");
            assert!(points.iter().all(|p| region.contains(*p)));
            let (right, bottom) = (region.right() - 1, region.bottom() - 1);
            for corner in [(10, 20), (right, 20), (10, bottom), (right, bottom)] {
                assert!(points.iter().any(|p| (p.x, p.y) == corner), "{corner:?}");
            }
        }
        // 1画素の範囲でも、その画素だけを指す。
        assert!(grid(Rect::new(5, 5, 1, 1)).all(|p| p == Point { x: 5, y: 5 }));
    }
}

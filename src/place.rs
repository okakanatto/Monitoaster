//! メインウィンドウを、監視する範囲に重ならない所へ置く計算。監視する所を、自分で隠さないようにする。
//!
//! メインウィンドウ(ui)が使う。座標は物理ピクセルの画面座標。OS に依存しない。

#![forbid(unsafe_code)]

use crate::types::{Point, Rect};

/// ウィンドウを置けるモニター1台。
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// 作業領域(タスクバーを除いた部分)。
    pub work: Rect,
    /// ここに置いたときの、ウィンドウの幅と高さ。拡大率の違うモニターでは変わる。
    pub size: (i32, i32),
}

/// 範囲に重ならないウィンドウの矩形。今の所 `window` から動かす距離がいちばん短いものを選ぶ。
///
/// `gap` は範囲との間に空ける長さ(範囲を囲む枠の分)。今の所で重なっていないか、どこにも置けなければ `None`
/// (動かさない)。
pub fn beside(window: Rect, region: Rect, gap: i32, rooms: &[Room]) -> Option<Rect> {
    let keep_out = region.inflate(gap);
    window.intersect(&keep_out)?;
    let candidates = rooms.iter().flat_map(|Room { work, size: (w, h) }| {
        let (w, h) = (*w, *h);
        // 範囲の右、左、下、上。もう一方の向きは、今の所に近い位置にする。
        let near = clamp_into(
            Point {
                x: window.x,
                y: window.y,
            },
            (w, h),
            work,
        );
        [
            near,
            Point {
                x: keep_out.right(),
                ..near
            },
            Point {
                x: keep_out.x.saturating_sub(w),
                ..near
            },
            Point {
                y: keep_out.bottom(),
                ..near
            },
            Point {
                y: keep_out.y.saturating_sub(h),
                ..near
            },
        ]
        .map(|p| Rect::new(p.x, p.y, w, h))
        .into_iter()
        .filter(move |rect| fits(*rect, work))
    });
    let distance = |rect: &Rect| {
        let (dx, dy) = (
            i64::from(rect.x) - i64::from(window.x),
            i64::from(rect.y) - i64::from(window.y),
        );
        dx * dx + dy * dy
    };
    candidates
        .filter(|rect| rect.intersect(&keep_out).is_none())
        .min_by_key(distance)
}

/// 作業領域に収まる、`at` にいちばん近い左上。収まらない大きさなら、作業領域の左上。
fn clamp_into(at: Point, (w, h): (i32, i32), work: &Rect) -> Point {
    let right = work.right().saturating_sub(w).max(work.x);
    let bottom = work.bottom().saturating_sub(h).max(work.y);
    Point {
        x: at.x.clamp(work.x, right),
        y: at.y.clamp(work.y, bottom),
    }
}

/// `rect` がすべて `work` の中にあるか。
fn fits(rect: Rect, work: &Rect) -> bool {
    rect.x >= work.x
        && rect.y >= work.y
        && rect.right() <= work.right()
        && rect.bottom() <= work.bottom()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect::new(0, 0, 1920, 1040);

    /// 拡大率の同じモニターの中で、`region` をよけた左上。
    fn beside_in(window: Rect, region: Rect, works: &[Rect]) -> Option<(i32, i32)> {
        let size = (window.w, window.h);
        let rooms: Vec<Room> = works.iter().map(|&work| Room { work, size }).collect();
        beside(window, region, 4, &rooms).map(|to| (to.x, to.y))
    }

    /// 重なっていなければ動かさない。
    #[test]
    fn stays_when_it_does_not_overlap() {
        let window = Rect::new(1200, 200, 400, 600);
        let region = Rect::new(100, 100, 800, 600);
        assert_eq!(beside_in(window, region, &[WORK]), None);
    }

    /// 近い方の脇へ、枠の分だけ空けてよける。
    #[test]
    fn moves_to_the_nearest_side() {
        let region = Rect::new(600, 200, 500, 500);
        let right = Rect::new(900, 300, 400, 600);
        assert_eq!(beside_in(right, region, &[WORK]), Some((1104, 300)));
        let left = Rect::new(400, 300, 400, 600);
        assert_eq!(beside_in(left, region, &[WORK]), Some((196, 300)));
    }

    /// 横に空きがなければ、縦に空いた所へよける。
    #[test]
    fn uses_the_room_above_or_below() {
        let region = Rect::new(0, 700, 1920, 300);
        let window = Rect::new(700, 300, 400, 600);
        assert_eq!(beside_in(window, region, &[WORK]), Some((700, 96)));
    }

    /// 画面いっぱいの範囲でも、別のモニターがあればそちらへ移る。なければ動かさない。
    #[test]
    fn uses_another_monitor_or_gives_up() {
        let region = Rect::new(0, 0, 1920, 1080);
        let window = Rect::new(760, 220, 400, 600);
        assert_eq!(beside_in(window, region, &[WORK]), None);
        let second = Rect::new(1920, 0, 1280, 984);
        let moved = beside_in(window, region, &[WORK, second]);
        assert_eq!(moved, Some((1924, 220)));
    }

    /// 拡大率の違うモニターへ移るときは、移った先での大きさで収める。左のモニターでも、範囲の側にはみ出さない。
    #[test]
    fn size_on_the_other_monitor_decides_the_place() {
        let region = Rect::new(0, 0, 2560, 1440);
        let window = Rect::new(1100, 900, 360, 430);
        let here = Room {
            work: Rect::new(0, 0, 2560, 1392),
            size: (360, 430),
        };
        for (x, expected) in [(2560, (2564, 363)), (-1920, (-544, 363))] {
            let other = Room {
                work: Rect::new(x, 0, 1920, 1008),
                size: (540, 645),
            };
            let moved = beside(window, region, 4, &[here, other]);
            let (left, top) = expected;
            assert_eq!(moved, Some(Rect::new(left, top, 540, 645)));
        }
    }

    /// 作業領域より大きなウィンドウや、端の座標でも止まらない。
    #[test]
    fn survives_odd_sizes() {
        let huge = Rect::new(0, 0, 5000, 5000);
        assert_eq!(beside_in(huge, Rect::new(10, 10, 20, 20), &[WORK]), None);
        let far = Rect::new(i32::MAX - 10, i32::MAX - 10, 400, 600);
        let region = Rect::new(i32::MAX - 20, i32::MAX - 20, 20, 20);
        let room = Room {
            work: WORK,
            size: (400, 600),
        };
        beside(far, region, i32::MAX, &[room]);
        assert_eq!(beside(huge, huge, 4, &[]), None);
    }
}

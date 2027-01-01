//! platform/canvas の単体試験。

use super::*;
use crate::platform::draw_offscreen;
use std::f32::consts::{FRAC_PI_2, PI};

const WHITE: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

/// 透明な 200 四方に描いた絵の、不透明度(0〜255)を調べる。
struct Alpha(Vec<[u8; 4]>);

impl Alpha {
    const SIZE: u32 = 200;

    fn draw(paint: impl FnOnce(&Canvas<'_>)) -> Self {
        Self(draw_offscreen(Self::SIZE, Self::SIZE, paint).expect("描画"))
    }

    fn at(&self, x: u32, y: u32) -> u8 {
        self.0[(y * Self::SIZE + x) as usize][3]
    }

    /// 少しでも描いた画素を囲む範囲(左、上、右、下。右と下は含まない)。なければ `None`。
    fn painted(&self) -> Option<(u32, u32, u32, u32)> {
        let all = (0..Self::SIZE).flat_map(|y| (0..Self::SIZE).map(move |x| (x, y)));
        all.filter(|&(x, y)| self.at(x, y) > 0)
            .map(|(x, y)| (x, y, x + 1, y + 1))
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
    }
}

/// 長方形は時計回りに回る。右下がり45度なら、中心から右下と左上に伸びる。
#[test]
fn rotated_rect_turns_clockwise() {
    let image = Alpha::draw(|c| {
        c.fill_rotated_rect(100.0, 100.0, 120.0, 10.0, PI / 4.0, WHITE);
    });
    assert_eq!(image.at(130, 130), 255);
    assert_eq!(image.at(70, 70), 255);
    assert_eq!(image.at(130, 70), 0);
    assert_eq!(image.at(150, 150), 0);
}

/// 半円は、角度0で左半分。時計回りに回り、90度で上半分、180度で右半分になる。
#[test]
fn half_disc_is_left_half_and_turns_clockwise() {
    // 中心から見て左上、右上、右下、左下。
    let painted = |angle| {
        let image = Alpha::draw(|c| c.fill_half_disc(100.0, 100.0, 50.0, angle, WHITE));
        [(75, 75), (125, 75), (125, 125), (75, 125)].map(|(x, y)| image.at(x, y) == 255)
    };
    assert_eq!(painted(0.0), [true, false, false, true]);
    assert_eq!(painted(FRAC_PI_2), [true, true, false, false]);
    assert_eq!(painted(PI), [false, true, true, false]);
}

/// 線の端は丸く、太さの半分だけ外に出る。長さが0なら点になる。
#[test]
fn line_has_round_ends() {
    let image = Alpha::draw(|c| c.draw_line((50.0, 50.0), (150.0, 50.0), 40.0, WHITE));
    assert_eq!(image.at(100, 35), 255);
    assert_eq!(image.at(34, 50), 255);
    assert_eq!(image.at(33, 33), 0);
    assert_eq!(image.at(165, 50), 255);
    assert_eq!((image.at(28, 50), image.at(171, 50)), (0, 0));

    let dot = Alpha::draw(|c| c.draw_line((50.0, 50.0), (50.0, 50.0), 40.0, WHITE));
    assert_eq!((dot.at(34, 50), dot.at(50, 65)), (255, 255));
    assert_eq!((dot.at(33, 33), dot.at(71, 50)), (0, 0));
}

/// 光は、中心から半径まで単調に弱くなり、半径の外には出ない。色は指定したとおり。
#[test]
fn glow_fades_to_nothing_at_radius() {
    let orange = D2D1_COLOR_F {
        r: 1.0,
        g: 0.5,
        b: 0.0,
        a: 1.0,
    };
    let image = Alpha::draw(|c| c.fill_glow(100.0, 100.0, 80.0, orange));
    let [b, g, r, a] = image.0[(100 * Alpha::SIZE + 100) as usize];
    assert!(b == 0 && g.abs_diff(128) <= 6 && r >= 250 && a >= 250);
    let ray: Vec<u8> = (100..200).map(|x| image.at(x, 100)).collect();
    assert!(ray.is_sorted_by(|a, b| a >= b));
    assert!(ray[40].abs_diff(143) <= 6, "半分の距離で約56%: {}", ray[40]);
    assert!(ray[80..].iter().all(|&a| a == 0));
    // 不透明度は、その割合だけ全体を薄くする。
    let faint = Alpha::draw(|c| c.fill_glow(100.0, 100.0, 80.0, D2D1_COLOR_F { a: 0.5, ..orange }));
    assert!(faint.at(100, 100).abs_diff(127) <= 3);
}

/// 抜いた矩形の中は塗らず、外へ向かって濃くなり、ぼかしの外は一様になる。つなぎ目は見えない。
#[test]
fn fill_except_leaves_hole_and_has_no_seams() {
    let hole = rect_f(80.0, 70.0, 120.0, 110.0);
    let image = Alpha::draw(|c| c.fill_except(hole, 40.0, WHITE));
    assert_eq!(
        (image.at(80, 70), image.at(100, 90), image.at(119, 109)),
        (0, 0, 0)
    );
    assert_eq!(
        (image.at(5, 5), image.at(100, 5), image.at(195, 100)),
        (255, 255, 255)
    );
    // 隣の画素と急に変わるところがない。
    for y in 1..Alpha::SIZE {
        for x in 1..Alpha::SIZE {
            let here = image.at(x, y);
            let step = here
                .abs_diff(image.at(x - 1, y))
                .max(here.abs_diff(image.at(x, y - 1)));
            assert!(step <= 16, "({x}, {y}) で {step}");
        }
    }
}

/// 文字は矩形の中央に収まる。縦書きは縦に、横書きは横に長い。空の文字列は何も描かない。
#[test]
fn text_fits_in_rect() {
    let area = rect_f(20.0, 20.0, 180.0, 180.0);
    for (text, vertical) in [("ジ\nョ\nブ\n完\n了", true), ("ジョブ完了", false)] {
        let image = Alpha::draw(|c| c.draw_text(text, vertical, area, 100.0, 0.0, WHITE));
        let (left, top, right, bottom) = image.painted().expect("文字");
        // 字の飾りやぼけで、枠からわずかに出ることがある。
        assert!(left >= 16 && top >= 16 && right <= 184 && bottom <= 184);
        let (w, h) = (right - left, bottom - top);
        assert!(if vertical { h > w * 3 } else { w > h * 3 }, "{w}×{h}");
        assert!((left + right).abs_diff(200) <= 16 && (top + bottom).abs_diff(200) <= 16);
    }
    // 直角に回すと、横書きの行が縦に長くなる。中心は動かない。
    let turned = Alpha::draw(|c| {
        let quarter = std::f32::consts::FRAC_PI_2;
        c.draw_text("ジョブ完了", false, area, 100.0, quarter, WHITE);
    });
    let (left, top, right, bottom) = turned.painted().expect("文字");
    assert!(bottom - top > (right - left) * 3);
    assert!((left + right).abs_diff(200) <= 16 && (top + bottom).abs_diff(200) <= 16);
    let empty = Alpha::draw(|c| c.draw_text("", true, area, 100.0, 0.0, WHITE));
    assert_eq!(empty.painted(), None);
}

/// 回した楕円は、中心を動かさずに、軸の向きだけが変わる。
#[test]
fn ellipse_turns_around_its_center() {
    let quarter = std::f32::consts::FRAC_PI_2;
    for (angle, (w, h)) in [(0.0, (80, 20)), (quarter, (20, 80))] {
        let image = Alpha::draw(|c| {
            c.fill_rotated_ellipse(100.0, 100.0, 40.0, 10.0, angle, WHITE);
        });
        let (left, top, right, bottom) = image.painted().expect("楕円");
        assert!((right - left).abs_diff(w) <= 2 && (bottom - top).abs_diff(h) <= 2);
        assert!((left + right).abs_diff(200) <= 2 && (top + bottom).abs_diff(200) <= 2);
    }
}

/// 変形は、描いたあとに元へ戻る。
#[test]
fn transform_does_not_leak_into_next_shape() {
    let image = Alpha::draw(|c| {
        let clear = D2D1_COLOR_F { a: 0.0, ..WHITE };
        c.fill_rotated_rect(60.0, 60.0, 10.0, 10.0, 1.0, clear);
        c.fill_half_disc(60.0, 60.0, 10.0, 1.0, clear);
        c.draw_line((50.0, 50.0), (60.0, 80.0), 3.0, clear);
        c.draw_text("あ", true, rect_f(50.0, 50.0, 90.0, 90.0), 20.0, 0.0, clear);
        c.fill_rect(rect_f(10.0, 20.0, 30.0, 50.0), WHITE);
    });
    assert_eq!(image.painted(), Some((10, 20, 30, 50)));
}

/// 塗り分けは、矩形の外の画素をちょうど1回ずつ覆う(隙間も重なりもない)。矩形が端にかかっても、
/// 描画先の外にはみ出していても、大きさがなくても同じ。
#[test]
fn surround_covers_each_pixel_once() {
    let bounds = rect_f(0.0, 0.0, 40.0, 30.0);
    for (hole, feather) in [
        (rect_f(10.0, 8.0, 20.0, 16.0), 4.0),
        (rect_f(10.4, 7.6, 20.4, 16.4), 3.7),
        (rect_f(10.0, 8.0, 20.0, 16.0), 0.0),
        (rect_f(-5.0, 20.0, 6.0, 50.0), 7.0),
        (rect_f(-90.0, -90.0, 90.0, 90.0), 7.0),
        (rect_f(60.0, 60.0, 70.0, 70.0), 5.0),
        (rect_f(12.0, 12.0, 12.0, 12.0), 6.0),
        (rect_f(20.0, 16.0, 10.0, 8.0), 2.0),
    ] {
        let inside =
            |r: &D2D_RECT_F, x: f32, y: f32| x > r.left && x < r.right && y > r.top && y < r.bottom;
        let rounded = rect_f(
            hole.left.round(),
            hole.top.round(),
            hole.right.round(),
            hole.bottom.round(),
        );
        for (x, y) in (0..30).flat_map(|y| (0..40).map(move |x| (x as f32 + 0.5, y as f32 + 0.5))) {
            let covered = surround(bounds, hole, feather)
                .filter(|piece| inside(&piece.dest, x, y))
                .count();
            let expected = usize::from(!inside(&rounded, x, y));
            assert_eq!(covered, expected, "{hole:?} の ({x}, {y})");
        }
    }
}

/// 収まるなら大きさを変えず、はみ出すなら、きつい方の辺に合わせて小さくする。
#[test]
fn fit_only_shrinks() {
    assert_eq!(fit(0.5, (100.0, 100.0), (80.0, 60.0)), 0.5);
    assert_eq!(fit(1.0, (100.0, 200.0), (50.0, 50.0)), 0.25);
    assert_eq!(fit(1.0, (0.0, 100.0), (50.0, 100.0)), 1.0);
}

/// 色が次々に変わっても、持っておく絵は増え続けない。
#[test]
fn blur_cache_is_bounded() {
    let color = |i: u32| D2D1_COLOR_F {
        r: (i % 32) as f32 / 31.0,
        g: (i / 32) as f32 / 31.0,
        ..WHITE
    };
    Alpha::draw(|c| {
        for i in 0..600 {
            c.fill_glow(50.0, 50.0, 10.0, color(i));
            assert!(c.tools.blurs.borrow().len() <= MAX_BLURS);
        }
        // 見分けられないほど近い色は、同じ絵を使う。
        let before = c.tools.blurs.borrow().len();
        c.fill_glow(
            50.0,
            50.0,
            10.0,
            D2D1_COLOR_F {
                b: 0.99,
                ..color(599)
            },
        );
        assert_eq!(c.tools.blurs.borrow().len(), before);
    });
}

//! detect の単体試験。

#![forbid(unsafe_code)]

use super::color::*;
use super::pixels::*;
use super::*;
use crate::random::Rng;
use crate::types::Point;

/// ロックやスリープのあとの再開では、画像は捨てるが、動きを見たことは保つので、戻ったあとの静止で検知する。
/// Change は新しい基準から数え直す。
#[test]
fn dropping_images_keeps_only_what_was_seen() {
    let (moving, still) = (solid(100, 100, GRAY), solid(100, 100, BLACK));
    let p = params(Trigger::Still, 0.03);
    let mut d = Detector::new();
    feed(&mut d, &moving, &p);
    feed(&mut d, &still, &p);
    assert!(!d.before_change.is_empty());
    d.drop_images();
    assert!(d.before_change.capacity() == 0 && d.prev.capacity() == 0);
    assert!(!feed(&mut d, &moving, &p).fired);
    assert!(feed(&mut d, &moving, &p).fired);

    let p = params(Trigger::Change, 0.03);
    let mut d = Detector::new();
    feed(&mut d, &moving, &p);
    d.drop_images();
    assert_eq!(d.base.image.capacity(), 0);
    assert!(!feed(&mut d, &still, &p).fired);
    assert!(!feed(&mut d, &still, &p).fired);
    assert!(feed(&mut d, &moving, &p).fired);
}

const RED: [u8; 3] = [255, 0, 0];
const NOTHING: Reading = Reading {
    value: 0.0,
    hit: false,
    fired: false,
};
const GRAY: [u8; 3] = [100, 100, 100];
const BLACK: [u8; 3] = [0, 0, 0];

/// 単色(R, G, B)で塗った BGRX 画像を作る。X は 0。
fn solid(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut v = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..w * h {
        v.extend_from_slice(&[rgb[2], rgb[1], rgb[0], 0]);
    }
    v
}

/// 左端の `percent`% の列を別の色で塗る。
fn paint_left(buf: &mut [u8], w: u32, percent: u32, rgb: [u8; 3]) {
    let cols = (w * percent / 100) as usize;
    for row in buf.chunks_exact_mut(w as usize * 4) {
        for px in row.as_chunks_mut::<4>().0.iter_mut().take(cols) {
            px[..3].copy_from_slice(&[rgb[2], rgb[1], rgb[0]]);
        }
    }
}

/// 単色の上に左端 `percent`% を別の色で塗った画像。
fn left(w: u32, h: u32, bg: [u8; 3], percent: u32, fg: [u8; 3]) -> Vec<u8> {
    let mut v = solid(w, h, bg);
    paint_left(&mut v, w, percent, fg);
    v
}

fn frame(w: u32, h: u32, data: &[u8]) -> Frame<'_> {
    Frame {
        width: w,
        height: h,
        bgra: data,
    }
}

/// 1コマで検知する設定。
fn params(trigger: Trigger, area: f64) -> Params {
    Params {
        trigger,
        tolerance: 10,
        area_ratio: area,
        full_pixels: 20_000,
        hold_ms: 0,
        color: RED,
        tint: None,
    }
}

/// 直前のコマの0.5秒後に、次のコマを渡す。
fn next(d: &mut Detector, frame: &Frame, p: &Params) -> Option<Reading> {
    d.feed(d.last_at.map_or(0, |last| last + 500), frame, &[], p, None)
}

fn feed(d: &mut Detector, data: &[u8], p: &Params) -> Reading {
    next(d, &frame(100, 100, data), p).expect("正しいフレーム")
}

/// 時刻を決めて、次のコマを渡す。
fn at(d: &mut Detector, now: u64, data: &[u8], p: &Params) -> Reading {
    d.feed(now, &frame(100, 100, data), &[], p, None)
        .expect("正しいフレーム")
}

/// 監視中に設定を変えたら、新しい設定で動き(指定色)を見たかを判断し直す。古い設定で見たものを
/// 「止まった」「消えた」と取り違えない。新しい設定でも見ていれば保つ。
#[test]
fn stricter_params_look_for_motion_again() {
    // 緑が10%見えている。
    let green = left(100, 100, GRAY, 10, [0x22, 0xaa, 0x44]);
    let mut p = params(Trigger::ColorOut, 0.03);
    p.color = [0x22, 0xaa, 0x44];
    type Change = fn(&mut Params);
    let changes: [(&str, Change, bool); 6] = [
        ("別の色", |p| p.color = RED, true),
        ("見た値より上げる", |p| p.area_ratio = 0.12, true),
        ("見た値まで上げる", |p| p.area_ratio = 0.10, false),
        ("許容差を下げる", |p| p.tolerance = 5, true),
        ("しきい値を下げる", |p| p.area_ratio = 0.01, false),
        ("通知するまでの時間", |p| p.hold_ms = 10_000, false),
    ];
    for (name, change, forgets) in changes {
        let mut d = Detector::new();
        feed(&mut d, &green, &p);
        assert!(!d.progress(&p).waiting);
        let mut q = p;
        change(&mut q);
        let reading = feed(&mut d, &solid(100, 100, GRAY), &q);
        assert_eq!(d.progress(&q).waiting, forgets, "{name}");
        assert_eq!(reading.fired, !forgets && q.hold_ms == 0, "{name}");
    }
}

/// 「監視を続ける」で戻ったとき、出たままの指定色ではもう一度検知しない。いったん消えて、また現れたら検知する。
#[test]
fn color_that_never_left_does_not_fire_again() {
    let p = params(Trigger::ColorIn, 0.03);
    let (red, gray) = (solid(100, 100, RED), solid(100, 100, GRAY));
    let mut d = Detector::new();
    d.await_next_event();
    assert!(d.progress(&p).waiting);
    for _ in 0..3 {
        assert!(!feed(&mut d, &red, &p).fired);
        assert!(d.progress(&p).waiting);
        d.forget_last_frame();
    }
    assert!(!feed(&mut d, &gray, &p).fired);
    assert!(!d.progress(&p).waiting);
    assert!(feed(&mut d, &red, &p).fired);
}

/// 設定を変えたら、続いた時間を数え直す。`hold_ms` だけの変更なら、数えた時間をそのまま使う。
#[test]
fn changing_the_condition_restarts_the_clock() {
    type Change = fn(&mut Params);
    let changes: [(&str, Change, u32); 5] = [
        ("しきい値", |p| p.area_ratio = 0.5, 0),
        ("許容差", |p| p.tolerance = 5, 0),
        ("色", |p| p.color = GRAY, 0),
        ("変化の量の上限", |p| p.full_pixels = 5_000, 0),
        ("通知するまでの時間", |p| p.hold_ms = 50_000, 6_000),
    ];
    for (name, change, held_ms) in changes {
        let mut p = params(Trigger::Change, 0.03);
        p.hold_ms = 60_000;
        let mut d = Detector::new();
        feed(&mut d, &solid(100, 100, GRAY), &p);
        let moved = solid(100, 100, BLACK);
        for _ in 0..12 {
            feed(&mut d, &moved, &p);
        }
        assert_eq!(d.progress(&p).held_ms, 5_500);
        change(&mut p);
        feed(&mut d, &moved, &p);
        assert_eq!(d.progress(&p).held_ms, held_ms, "{name}");
    }
    // 縮めた `hold_ms` にもう届いていれば、次のコマで検知する。
    let mut p = params(Trigger::Change, 0.03);
    p.hold_ms = 60_000;
    let mut d = Detector::new();
    feed(&mut d, &solid(100, 100, GRAY), &p);
    for _ in 0..3 {
        assert!(!feed(&mut d, &solid(100, 100, BLACK), &p).fired);
    }
    p.hold_ms = 1_500;
    assert!(feed(&mut d, &solid(100, 100, BLACK), &p).fired);
}

/// しきい値が3%なら、1%の変化では検知しない。
#[test]
fn one_percent_change_does_not_fire() {
    let p = params(Trigger::Change, 0.03);
    let mut d = Detector::new();
    let base = solid(100, 100, GRAY);
    let moved = left(100, 100, GRAY, 1, RED);
    assert_eq!(feed(&mut d, &base, &p), NOTHING);
    for _ in 0..5 {
        let r = feed(&mut d, &moved, &p);
        assert!((r.value - 0.01).abs() < 1e-12);
        assert!(!r.fired);
    }
}

/// しきい値が3%、`hold_ms` が1秒なら、9%の変化が1秒続くと検知する。
#[test]
fn nine_percent_change_for_one_second_fires() {
    let p = Params {
        hold_ms: 1000,
        ..params(Trigger::Change, 0.03)
    };
    let mut d = Detector::new();
    let moved = left(100, 100, GRAY, 9, RED);
    assert!(!feed(&mut d, &solid(100, 100, GRAY), &p).fired);
    let r1 = feed(&mut d, &moved, &p);
    assert!((r1.value - 0.09).abs() < 1e-12);
    assert!(r1.hit && !r1.fired);
    assert!(!feed(&mut d, &moved, &p).fired);
    assert!(feed(&mut d, &moved, &p).fired);
    // 条件が続く限り検知したまま。
    assert!(feed(&mut d, &moved, &p).fired);
}

/// 許容差と同じ大きさまでの色のずれは数えない。それより1でも大きければ数える。
#[test]
fn shift_within_tolerance_is_zero() {
    for trigger in [Trigger::Change, Trigger::Still] {
        for ch in 0..3 {
            let p = params(trigger, 0.5);
            let mut d = Detector::new();
            feed(&mut d, &solid(100, 100, GRAY), &p);
            let mut c = GRAY;
            c[ch] += 10;
            assert_eq!(feed(&mut d, &solid(100, 100, c), &p).value, 0.0);

            let mut d = Detector::new();
            feed(&mut d, &solid(100, 100, GRAY), &p);
            c[ch] += 1;
            assert_eq!(feed(&mut d, &solid(100, 100, c), &p).value, 1.0);
        }
    }
    // 色の条件でも、境目は同じ。
    let p = Params {
        color: GRAY,
        ..params(Trigger::ColorIn, 0.5)
    };
    let mut d = Detector::new();
    assert_eq!(
        feed(&mut d, &solid(100, 100, [110, 90, 110]), &p).value,
        1.0
    );
    assert_eq!(
        feed(&mut d, &solid(100, 100, [111, 100, 100]), &p).value,
        0.0
    );
    assert_eq!(
        feed(&mut d, &solid(100, 100, [100, 89, 100]), &p).value,
        0.0
    );
}

/// Still は、最初から静止している画面では検知しない。
#[test]
fn still_does_not_fire_on_screen_still_from_start() {
    let p = params(Trigger::Still, 0.03);
    let mut d = Detector::new();
    let img = solid(100, 100, GRAY);
    for _ in 0..10 {
        let r = feed(&mut d, &img, &p);
        assert_eq!(r.value, 0.0);
        assert!(!r.fired);
    }
}

/// ColorOut は、指定色が一度現れるまで検知しない。
#[test]
fn color_out_does_not_fire_until_color_appears() {
    let p = params(Trigger::ColorOut, 0.05);
    let mut d = Detector::new();
    let absent = solid(100, 100, GRAY);
    let present = left(100, 100, GRAY, 10, RED);
    for _ in 0..3 {
        assert!(!feed(&mut d, &absent, &p).fired);
    }
    let r = feed(&mut d, &present, &p);
    assert!((r.value - 0.10).abs() < 1e-12);
    assert!(!r.fired);
    let r = feed(&mut d, &absent, &p);
    assert_eq!(r.value, 0.0);
    assert!(r.fired);
}

/// 途中で条件が外れたら、続いた時間を数え直す。
#[test]
fn clock_restarts_when_condition_breaks() {
    let p = Params {
        hold_ms: 1000,
        ..params(Trigger::Change, 0.03)
    };
    let mut d = Detector::new();
    let base = solid(100, 100, GRAY);
    let moved = left(100, 100, GRAY, 9, RED);
    feed(&mut d, &base, &p);
    assert!(!feed(&mut d, &moved, &p).fired);
    assert!(!feed(&mut d, &moved, &p).fired);
    assert!(!feed(&mut d, &base, &p).fired); // 外れた
    assert!(!feed(&mut d, &moved, &p).fired);
    assert!(!feed(&mut d, &moved, &p).fired);
    assert!(feed(&mut d, &moved, &p).fired);
    assert!(!feed(&mut d, &base, &p).fired); // 外れたら止まる
}

/// 続いた時間は、コマ数ではなく時計で数える。間隔がばらついても、満たし始めてからの時間で検知する。
#[test]
fn hold_is_measured_by_the_clock() {
    let p = Params {
        hold_ms: 1_000,
        ..params(Trigger::Change, 0.03)
    };
    let (gray, red) = (solid(100, 100, GRAY), solid(100, 100, RED));
    let run = |times: &[u64]| -> Option<u64> {
        let mut d = Detector::new();
        at(&mut d, 0, &gray, &p);
        times
            .iter()
            .copied()
            .find(|now| at(&mut d, *now, &red, &p).fired)
    };
    assert_eq!(run(&[300, 400, 500, 1_299, 1_300, 1_400]), Some(1_300));
    assert_eq!(run(&[300, 1_350, 1_400]), Some(1_350));
    // コマがいくつあっても、時間がたつまでは検知しない。
    let crowded: Vec<u64> = (0..100).map(|i| 300 + i * 9).collect();
    assert_eq!(run(&crowded), None);
    // コマの間が5秒を超えたら、数え直す。ちょうど5秒なら続いている。
    assert_eq!(run(&[300, 5_300]), Some(5_300));
    assert_eq!(run(&[300, 5_301, 6_300, 6_301]), Some(6_301));
    // 時計が戻ったら、そこから数え直す。
    assert_eq!(run(&[10_000, 500, 1_499, 1_500]), Some(1_500));
}

/// `hold_ms` が 0 なら、満たした最初のコマで検知する。
#[test]
fn zero_hold_fires_on_the_first_hit() {
    let p = params(Trigger::Change, 0.03);
    let mut d = Detector::new();
    feed(&mut d, &solid(100, 100, GRAY), &p);
    let r = feed(&mut d, &solid(100, 100, RED), &p);
    assert!(r.hit && r.fired);
}

/// 範囲の大きさが変わったら基準を取り直す(最初のコマとして扱う)。
#[test]
fn size_change_starts_from_a_new_base() {
    let p = params(Trigger::Change, 0.03);
    let mut d = Detector::new();
    let a = solid(100, 100, GRAY);
    feed(&mut d, &a, &p);
    assert!(feed(&mut d, &solid(100, 100, RED), &p).fired);

    let small = solid(50, 40, RED);
    let r = next(&mut d, &frame(50, 40, &small), &p).unwrap();
    assert_eq!(r, NOTHING);
    // 新しい大きさのコマが基準になっている。
    let r = next(&mut d, &frame(50, 40, &small), &p).unwrap();
    assert_eq!(r, NOTHING);
    let other = solid(50, 40, GRAY);
    assert!(next(&mut d, &frame(50, 40, &other), &p).unwrap().fired);
}

/// Still は、動いたあと止まり続けたら検知する。
#[test]
fn still_fires_after_motion_then_stillness() {
    let p = Params {
        hold_ms: 500,
        ..params(Trigger::Still, 0.03)
    };
    let mut d = Detector::new();
    let a = solid(100, 100, GRAY);
    let b = left(100, 100, GRAY, 20, RED);
    assert!(!feed(&mut d, &a, &p).fired); // 最初のコマ
    let r = feed(&mut d, &b, &p); // 動いた
    assert!((r.value - 0.20).abs() < 1e-12);
    assert!(!r.hit);
    let r = feed(&mut d, &b, &p); // 止まった
    assert!(r.hit && !r.fired);
    assert!(feed(&mut d, &b, &p).fired); // 0.5秒止まっていた
    assert!(feed(&mut d, &b, &p).fired);
    assert!(!feed(&mut d, &a, &p).fired); // また動いた
    assert!(!feed(&mut d, &a, &p).fired);
    assert!(feed(&mut d, &a, &p).fired);
}

// ---- 実際の画面に近い絵 ----

const WHITE: [u8; 3] = [255; 3];

/// 幅 `w` の絵の (x, y) に、標準の大きさ(12画素)の漢字のような字を描く。線の縁は、左右で逆の色ににじむ
/// (ClearType)。`kind` ごとに形が違う。
fn glyph(img: &mut [u8], w: usize, (x, y): (usize, usize), kind: usize, fg: [u8; 3]) {
    let (across, down) = [
        ([1, 4, 7, 10], [6, 18]),
        ([2, 5, 8, 11], [4, 28]),
        ([0, 3, 6, 10], [12, 23]),
        ([1, 5, 6, 9], [9, 31]),
        ([2, 4, 9, 10], [5, 16]),
    ][kind];
    for row in 0..12usize {
        // 横を3倍の細かさで塗ってから、隣へにじませる。
        let ink = |at: isize| {
            let at = usize::try_from(at).unwrap_or(usize::MAX);
            let in_stroke = down.iter().any(|&left| (left..left + 3).contains(&at));
            (at < 36 && ((across.contains(&row) && at > 1) || (in_stroke && row > 0))) as u32
        };
        for column in 0..13usize {
            let px = ((y + row) * w + x + column) * 4;
            for (channel, color) in fg.into_iter().enumerate() {
                let at = (column * 3 + channel) as isize;
                let near = [(-2, 1), (-1, 2), (0, 3), (1, 2), (2, 1)];
                let cover: u32 = near.iter().map(|&(d, weight)| ink(at + d) * weight).sum();
                let old = &mut img[px + 2 - channel];
                *old = ((u32::from(*old) * (9 - cover) + u32::from(color) * cover) / 9) as u8;
            }
        }
    }
}

/// `bg` の上に、字を並べた絵。
fn text(size: (u32, u32), bg: [u8; 3], kinds: &[usize], fg: [u8; 3]) -> Vec<u8> {
    let mut img = solid(size.0, size.1, bg);
    for (i, &kind) in kinds.iter().enumerate() {
        glyph(&mut img, size.0 as usize, (4 + i * 13, 4), kind, fg);
    }
    img
}

/// 既定の設定(通知するまでの時間は1秒。「動きが止まったとき」は10秒)。
fn defaults(trigger: Trigger, color: [u8; 3]) -> Params {
    let mut watch = crate::config::Settings::default().watch().clone();
    watch.trigger = trigger;
    watch.color = crate::types::Rgb::new(color[0], color[1], color[2]);
    watch.params(96)
}

/// 「似た色」を `margin` の段階(1〜5。まん中は 3)にして、`color` が表示されたら通知する設定。ほかは既定のまま。
fn color_params(color: [u8; 3], margin: u8) -> Params {
    let mut watch = crate::config::Settings::default().watch().clone();
    watch.trigger = Trigger::ColorIn;
    watch.color = crate::types::Rgb::new(color[0], color[1], color[2]);
    watch.color_margin = margin;
    watch.params(96)
}

/// ふだんの確認の間隔で、`until` まで絵を渡し、検知した時刻を返す。時刻は、監視を始めてからのミリ秒。判定器に渡す時計は
/// 0 から始めず、アプリを起動してしばらくたったときの値にする。
fn first_fired(
    p: &Params,
    size: (u32, u32),
    until: u64,
    picture: impl Fn(u64) -> Vec<u8>,
) -> Option<u64> {
    let mut d = Detector::new();
    let interval = crate::judge::INTERVAL_MS as usize;
    (0..until).step_by(interval).find(|&now| {
        let img = picture(now);
        let reading = d.feed(60_000 + now, &frame(size.0, size.1, &img), &[], p, None);
        reading.expect("正しいフレーム").fired
    })
}

/// 既定の設定のままで、標準の大きさの文字が「実行中」から「完了」に変わったら、範囲を広く囲んであっても通知する。
/// 数字が1つ変わっただけでは、通知しない。
#[test]
fn defaults_notice_small_text_in_any_region() {
    let p = defaults(Trigger::Change, RED);
    for size in [(60, 20), (200, 50), (400, 300)] {
        for (bg, fg) in [(WHITE, BLACK), ([12; 3], [230; 3])] {
            let fired = first_fired(&p, size, 6_000, |now| {
                let kinds: &[usize] = if now < 3_000 { &[0, 1, 2] } else { &[3, 4] };
                text(size, bg, kinds, fg)
            });
            assert!(
                fired.is_some_and(|at| (4_000..4_700).contains(&at)),
                "範囲 {size:?} 検知した時刻 {fired:?}"
            );
        }
    }
    let size = (400, 300);
    let fired = first_fired(&p, size, 6_000, |now| {
        let mut img = solid(size.0, size.1, WHITE);
        // 幅6、高さ9の数字の、線の一部が動く。
        let height = if now < 3_000 { 9 } else { 4 };
        for y in 0..height {
            img[((10 + y) * 400 + 20) * 4..][..4 * 6].fill(0);
        }
        img
    });
    assert_eq!(fired, None);
}

/// 設定の一覧の色を選べば、濃さの違う色や、標準の大きさの文字の色にも気付く。黒や白の文字の縁のにじみを、色と
/// 取り違えない。
#[test]
fn named_colors_find_small_colored_text() {
    let named = |name| {
        crate::text::COLORS
            .iter()
            .find(|(n, _)| *n == name)
            .expect("ある")
            .1
    };
    let size = (160, 70);
    let shows = |p: &Params, kinds: &[usize], bg, fg| {
        let show = |now| text(size, bg, if now < 3_000 { &[] } else { kinds }, fg);
        first_fired(p, size, 6_000, show).is_some()
    };
    let fires = |p: &Params, bg, fg| shows(p, &[0, 1], bg, fg);
    // 縁のにじみは、文字が多いほど増える。取り違えないことは、6文字で確かめる。
    let word = [0, 1, 2, 3, 4, 0];
    for (name, fg) in [
        ("緑", [0x28, 0xa7, 0x45]),
        ("緑", [0x06, 0xb0, 0x25]), // Windows の進捗バー
        ("緑", [0x13, 0xa1, 0x0e]), // ターミナル
        ("緑", [0x1a, 0x7f, 0x37]),
        ("緑", [0x4c, 0xaf, 0x50]),
        ("緑", [0, 128, 0]),
        ("赤", [0xdc, 0x35, 0x45]),
        ("赤", [255, 0, 0]),
        ("赤", [0xc0, 0x39, 0x2b]),
        ("青", [0, 0x78, 0xd4]),
        ("黄", [0xff, 0xc1, 0x07]),
        ("オレンジ", [0xff, 0x8c, 0]),
        ("紫", [0x6f, 0x42, 0xc1]),
    ] {
        for bg in [WHITE, [12; 3]] {
            let p = defaults(Trigger::ColorIn, named(name));
            assert!(fires(&p, bg, fg), "{name} 文字 {fg:?} 背景 {bg:?}");
        }
    }
    // 画像から選ばれやすい、薄い赤と、落ち着いた緑や淡い緑。暗い画面のエラーと成功など。
    for color in [
        [0xbf, 0x61, 0x6a],
        [0xf3, 0x8b, 0xa8],
        [0xa9, 0x44, 0x42],
        [0xa3, 0xbe, 0x8c],
        [0x3c, 0x76, 0x3d],
    ] {
        for bg in [WHITE, [12; 3]] {
            let p = defaults(Trigger::ColorIn, color);
            assert!(shows(&p, &word, bg, color), "{color:?} 背景 {bg:?}");
        }
    }
    for (name, color) in crate::text::COLORS {
        let p = defaults(Trigger::ColorIn, color);
        for (bg, fg) in [(WHITE, BLACK), ([12; 3], [230; 3]), (WHITE, [110; 3])] {
            let found = shows(&p, &word, bg, fg);
            assert!(!found, "{name} 文字 {fg:?} 背景 {bg:?}");
        }
    }
    // 一覧の別の色や、ターミナルの水色では、通知しない。よく使われる警告の黄とオレンジも見分ける。
    let others = [
        ("水色", [0x61, 0xd6, 0xd6]),
        ("暗い水色", [0, 0xbf, 0xbf]),
        ("明るい水色", [0, 255, 255]),
    ];
    for (name, color) in crate::text::COLORS {
        let p = defaults(Trigger::ColorIn, color);
        for (other, fg) in crate::text::COLORS.into_iter().chain(others) {
            for bg in [WHITE, [12; 3]] {
                let found = name != other && shows(&p, &word, bg, fg);
                assert!(!found, "指定 {name} 画面 {other} 背景 {bg:?}");
            }
        }
    }
    for (name, fg) in [("オレンジ", [0xff, 0xc1, 0x07]), ("黄", [0xfd, 0x7e, 0x14])] {
        assert!(
            !fires(&defaults(Trigger::ColorIn, named(name)), WHITE, fg),
            "{name}"
        );
    }
    // 塗られている所は、色の名前のとおりに見分ける。
    for (name, fill, expected) in [
        ("黄", [255, 255, 0], true),
        ("黄", [0xe5, 0xe5, 0x10], true),
        ("黄", [0x9a, 0x67, 0], true), // 進行中の印
        ("黄", [0xd2, 0x99, 0x22], true),
        ("黄", [0xfa, 0xad, 0x14], true),
        ("黄", [0xff, 0x98, 0], false),
        ("オレンジ", [0xff, 0x98, 0], true),
        ("青", [0, 0, 255], true),
        ("青", [0, 0, 128], true),
        ("緑", [0x0d, 0xbc, 0x79], true),
        ("緑", [0x52, 0xc4, 0x1a], true), // 黄みのある成功の緑
        ("緑", [0x14, 0xb8, 0xa6], false),
        ("緑", [0xff, 0xc1, 0x07], false),
        ("赤", [0xf9, 0x73, 0x16], false),
        ("赤", [0xca, 0x50, 0x10], false),
        ("紫", [0, 0, 0xee], false),
        ("紫", [0x1a, 0x0d, 0xab], false),
    ] {
        let p = defaults(Trigger::ColorIn, named(name));
        let img = left(100, 100, WHITE, 20, fill);
        let found = feed(&mut Detector::new(), &img, &p).hit;
        assert_eq!(found, expected, "{name} {fill:?}");
    }
}

/// 画面から拾った薄い色や落ち着いた色を、黒や白の文字の縁のにじみと取り違えない。塗られていれば見つける。
#[test]
fn picked_colors_are_not_found_in_plain_text() {
    let size = (160, 70);
    let kinds: Vec<usize> = (0..11).map(|i| i % 5).collect();
    for color in [
        [0xcc, 0xe5, 0xff],
        [0xbf, 0xdb, 0xfe],
        [0xad, 0xd6, 0xff],
        [0x26, 0x4f, 0x78],
        [0x90, 0xca, 0xf9],
        [0xff, 0xf3, 0xcd],
        [0xfe, 0xca, 0xca],
        [0xd4, 0xed, 0xda],
        [0x44, 0x72, 0xc4],
        [0x2b, 0x57, 0x9a],
        [0x8a, 0xb4, 0xf8],
    ] {
        for margin in 1..=5 {
            let p = color_params(color, margin);
            for (bg, fg) in [(WHITE, BLACK), ([30; 3], [212; 3])] {
                let plain = text(size, bg, &kinds, fg);
                let fires = |img: &[u8]| {
                    let frame = frame(size.0, size.1, img);
                    let reading = Detector::new().feed(0, &frame, &[], &p, None);
                    reading.expect("正しいフレーム").hit
                };
                assert!(
                    !fires(&plain),
                    "指定 {color:?} 似た色の段階 {margin} 背景 {bg:?}"
                );
                // 帯が出て、その上に文字がある。
                let mut band = text(size, color, &kinds, fg);
                band[160 * 4 * 24..].copy_from_slice(&plain[160 * 4 * 24..]);
                assert!(
                    fires(&band),
                    "指定 {color:?} 似た色の段階 {margin} 背景 {bg:?}"
                );
            }
        }
    }
}

/// 本物の Windows が描いた文字での確かめ。縁のにじみの濃さは明るさに比例せず、[`glyph`] の字とは違う。
#[cfg(windows)]
mod drawn_by_windows {
    use super::*;
    use crate::platform::text_picture;

    /// 確かめる書体。
    const FACES: [&str; 6] = [
        "Segoe UI",
        "Consolas",
        "Arial",
        "Courier New",
        "Yu Gothic UI",
        "MS Gothic",
    ];

    /// 黒い画面。ターミナルの地の色。
    const DARK: [u8; 3] = [12; 3];

    /// 画像から選ばれやすい、一覧にない色。よく使われる配色の、濃い色から薄い色まで。
    const PICKED: [[u8; 3]; 19] = [
        [0xa9, 0x44, 0x42],
        [0xbf, 0x61, 0x6a],
        [0xf3, 0x8b, 0xa8],
        [0xff, 0x79, 0xc6],
        [0xc6, 0x78, 0xdd],
        [0x00, 0x78, 0xd4],
        [0x3a, 0x96, 0xdd],
        [0x56, 0x9c, 0xd6],
        [0x89, 0xb4, 0xfa],
        [0x4e, 0xc9, 0xb0],
        [0x1a, 0x7f, 0x37],
        [0x3c, 0x76, 0x3d],
        [0xa3, 0xbe, 0x8c],
        [0x6a, 0x99, 0x55],
        [0x98, 0xc3, 0x79],
        [0xa6, 0xe3, 0xa1],
        [0xd2, 0x99, 0x22],
        [0xf0, 0x88, 0x3e],
        [0xce, 0x91, 0x78],
    ];

    /// 幅、高さ、画素。
    type Page = (u32, u32, Vec<u8>);

    /// `text` を `lines` 行並べた画面。
    fn page(text: &str, font: (&str, i32), lines: u32, bg: [u8; 3], fg: [u8; 3]) -> Page {
        let (w, h, line) = text_picture(text, font, bg, fg);
        let h = h * lines;
        // 範囲が狭いと、通知に要る画素の数も減る。ふつうの広さ(100×100画素)になるように、下に余白を足す。
        let margin = 10_000_u32.div_ceil(w).saturating_sub(h);
        let img = [line.repeat(lines as usize), solid(w, margin, bg)].concat();
        (w, h + margin, img)
    }

    /// 「似た色」を `margin` の段階にしたとき、`page` に `color` があるとみなすか。
    fn finds(color: [u8; 3], margin: u8, page: &Page) -> bool {
        let (w, h, ref img) = *page;
        let p = color_params(color, margin);
        let reading = Detector::new().feed(0, &frame(w, h, img), &[], &p, None);
        reading.expect("正しいフレーム").hit
    }

    /// 黒、白、灰色の文字を、何行か並んでいても、どの色とも取り違えない。
    #[test]
    fn plain_text_has_no_color() {
        let text = "Build failed: 3 errors, WMNHIl 0123456789 実行中 完了";
        let colors = || crate::text::COLORS.into_iter().map(|(_, color)| color);
        let mut mistakes = Vec::new();
        for face in FACES {
            for (height, lines) in [(12, 10), (13, 10), (15, 10), (16, 10), (18, 3), (24, 3)] {
                for (bg, fg) in [
                    (WHITE, BLACK),
                    ([0xf0; 3], BLACK),
                    (WHITE, [0x57, 0x60, 0x6a]),
                    (DARK, [204; 3]),
                    ([30; 3], WHITE),
                    ([30, 30, 46], WHITE),
                ] {
                    let page = page(text, (face, height), lines, bg, fg);
                    for color in colors().chain(PICKED) {
                        for margin in [1, 3] {
                            if finds(color, margin, &page) {
                                mistakes.push(format!(
                                    "{face} {height} 背景 {bg:?} 文字 {fg:?} 指定 {color:?} \
                                     似た色の段階 {margin}"
                                ));
                            }
                        }
                    }
                }
            }
        }
        assert!(mistakes.is_empty(), "{} 件 {mistakes:#?}", mistakes.len());
    }

    /// ふだんの大きさの色の付いた文字は、その色を指定すれば見つかり、別の色とは取り違えない。
    #[test]
    fn colored_text_has_its_own_color() {
        let text = "error: build failed";
        let mut mistakes = Vec::new();
        for face in FACES {
            for height in [12, 15] {
                for bg in [WHITE, DARK] {
                    let mut check = |ink: &str, fg, name: &str, color, expected| {
                        if finds(color, 3, &page(text, (face, height), 1, bg, fg)) != expected {
                            let what = if expected {
                                "見つからない"
                            } else {
                                "取り違えた"
                            };
                            mistakes.push(format!(
                                "{face} {height} 背景 {bg:?} 文字 {ink} 指定 {name} {what}"
                            ));
                        }
                    };
                    let cyan = [("水色", [0x61, 0xd6, 0xd6]), ("暗い水色", [0, 0xbf, 0xbf])];
                    for (ink, fg) in crate::text::COLORS.into_iter().chain(cyan) {
                        for (name, color) in crate::text::COLORS {
                            // 黄の文字の縁には、オレンジが残る。隣どうしの色なので、区別しきれない。
                            if (ink, name) != ("黄", "オレンジ") {
                                check(ink, fg, name, color, ink == name);
                            }
                        }
                    }
                    for (name, color) in [
                        ("薄い赤", [0xbf, 0x61, 0x6a]),
                        ("薄いピンク", [0xf3, 0x8b, 0xa8]),
                        ("落ち着いた緑", [0x3c, 0x76, 0x3d]),
                        ("淡い緑", [0x98, 0xc3, 0x79]),
                        ("薄い青", [0x56, 0x9c, 0xd6]),
                    ] {
                        check(name, color, name, color, true);
                    }
                }
            }
        }
        assert!(mistakes.is_empty(), "{} 件 {mistakes:#?}", mistakes.len());
    }
}

/// 範囲の端や、重なったウィンドウの端が文字の途中にあっても、切れた縁のにじみを、指定した色と取り違えない。
#[test]
fn text_cut_by_an_edge_is_not_a_color() {
    let (w, h) = (160, 90);
    for (bg, fg) in [(WHITE, BLACK), ([12; 3], [230; 3])] {
        let mut page = solid(w, h, bg);
        for i in 0..11 * 5 {
            let place = (4 + i % 11 * 13, 4 + i / 11 * 16);
            glyph(&mut page, w as usize, place, i % 5, fg);
        }
        for (name, color) in crate::text::COLORS {
            let p = defaults(Trigger::ColorIn, color);
            let hit = |frame: &Frame, hidden: &[Rect]| {
                let reading = Detector::new().feed(0, frame, hidden, &p, None);
                reading.expect("正しいフレーム").hit
            };
            // 字の幅だけ、1画素ずつずらす。
            for cut in 0..13 {
                let region = Rect::new(4 + cut, 0, 130, h as i32);
                let inside = rows(&page, w as usize, &region, 1);
                let inside: Vec<u8> = inside.flatten().flatten().copied().collect();
                assert!(!hit(&frame(130, h, &inside), &[]), "{name} 範囲の端 {cut}");
                let cover = Rect::new(30 + cut, 0, 60, h as i32);
                assert!(!hit(&frame(w, h, &page), &[cover]), "{name} 重なり {cut}");
            }
        }
    }
}

/// 進捗バーは、数秒で終わるものも、何分もかかるものも、伸び切ってから通知する。伸びている間は通知しない。
#[test]
fn slow_progress_bars_are_motion() {
    let p = defaults(Trigger::Still, RED);
    for (size, bar, seconds) in [
        ((400, 20), 20, 5),
        ((400, 20), 20, 15),
        ((400, 20), 20, 60),
        ((400, 20), 20, 300),
        ((300, 6), 6, 120),
        ((400, 60), 20, 60),
        ((400, 30), 20, 900),
        // Windows 11 やブラウザーの細いバー。
        ((300, 60), 3, 30),
        ((400, 40), 4, 180),
        ((220, 40), 3, 900),
    ] {
        let ends = seconds * 1_000;
        // 一定の速さで伸びるものと、初めの2秒で3割進み、あとはゆっくり伸びるもの。
        for head_start in [false, true] {
            let fired = first_fired(&p, size, ends + 15_000, |now| {
                let mut img = solid(size.0, size.1, WHITE);
                let now = now.min(ends) as f64 / ends as f64;
                let quick = 2_000.0 / ends as f64;
                let done = match head_start {
                    true if now < quick => 0.3 * now / quick,
                    true => 0.3 + 0.7 * (now - quick) / (1.0 - quick),
                    false => now,
                };
                let filled = (f64::from(size.0) * done) as usize;
                for row in img.chunks_exact_mut(size.0 as usize * 4).take(bar) {
                    row[..filled * 4].fill(90);
                }
                img
            });
            let range = ends + 9_000..ends + 11_000;
            let what = (size, bar, seconds, head_start);
            assert!(
                fired.is_some_and(|at| range.contains(&at)),
                "範囲、バーの高さ、秒数、初めだけ速いか {what:?} 検知した時刻 {fired:?}"
            );
        }
    }
}

/// 細い進捗バーがほかのウィンドウに隠れて、また見えたとき、まだ伸びているうちに止まったとみなさない。
#[test]
fn a_bar_seen_again_is_still_moving() {
    let size = (400, 40);
    let p = defaults(Trigger::Still, RED);
    let mut d = Detector::new();
    let fired = (0..150_000).step_by(300).find(|&now| {
        if (30_000..42_000).contains(&now) {
            d.forget_last_frame();
            return false;
        }
        let mut img = solid(size.0, size.1, WHITE);
        let filled = (400 * now.min(120_000) / 120_000) as usize;
        for row in img.as_chunks_mut::<{ 400 * 4 }>().0.iter_mut().take(4) {
            row[..filled * 4].fill(90);
        }
        let reading = d.feed(now, &frame(size.0, size.1, &img), &[], &p, None);
        reading.expect("正しいフレーム").fired
    });
    assert!(
        fired.is_some_and(|at| (129_000..131_500).contains(&at)),
        "検知した時刻 {fired:?}"
    );
}

/// 動きが止まったあとに、点滅するカーソルや、回る小さな印が残っていても、止まったと気付く。
#[test]
fn small_leftovers_do_not_hide_the_end() {
    let size = (200, 60);
    let p = defaults(Trigger::Still, RED);
    // 2秒の間、文字が流れる。
    let log = |now: u64| {
        let first = now.min(2_000) as usize / 300;
        let kinds: Vec<usize> = (0..12).map(|i| (i * 2 + first) % 5).collect();
        text(size, [12; 3], &kinds, [204; 3])
    };
    for half in [300, 500, 530, 1_200] {
        for phase in 0..5 {
            let fired = first_fired(&p, size, 40_000, |now| {
                let mut img = log(now);
                if (now + phase * half * 2 / 5) / half % 2 == 0 {
                    for y in 30..45 {
                        img[(y * 200 + 50) * 4..][..4].fill(204);
                    }
                }
                img
            });
            assert!(
                fired.is_some_and(|at| (11_500..14_000).contains(&at)),
                "点滅 {half} ミリ秒ごと 位相 {phase} 検知した時刻 {fired:?}"
            );
        }
    }
    for every in [80, 100, 330] {
        let fired = first_fired(&p, size, 40_000, |now| {
            let mut img = log(now);
            let spots = [
                (6, 0),
                (11, 2),
                (13, 7),
                (11, 12),
                (6, 13),
                (2, 11),
                (0, 6),
                (2, 2),
            ];
            let (x, y) = spots[(now / every % 8) as usize];
            for row in 0..3 {
                img[((30 + y + row) * 200 + 50 + x) * 4..][..4 * 3].fill(204);
            }
            img
        });
        assert!(
            fired.is_some_and(|at| (11_500..18_000).contains(&at)),
            "印が {every} ミリ秒ごとに動く 検知した時刻 {fired:?}"
        );
    }
}

/// 画面が何度か大きく切り替わったあと、読み込みの輪だけが回っている間は、止まったとみなさない。輪が消えれば気付く。
#[test]
fn a_loading_ring_is_motion() {
    let size = (300, 80);
    let p = defaults(Trigger::Still, RED);
    for changes in [1, 4] {
        for period in [600, 800, 1_000, 1_400] {
            let fired = first_fired(&p, size, 60_000, |now| {
                let step = (now / 1_500).min(changes) as usize;
                let kinds: Vec<usize> = (0..10).map(|i| (i + step) % 5).collect();
                let mut img = text(size, WHITE, &kinds, BLACK);
                if (1_500..40_000).contains(&now) {
                    // 直径16の輪の、4分の1。
                    let turn = (now % period) as f64 / period as f64;
                    for (x, y) in (0..16).flat_map(|y| (0..16).map(move |x| (x, y))) {
                        let (dx, dy) = (x as f64 - 7.5, y as f64 - 7.5);
                        let at = dy.atan2(dx) / std::f64::consts::TAU + 1.0 - turn;
                        if (5.5..8.0).contains(&dx.hypot(dy)) && at.rem_euclid(1.0) < 0.25 {
                            img[((40 + y) * 300 + 10 + x) * 4..][..3].fill(90);
                        }
                    }
                }
                img
            });
            assert!(
                fired.is_some_and(|at| (49_000..51_500).contains(&at)),
                "切り替わり {changes} 回 輪が {period} ミリ秒で1周 検知した時刻 {fired:?}"
            );
        }
    }
}

/// 結果が1回で出て、点滅する下線のカーソルだけが残っても、止まったと気付く。
#[test]
fn a_result_shown_at_once_is_noticed() {
    let size = (200, 60);
    let p = defaults(Trigger::Still, RED);
    for (w, h) in [(8, 4), (2, 19)] {
        for phase in 0..5 {
            let fired = first_fired(&p, size, 40_000, |now| {
                let kinds: &[usize] = if now < 3_000 {
                    &[]
                } else {
                    &[0, 1, 2, 3, 4, 0, 1]
                };
                let mut img = text(size, [12; 3], kinds, [204; 3]);
                if (now + phase * 106) / 530 % 2 == 0 {
                    for y in 0..h {
                        img[((30 + y) * 200 + 10) * 4..][..4 * w].fill(204);
                    }
                }
                img
            });
            assert!(
                fired.is_some_and(|at| (12_500..14_500).contains(&at)),
                "カーソル {w}x{h} 位相 {phase} 検知した時刻 {fired:?}"
            );
        }
    }
}

/// 高さ9の数字の形。1行を5ビットで表し、上の桁が左。
const DIGITS: [[u8; 9]; 10] = [
    [14, 17, 17, 17, 17, 17, 17, 17, 14],
    [4, 12, 4, 4, 4, 4, 4, 4, 14],
    [14, 17, 1, 1, 2, 4, 8, 16, 31],
    [14, 17, 1, 1, 6, 1, 1, 17, 14],
    [2, 6, 6, 10, 10, 18, 31, 2, 2],
    [31, 16, 16, 30, 1, 1, 1, 17, 14],
    [14, 17, 16, 30, 17, 17, 17, 17, 14],
    [31, 1, 1, 2, 2, 4, 4, 8, 8],
    [14, 17, 17, 17, 14, 17, 17, 17, 14],
    [14, 17, 17, 17, 15, 1, 1, 17, 14],
];

/// 秒の数字や件数が増え続けている間は、数字の形が出そろって印が増えなくても、止まったとみなさない。止まれば気付く。
#[test]
fn counting_up_is_motion() {
    let size = (200, 60);
    let p = defaults(Trigger::Still, RED);
    for (from, every) in [(1_000, 1_000), (5_340, 330), (9_990, 700)] {
        let fired = first_fired(&p, size, 280_000, |now| {
            let mut img = solid(size.0, size.1, WHITE);
            let number = from + now.min(240_000) / every;
            for (i, digit) in number.to_string().bytes().enumerate() {
                for (y, bits) in DIGITS[usize::from(digit - b'0')].iter().enumerate() {
                    for x in (0..5).filter(|x| bits >> (4 - x) & 1 == 1) {
                        // 線の太さは2画素。
                        img[((10 + y) * 200 + 20 + i * 8 + x) * 4..][..8].fill(0);
                    }
                }
            }
            img
        });
        assert!(
            fired.is_some_and(|at| (249_000..253_500).contains(&at)),
            "{from} から {every} ミリ秒ごとに増える 検知した時刻 {fired:?}"
        );
    }
}

/// 1分ごとに数字が1つ変わるだけの時計は、いつまで見ていても、動きとみなさない。
#[test]
fn a_clock_is_not_motion() {
    let size = (160, 70);
    let p = defaults(Trigger::Still, RED);
    let fired = first_fired(&p, size, 290_000, |now| {
        let mut img = solid(size.0, size.1, WHITE);
        for digit in 0..(now / 60_000) as usize {
            // 数字は毎分、前とは違う所が変わる。
            let start = ((5 + digit * 12) * 160 + 20) * 4;
            (0..7).for_each(|y| img[start + y * 640..][..4 * 8].fill(0));
        }
        img
    });
    assert_eq!(fired, None);
}

/// Still では、許容差に収まるゆっくりした色の移り変わりは、積み重なっても動きとみなさない。
#[test]
fn slow_drift_is_not_motion() {
    let p = params(Trigger::Still, 0.03);
    let mut d = Detector::new();
    for shade in (0..250).step_by(5) {
        let r = feed(&mut d, &solid(100, 100, [shade; 3]), &p);
        assert_eq!(r, NOTHING);
    }
    assert!(d.progress(&p).waiting);
}

/// ColorIn は、指定色の量がしきい値以上なら検知し、減ったら検知しない。
#[test]
fn color_in_basic() {
    let p = params(Trigger::ColorIn, 0.05);
    let mut d = Detector::new();
    let r = feed(&mut d, &solid(100, 100, GRAY), &p);
    assert_eq!(r, NOTHING);
    let r = feed(&mut d, &left(100, 100, GRAY, 4, RED), &p);
    assert!((r.value - 0.04).abs() < 1e-12);
    assert!(!r.fired);
    let r = feed(&mut d, &left(100, 100, GRAY, 5, RED), &p);
    assert!((r.value - 0.05).abs() < 1e-12);
    assert!(r.fired);
    // 色の条件は、最初のコマから判定する。
    let mut d = Detector::new();
    assert!(feed(&mut d, &solid(100, 100, RED), &p).fired);
    assert!(!feed(&mut d, &solid(100, 100, BLACK), &p).fired);
}

/// 間引く歩幅は、標本の数が100万以下になる最小の整数。
#[test]
fn sample_step_values() {
    assert_eq!(sample_step(1000, 1000), 1);
    assert_eq!(sample_step(1001, 1000), 2);
    assert_eq!(sample_step(2000, 1000), 2);
    assert_eq!(sample_step(2560, 1440), 2);
    assert_eq!(sample_step(3840, 2160), 3);
    assert_eq!(sample_step(1, 5_000_000), 5);
}

/// 単色の上に、幅 `bw`、高さ `bh` の別の色の四角を1つ置いた画像。
fn boxed(w: u32, h: u32, (bw, bh): (u32, u32)) -> Vec<u8> {
    let mut v = solid(w, h, GRAY);
    for row in v.chunks_exact_mut(w as usize * 4).take(bh as usize) {
        for px in row.as_chunks_mut::<4>().0.iter_mut().take(bw as usize) {
            px[..3].copy_from_slice(&[RED[2], RED[1], RED[0]]);
        }
    }
    v
}

/// 大きな範囲では、変わった画素の数で値が決まる。範囲を広げても、間引いても(2000x1000)、同じ変化なら同じ値になる。
#[test]
fn large_regions_measure_pixels_not_share() {
    for (w, h) in [(200, 100), (1094, 517), (2000, 1000)] {
        let base = solid(w, h, GRAY);
        for (size, expected) in [((20, 10), 0.01), ((100, 60), 0.3), ((154, 100), 0.77)] {
            let img = boxed(w, h, size);
            let mut d = Detector::new();
            let p = params(Trigger::Change, 0.5);
            next(&mut d, &frame(w, h, &base), &p).unwrap();
            let r = next(&mut d, &frame(w, h, &img), &p).unwrap();
            assert!((r.value - expected).abs() < 1e-9, "{w}x{h}: {r:?}");
            let p = params(Trigger::ColorIn, 0.5);
            let r = next(&mut Detector::new(), &frame(w, h, &img), &p).unwrap();
            assert!((r.value - expected).abs() < 1e-9, "{w}x{h}: {r:?}");
        }
    }
}

/// 大きな範囲で全部が変わっても、値は 1.0 を超えない。
#[test]
fn value_never_exceeds_one() {
    let (w, h) = (2000, 1000);
    let p = params(Trigger::Change, 1.0);
    let mut d = Detector::new();
    next(&mut d, &frame(w, h, &solid(w, h, GRAY)), &p).unwrap();
    let r = next(&mut d, &frame(w, h, &solid(w, h, RED)), &p).unwrap();
    assert_eq!((r.value, r.fired), (1.0, true));
}

/// 前と同じ画像なら数えずに済ませても、毎回数えても、どの条件でも結果が同じ(色や許容差を途中で変えても)。
#[test]
fn early_exit_matches_full_computation() {
    let gray = solid(100, 100, GRAY);
    let red10 = left(100, 100, GRAY, 10, RED);
    let red40 = left(100, 100, GRAY, 40, RED);
    let near = left(100, 100, GRAY, 40, [250, 5, 5]);
    let seq: [&[u8]; 12] = [
        &gray, &gray, &red10, &red10, &red10, &gray, &red40, &red40, &near, &near, &gray, &gray,
    ];
    for trigger in [
        Trigger::Change,
        Trigger::Still,
        Trigger::ColorIn,
        Trigger::ColorOut,
    ] {
        let mut fast = Detector::new();
        let mut slow = Detector::new();
        slow.skip_identical = false;
        for (i, img) in seq.iter().enumerate() {
            let p = Params {
                hold_ms: 1000,
                // 同じコマのまま色・許容差を変えても、使い回しで古い値を返さないこと。
                tolerance: if i >= 9 { 2 } else { 10 },
                color: if i == 3 { GRAY } else { RED },
                ..params(trigger, 0.3)
            };
            let a = feed(&mut fast, img, &p);
            let b = feed(&mut slow, img, &p);
            assert_eq!(a.value.to_bits(), b.value.to_bits(), "{trigger:?} #{i}");
            assert_eq!(a.fired, b.fired, "{trigger:?} #{i}");
        }
    }
}

/// 4バイト目(X)が違っても差とみなさない。
#[test]
fn fourth_byte_is_ignored() {
    let a = solid(100, 100, GRAY);
    let mut b = a.clone();
    for px in b.as_chunks_mut::<4>().0 {
        px[3] = 0xff;
    }
    for skip in [true, false] {
        for trigger in [Trigger::Change, Trigger::Still] {
            let p = params(trigger, 0.01);
            let mut d = Detector::new();
            d.skip_identical = skip;
            feed(&mut d, &a, &p);
            let r = feed(&mut d, &b, &p);
            assert_eq!(r.value, 0.0);
            assert!(!r.fired);
        }
        let p = Params {
            color: GRAY,
            ..params(Trigger::ColorIn, 0.5)
        };
        let mut d = Detector::new();
        d.skip_identical = skip;
        assert_eq!(feed(&mut d, &a, &p).value, 1.0);
        assert_eq!(feed(&mut d, &b, &p).value, 1.0);
    }
}

/// 長さや大きさの正しくないコマには、パニックせず `None` を返し、状態も変えない。
#[test]
fn invalid_frame_returns_none_without_panic() {
    let p = params(Trigger::Change, 0.03);
    let mut d = Detector::new();
    let base = solid(100, 100, GRAY);
    feed(&mut d, &base, &p);

    let short = vec![0u8; 100 * 100 * 4 - 1];
    let long = vec![0u8; 100 * 100 * 4 + 4];
    assert_eq!(next(&mut d, &frame(100, 100, &short), &p), None);
    assert_eq!(next(&mut d, &frame(100, 100, &long), &p), None);
    assert_eq!(next(&mut d, &frame(0, 100, &[]), &p), None);
    assert_eq!(next(&mut d, &frame(100, 0, &[]), &p), None);
    assert_eq!(next(&mut d, &frame(u32::MAX, u32::MAX, &[]), &p), None);
    assert_eq!(next(&mut d, &frame(1, 1, &[0, 0, 0]), &p), None);

    // 基準は残っている。
    let r = feed(&mut d, &left(100, 100, GRAY, 9, RED), &p);
    assert!((r.value - 0.09).abs() < 1e-12);
    assert!(r.fired);
}

/// `reset` は、基準と、指定色を見たことを忘れる。
#[test]
fn reset_discards_state() {
    let p = params(Trigger::ColorOut, 0.05);
    let mut d = Detector::new();
    feed(&mut d, &solid(100, 100, RED), &p); // 指定色が現れた
    d.reset();
    assert!(!feed(&mut d, &solid(100, 100, GRAY), &p).fired);

    let p = params(Trigger::Change, 0.03);
    let mut d = Detector::new();
    feed(&mut d, &solid(100, 100, GRAY), &p);
    d.reset();
    let r = feed(&mut d, &solid(100, 100, RED), &p);
    assert_eq!(r, NOTHING);
}

/// 条件を途中で切り替えても、パニックや誤った検知をしない(最初のコマとして扱う)。
#[test]
fn switching_trigger_without_reset_is_safe() {
    let gray = solid(100, 100, GRAY);
    let red = solid(100, 100, RED);
    let mut d = Detector::new();
    // Still で動きを見てから ColorOut へ。ColorOut としてはまだ色を見ていないので、検知しない。
    feed(&mut d, &gray, &params(Trigger::Still, 0.03));
    feed(&mut d, &red, &params(Trigger::Still, 0.03));
    let r = feed(&mut d, &gray, &params(Trigger::ColorOut, 0.05));
    assert!(!r.fired);
    // ColorIn から Change へ: Change の最初のコマになる。
    feed(&mut d, &red, &params(Trigger::ColorIn, 0.05));
    let r = feed(&mut d, &gray, &params(Trigger::Change, 0.03));
    assert_eq!(r, NOTHING);
    // Change から Still へ: Still の最初のコマになる。
    let r = feed(&mut d, &red, &params(Trigger::Still, 0.03));
    assert_eq!(r, NOTHING);
    // まだ動きを見ていない Still から ColorIn へ。色が見えていれば、すぐ検知する。
    assert!(feed(&mut d, &red, &params(Trigger::ColorIn, 0.05)).fired);
}

/// 条件を切り替えたら、前の条件でだけ使う画像を、領域ごと手放す。画像を3枚以上は持たない。
#[test]
fn switching_trigger_drops_images_of_the_old_one() {
    let (gray, red) = (solid(100, 100, GRAY), solid(100, 100, RED));
    let mut d = Detector::new();
    let change = params(Trigger::Change, 0.03);
    let still = params(Trigger::Still, 0.03);
    feed(&mut d, &gray, &change);
    assert!(!d.base.is_empty());
    for img in [&gray, &red, &gray] {
        feed(&mut d, img, &still);
    }
    assert!(!d.before_change.is_empty());
    assert_eq!(d.base.image.capacity(), 0);
    feed(&mut d, &gray, &change);
    assert!(!d.base.is_empty());
    assert_eq!(d.before_change.capacity(), 0);
}

const ALL: [Trigger; 4] = [
    Trigger::Change,
    Trigger::Still,
    Trigger::ColorIn,
    Trigger::ColorOut,
];

/// 画素を、許容差の前後に散らした画像。色は `around` の近く。
fn noisy_image(rng: &mut Rng, (w, h): (u32, u32), around: [u8; 3], spread: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..w * h {
        for c in [around[2], around[1], around[0], 0] {
            let shift = rng.below(spread * 2 + 1);
            v.push((usize::from(c) + shift).saturating_sub(spread).min(255) as u8);
        }
    }
    v
}

/// 速くする工夫をしない、素直な数え方。標本は、縦横とも `step` の倍数の位置。
fn naive_count(w: u32, h: u32, step: usize, hit: impl Fn(usize) -> bool) -> u64 {
    let mut n = 0;
    for y in (0..h as usize).step_by(step) {
        for x in (0..w as usize).step_by(step) {
            n += u64::from(hit((y * w as usize + x) * 4));
        }
    }
    n
}

/// 速くした数え方が、素直な数え方と一致する(端数の出る大きさと間引きで)。
#[test]
fn counting_matches_naive_implementation() {
    let mut rng = Rng::new(1);
    for (w, h) in [(1, 1), (3, 5), (17, 9), (64, 4), (101, 37)] {
        for tol in [0, 10, 120, 255] {
            let a = noisy_image(&mut rng, (w, h), GRAY, 60);
            let b = noisy_image(&mut rng, (w, h), GRAY, 60);
            for step in [1, 2, 3, 7, 200] {
                let over = |i: usize, c: usize, v: u8| {
                    (i32::from(a[i + c]) - i32::from(v)).abs() > i32::from(tol)
                };
                let changed = naive_count(w, h, step, |i| (0..3).any(|c| over(i, c, b[i + c])));
                let near = naive_count(w, h, step, |i| {
                    !(over(i, 0, 110) || over(i, 1, 100) || over(i, 2, 90))
                });
                // 両隣と合わせて見る見分け方。左右の端は数えない。
                let wu = w as usize;
                let solid = naive_count(w, h, step, |i| {
                    let x = i / 4 % wu;
                    let is_near =
                        |i: usize| !(over(i, 0, 110) || over(i, 1, 100) || over(i, 2, 90));
                    x > 0 && x + 1 < wu && [i - 4, i, i + 4].into_iter().all(is_near)
                });
                let label = format!("{w}x{h} step {step} tol {tol}");
                let whole = [Rect::new(0, 0, w as i32, h as i32)];
                assert_eq!(
                    count_changed(&a, &b, wu, step, &whole, tol),
                    changed,
                    "{label}"
                );
                let count = |likeness| count_alike(&a, wu, step, &whole, &likeness);
                let target = bgrx([90, 100, 110]);
                assert_eq!(count(Likeness::Near { target, tol }), near, "{label}");
                assert_eq!(count(Likeness::Solid { target, tol }), solid, "{label}");
            }
        }
    }
}

/// 進み具合では、満たしている時間が増え、`hold_ms` で頭打ちになり、外れたら0に戻る。
#[test]
fn progress_counts_up_and_saturates() {
    let p = Params {
        hold_ms: 1000,
        ..params(Trigger::Change, 0.03)
    };
    let held = |held_ms| Progress {
        held_ms,
        hold_ms: 1000,
        waiting: false,
    };
    let base = solid(100, 100, GRAY);
    let moved = left(100, 100, GRAY, 9, RED);
    let mut d = Detector::new();
    assert_eq!(d.progress(&p), held(0));
    feed(&mut d, &base, &p);
    assert_eq!(d.progress(&p), held(0));
    assert!(!d.is_counting());
    for expected in [0, 500, 1000, 1000, 1000] {
        let r = feed(&mut d, &moved, &p);
        assert_eq!(d.progress(&p), held(expected));
        assert!(d.is_counting());
        assert_eq!(r.fired, expected == 1000);
    }
    // `hold_ms` を延ばしたら、満たした時間はそのままで、要る時間だけが増える。
    let longer = Params { hold_ms: 5000, ..p };
    assert_eq!(d.progress(&longer).held_ms, 2000);
    assert_eq!(d.progress(&longer).hold_ms, 5000);
    feed(&mut d, &base, &p);
    assert_eq!(d.progress(&p), held(0));
}

/// 進み具合では、Still と ColorOut は、動きや指定色を一度見るまで待っていると示す。
#[test]
fn progress_waits_until_primed() {
    let gray = solid(100, 100, GRAY);
    let red = solid(100, 100, RED);
    for trigger in ALL {
        let p = params(trigger, 0.05);
        let waits = matches!(trigger, Trigger::Still | Trigger::ColorOut);
        let mut d = Detector::new();
        assert_eq!(d.progress(&p).waiting, waits, "{trigger:?}");
        feed(&mut d, &gray, &p);
        feed(&mut d, &gray, &p);
        assert_eq!(d.progress(&p).waiting, waits, "{trigger:?}");
        feed(&mut d, &red, &p); // 動いた、現れた
        assert!(!d.progress(&p).waiting, "{trigger:?}");
        feed(&mut d, &red, &p);
        assert!(!d.progress(&p).waiting, "{trigger:?}");
        d.reset();
        assert_eq!(d.progress(&p).waiting, waits, "{trigger:?}");
    }
}

/// 進み具合では、条件を変えた直後は、前の条件で見たことや数えた時間を引き継がない。
#[test]
fn progress_ignores_state_of_other_trigger() {
    let p = |trigger| Params {
        hold_ms: 1000,
        ..params(trigger, 0.05)
    };
    let mut d = Detector::new();
    let still = p(Trigger::Still);
    feed(&mut d, &solid(100, 100, GRAY), &still);
    for _ in 0..3 {
        feed(&mut d, &solid(100, 100, RED), &still);
    }
    assert_eq!(d.progress(&still).held_ms, 500);
    let out = d.progress(&p(Trigger::ColorOut));
    assert_eq!((out.held_ms, out.waiting), (0, true));
    let change = d.progress(&p(Trigger::Change));
    assert_eq!((change.held_ms, change.waiting), (0, false));
}

/// 再開のあと、Change は同じ基準と比べ続ける。続いた時間は数え直す。
#[test]
fn forgetting_the_last_frame_keeps_the_base_but_not_the_clock() {
    let p = Params {
        hold_ms: 500,
        ..params(Trigger::Change, 0.03)
    };
    let moved = left(100, 100, GRAY, 9, RED);
    let mut d = Detector::new();
    at(&mut d, 0, &solid(100, 100, GRAY), &p);
    at(&mut d, 500, &moved, &p);
    d.forget_last_frame();
    assert!(!d.is_counting());
    let r = at(&mut d, 1_000, &moved, &p);
    assert!((r.value - 0.09).abs() < 1e-12);
    assert!(!r.fired);
    assert!(at(&mut d, 1_500, &moved, &p).fired);
}

/// 始め直すと、次のコマが基準になる。別のものになったのなら、動きを見たことも忘れる。出たままの指定色が消えるのを
/// 待っていることは保つ。
#[test]
fn a_new_scene_forgets_what_was_seen() {
    let (gray, red) = (solid(100, 100, GRAY), solid(100, 100, RED));
    let p = params(Trigger::Still, 0.03);
    let mut d = Detector::new();
    feed(&mut d, &gray, &p);
    feed(&mut d, &red, &p);
    d.begin_new_scene(MotionSeen::Forget);
    assert!(d.progress(&p).waiting);
    assert!(!feed(&mut d, &gray, &p).fired);
    assert!(!feed(&mut d, &gray, &p).fired);
    // 同じものの大きさが変わっただけなら、動いたことは覚えておく。
    feed(&mut d, &red, &p);
    d.begin_new_scene(MotionSeen::Keep);
    let wide = solid(200, 100, RED);
    let wide = Frame {
        width: 200,
        height: 100,
        bgra: &wide,
    };
    for fired in [false, true] {
        let reading = d.feed(0, &wide, &[], &p, None);
        assert_eq!(reading.map(|r| r.fired), Some(fired));
    }

    // 次のコマを渡す前に、もう一度大きさが変わっても、まだ覚えている。
    let mut d = Detector::new();
    feed(&mut d, &gray, &p);
    feed(&mut d, &red, &p);
    d.begin_new_scene(MotionSeen::Keep);
    d.begin_new_scene(MotionSeen::Keep);
    assert!(!feed(&mut d, &gray, &p).fired);
    assert!(feed(&mut d, &gray, &p).fired);
    // その間に、動きを見ない条件で監視したら忘れる。
    d.begin_new_scene(MotionSeen::Keep);
    feed(&mut d, &gray, &params(Trigger::Change, 0.03));
    d.begin_new_scene(MotionSeen::Keep);
    assert!(!feed(&mut d, &gray, &p).fired);
    assert!(!feed(&mut d, &gray, &p).fired);

    let p = params(Trigger::Change, 0.03);
    let mut d = Detector::new();
    feed(&mut d, &gray, &p);
    d.begin_new_scene(MotionSeen::Keep);
    assert_eq!(feed(&mut d, &red, &p), NOTHING);
    assert!(feed(&mut d, &gray, &p).fired);

    let p = params(Trigger::ColorIn, 0.03);
    let mut d = Detector::new();
    d.await_next_event();
    feed(&mut d, &red, &p);
    d.begin_new_scene(MotionSeen::Keep);
    assert!(!feed(&mut d, &red, &p).fired);
    feed(&mut d, &gray, &p);
    assert!(feed(&mut d, &red, &p).fired);
}

/// 再開のあと、Still は直前のコマだけ取り直し、動きを見たことは保つ。
#[test]
fn forgetting_the_last_frame_keeps_motion_seen() {
    let p = params(Trigger::Still, 0.03);
    let gray = solid(100, 100, GRAY);
    let red = solid(100, 100, RED);
    let mut d = Detector::new();
    feed(&mut d, &gray, &p);
    feed(&mut d, &red, &p); // 動いた
    d.forget_last_frame();
    // 休む前のコマ(赤)とは比べない。
    let r = feed(&mut d, &gray, &p);
    assert_eq!((r.value, r.fired), (0.0, false));
    assert!(!d.progress(&p).waiting);
    // 動きは見たことになっているので、止まっていれば検知する。
    assert!(feed(&mut d, &gray, &p).fired);

    // 動きを見る前に休んだのなら、休んだ間に見た目が変わっていても、動いたことにはしない。
    let mut d = Detector::new();
    feed(&mut d, &gray, &p);
    d.forget_last_frame();
    feed(&mut d, &red, &p);
    assert!(!feed(&mut d, &red, &p).fired);
    assert!(d.progress(&p).waiting);
}

/// 再開のあと、ColorOut は指定色を見たことを保つ。
#[test]
fn forgetting_the_last_frame_keeps_color_seen() {
    let p = params(Trigger::ColorOut, 0.05);
    let mut d = Detector::new();
    feed(&mut d, &solid(100, 100, RED), &p);
    d.forget_last_frame();
    assert!(!d.progress(&p).waiting);
    assert!(feed(&mut d, &solid(100, 100, GRAY), &p).fired);
}

/// まだ何も渡していない判定器を再開しても、範囲の大きさが変わっていても、最初のコマから始まる。
#[test]
fn forgetting_the_last_frame_is_safe_on_empty_or_resized() {
    let p = params(Trigger::Change, 0.03);
    let mut d = Detector::new();
    d.forget_last_frame();
    assert!(!feed(&mut d, &solid(100, 100, GRAY), &p).fired);
    d.forget_last_frame();
    let small = solid(10, 10, RED);
    let r = next(&mut d, &frame(10, 10, &small), &p).unwrap();
    assert_eq!((r.value, r.fired), (0.0, false));
}

// ---- 隠れている所 ----

/// 隠れている所を渡して、1コマ判定する。
fn feed_hidden(d: &mut Detector, data: &[u8], hidden: &[Rect], p: &Params) -> Reading {
    let now = d.last_at.map_or(0, |last| last + 500);
    d.feed(now, &frame(100, 100, data), hidden, p, None)
        .expect("正しいフレーム")
}

/// 隠れている所の変化は数えない。見えている所の変化の量は、隠れていないときと同じになる。
#[test]
fn hidden_pixels_are_not_counted() {
    let p = params(Trigger::Change, 0.05);
    let gray = solid(100, 100, GRAY);
    let hidden = [Rect::new(0, 0, 40, 100)];
    let mut d = Detector::new();
    feed(&mut d, &gray, &p);
    // 左の40列を、別のウィンドウ(赤)が隠した。
    let r = feed_hidden(&mut d, &left(100, 100, GRAY, 40, RED), &hidden, &p);
    assert_eq!(r, NOTHING);
    // 見えている10列も変わった。分母は、隠れていても範囲の全体。
    let r = feed_hidden(&mut d, &left(100, 100, GRAY, 50, RED), &hidden, &p);
    assert!((r.value - 0.10).abs() < 1e-12 && r.fired);
    // 指定色も、見えている所だけを数える。
    let p = params(Trigger::ColorIn, 0.05);
    let mut d = Detector::new();
    let r = feed_hidden(&mut d, &left(100, 100, GRAY, 40, RED), &hidden, &p);
    assert_eq!(r, NOTHING);
    let r = feed_hidden(&mut d, &left(100, 100, GRAY, 50, RED), &hidden, &p);
    assert!((r.value - 0.10).abs() < 1e-12 && r.fired);
}

/// 基準を取ったあとに隠れた所は、見えたときに基準と比べる。隠れている間に変わっていれば気付き、
/// 変わっていなければ何も起きない。
#[test]
fn uncovered_pixels_are_compared_with_the_base() {
    let p = params(Trigger::Change, 0.05);
    let gray = solid(100, 100, GRAY);
    let over = left(100, 100, GRAY, 40, BLACK);
    let hidden = [Rect::new(0, 0, 40, 100)];
    for (after, changed) in [(gray.clone(), false), (left(100, 100, GRAY, 20, RED), true)] {
        let mut d = Detector::new();
        feed(&mut d, &gray, &p);
        assert_eq!(feed_hidden(&mut d, &over, &hidden, &p), NOTHING);
        let r = feed(&mut d, &after, &p);
        assert_eq!((r.fired, r.value > 0.0), (changed, changed));
    }
}

/// 基準を取るときに隠れていた所は、初めて見えたときの画素が基準になる。見えたこと自体は数えず、
/// そのあとの変化は数える。
#[test]
fn pixels_hidden_at_the_base_are_learned_when_seen() {
    let p = params(Trigger::Change, 0.05);
    let mut d = Detector::new();
    // 左の40列が隠れている(黒いウィンドウ)ときに始めた。
    let hidden = [Rect::new(0, 0, 40, 100)];
    feed_hidden(&mut d, &left(100, 100, GRAY, 40, BLACK), &hidden, &p);
    assert_eq!(d.base.unknown, 4_000);
    // 隠しているウィンドウの中身が変わっても、数えない。
    let r = feed_hidden(&mut d, &left(100, 100, GRAY, 40, RED), &hidden, &p);
    assert_eq!(r, NOTHING);
    // 右半分だけ見えた。その分だけ覚える。
    let half = [Rect::new(0, 0, 20, 100)];
    let scene = left(100, 100, GRAY, 30, [10, 200, 30]);
    assert_eq!(feed_hidden(&mut d, &scene, &half, &p), NOTHING);
    assert_eq!(d.base.unknown, 2_000);
    // 全部見えた。
    assert_eq!(feed(&mut d, &scene, &p), NOTHING);
    assert_eq!(d.base.unknown, 0);
    // もう印は残らず、次のコマからは、完全に同じなら数えずに済む。
    assert_eq!(d.base.image, scene);
    assert_eq!(feed(&mut d, &scene, &p), NOTHING);
    // 覚えた所が変われば数える。初めから見えていた所も、初めの基準と比べる。
    let r = feed(&mut d, &left(100, 100, GRAY, 10, RED), &p);
    assert!((r.value - 0.30).abs() < 1e-12 && r.fired, "{r:?}");
    let r = feed(&mut d, &left(100, 100, GRAY, 45, [10, 200, 30]), &p);
    assert!((r.value - 0.15).abs() < 1e-12 && r.fired, "{r:?}");
}

/// 隠す矩形が動いている途中でも、隠れていない画素だけを、知っている基準と比べる。
#[test]
fn moving_cover_never_looks_like_a_change() {
    let p = params(Trigger::Change, 0.01);
    let mut rng = Rng::new(3);
    let scene = noisy_image(&mut rng, (100, 100), GRAY, 60);
    for starts_hidden in [false, true] {
        let mut d = Detector::new();
        if !starts_hidden {
            feed(&mut d, &scene, &p);
        }
        for i in 0..30 {
            let cover = Rect::new(-20 + i * 5, 10 + i, 40, 50);
            let mut img = scene.clone();
            for y in 0..100 {
                for x in 0..100 {
                    if cover.contains(Point { x, y }) {
                        let at = ((y * 100 + x) * 4) as usize;
                        img[at..at + 3].copy_from_slice(&[i as u8, 0, 255]);
                    }
                }
            }
            assert_eq!(feed_hidden(&mut d, &img, &[cover], &p), NOTHING, "{i}");
        }
        assert_eq!(feed(&mut d, &scene, &p), NOTHING);
        assert!(feed(&mut d, &solid(100, 100, BLACK), &p).fired);
    }
}

/// 忘れた所だけを、次に見えたときの絵で覚え直す。ほかの所は同じ基準のまま。覚え直したあとは、完全に同じなら
/// 数えずに済むように戻る。
#[test]
fn relearned_part_gets_a_new_base() {
    let p = params(Trigger::Change, 0.03);
    let (gray, band) = (solid(100, 100, GRAY), left(100, 100, GRAY, 30, RED));
    let part = [Rect::new(0, 0, 30, 100)];
    let mut d = Detector::new();
    d.relearn(&part); // まだ基準がなければ、何もしない。
    feed(&mut d, &gray, &p);
    d.relearn(&[Rect::new(100, 0, 9, 9)]);
    assert!(d.base.unknown == 0 && d.base.image == gray);
    d.relearn(&part);
    d.relearn(&part); // 重ねて忘れても、知らない画素の数は変わらない。
    assert_eq!(feed_hidden(&mut d, &band, &part, &p), NOTHING);
    assert_eq!(d.base.unknown, 3_000);
    assert_eq!(feed(&mut d, &band, &p), NOTHING);
    assert!(d.base.unknown == 0 && d.base.image == band);
    assert!(feed(&mut d, &gray, &p).fired);
    assert!(feed(&mut d, &solid(100, 100, RED), &p).fired);
}

/// 数えないと決めた所の変化は、どの条件でも数えない。基準には含めるので、知らない画素は残らない。
#[test]
fn ignored_part_is_never_counted() {
    let (gray, band) = (solid(100, 100, GRAY), left(100, 100, GRAY, 30, RED));
    let part = [Rect::new(0, 0, 30, 100)];
    for trigger in [Trigger::Change, Trigger::Still, Trigger::ColorIn] {
        let p = params(trigger, 0.03);
        let mut d = Detector::new();
        d.ignore(&part);
        feed(&mut d, &gray, &p);
        assert_eq!(d.base.unknown, 0);
        assert_eq!(feed(&mut d, &band, &p), NOTHING, "{trigger:?}");
        d.ignore(&[]);
        feed(&mut d, &gray, &p);
        assert!(feed(&mut d, &band, &p).value > 0.0, "{trigger:?}");
    }
}

/// 出来事ではない理由で現れた・消えたかもしれない色では検知しない。もう数えているなら、そのまま続ける。
#[test]
fn forgotten_color_has_to_change_again() {
    let (red, gray) = (solid(100, 100, RED), solid(100, 100, GRAY));
    for (trigger, before, after) in [
        (Trigger::ColorIn, &gray, &red),
        (Trigger::ColorOut, &red, &gray),
    ] {
        let p = params(trigger, 0.03);
        let mut d = Detector::new();
        feed(&mut d, before, &p);
        d.forget_color();
        assert!(!feed(&mut d, after, &p).fired, "{trigger:?}");
        feed(&mut d, before, &p);
        assert!(feed(&mut d, after, &p).fired, "{trigger:?}");
        d.forget_color();
        assert!(feed(&mut d, after, &p).fired, "{trigger:?}");
    }
}

/// 「監視を続ける」で戻ったあとの指定色は、隠れただけでは、消えたことにならない。
#[test]
fn color_that_is_only_hidden_has_not_left() {
    let p = params(Trigger::ColorIn, 0.03);
    let (red, gray) = (left(100, 100, GRAY, 30, RED), solid(100, 100, GRAY));
    let hidden = [Rect::new(0, 0, 40, 100)];
    let mut d = Detector::new();
    d.await_next_event();
    feed(&mut d, &red, &p);
    assert_eq!(feed_hidden(&mut d, &gray, &hidden, &p), NOTHING);
    assert!(!feed(&mut d, &red, &p).fired);
    feed(&mut d, &gray, &p);
    assert!(feed(&mut d, &red, &p).fired);

    // 前の検知のときから隠れたままの所があっても、色を見た所が見えていれば、消えたと分かる。
    let beside = [Rect::new(40, 0, 60, 100)];
    for hidden in [&hidden[..], &beside] {
        let mut d = Detector::new();
        feed_hidden(&mut d, &red, &beside, &p);
        d.await_next_event();
        feed_hidden(&mut d, &gray, hidden, &p);
        let seen_to_leave = hidden == beside;
        assert_eq!(feed_hidden(&mut d, &red, &beside, &p).fired, seen_to_leave);
    }
}

/// 同じ画像でも、隠れ方が変われば、指定色を数え直す。
#[test]
fn color_count_follows_the_hidden_part() {
    let p = params(Trigger::ColorIn, 0.5);
    let red = solid(100, 100, RED);
    let mut d = Detector::new();
    let hidden = [Rect::new(0, 0, 40, 100)];
    for (hidden, expected) in [(&[][..], 1.0), (&hidden, 0.6), (&hidden, 0.6), (&[], 1.0)] {
        let r = feed_hidden(&mut d, &red, hidden, &p);
        assert!((r.value - expected).abs() < 1e-12);
    }
}

/// 見えている部分は、重なる矩形やはみ出す矩形でも、重ならない矩形に過不足なく分かれる。
#[test]
fn visible_parts_cover_exactly_what_is_not_hidden() {
    assert_eq!(visible_parts(30, 20, &[]), [Rect::new(0, 0, 30, 20)]);
    let outside = Rect::new(30, 0, 10, 10);
    assert_eq!(visible_parts(30, 20, &[outside]), [Rect::new(0, 0, 30, 20)]);
    assert_eq!(visible_parts(30, 20, &[Rect::new(-5, -5, 99, 99)]), []);
    let mut rng = Rng::new(5);
    for _ in 0..200 {
        let mut random = |n: usize| rng.below(n) as i32;
        let hidden: Vec<Rect> = (0..random(5))
            .map(|_| Rect::new(random(40) - 8, random(30) - 8, random(20), random(20)))
            .collect();
        let parts = visible_parts(30, 20, &hidden);
        let mut seen = 0;
        for (x, y) in (0..20).flat_map(|y| (0..30).map(move |x| (x, y))) {
            let p = Point { x, y };
            let visible = parts.iter().filter(|r| r.contains(p)).count();
            let covered = hidden.iter().any(|r| r.contains(p));
            assert_eq!(visible, usize::from(!covered), "{hidden:?} {p:?}");
            seen += visible as u64;
        }
        assert_eq!(area(&parts), seen);
    }
}

// ---- 数えた所の矩形 ----

/// 条件を満たしたコマでだけ、数えた画素の場所を集める。1画素の違いも残る。
#[test]
fn marks_show_where_the_change_is() {
    let p = params(Trigger::Change, 0.000_1);
    let gray = solid(100, 100, GRAY);
    let mut img = gray.clone();
    img[(50 * 100 + 70) * 4] = 255;
    let mut d = Detector::new();
    let mut look = |img: &[u8], hidden: &[Rect]| {
        let mut marker = Marker::new(1);
        let now = d.last_at.map_or(0, |last| last + 500);
        d.feed(now, &frame(100, 100, img), hidden, &p, Some(&mut marker));
        marker.rects()
    };
    assert_eq!(look(&gray, &[]), []);
    assert_eq!(look(&gray, &[]), []);
    assert_eq!(look(&img, &[]), [Rect::new(66, 48, 6, 6)]);
    assert_eq!(look(&img, &[Rect::new(60, 40, 20, 20)]), []);
}

/// 1画素ずつ比べる条件で数えた画素は、間引いていても、必ずどれかの矩形に入る。
#[test]
fn marks_contain_every_counted_sample() {
    let mut rng = Rng::new(11);
    for (w, h, shrink) in [(40, 30, 1), (1_501, 1_001, 2)] {
        let step = sample_step(w as usize, h as usize) as u32;
        let base = solid(w, h, GRAY);
        let mut spots = Vec::new();
        let mut img = base.clone();
        for _ in 0..9 {
            let (x, y) = (rng.below(w as usize) as u32, rng.below(h as usize) as u32);
            let (x, y) = (x - x % step, y - y % step);
            spots.push((x, y));
            let at = ((y * w + x) * 4) as usize;
            img[at..at + 3].copy_from_slice(&[RED[2], RED[1], RED[0]]);
        }
        let sees = |trigger| {
            let p = params(trigger, 0.000_001);
            let mut d = Detector::new();
            let mut marker = Marker::new(shrink);
            next(&mut d, &frame(w, h, &base), &p);
            let r = d.feed(500, &frame(w, h, &img), &[], &p, Some(&mut marker));
            assert!(r.unwrap().hit);
            marker.rects()
        };
        for rects in [sees(Trigger::Change), sees(Trigger::ColorIn)] {
            for (x, y) in &spots {
                let point = Point {
                    x: (x / shrink) as i32,
                    y: (y / shrink) as i32,
                };
                assert!(rects.iter().any(|r| r.contains(point)), "{point:?}");
            }
        }
    }
}

/// 両隣と合わせて見分ける色でも、印は数えた所に付く。同じ行に黒い文字があっても、そこには付かない。
#[test]
fn marks_follow_colors_seen_with_their_neighbors() {
    let (w, h) = (300, 20);
    let marks = |img: &[u8], color| {
        let mut marker = Marker::new(1);
        let p = defaults(Trigger::ColorIn, color);
        let reading = Detector::new().feed(0, &frame(w, h, img), &[], &p, Some(&mut marker));
        assert!(reading.expect("正しいフレーム").hit, "{color:?}");
        marker.rects()
    };
    for (name, color) in crate::text::COLORS {
        let mut img = text((w, h), WHITE, &[0, 1, 2, 3, 4, 0, 1, 2, 3, 4], BLACK);
        for (i, kind) in [0, 1].into_iter().enumerate() {
            glyph(&mut img, w as usize, (240 + i * 13, 4), kind, color);
        }
        let found = marks(&img, color);
        assert!(
            !found.is_empty() && found.iter().all(|r| r.x >= 234),
            "{name} {found:?}"
        );
    }
    // 薄い色の、細い縦の線。升目のどこにあっても、まん中に印が付く。
    let pale = [0xcc, 0xe5, 0xff];
    for left in 4..16 {
        let mut img = solid(w, h, WHITE);
        for px in img.as_chunks_mut::<4>().0.chunks_exact_mut(w as usize) {
            px[left..left + 3].fill(bgrx(pale));
        }
        let center = Point {
            x: left as i32 + 1,
            y: 10,
        };
        let found = marks(&img, pale);
        assert!(found.iter().any(|r| r.contains(center)), "{left} {found:?}");
    }
}

/// しきい値が NaN や範囲の外の値でも、パニックしない。NaN では検知しない。
#[test]
fn odd_area_ratio_does_not_panic() {
    let gray = solid(100, 100, GRAY);
    let red = solid(100, 100, RED);
    for trigger in ALL {
        for area in [f64::NAN, f64::INFINITY, -1.0, 0.0, 2.0] {
            let p = params(trigger, area);
            let mut d = Detector::new();
            for img in [&gray, &red, &red, &gray, &gray] {
                let r = feed(&mut d, img, &p);
                assert!(!(area.is_nan() && r.fired));
            }
        }
    }
}

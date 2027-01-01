//! health の単体試験。

#![forbid(unsafe_code)]

use super::*;

/// 監視を始めたときの様子。
const HOME: Snapshot = Snapshot {
    exists: true,
    front: false,
    popup: false,
    minimized: false,
    cloaked: false,
    rect: Rect::new(100, 200, 800, 600),
    visible: Rect::new(107, 200, 786, 593),
    title: 0,
    dpi: 96,
    monitor_dpi: 96,
};
/// 選んである範囲。ウィンドウの中にある。
const REGION: Rect = Rect::new(300, 400, 100, 50);

const FINE: Health = Health::Fine;
const MINIMIZED: Health = Health::Trouble(Trouble::Minimized);
const OTHER_DESKTOP: Health = Health::Trouble(Trouble::OtherDesktop);
const MOVED: Health = Health::Trouble(Trouble::Moved);
const RESIZED: Health = Health::Trouble(Trouble::Resized);

const REPLACED: Health = Health::Settled { resized: false };
const REMADE: Health = Health::Settled { resized: true };

/// 範囲と、それがウィンドウの中に十分残っているか。
fn region_of(tracker: &Tracker) -> (Rect, bool) {
    (tracker.region(), tracker.is_region_inside())
}

fn tracker() -> Tracker {
    Tracker::new(&HOME, REGION)
}

/// 位置だけを (`dx`, `dy`) ずらした様子。
fn moved(dx: i32, dy: i32) -> Snapshot {
    Snapshot {
        rect: HOME.rect.offset(dx, dy),
        visible: HOME.visible.offset(dx, dy),
        ..HOME
    }
}

fn minimized() -> Snapshot {
    Snapshot {
        minimized: true,
        // 最小化されたウィンドウの矩形は、画面の外の小さなものになる。
        rect: Rect::new(-32_000, -32_000, 160, 28),
        ..HOME
    }
}

fn resized(w: i32, h: i32) -> Snapshot {
    Snapshot {
        rect: Rect::new(100, 200, w, h),
        visible: Rect::new(107, 200, w - 14, h - 7),
        ..HOME
    }
}

/// 枠のないウィンドウの様子。
fn plain(rect: Rect, dpi: u32, monitor_dpi: u32) -> Snapshot {
    Snapshot {
        rect,
        visible: rect,
        dpi,
        monitor_dpi,
        ..HOME
    }
}

/// `from` で `region` を選んだあと、順に `to` になったときの範囲。
fn placed(from: Snapshot, region: Rect, to: &[Snapshot]) -> (Rect, bool) {
    let mut t = Tracker::new(&from, region);
    assert_eq!(region_of(&t), (region, true));
    for (i, next) in to.iter().enumerate() {
        let now = i as u64 * 10_000;
        t.observe(now, next);
        let settled = t.observe(now + SETTLE_MS, next);
        assert!(matches!(settled, Health::Settled { .. }), "{i} {settled:?}");
    }
    region_of(&t)
}

/// 監視を始めた最初の確認で問題がなければ、待たずに判定を始める。問題が起きなければ、
/// 早めの見直しも頼まない。
#[test]
fn first_clean_look_is_fine_without_waiting() {
    let mut t = tracker();
    assert!(!t.is_unsettled());
    for now in [0, 1, 500, 100_000] {
        assert_eq!(t.observe(now, &HOME), FINE);
        assert!(!t.is_unsettled());
    }
}

/// 問題が重なったときの順番: 閉じた > 最小化 > 別のデスクトップ > 大きさ > 位置。
#[test]
fn most_serious_problem_wins() {
    let mut s = Snapshot {
        exists: false,
        minimized: true,
        cloaked: true,
        rect: Rect::new(0, 0, 10, 10),
        visible: Rect::new(0, 0, 10, 10),
        dpi: 144,
        ..HOME
    };
    let look = |s: &Snapshot| tracker().observe(0, s);
    assert_eq!(look(&s), Health::Closed);
    s.exists = true;
    assert_eq!(look(&s), MINIMIZED);
    s.minimized = false;
    assert_eq!(look(&s), OTHER_DESKTOP);
    s.cloaked = false;
    assert_eq!(look(&s), RESIZED);
    // 大きさが同じでも、拡大率が違えば大きさの変化とみなす。
    s.rect = Rect::new(0, 0, HOME.rect.w, HOME.rect.h);
    assert_eq!(look(&s), RESIZED);
    s.dpi = HOME.dpi;
    assert_eq!(look(&s), MOVED);
    s.rect = HOME.rect;
    assert_eq!(look(&s), FINE);
}

/// 縦だけ、横だけの違いも見落とさない。
#[test]
fn every_axis_counts() {
    for s in [moved(1, 0), moved(0, 1), moved(-1, 0), moved(0, -1)] {
        assert_eq!(tracker().observe(0, &s), MOVED);
    }
    for (w, h) in [(799, 600), (801, 600), (800, 599), (800, 601)] {
        assert_eq!(tracker().observe(0, &resized(w, h)), RESIZED);
    }
}

/// 1秒止まったら範囲を同じだけずらし、以後はそこを基準にする。
#[test]
fn follow_shifts_once_after_one_second_of_rest() {
    let mut t = tracker();
    assert_eq!(t.observe(0, &HOME), FINE);
    assert_eq!(t.observe(1_000, &moved(30, -20)), MOVED);
    assert!(t.is_unsettled());
    assert_eq!(t.observe(1_999, &moved(30, -20)), MOVED);
    assert_eq!(t.observe(2_000, &moved(30, -20)), REPLACED);
    assert_eq!(region_of(&t), (REGION.offset(30, -20), true));
    assert!(!t.is_unsettled());
    // 1回だけ返す。止まるのを待ったあとなので、続きは待たない。
    assert_eq!(t.observe(2_200, &moved(30, -20)), FINE);
    // 次の移動量は、新しい位置から数える。
    t.observe(3_000, &moved(35, -20));
    assert_eq!(t.observe(4_000, &moved(35, -20)), REPLACED);
    assert_eq!(region_of(&t), (REGION.offset(35, -20), true));
    // 初めの位置に戻るのも、もう「元の位置」ではなく移動。
    assert_eq!(t.observe(5_000, &HOME), MOVED);
}

/// 動いている間は、いつまでも止まったとみなさない。位置が変わるたびに数え直す。
#[test]
fn follow_restarts_the_clock_while_moving() {
    let mut t = tracker();
    let mut now = 0;
    for dx in 1..=20 {
        now += 900;
        assert_eq!(t.observe(now, &moved(dx, 0)), MOVED);
        assert!(t.is_unsettled());
    }
    assert_eq!(t.observe(18_999, &moved(20, 0)), MOVED);
    assert_eq!(t.observe(19_000, &moved(20, 0)), REPLACED);
}

/// 確認の間が空いても、動いたのを見てから1秒の静止を確かめる(最初に見た時刻から数える)。
#[test]
fn follow_needs_two_looks_even_with_long_interval() {
    let mut t = tracker();
    t.observe(0, &HOME);
    assert_eq!(t.observe(60_000, &moved(5, 5)), MOVED);
    assert_eq!(t.observe(120_000, &moved(5, 5)), REPLACED);
}

/// 掴んで動かしたあと元の位置に戻したら、範囲はずらさない。
#[test]
fn follow_back_home_is_fine_without_shift() {
    let mut t = tracker();
    t.observe(0, &moved(10, 0));
    assert_eq!(t.observe(400, &HOME), MOVED);
    assert!(t.is_unsettled());
    assert_eq!(t.observe(899, &HOME), MOVED);
    assert_eq!(t.observe(900, &HOME), FINE);
    assert!(!t.is_unsettled());
}

/// 動いている途中で最小化されたら、最小化を優先し、戻ってから止まるのを待ち直す。
#[test]
fn follow_waits_again_after_minimize() {
    let mut t = tracker();
    assert_eq!(t.observe(0, &moved(10, 0)), MOVED);
    assert_eq!(t.observe(900, &minimized()), MINIMIZED);
    assert!(!t.is_unsettled());
    assert_eq!(t.observe(5_000, &moved(10, 0)), MOVED);
    assert_eq!(t.observe(5_999, &moved(10, 0)), MOVED);
    assert_eq!(t.observe(6_000, &moved(10, 0)), REPLACED);
}

/// 大きさか拡大率が変わったときも、1秒止まったら新しい基準にする。変わったことは区別して伝える。
#[test]
fn resizing_settles_like_moving() {
    let mut t = tracker();
    assert_eq!(t.observe(0, &resized(900, 600)), RESIZED);
    assert!(t.is_unsettled());
    // 大きさが変わり続けている間は待つ。
    assert_eq!(t.observe(900, &resized(950, 600)), RESIZED);
    assert_eq!(t.observe(1_800, &resized(950, 600)), RESIZED);
    assert_eq!(t.observe(1_900, &resized(950, 600)), REMADE);
    assert_eq!(region_of(&t), (REGION, true));
    assert_eq!(t.observe(2_000, &resized(950, 600)), FINE);

    // 左の端を引いて広げると、位置も変わる。
    let wider = Snapshot {
        rect: Rect::new(50, 200, 1_000, 600),
        visible: Rect::new(57, 200, 986, 593),
        ..HOME
    };
    assert_eq!(t.observe(3_000, &wider), RESIZED);
    assert_eq!(t.observe(4_000, &wider), REMADE);
    assert_eq!(region_of(&t), (REGION.offset(-50, 0), true));

    // 拡大率だけ。拡大率に対応していないアプリでは、モニターの拡大率だけが変わる。
    let aware = Snapshot { dpi: 144, ..HOME };
    let unaware = Snapshot {
        monitor_dpi: 144,
        ..HOME
    };
    for scaled in [aware, unaware] {
        let mut t = tracker();
        assert_eq!(t.observe(0, &scaled), RESIZED);
        assert_eq!(t.observe(1_000, &scaled), REMADE);
        assert_eq!(t.observe(1_200, &scaled), FINE);
    }
}

/// 最大化してすぐ戻したときのように、1秒のうちに元に戻れば、同じ基準で続けられる。
#[test]
fn brief_resize_keeps_the_anchor() {
    let mut t = tracker();
    assert_eq!(t.observe(0, &resized(1_920, 1_080)), RESIZED);
    assert_eq!(t.observe(800, &HOME), RESIZED);
    assert_eq!(t.observe(1_300, &HOME), FINE);
}

/// 閉じられたら、待たずに伝える。
#[test]
fn closing_is_told_at_once() {
    let gone = Snapshot {
        exists: false,
        ..HOME
    };
    let mut t = tracker();
    t.observe(0, &HOME);
    assert_eq!(t.observe(100, &gone), Health::Closed);
    assert_eq!(t.observe(200, &gone), Health::Closed);
    assert!(!t.is_unsettled());
}

/// 問題が解消しても、0.5秒続くまでは直前の結果を返す。ウィンドウの消える動きを、変化と取り違えないため。
#[test]
fn clearing_needs_half_a_second() {
    let elsewhere = Snapshot {
        cloaked: true,
        ..HOME
    };
    for (problem, health) in [(minimized(), MINIMIZED), (elsewhere, OTHER_DESKTOP)] {
        let mut t = tracker();
        assert_eq!(t.observe(0, &problem), health);
        assert!(!t.is_unsettled());
        assert_eq!(t.observe(10_000, &HOME), health);
        assert!(t.is_unsettled());
        assert_eq!(t.observe(10_499, &HOME), health);
        assert_eq!(t.observe(10_500, &HOME), FINE);
        assert!(!t.is_unsettled());
        assert_eq!(t.observe(10_501, &HOME), FINE);
    }
}

/// 確かめている途中で別の問題が起きたら、すぐ伝え、確かめるのは初めからやり直す。
#[test]
fn new_problem_during_clearing_restarts_it() {
    let mut t = tracker();
    t.observe(0, &minimized());
    assert_eq!(t.observe(1_000, &HOME), MINIMIZED);
    assert_eq!(t.observe(1_400, &moved(1, 0)), MOVED);
    assert_eq!(t.observe(1_600, &HOME), MOVED);
    assert_eq!(t.observe(2_099, &HOME), MOVED);
    assert_eq!(t.observe(2_100, &HOME), FINE);
}

/// 時刻が戻っても panic せず、戻ったところから数え直す。
#[test]
fn clock_going_back_restarts_the_wait() {
    let mut t = tracker();
    t.observe(10_000, &moved(10, 0));
    assert_eq!(t.observe(0, &moved(10, 0)), MOVED);
    assert_eq!(t.observe(999, &moved(10, 0)), MOVED);
    assert_eq!(t.observe(1_000, &moved(10, 0)), REPLACED);

    let mut t = tracker();
    t.observe(9_000, &minimized());
    t.observe(10_000, &HOME);
    assert_eq!(t.observe(0, &HOME), MINIMIZED);
    assert_eq!(t.observe(500, &HOME), FINE);
}

/// 端の値の座標と時刻でも panic しない。
#[test]
fn extreme_values_do_not_panic() {
    let far = |x: i32, y: i32, w: i32, h: i32| Snapshot {
        rect: Rect::new(x, y, w, h),
        visible: Rect::new(x, y, w, h),
        ..HOME
    };
    let corner = far(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
    let mut t = Tracker::new(&corner, REGION);
    let opposite = far(i32::MAX, i32::MAX, i32::MAX, i32::MAX);
    assert_eq!(t.observe(0, &opposite), MOVED);
    assert_eq!(t.observe(u64::MAX, &opposite), REPLACED);
    assert_eq!(t.observe(u64::MAX, &opposite), FINE);
    t.region();
    assert_eq!(t.observe(0, &far(0, 0, -1, 0)), RESIZED);
    t.observe(SETTLE_MS, &far(0, 0, -1, 0));
    assert!(!t.is_region_inside());
}

// ---- 範囲の位置 ----

/// ウィンドウ全体を選んだのなら、縮めても、広げても、戻しても、全体のままになる。
#[test]
fn whole_window_stays_whole() {
    let at = |x, y, w, h| plain(Rect::new(x, y, w, h), 96, 96);
    let home = at(100, 100, 800, 600);
    for to in [
        at(100, 100, 790, 600),
        at(0, 0, 1_920, 1_040),
        at(960, 0, 960, 1_040),
    ] {
        assert_eq!(placed(home, home.rect, &[to]), (to.rect, true));
        assert_eq!(placed(home, home.rect, &[to, home]), (home.rect, true));
    }
    // タイトルバーを除いて選んだのなら、その分だけ除いたままになる。
    let body = Rect::new(100, 131, 800, 569);
    let to = at(0, 0, 1_920, 1_040);
    let wanted = (Rect::new(0, 31, 1_920, 1_009), true);
    assert_eq!(placed(home, body, &[to]), wanted);
}

/// 一部を選んだのなら、左上からの位置を保ち、外に出た分だけを切り取る。戻せば、元の大きさに戻る。
#[test]
fn part_of_a_window_is_cut_and_comes_back() {
    let at = |w, h| plain(Rect::new(100, 100, w, h), 96, 96);
    let home = at(800, 600);
    let part = Rect::new(200, 500, 300, 100);
    assert_eq!(placed(home, part, &[at(1_500, 900)]), (part, true));
    let cut = Rect::new(200, 500, 300, 50);
    assert_eq!(placed(home, part, &[at(800, 450)]), (cut, true));
    assert_eq!(placed(home, part, &[at(800, 450), home]), (part, true));
    // 8画素に満たなければ、切り取らずに待つ。
    assert_eq!(placed(home, part, &[at(800, 408)]).0.h, 8);
    assert_eq!(placed(home, part, &[at(800, 407)]), (part, false));
    assert_eq!(placed(home, part, &[at(50, 600)]), (part, false));
}

/// 少し外まで囲んであったら、はみ出した幅を保って、今の端に合わせる。
#[test]
fn overhang_follows_the_edges() {
    let home = plain(Rect::new(100, 100, 450, 200), 96, 96);
    let around = home.rect.inflate(12);
    let to = plain(Rect::new(300, 50, 500, 180), 96, 96);
    assert_eq!(placed(home, around, &[to]), (to.rect.inflate(12), true));
}

/// 拡大率の違うモニターに移ったら、中身と同じ比で範囲も伸縮させ、少しだけ広めに取る。戻せば元に戻る。
/// 端まで選んであった辺は、比によらず端に合わせる。
#[test]
fn region_scales_with_the_monitor() {
    let laptop = plain(Rect::new(0, 0, 1_200, 900), 144, 144);
    let desk = plain(Rect::new(3_000, 100, 800, 600), 96, 96);
    let text = Rect::new(600, 450, 300, 90);
    let there = Rect::new(3_400, 400, 200, 60).inflate(ZOOM_SLACK);
    assert_eq!(placed(laptop, text, &[desk]), (there, true));
    assert_eq!(placed(laptop, text, &[desk, laptop]), (text, true));
    // 最大化したまま移すと、大きさは拡大率の比にならない。
    let maximized = plain(Rect::new(3_000, 0, 1_920, 1_040), 96, 96);
    let whole = placed(laptop, laptop.rect, &[maximized]);
    assert_eq!(whole, (maximized.rect, true));
    // 拡大率に対応していないアプリ。ウィンドウの DPI は変わらない。
    let old_app = |rect, monitor_dpi| plain(rect, 96, monitor_dpi);
    let from = old_app(laptop.rect, 144);
    assert_eq!(placed(from, text, &[old_app(desk.rect, 96)]), (there, true));
    // 移してから大きさを変えても、中身の拡大は、移した先のモニターで決まる。
    let same = old_app(Rect::new(3_000, 100, 1_200, 900), 96);
    assert_eq!(placed(from, text, &[same]), (there, true));
}

/// 奥の端に付いた細い範囲(下端の状態の行など)は、ウィンドウの大きさが変わっても、太さを保って端に付いて行く。
/// 縮めても、大きさが負になったりしない。
#[test]
fn thin_region_sticks_to_the_far_edge() {
    let at = |h| plain(Rect::new(100, 100, 400, h), 96, 96);
    let status = |bottom: i32, h: i32| Rect::new(100, bottom - h, 400, h);
    let home = at(300);
    for h in [700, 200] {
        let expected = (status(100 + h, 22), true);
        assert_eq!(placed(home, status(400, 22), &[at(h)]), expected);
    }
    // 少し外まで囲んであっても同じ。
    let around = Rect::new(90, 375, 420, 30);
    assert_eq!(
        placed(home, around, &[at(200)]),
        (Rect::new(90, 275, 420, 30), true)
    );
    // ウィンドウより太くなったら、中に収める。
    assert_eq!(placed(home, status(400, 100), &[at(60)]).0, status(160, 60));
    for h in [1, 7, 20, 31] {
        let (region, _) = placed(home, home.rect, &[at(h)]);
        assert!(region.w > 0 && region.h > 0, "{h} {region:?}");
    }
}

/// 拡大率の低い画面に移して8画素より細くなっても、全部見えているなら続ける。
#[test]
fn thin_region_survives_a_smaller_scale() {
    let home = plain(Rect::new(0, 0, 1_600, 1_200), 192, 192);
    let there = plain(Rect::new(3_000, 0, 800, 600), 96, 96);
    for h in [8, 10, 11, 12] {
        for y in [0, 500, 1_200 - h] {
            let bar = Rect::new(0, y, 1_600, h);
            let (region, inside) = placed(home, bar, &[there]);
            assert!(inside && region.h >= MIN_REGION_SIZE, "{h} {y} {region:?}");
            assert_eq!(region.intersect(&there.rect), Some(region));
        }
    }
}

/// 端に少しだけかかっている範囲でも、初めから足りないとはみなさない。
#[test]
fn region_on_a_corner_is_accepted() {
    let home = plain(Rect::new(100, 100, 400, 300), 96, 96);
    let corner = Rect::new(95, 95, 10, 10);
    let to = plain(Rect::new(150, 100, 400, 300), 96, 96);
    assert_eq!(placed(home, corner, &[to]), (corner.offset(50, 0), true));
}

/// 隠していたものは、なくなってから0.5秒たつまで、隠れているものとして扱う。
#[test]
fn covers_linger_for_half_a_second() {
    let (a, b) = (Rect::new(0, 0, 10, 10), Rect::new(50, 0, 10, 10));
    let mut c = Lingering::default();
    let rects = |c: &Lingering| c.rects().collect::<Vec<_>>();
    c.observe(0, &[a]);
    assert_eq!(rects(&c), [a]);
    assert!(!c.is_clearing());
    // 動いた: 前の場所は、しばらく残る。
    c.observe(300, &[b]);
    assert_eq!(rects(&c), [a, b]);
    assert!(c.is_clearing());
    c.observe(500, &[b]);
    assert_eq!(rects(&c), [b]);
    assert!(!c.is_clearing());
    // 同じ場所にある間は、1つのまま。
    c.observe(900, &[b]);
    assert_eq!(rects(&c), [b]);
    // なくなった。
    c.observe(1_000, &[]);
    assert!(c.is_clearing());
    c.observe(1_399, &[]);
    assert_eq!(rects(&c), [b]);
    c.observe(1_400, &[]);
    assert_eq!(rects(&c), []);
    assert!(!c.is_clearing());
    // 時刻が戻っても、残り続けない。
    c.observe(9_000, &[a]);
    c.observe(0, &[]);
    assert_eq!(rects(&c), []);
    c.observe(9_000, &[a]);
    c.clear();
    assert_eq!(rects(&c), []);
}

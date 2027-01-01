//! pick の単体試験。

#![forbid(unsafe_code)]

use super::*;

/// 左にもモニターがある、2画面分の範囲。
const BOUNDS: Rect = Rect::new(-1920, 0, 3840, 1080);

const fn pt(x: i32, y: i32) -> Point {
    Point { x, y }
}

/// ドラッグなどで、矩形を決めた。
fn drawn(region: Rect) -> PickResult {
    PickResult::Picked {
        region,
        window: None,
    }
}

/// `index` 番のウィンドウを選んだ。
fn clicked(index: usize, region: Rect) -> PickResult {
    PickResult::Picked {
        region,
        window: Some(index),
    }
}

/// タイトルバーのないウィンドウ。
fn bare(rect: Rect) -> WindowChoice {
    WindowChoice {
        visible: rect,
        body: rect,
    }
}

fn picker() -> Picker {
    Picker::new(vec![BOUNDS], pt(100, 100))
}

/// 順に渡し、途中がすべて「続ける」であることを確かめて、最後の結果を返す。
fn feed(p: &mut Picker, inputs: &[PickInput]) -> PickResult {
    let (last, rest) = inputs.split_last().expect("入力が要る");
    for i in rest {
        assert_eq!(p.input(*i), PickResult::Continue, "{i:?}");
    }
    p.input(*last)
}

fn arrow(dx: i32, dy: i32, fast: bool) -> PickInput {
    PickInput::Arrow { dx, dy, fast }
}

/// ドラッグ中は動くたびに矩形が変わり、離したら決まる。
#[test]
fn drag_picks_rectangle() {
    let mut p = picker();
    assert_eq!(p.selection(), None);
    assert_eq!(p.input(PickInput::Down(pt(10, 20))), PickResult::Continue);
    assert_eq!(p.selection(), None);
    p.input(PickInput::Move(pt(50, 40)));
    assert_eq!(p.selection(), Some(Rect::new(10, 20, 41, 21)));
    p.input(PickInput::Move(pt(1, 60)));
    assert_eq!(p.selection(), Some(Rect::new(1, 20, 10, 41)));
    assert_eq!(p.cursor(), pt(1, 60));
    assert_eq!(
        p.input(PickInput::Up(pt(229, 67))),
        drawn(Rect::new(10, 20, 220, 48))
    );
}

/// どの向きにドラッグしても、同じ矩形になる。範囲はモニターをまたいでもよい。
#[test]
fn drag_direction_does_not_matter() {
    let expected = drawn(Rect::new(-30, 10, 61, 41));
    for (a, b) in [
        (pt(-30, 10), pt(30, 50)),
        (pt(30, 50), pt(-30, 10)),
        (pt(30, 10), pt(-30, 50)),
        (pt(-30, 50), pt(30, 10)),
    ] {
        let mut p = picker();
        assert_eq!(
            feed(&mut p, &[PickInput::Down(a), PickInput::Up(b)]),
            expected
        );
    }
}

/// 幅か高さが 8px に満たないまま離したらクリックとみなし、始点を忘れて選択を続ける。
#[test]
fn small_drag_is_a_click() {
    for end in [pt(10, 10), pt(16, 100), pt(100, 16), pt(16, 16), pt(4, 4)] {
        let mut p = picker();
        let r = feed(&mut p, &[PickInput::Down(pt(10, 10)), PickInput::Up(end)]);
        assert_eq!(r, PickResult::Continue, "{end:?}");
        assert_eq!(p.selection(), None, "{end:?}");
    }
    // ちょうど 8×8 は選べる。
    let mut p = picker();
    assert_eq!(
        feed(
            &mut p,
            &[PickInput::Down(pt(10, 10)), PickInput::Up(pt(17, 17))]
        ),
        drawn(Rect::new(10, 10, 8, 8))
    );
}

/// クリックすると、カーソルの下のいちばん手前のウィンドウを選ぶ。画面の外の部分は除く。ドラッグした
/// ときは、ドラッグした矩形が優先。
#[test]
fn click_picks_the_window_under_the_cursor() {
    let front = Rect::new(0, 0, 200, 100);
    let behind = Rect::new(-2000, 50, 2500, 500);
    let start = || {
        let mut p = picker();
        p.set_windows(vec![bare(front), bare(behind)]);
        p
    };
    let mut p = start();
    p.input(PickInput::Move(pt(50, 60)));
    assert_eq!(p.selection(), Some(front));
    p.input(PickInput::Move(pt(300, 60)));
    let visible = Rect::new(-1920, 50, 2420, 500);
    assert_eq!(p.selection(), Some(visible));
    let at = pt(300, 60);
    p.input(PickInput::Down(at));
    assert_eq!(p.selection(), Some(visible));
    assert_eq!(p.input(PickInput::Up(at)), clicked(1, visible));
    // ドラッグ。
    let mut p = start();
    let drag = [PickInput::Down(pt(10, 10)), PickInput::Up(pt(29, 29))];
    let small = drawn(Rect::new(10, 10, 20, 20));
    assert_eq!(feed(&mut p, &drag), small);
    // キーボードで動かし、Enter。
    let mut p = start();
    p.input(PickInput::Move(pt(195, 60)));
    p.input(arrow(1, 0, true));
    assert_eq!(p.input(PickInput::Enter), clicked(1, visible));
    // ウィンドウのない所では、何も決まらない。
    let mut p = start();
    let empty = [PickInput::Down(pt(900, 900)), PickInput::Up(pt(900, 900))];
    assert_eq!(feed(&mut p, &empty), PickResult::Continue);
    assert_eq!(p.input(PickInput::Enter), PickResult::Continue);
}

/// タイトルバーをクリックしても、その後ろのウィンドウではなく、そのウィンドウを選ぶ。選ぶ範囲に帯は入れない。
/// 帯のほかにほとんど何もないウィンドウなら、帯も入れる。
#[test]
fn title_is_clickable_but_not_picked() {
    let visible = Rect::new(100, 100, 400, 300);
    let body = Rect::new(100, 131, 400, 269);
    let only_title = Rect::new(600, 100, 200, 33);
    let mut p = picker();
    p.set_windows(vec![
        WindowChoice { visible, body },
        WindowChoice {
            visible: only_title,
            body: Rect::new(600, 131, 200, 2),
        },
        bare(BOUNDS),
    ]);
    for (at, picked) in [
        (pt(300, 110), clicked(0, body)),
        (pt(300, 300), clicked(0, body)),
        (pt(700, 110), clicked(1, only_title)),
        (pt(700, 500), clicked(2, BOUNDS)),
    ] {
        let click = [PickInput::Down(at), PickInput::Up(at)];
        assert_eq!(feed(&mut p, &click), picked, "{at:?}");
    }
}

/// 高さの違う2画面の低い方で、下端にタイトルバーだけが見えているウィンドウは、帯も含めて選ぶ。中身は、画面のない所に
/// 隠れている。
#[test]
fn hidden_below_a_short_screen_does_not_count() {
    let screens = vec![Rect::new(0, 0, 1920, 1080), Rect::new(1920, 0, 2560, 1440)];
    let window = WindowChoice {
        visible: Rect::new(200, 1044, 800, 600),
        body: Rect::new(200, 1075, 800, 569),
    };
    let mut p = Picker::new(screens, pt(300, 1050));
    p.set_windows(vec![window]);
    assert_eq!(p.selection(), Some(Rect::new(200, 1044, 800, 36)));
}

/// 2画面にまたがるウィンドウは、端が画面の外に出ていても、両方の画面の分を選ぶ。
#[test]
fn window_across_two_screens_is_picked_whole() {
    let screens = vec![Rect::new(0, 0, 1920, 1080), Rect::new(1920, 0, 1920, 1080)];
    let mut p = Picker::new(screens, pt(2300, 700));
    p.set_windows(vec![bare(Rect::new(1200, 500, 1400, 620))]);
    assert_eq!(p.selection(), Some(Rect::new(1200, 500, 1400, 580)));
}

/// 矢印キーでは、画面のない所に進まない。隣の画面には、同じ高さに画面があれば移れる。
#[test]
fn arrow_keys_stay_on_the_screens() {
    let screens = vec![Rect::new(0, 0, 1920, 1080), Rect::new(1920, 0, 2560, 1440)];
    let mut p = Picker::new(screens, pt(1900, 900));
    for _ in 0..40 {
        p.input(arrow(0, 1, true));
    }
    assert_eq!(p.cursor(), pt(1900, 1079));
    for _ in 0..3 {
        p.input(arrow(1, 0, true));
    }
    assert_eq!(p.cursor(), pt(1930, 1079));
    for _ in 0..10 {
        p.input(arrow(0, 1, true));
    }
    assert_eq!(p.cursor(), pt(1930, 1179));
    // 左の画面には、この高さの所がない。
    for _ in 0..3 {
        p.input(arrow(-1, 0, true));
    }
    assert_eq!(p.cursor(), pt(1920, 1179));
}

/// 選択を開くボタンをダブルクリックした2回目では、後ろのウィンドウを選ばず、選択を続ける。ドラッグなら選べる。
#[test]
fn second_half_of_a_double_click_picks_nothing() {
    let window = Rect::new(0, 0, 500, 500);
    let mut p = picker();
    p.set_windows(vec![bare(window)]);
    let (at, shaken) = (pt(50, 50), pt(52, 51));
    let second = [PickInput::SecondDown(at), PickInput::Up(shaken)];
    assert_eq!(feed(&mut p, &second), PickResult::Continue);
    assert_eq!(p.selection(), Some(window));
    // そのまま、クリックで選べる。
    let click = [PickInput::Down(at), PickInput::Up(at)];
    assert_eq!(feed(&mut p, &click), clicked(0, window));
    let drag = [PickInput::SecondDown(at), PickInput::Up(pt(69, 59))];
    assert_eq!(feed(&mut p, &drag), drawn(Rect::new(50, 50, 20, 10)));
}

/// クリックのあと、そのままもう一度ドラッグして選べる。
#[test]
fn can_drag_again_after_a_click() {
    let mut p = picker();
    let r = feed(
        &mut p,
        &[
            PickInput::Down(pt(10, 10)),
            PickInput::Up(pt(11, 11)),
            PickInput::Move(pt(200, 200)),
            PickInput::Down(pt(200, 200)),
            PickInput::Up(pt(219, 209)),
        ],
    );
    assert_eq!(r, drawn(Rect::new(200, 200, 20, 10)));
}

/// Esc と右クリックは、どの途中でも取り消す。
#[test]
fn escape_and_right_click_cancel() {
    for cancel in [PickInput::Escape, PickInput::RightClick] {
        for before in [
            vec![],
            vec![PickInput::Down(pt(0, 0)), PickInput::Move(pt(50, 50))],
            vec![PickInput::Space, arrow(1, 1, true)],
        ] {
            let mut p = picker();
            for i in before {
                p.input(i);
            }
            assert_eq!(p.input(cancel), PickResult::Cancelled);
        }
    }
}

/// キーボードだけで選べる。矢印は1px、Shift と一緒なら10px。
#[test]
fn keyboard_only_selection() {
    let mut p = picker();
    p.input(arrow(-1, 0, false));
    p.input(arrow(0, 1, true));
    assert_eq!(p.cursor(), pt(99, 110));
    assert_eq!(p.selection(), None);
    p.input(PickInput::Space);
    assert_eq!(p.selection(), Some(Rect::new(99, 110, 1, 1)));
    p.input(arrow(1, 0, true));
    p.input(arrow(1, 0, true));
    p.input(arrow(0, -1, true));
    assert_eq!(p.selection(), Some(Rect::new(99, 100, 21, 11)));
    assert_eq!(p.input(PickInput::Enter), drawn(Rect::new(99, 100, 21, 11)));
}

/// 始点がない、または小さすぎるうちは Enter で決まらない。小さすぎるだけなら始点は残る。
#[test]
fn enter_needs_a_large_enough_selection() {
    let mut p = picker();
    assert_eq!(p.input(PickInput::Enter), PickResult::Continue);
    p.input(PickInput::Space);
    p.input(arrow(1, 1, false));
    assert_eq!(p.input(PickInput::Enter), PickResult::Continue);
    assert_eq!(p.selection(), Some(Rect::new(100, 100, 2, 2)));
    p.input(arrow(1, 1, true));
    assert_eq!(
        p.input(PickInput::Enter),
        drawn(Rect::new(100, 100, 12, 12))
    );
}

/// もう一度 Space を押すと、始点を決め直す。
#[test]
fn space_again_resets_the_anchor() {
    let mut p = picker();
    let r = feed(
        &mut p,
        &[
            PickInput::Space,
            arrow(1, 1, true),
            PickInput::Space,
            arrow(1, 1, true),
            PickInput::Enter,
        ],
    );
    assert_eq!(r, drawn(Rect::new(110, 110, 11, 11)));
}

/// ドラッグ中のキー操作は、選択にも位置にも影響しない。
#[test]
fn keys_are_ignored_while_dragging() {
    let mut p = picker();
    p.input(PickInput::Down(pt(10, 10)));
    p.input(PickInput::Move(pt(60, 60)));
    let before = p.selection();
    for key in [arrow(1, 0, true), PickInput::Space, PickInput::Enter] {
        assert_eq!(p.input(key), PickResult::Continue, "{key:?}");
        assert_eq!(p.selection(), before, "{key:?}");
    }
    assert_eq!(
        p.input(PickInput::Up(pt(60, 60))),
        drawn(Rect::new(10, 10, 51, 51))
    );
}

/// キーボードで始点を決めたあとにマウスを動かすと、選択はマウスの位置まで広がる。
#[test]
fn mouse_can_extend_a_keyboard_selection() {
    let mut p = picker();
    let r = feed(
        &mut p,
        &[
            PickInput::Space,
            PickInput::Move(pt(150, 120)),
            arrow(1, 0, false),
            PickInput::Enter,
        ],
    );
    assert_eq!(r, drawn(Rect::new(100, 100, 52, 21)));
}

/// 左ボタンを押したらマウスの操作に切り替わり、キーボードで決めた始点は使わない。
#[test]
fn mouse_button_takes_over_from_keyboard() {
    let mut p = picker();
    p.input(PickInput::Space);
    p.input(PickInput::Down(pt(300, 300)));
    assert_eq!(p.selection(), None);
    // クリックで終わったら、始点のない状態に戻る。
    assert_eq!(p.input(PickInput::Up(pt(300, 300))), PickResult::Continue);
    assert_eq!(p.selection(), None);
    assert_eq!(p.input(PickInput::Enter), PickResult::Continue);
}

/// 位置の変わらないマウスの入力は、キーボードで動かした位置を戻さない。
#[test]
fn stationary_mouse_does_not_undo_arrow_keys() {
    let mut p = picker();
    p.input(arrow(1, 1, true));
    p.input(PickInput::Move(pt(100, 100)));
    assert_eq!(p.cursor(), pt(110, 110));
    p.input(PickInput::Move(pt(101, 100)));
    assert_eq!(p.cursor(), pt(101, 100));
}

/// マウスの捕捉を失ったら、ドラッグをやめて続ける。あとから届いた「離した」では決まらない。
#[test]
fn capture_lost_abandons_the_drag() {
    let mut p = picker();
    let r = feed(
        &mut p,
        &[
            PickInput::Down(pt(10, 10)),
            PickInput::Move(pt(90, 90)),
            PickInput::CaptureLost,
        ],
    );
    assert_eq!(r, PickResult::Continue);
    assert_eq!(p.selection(), None);
    assert_eq!(p.input(PickInput::Up(pt(95, 95))), PickResult::Continue);
    // キーボードの始点は、マウスの捕捉と関係がないので残る。
    p.input(PickInput::Space);
    p.input(PickInput::CaptureLost);
    assert_eq!(p.selection(), Some(Rect::new(95, 95, 1, 1)));
}

/// 座標は範囲の中に丸める。端の画素まで選べる。
#[test]
fn coordinates_are_clamped_to_bounds() {
    let p = Picker::new(vec![BOUNDS], pt(5000, -5));
    assert_eq!(p.cursor(), pt(1919, 0));
    let mut p = picker();
    let r = feed(
        &mut p,
        &[
            PickInput::Down(pt(-9999, -9999)),
            PickInput::Up(pt(9999, 9999)),
        ],
    );
    assert_eq!(r, drawn(BOUNDS));

    let mut p = Picker::new(vec![BOUNDS], pt(1915, 5));
    p.input(arrow(1, -1, true));
    assert_eq!(p.cursor(), pt(1919, 0));
}

/// 端の値(空の範囲、最大値)でも panic しない。
#[test]
fn extreme_values_do_not_panic() {
    let (min, max) = (i32::MIN, i32::MAX);
    for bounds in [
        Rect::default(),
        Rect::new(min, min, 0, 0),
        Rect::new(max, max, max, max),
        Rect::new(0, 0, -5, -5),
        Rect::new(min, min, max, max),
    ] {
        let mut p = Picker::new(vec![bounds], pt(max, min));
        for i in [
            arrow(max, min, true),
            PickInput::Space,
            arrow(min, max, true),
            PickInput::Enter,
            PickInput::Down(pt(min, max)),
            PickInput::Move(pt(max, min)),
            PickInput::Up(pt(max, max)),
        ] {
            let _ = (p.input(i), p.selection(), p.cursor());
        }
    }
}

const MONITOR: Rect = Rect::new(0, 0, 1000, 500);

/// 大きさの表示はカーソルの右下に出し、はみ出すなら左や上に回す。
#[test]
fn label_flips_at_the_edges() {
    let at = |x, y| label_position(pt(x, y), 100, 20, 16, MONITOR);
    assert_eq!(at(200, 200), pt(216, 216));
    assert_eq!(at(950, 200), pt(834, 216));
    assert_eq!(at(200, 490), pt(216, 454));
    assert_eq!(at(999, 499), pt(883, 463));
    // ちょうど収まるところまでは右下のまま。
    assert_eq!(at(884, 464), pt(900, 480));
    assert_eq!(at(885, 465), pt(769, 429));
}

/// 原点が負のモニターでも、そのモニターの中に収まる。
#[test]
fn label_stays_in_its_monitor() {
    let left = Rect::new(-800, -300, 800, 600);
    for y in (-300..300).step_by(7) {
        for x in (-800..0).step_by(7) {
            let p = label_position(pt(x, y), 120, 24, 16, left);
            let label = Rect::new(p.x, p.y, 120, 24);
            assert_eq!(label.intersect(&left), Some(label), "{x} {y}");
            assert!(!label.contains(pt(x, y)), "{x} {y}");
        }
    }
}

/// 反対側にも入らなければ中に寄せ、表示の方が大きければ左上をそろえる。
#[test]
fn label_in_a_tiny_monitor() {
    let tiny = Rect::new(10, 10, 110, 30);
    assert_eq!(label_position(pt(60, 20), 100, 20, 16, tiny), pt(10, 10));
    assert_eq!(label_position(pt(60, 20), 500, 200, 16, tiny), pt(10, 10));
}

/// 端の値でも panic しない。
#[test]
fn label_extreme_values_do_not_panic() {
    let values = [i32::MIN, -1, 0, 1, i32::MAX];
    for a in values {
        for b in values {
            for m in [
                MONITOR,
                Rect::default(),
                Rect::new(a, b, a, b),
                Rect::new(b, a, i32::MAX, i32::MIN),
            ] {
                let _ = label_position(pt(a, b), b, a, a, m);
                let _ = label_position(pt(b, a), a, a, b, m);
            }
        }
    }
}

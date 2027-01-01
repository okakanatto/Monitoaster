//! platform/target_window の単体試験。

use super::*;
use crate::platform::{Window, WindowClass, WindowSpec, create_window, play_other_app};
use windows::Win32::UI::WindowsAndMessaging::{
    WDA_EXCLUDEFROMCAPTURE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_NCCALCSIZE, WS_EX_LAYERED,
    WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP,
};

/// 試験用のウィンドウを作る。試験と関係のないウィンドウに隠れないように、常に手前に出す。
fn open(class: WindowClass, rect: Rect, more: WINDOW_EX_STYLE, style: WINDOW_STYLE) -> Window {
    let spec = WindowSpec {
        ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | more,
        style: WS_POPUP | style,
        x: rect.x,
        y: rect.y,
        width: rect.w,
        height: rect.h,
        ..Default::default()
    };
    let window = create_window(class, &spec, |_, _| None).expect("作成");
    window.show_no_activate();
    window
}

fn watch(window: &Window) -> TargetWindow {
    TargetWindow::new(window.hwnd()).expect("ある")
}

/// 隣に並んだウィンドウに範囲がかかっていても、隠れてはいない。上に重なったら、影の分だけ広げた
/// 矩形になる。
#[test]
fn neighbours_do_not_cover_but_overlaps_do() {
    let class = WindowClass::register("Monitoaster.Test.Target").expect("登録");
    let plain = WINDOW_EX_STYLE::default();
    let open = |rect, more| open(class, rect, more, WINDOW_STYLE::default());
    let target = open(Rect::new(200, 200, 300, 100), plain);
    let below = open(Rect::new(200, 300, 300, 100), plain);
    let watched = watch(&target);
    // 下の5画素が、隣のウィンドウにかかる。
    let region = Rect::new(250, 260, 100, 45);
    let margin = scale_for_dpi(COVER_SHADOW, dpi_near(region));
    let covers = || watched.covers(region);
    let hidden_by = |rect: Rect| vec![rect.inflate(margin).intersect(&region).expect("重なる")];
    assert_eq!(covers(), []);
    let over = open(Rect::new(240, 250, 40, 40), plain);
    assert_eq!(covers(), hidden_by(Rect::new(240, 250, 40, 40)));
    over.hide();
    assert_eq!(covers(), []);
    // 格子の点(260、282、304 の行)の間に入る、小さなものも見落とさない。
    let tip = open(Rect::new(300, 288, 20, 8), plain);
    assert_eq!(covers(), hidden_by(Rect::new(300, 288, 20, 8)));
    tip.hide();
    // 自分のバナーや枠は、素通しでも数える。画面いっぱいのエフェクトのオーバーレイは数えない。
    let low = Rect::new(262, 265, 60, 10);
    let banner = open(low, WS_EX_NOACTIVATE);
    assert_eq!(covers(), hidden_by(low));
    assert_eq!(own_covers(region), hidden_by(low));
    banner.hide();
    let through = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
    let label = open(low, through);
    let _ = label.set_layered_alpha(u8::MAX);
    assert_eq!(covers(), hidden_by(low));
    label.hide();
    let whole = Rect::new(0, 0, 1000, 700);
    let overlay = open(whole, through | WS_EX_NOREDIRECTIONBITMAP);
    let _ = overlay.set_layered_alpha(u8::MAX);
    assert_eq!(covers(), []);
    // ほかのアプリが出すような、クリックを素通しする画面いっぱいのウィンドウも数えない。
    let glass = open(whole, WS_EX_TRANSPARENT | WS_EX_LAYERED);
    let _ = glass.set_layered_alpha(u8::MAX);
    assert_eq!(covers(), []);
    assert_eq!(own_covers(region), []);
    for window in [target, below, over, tip, banner, label, overlay, glass] {
        window.destroy().expect("破棄");
    }
}

/// 取り込みに写らない自分のウィンドウは数えず、その下に別のウィンドウがあれば、それを数える。
#[test]
fn uncaptured_window_is_seen_through() {
    let class = WindowClass::register("Monitoaster.Test.Uncaptured").expect("登録");
    let plain = WINDOW_EX_STYLE::default();
    let open = |rect| open(class, rect, plain, WINDOW_STYLE::default());
    let target = open(Rect::new(700, 200, 300, 200));
    let watched = watch(&target);
    let region = Rect::new(710, 210, 200, 100);
    let under = open(Rect::new(720, 220, 40, 40));
    let main = open(Rect::new(690, 190, 320, 220));
    // 設定できない環境(Wine)では、写るので数える。
    let excluded = main.set_display_affinity(WDA_EXCLUDEFROMCAPTURE).is_ok();
    if excluded && is_own_and_uncaptured(main.hwnd()) {
        let margin = scale_for_dpi(COVER_SHADOW, dpi_near(region));
        let expected = Rect::new(720, 220, 40, 40).inflate(margin);
        assert_eq!(
            watched.covers(region),
            [expected.intersect(&region).expect("重なる")]
        );
        under.hide();
        assert_eq!(watched.covers(region), []);
    }
    for window in [target, under, main] {
        window.destroy().expect("破棄");
    }
}

/// もうないウィンドウは「閉じた」になる。
#[test]
fn missing_window_does_not_exist() {
    let mut target = TargetWindow {
        hwnd: HWND::default(),
        thread: 1,
        rect: Rect::default(),
    };
    assert!(!target.snapshot().exists);
}

/// 持ち主のスレッドだけが替わっても、同じウィンドウとして監視を続ける。位置か大きさも変わっていたら、ハンドルの
/// 値が使い回された別のウィンドウなので、「閉じた」になる。
#[test]
fn window_survives_a_change_of_owner() {
    let class = WindowClass::register("Monitoaster.Test.Owner").expect("登録");
    let place = Rect::new(1_000, 500, 200, 100);
    let window = open(class, place, WINDOW_EX_STYLE::default(), WS_POPUP);
    let mut target = watch(&window);
    let thread = target.thread;
    target.thread = thread + 1;
    assert!(target.snapshot().exists);
    assert_eq!(target.thread, thread, "覚え直す");
    // 持ち主が同じなら、動いてもよい。
    window.move_to(place.offset(10, 0)).expect("移動");
    assert!(target.snapshot().exists);
    assert_eq!(target.rect, place.offset(10, 0));
    target.thread = thread + 1;
    window.move_to(place).expect("移動");
    assert!(!target.snapshot().exists);
    target.thread = thread;
    window.destroy().expect("破棄");
    assert!(!target.snapshot().exists);
}

/// クリックで選ぶ範囲は、タイトルバーを除いた、見えている所すべて。タイトルバーのないウィンドウなら全体。
#[test]
fn title_is_left_out_of_the_choice() {
    let class = WindowClass::register("Monitoaster.Test.Choice").expect("登録");
    let open = |style, ex_style| {
        let spec = WindowSpec {
            ex_style,
            style,
            x: 600,
            y: 400,
            width: 400,
            height: 300,
            ..Default::default()
        };
        let window = create_window(class, &spec, |_, _| None).expect("作成");
        play_other_app(window);
        window.show_no_activate();
        window
    };
    let plain = WINDOW_EX_STYLE::default();
    let framed = open(WS_OVERLAPPEDWINDOW, plain);
    let bare = open(WS_POPUP, plain);
    let tool = open(WS_POPUP, WS_EX_TOOLWINDOW);
    let windows = app_windows();
    let find = |window: &Window| {
        let found = windows.iter().find(|(w, _)| w.hwnd == window.hwnd());
        found.map(|(_, choice)| *choice)
    };
    let choice = find(&framed).expect("選べる");
    let (visible, body) = (choice.visible, choice.body);
    assert_eq!(visible, visible_rect(framed.hwnd()));
    assert!((20..80).contains(&(body.y - visible.y)), "{choice:?}");
    assert_eq!((body.x, body.w), (visible.x, visible.w));
    assert_eq!(body.bottom(), visible.bottom());
    let whole = find(&bare).expect("選べる");
    assert_eq!(whole.body, whole.visible);
    assert_eq!(find(&tool), None);
    // 監視中に見るタイトルバーの高さも、同じ。自分で描くアプリなら、タブの列の分まで。
    let drawn = create_window(
        class,
        &WindowSpec {
            style: WS_OVERLAPPEDWINDOW,
            width: 400,
            height: 300,
            ..Default::default()
        },
        |_, message| (message.id() == WM_NCCALCSIZE).then_some(0),
    )
    .expect("作成");
    let title = |window: &Window| watch(window).snapshot().title;
    assert_eq!(title(&framed), body.y - visible.y);
    assert_eq!(title(&bare), 0);
    let dpi = dpi_near(window_rect(drawn.hwnd()));
    assert_eq!(title(&drawn), scale_for_dpi(OWN_TITLE, dpi));
    for window in [framed, bare, tool, drawn] {
        window.destroy().expect("破棄");
    }
}

/// 自分のウィンドウは、監視先の候補にしない。範囲の上に重なっていれば、その下にあるほかのアプリのものを選ぶ。
#[test]
fn own_windows_are_never_chosen() {
    let class = WindowClass::register("Monitoaster.Test.At").expect("登録");
    let place = Rect::new(1_200, 700, 200, 100);
    let open = || {
        let spec = WindowSpec {
            ex_style: WS_EX_TOPMOST,
            style: WS_POPUP,
            x: place.x,
            y: place.y,
            width: place.w,
            height: place.h,
            ..Default::default()
        };
        let window = create_window(class, &spec, |_, _| None).expect("作成");
        window.show_no_activate();
        window
    };
    let app = open();
    play_other_app(app);
    let own = open();
    let listed = app_windows();
    let is_listed = |window: Window| listed.iter().any(|(w, _)| w.hwnd == window.hwnd());
    assert!(is_listed(app) && !is_listed(own));
    let chosen = TargetWindow::at(place);
    assert_eq!(inspect::root_at(place.center()), Some(own.hwnd()));
    assert_eq!(chosen.map(|target| target.hwnd), Some(app.hwnd()));
    for window in [app, own] {
        window.destroy().expect("破棄");
    }
}

/// 前面かどうかと、そのウィンドウが出したポップアップが前面にあるかが分かる。
#[test]
fn front_window_is_known() {
    let class = WindowClass::register("Monitoaster.Test.Front").expect("登録");
    let plain = WINDOW_EX_STYLE::default();
    let window = open(class, Rect::new(900, 650, 200, 100), plain, WS_POPUP);
    let spec = WindowSpec {
        style: WS_POPUP,
        parent: Some(window),
        width: 100,
        height: 50,
        ..Default::default()
    };
    let popup = create_window(class, &spec, |_, _| None).expect("作成");
    popup.show_no_activate();
    // 前面にできるとは限らない(利用者がほかのアプリを使っているなど)ので、実際の前面と比べる。
    for target in [window, popup, window] {
        target.set_foreground();
        let front = foreground_window().map(|front| front.hwnd());
        let seen = watch(&window).snapshot();
        let expected = [window, popup].map(|w| front == Some(w.hwnd()));
        assert_eq!([seen.front, seen.popup], expected);
    }
    window.destroy().expect("破棄");
}

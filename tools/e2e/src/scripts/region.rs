//! 範囲の選択と、監視先のウィンドウが動いたときの追従。

use std::thread::sleep;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_DOWN, VK_ESCAPE, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, SW_SHOWNOACTIVATE};

use crate::app::{Config, Kind, Runner, SECOND, ms, open_job};
use crate::win::{self, ctrl_alt, wait_until};

/// 最小化・移動・大きさの変更・終了。どれも、手で再開しなくてよい。
pub fn pause(runner: &mut Runner) {
    let job = open_job();
    let region = job.text_region();
    let app = runner.start(
        "pause",
        &Config {
            region: Some(region),
            ..Default::default()
        },
    );
    job.activate();
    app.watch();

    job.show(SW_MINIMIZE);
    let paused = app.wait_state("一時停止中", 3 * SECOND);
    runner.check(
        "最小化で一時停止する",
        paused.is_some() && app.shows("最小化されています"),
        app.status(),
    );
    job.show(SW_SHOWNOACTIVATE);
    let resumed = app.wait_state("監視中", 4 * SECOND);
    runner.check("戻すと自動で再開する", resumed.is_some(), app.status());
    sleep(2 * SECOND);
    runner.check("戻しても通知しない", app.is_watching(), app.status());

    job.move_by(120, 30);
    let moved = wait_until(5 * SECOND, || {
        app.config().contains(&format!("\"x\": {}", region.0 + 120))
    });
    runner.check(
        "移動に範囲が追従する",
        moved.is_some(),
        app.config().replace('\n', " "),
    );
    sleep(2 * SECOND);
    runner.check("移動で通知しない", app.is_watching(), app.status());

    job.resize(420, 260);
    let paused = app.wait_state("一時停止中", 2 * SECOND);
    runner.check(
        "サイズの変更中は一時停止する",
        paused.is_some(),
        app.status(),
    );
    let resumed = app.wait_state("監視中", 4 * SECOND);
    runner.check(
        "サイズの変更が終わると自動で再開する",
        resumed.is_some(),
        app.status(),
    );
    sleep(2 * SECOND);
    runner.check("サイズの変更で通知しない", app.is_watching(), app.status());

    job.close();
    let closed = app.wait_shows("ウィンドウが閉じました", 3 * SECOND);
    let banner = app.wait_open(Kind::Banner, SECOND);
    runner.check(
        "監視先が閉じたら通知する",
        closed.is_some() && banner.is_some(),
        app.status(),
    );
    runner.shot("pause-closed");
    runner.check(
        "閉じたあとは、範囲を選び直してもらう",
        app.wait_shows("範囲を選択", SECOND).is_some() && !app.shows("もう一度監視"),
        app.status(),
    );
}

/// 範囲を選ぶと、すぐ監視が始まる。ウィンドウのクリックでも選べる。Esc で取り消せる。
pub fn pick(runner: &mut Runner) {
    let job = open_job();
    let (x, y, w, h) = job.text_region();
    let app = runner.start("pick", &Config::default());
    runner.check(
        "範囲がなければ、選ぶように案内する",
        app.shows("監視する範囲を選択してください"),
        app.status(),
    );
    runner.shot("pick-0-first");
    // 範囲がないうちに監視を始めようとすると、選択に入り直す。閉じた選択の取り消しが、開き直した
    // ほうを閉じてしまわない。
    app.push("範囲を選択");
    app.wait_open(Kind::Picker, 2 * SECOND);
    sleep(ms(700));
    ctrl_alt(b'W');
    sleep(SECOND);
    let reopened = app.has(Kind::Picker);
    runner.check("選択に入り直せる", reopened, app.status());
    win::press(&[], VK_ESCAPE);
    app.wait_gone(Kind::Picker, 2 * SECOND);
    sleep(ms(300));

    job.activate();
    ctrl_alt(b'R');
    let opened = app.wait_open(Kind::Picker, 2 * SECOND);
    runner.check(
        "ショートカットキーで選択に入る",
        opened.is_some(),
        format!("{:?}", app.windows()),
    );
    sleep(ms(300));
    win::mouse_to(x, y);
    sleep(ms(300));
    runner.shot("pick-1-open");
    win::press(&[], VK_ESCAPE);
    let closed = app.wait_gone(Kind::Picker, 2 * SECOND);
    runner.check("Esc で取り消す", closed.is_some(), app.status());
    sleep(ms(200));
    runner.check(
        "元のウィンドウに戻る",
        win::foreground() == job.hwnd(),
        win::class_name(win::foreground()),
    );

    ctrl_alt(b'R');
    app.wait_open(Kind::Picker, 2 * SECOND);
    sleep(ms(200));
    let out = runner.out.clone();
    let (sw, sh) = win::screen_size();
    win::drag((x, y), (x + w - 1, y + h - 1), || {
        win::capture(0, 0, sw, sh).save(&out.join("pick-2-drag.bmp"));
    });
    let watching = app.wait_state("監視中", 3 * SECOND);
    runner.check("選ぶとすぐ監視を始める", watching.is_some(), app.status());
    sleep(ms(400));
    runner.shot("pick-3-frame");
    let expected = format!("\"region\":{{\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h}}}");
    let saved = || app.config().split_whitespace().collect::<String>();
    let same = wait_until(3 * SECOND, || saved().contains(&expected));
    runner.check("選んだとおりの範囲になる", same.is_some(), saved());
    job.finish();
    let notified = app.wait_notified(4 * SECOND);
    runner.check(
        "選んだ範囲の変化を通知する",
        notified.is_some(),
        app.status(),
    );

    // ウィンドウのクリックで、タイトルバーを除いた全体を選ぶ。開いてすぐのクリックでは選ばない
    // (ボタンのダブルクリックの2回目が届くことがある)。
    job.restart();
    ctrl_alt(b'R');
    app.wait_open(Kind::Picker, 2 * SECOND);
    sleep(ms(100));
    win::click(x + w / 2, y + h / 2);
    sleep(ms(700));
    runner.check(
        "開いてすぐのクリックでは選ばない",
        app.has(Kind::Picker),
        app.status(),
    );
    win::click(x + w / 2, y + h / 2);
    let watching = app.wait_state("監視中", 3 * SECOND);
    let r = win::visible_rect(job.hwnd());
    let whole = || {
        let [x, y, w, h] = region_in(&saved())?;
        let sides = x == r.left && x + w == r.right && y + h == r.bottom;
        (sides && y > r.top && y < r.top + 60).then_some(())
    };
    let same = wait_until(3 * SECOND, || whole().is_some());
    runner.check(
        "ウィンドウのクリックで全体を選ぶ",
        watching.is_some() && same.is_some(),
        format!("{:?} {}", (r.left, r.top, r.right, r.bottom), saved()),
    );
    // タイトルバーの色が変わっただけでは、通知しない。
    for _ in 0..2 {
        let r = win::window_rect(app.main_window());
        win::click(r.left + 80, r.top + 12);
        sleep(ms(900));
        job.activate();
        sleep(ms(900));
    }
    runner.check(
        "ウィンドウを切り替えただけでは通知しない",
        app.state() == "監視中",
        app.status(),
    );
    drop(app);
    job.close();
}

/// 始めてすぐ監視先を隠しても、その間の変化を、再開したときに通知する。
pub fn hidden_at_once(runner: &mut Runner) {
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        ..Default::default()
    };
    let app = runner.start("hidden-at-once", &config);
    job.activate();
    ctrl_alt(b'W');
    app.wait_state("監視中", 2 * SECOND);
    sleep(ms(200));
    job.show(SW_MINIMIZE);
    let paused = app.wait_state("一時停止中", 3 * SECOND);
    job.finish();
    job.show(SW_SHOWNOACTIVATE);
    let notified = app.wait_notified(6 * SECOND);
    runner.check(
        "始めてすぐ最小化した間の変化も、戻したときに通知する",
        paused.is_some() && notified.is_some(),
        app.status(),
    );
    drop(app);
    job.close();
}

/// キーボードだけで、範囲を選び、通知を閉じる。
pub fn keyboard(runner: &mut Runner) {
    let job = open_job();
    let (x, y, w, h) = job.text_region();
    let config = Config {
        // エフェクトの間の Esc は別の仕組みなので、出さずに確かめる。
        effects: "",
        after_detect: "continue",
        repeat: true,
        ..Default::default()
    };
    let app = runner.start("keyboard", &config);
    let r = win::window_rect(app.main_window());
    win::click(r.left + 80, r.top + 12);
    let first = win::focused_text();
    win::press(&[], VK_TAB);
    let next = win::focused_text();
    win::press(&[VK_SHIFT], VK_TAB);
    let back = win::focused_text();
    runner.check(
        "Tab で次のボタンに進み、Shift+Tab で戻る",
        first == "範囲を選択" && next != first && back == first,
        format!("{first} → {next} → {back}"),
    );

    win::mouse_to(x, y);
    win::press(&[], VK_RETURN);
    let opened = app.wait_open(Kind::Picker, 2 * SECOND);
    sleep(ms(400));
    win::press(&[], VK_SPACE);
    // Shift を押している間は、1回で10画素ずつ動く。
    for _ in 0..=w / 10 {
        win::press(&[VK_SHIFT], VK_RIGHT);
    }
    for _ in 0..=h / 10 {
        win::press(&[VK_SHIFT], VK_DOWN);
    }
    win::press(&[], VK_RETURN);
    let watching = app.wait_state("監視中", 3 * SECOND);
    runner.check(
        "矢印キー、スペースキー、Enter キーで範囲を選ぶ",
        opened.is_some() && watching.is_some(),
        app.status(),
    );

    sleep(ms(700));
    job.finish();
    let notified = app.wait_notified(4 * SECOND);
    let banner = app.wait_open(Kind::Banner, SECOND);
    win::click(r.left + 80, r.top + 12);
    win::press(&[], VK_ESCAPE);
    let gone = app.wait_gone(Kind::Banner, 2 * SECOND);
    let watching = app.wait_state("監視中", 2 * SECOND);
    runner.check(
        "Esc で通知を閉じて、監視に戻る",
        notified.is_some() && banner.is_some() && gone.is_some() && watching.is_some(),
        app.status(),
    );
    drop(app);
    job.close();
}

/// 追従した先の範囲が画面の外に出たら一時停止し、戻したら続ける。
pub fn offscreen(runner: &mut Runner) {
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        ..Default::default()
    };
    let app = runner.start("offscreen", &config);
    app.watch();
    job.move_by(-300, 0);
    let paused = app.wait_shows("画面の外に出ました", 5 * SECOND);
    runner.check(
        "画面の外に出たら一時停止する",
        paused.is_some(),
        app.status(),
    );
    runner.check(
        "ウィンドウのいなくなった所を、枠で囲まない",
        !app.has(Kind::Popup),
        format!("{} 枚", app.visible(Kind::Popup).len()),
    );
    sleep(SECOND);
    job.move_by(300, 0);
    let resumed = app.wait_state("監視中", 5 * SECOND);
    runner.check("画面の中に戻すと再開する", resumed.is_some(), app.status());
    sleep(SECOND);
    job.finish();
    let notified = app.wait_notified(4 * SECOND);
    runner.check(
        "戻したあとの変化を通知する",
        notified.is_some(),
        app.status(),
    );

    // 外に出たまま止めても、範囲は失わない。始めると、戻るのを待ち、戻したら続ける。
    job.restart();
    app.watch();
    job.move_by(-300, 0);
    app.wait_shows("画面の外に出ました", 5 * SECOND);
    app.push("監視を停止");
    sleep(SECOND);
    runner.shot("offscreen-stopped");
    app.push("監視を開始");
    let waits = app.wait_shows("画面の外に出ました", 5 * SECOND);
    job.move_by(300, 0);
    let resumed = app.wait_state("監視中", 5 * SECOND);
    runner.check(
        "外に出たまま止めても、また始められる",
        waits.is_some() && resumed.is_some(),
        format!("{waits:?} {}", app.status()),
    );
    sleep(SECOND);
    job.finish();
    let notified = app.wait_notified(4 * SECOND);
    runner.check("同じ所を監視している", notified.is_some(), app.status());
    drop(app);
    job.close();
}

/// 「画面の同じ位置を監視する」: 監視先のウィンドウを追わない。
pub fn fixed_place(runner: &mut Runner) {
    let job = open_job();
    let region = job.text_region();
    let config = Config {
        region: Some(region),
        fixed_place: true,
        ..Default::default()
    };
    let app = runner.start("fixed", &config);
    app.watch();
    job.move_by(200, -60);
    let notified = app.wait_notified(4 * SECOND);
    runner.check(
        "ウィンドウが動いても、同じ位置を監視する",
        notified.is_some() && app.config().contains(&format!("\"x\": {},", region.0)),
        app.status(),
    );
    drop(app);
    job.close();

    // 追っている間に画面の外へ出てから「画面の同じ位置」に変えたら、画面の中にあったときの位置で続ける。
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        ..Default::default()
    };
    let app = runner.start("fixed-off", &config);
    app.watch();
    job.move_by(-300, 0);
    let paused = app.wait_shows("画面の外に出ました", 5 * SECOND);
    app.open_tab("監視");
    app.push("画面の同じ位置を監視する");
    let resumed = app.wait_state("監視中", 5 * SECOND);
    runner.check(
        "外にいる間に同じ位置の監視へ変えたら、元の位置で続ける",
        paused.is_some() && resumed.is_some(),
        app.status(),
    );
    drop(app);
    job.close();
}

/// 空白を除いた設定ファイルの中の、範囲(x、y、幅、高さ)。
fn region_in(config: &str) -> Option<[i32; 4]> {
    let (_, rest) = config.split_once("\"region\":{")?;
    let (numbers, _) = rest.split_once('}')?;
    let values = numbers
        .split(',')
        .map(|n| n.split(':').nth(1)?.parse().ok());
    values.collect::<Option<Vec<i32>>>()?.try_into().ok()
}

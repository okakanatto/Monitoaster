//! 通知する条件。監視中の変更と、条件ごとの動き。

use std::thread::sleep;

use windows::Win32::UI::Input::KeyboardAndMouse::VK_RIGHT;

use crate::app::{Config, Runner, SECOND, ms, open_job};
use crate::win::{self, wait_until};

/// 監視中に条件を変えると、その条件で続ける。スライダーを動かしても、途中の値で通知しない。
pub fn change(runner: &mut Runner) {
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        hold_sec: 2.0,
        ..Default::default()
    };
    let app = runner.start("change", &config);
    app.watch();
    app.open_tab("監視");
    app.push("動きが止まったとき");
    let changed = app.wait_shows("動きが止まると通知します", 2 * SECOND);
    sleep(3 * SECOND);
    runner.check(
        "監視中に条件を変えて続ける",
        changed.is_some() && app.is_watching(),
        app.status(),
    );
    app.push("画面が変化したとき");
    app.wait_shows("画面が変化すると通知します", 2 * SECOND);
    let slider = win::visible_children(app.main_window())
        .into_iter()
        .find(|part| part.class.contains("trackbar"))
        .expect("感度のスライダー");
    win::post_key(slider.hwnd, VK_RIGHT);
    let saved = wait_until(3 * SECOND, || app.config().contains("\"sensitivity\": 4"));
    runner.check(
        "スライダーで感度を変える",
        saved.is_some() && app.is_watching(),
        app.status(),
    );
    // 条件を変えると、次のコマで基準を取り直す。それが済んでから変える。
    sleep(ms(700));
    job.finish();
    let notified = app.wait_notified(5 * SECOND);
    runner.check("変えたあとも通知する", notified.is_some(), app.status());
    app.push("感度を下げて再開");
    let again = app.wait_state("監視中", 2 * SECOND);
    let saved = wait_until(3 * SECOND, || app.config().contains("\"sensitivity\": 3"));
    runner.check(
        "感度を下げて再開する",
        again.is_some() && saved.is_some(),
        app.status(),
    );
    drop(app);
    job.close();
}

/// 変化のほかの、3つの条件。
pub fn triggers(runner: &mut Runner) {
    let job = open_job();
    let region = Some(job.text_region());
    let start = |runner: &mut Runner, name: &str, trigger| {
        let config = Config {
            region,
            trigger,
            effects: "\"confetti\"",
            ..Default::default()
        };
        let app = runner.start(name, &config);
        app.watch();
        app
    };

    let app = start(runner, "still", "still");
    sleep(2 * SECOND);
    runner.check(
        "最初から止まっていれば通知しない",
        app.is_watching() && app.shows("動き始めるのを待っています"),
        app.status(),
    );
    for i in 0..12 {
        job.progress(i);
        sleep(ms(250));
    }
    runner.check("動いている間は通知しない", app.is_watching(), app.status());
    let notified = app.wait_shows("動きが止まりました", 4 * SECOND);
    runner.check("動きが止まったら通知する", notified.is_some(), app.status());
    drop(app);

    job.restart();
    let app = start(runner, "color-in", "color_in");
    sleep(ms(1_500));
    job.finish();
    let notified = app.wait_shows("色が表示されました", 4 * SECOND);
    runner.check("色が表示されたら通知する", notified.is_some(), app.status());
    drop(app);

    job.restart();
    let app = start(runner, "color-out", "color_out");
    sleep(2 * SECOND);
    runner.check(
        "表示されるまでは通知しない",
        app.is_watching() && app.shows("表示されるのを待っています"),
        app.status(),
    );
    job.finish();
    sleep(ms(1_500));
    job.restart();
    let notified = app.wait_shows("色が消えました", 4 * SECOND);
    runner.check("色が消えたら通知する", notified.is_some(), app.status());
    drop(app);
    job.close();
}

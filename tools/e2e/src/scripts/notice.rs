//! 通知。気付いてからバナーを閉じるまでと、そのあとの監視。

use std::fs;
use std::thread::sleep;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_A, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, SW_RESTORE};

use crate::app::{Config, Kind, Runner, SECOND, ms, open_job};
use crate::job;
use crate::win::{self, ctrl_alt, wait_until};

/// 変化したら通知する。エフェクトの間も下のアプリを操作できる。
pub fn detect(runner: &mut Runner) {
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        ..Default::default()
    };
    let app = runner.start("detect", &config);
    job.activate();
    ctrl_alt(b'W');
    let watching = app.wait_state("監視中", 2 * SECOND);
    runner.check(
        "ショートカットキーで監視を始める",
        watching.is_some(),
        app.status(),
    );
    sleep(ms(300));
    runner.shot("detect-1-watching");
    sleep(ms(2_200));
    runner.check("変化がなければ通知しない", app.is_watching(), app.status());

    job.finish();
    // ふだんは 0.6 秒以内。PC が混んで1回の確認が長引くと、次の確認まで1秒空ける。
    let happening = app.wait_shows("変化しています", 2 * SECOND);
    runner.check(
        "変化に気付いたことをすぐ見せる",
        happening.is_some(),
        format!("{happening:?}"),
    );
    runner.shot("detect-2-happening");
    let notified = app.wait_notified(4 * SECOND);
    let total = happening.unwrap_or_default() + notified.unwrap_or_default();
    // 1秒続いたら通知する。気付くまでと画面に出るまでの分を足しても、ふだんは 1.5 秒以内。
    runner.check(
        "変化が続いたら通知する",
        notified.is_some() && total < ms(2_700),
        format!("{total:?} {}", app.status()),
    );
    let banner = app.wait_open(Kind::Banner, SECOND);
    runner.check("バナーを出す", banner.is_some(), format!("{banner:?}"));
    if runner.composition {
        let overlay = app.wait_open(Kind::Overlay, 3 * SECOND);
        let detail = format!("{overlay:?} {}", app.status());
        runner.check("エフェクトを出す", overlay.is_some(), detail);
    }
    sleep(ms(1_000));
    runner.shot("detect-3-notified");
    let front = win::foreground();
    runner.check(
        "前面のウィンドウを変えない",
        front == job.hwnd(),
        win::class_name(front),
    );

    let before = job::input_counts();
    let (x, y, ..) = job.text_region();
    win::click(x - 40, y - 20);
    win::press(&[], VK_A);
    let after = job::input_counts();
    let through = after.0 > before.0 && after.1 > before.1;
    runner.check(
        "エフェクトの間も下のアプリを操作できる",
        through,
        format!("{before:?} → {after:?}"),
    );

    // Esc で消す(エフェクトの間だけ)。
    job.restart();
    app.watch();
    job.finish();
    app.wait_notified(4 * SECOND);
    if runner.composition {
        sleep(ms(600));
        win::press(&[], VK_ESCAPE);
        let gone = wait_until(2 * SECOND, || {
            !app.has(Kind::Banner) && !app.has(Kind::Overlay)
        });
        runner.check("Esc で消す", gone.is_some(), app.status());
    }
    let files: Vec<String> = fs::read_dir(&app.dir)
        .unwrap()
        .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|f| !f.ends_with(".manifest"))
        .collect();
    let only = files
        .iter()
        .all(|f| f == "Monitoaster.exe" || f == "monitoaster.json");
    runner.check(
        "設定ファイルのほかに何も作らない",
        only,
        format!("{files:?}"),
    );
    drop(app);
    job.close();
}

/// バナーのボタンと、「通知をテスト」。
pub fn banner(runner: &mut Runner) {
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        ..Default::default()
    };
    let app = runner.start("banner", &config);
    app.push("通知をテスト");
    let shown = app.wait_open(Kind::Banner, SECOND);
    sleep(ms(400));
    runner.shot("banner-1-test");
    runner.check(
        "テストのバナーを出す",
        shown.is_some() && app.state().is_empty(),
        app.status(),
    );
    job.activate();
    let click = |banner: HWND, button: Button| {
        // 右下に2つ並ぶ。右端が「閉じる」、その左が「もう一度監視」。
        let r = win::window_rect(banner);
        let scale = win::scale();
        let from_right = match button {
            Button::Close => 64.0,
            Button::Again => 200.0,
        };
        win::click(
            r.right - (from_right * scale) as i32,
            r.bottom - (34.0 * scale) as i32,
        );
    };
    if let Some(banner) = app.visible(Kind::Banner).first() {
        click(*banner, Button::Close);
    }
    let gone = app.wait_gone(Kind::Banner, 2 * SECOND);
    runner.check("「閉じる」で閉じる", gone.is_some(), format!("{gone:?}"));

    app.watch();
    job.finish();
    app.wait_notified(4 * SECOND);
    sleep(ms(600));
    runner.shot("banner-2-notified");
    if let Some(banner) = app.visible(Kind::Banner).first() {
        click(*banner, Button::Again);
    }
    // バナーを閉じてすぐの変化は、バナーが消えていくところのことがあるので、基準に含める。
    sleep(ms(100));
    job.progress(0);
    let again = app.wait_state("監視中", 2 * SECOND);
    runner.check("「もう一度監視」で始める", again.is_some(), app.status());
    let gone = app.wait_gone(Kind::Banner, SECOND);
    runner.check(
        "始めるとバナーを閉じる",
        gone.is_some(),
        format!("{gone:?}"),
    );
    runner.check(
        "バナーは前面を奪わない",
        win::foreground() == job.hwnd(),
        win::class_name(win::foreground()),
    );
    sleep(3 * SECOND);
    runner.check(
        "バナーを閉じてすぐの変化では通知しない",
        app.is_watching(),
        app.status(),
    );
    // 本体のクリックで、ウィンドウを開く。
    job.restart();
    app.wait_notified(4 * SECOND);
    win::show(app.main_window(), SW_MINIMIZE);
    sleep(ms(600));
    if let Some(banner) = app.visible(Kind::Banner).first() {
        let r = win::window_rect(*banner);
        win::click(r.left + 40, r.top + 24);
    }
    let main = app.main_window();
    let opened = wait_until(2 * SECOND, || win::foreground() == main);
    runner.check(
        "バナーのクリックでウィンドウを開く",
        opened.is_some(),
        win::class_name(win::foreground()),
    );
    drop(app);
    job.close();
}

/// エフェクトを描けない環境では、音とバナーがオフでも、バナーを出す。描ける環境では出さない。
pub fn stand_in(runner: &mut Runner) {
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        sound: false,
        banner: false,
        ..Default::default()
    };
    let app = runner.start("stand-in", &config);
    app.push("通知をテスト");
    sleep(SECOND);
    runner.check(
        "オフなら、テストではバナーを出さない",
        !app.has(Kind::Banner),
        app.status(),
    );
    app.watch();
    job.finish();
    app.wait_notified(4 * SECOND);
    let banner = app.wait_open(Kind::Banner, SECOND);
    runner.check(
        "エフェクトを出せなければ、オフでもバナーを出す",
        banner.is_some() != runner.composition,
        app.status(),
    );
    runner.shot("stand-in");
    drop(app);
    job.close();
}

/// 最小化していても通知する。監視中の選び直しは、そのまま続ける。
pub fn minimized(runner: &mut Runner) {
    let job = open_job();
    let (x, y, w, h) = job.text_region();
    let config = Config {
        region: Some((x, y, w, h)),
        effects: "",
        ..Default::default()
    };
    let app = runner.start("seen", &config);
    let main = app.main_window();
    app.watch();
    win::show(main, SW_MINIMIZE);
    sleep(ms(500));
    job.finish();
    let banner = app.wait_open(Kind::Banner, 4 * SECOND);
    runner.check(
        "最小化していても通知する",
        banner.is_some(),
        format!("{banner:?}"),
    );
    sleep(ms(500));
    win::show(main, SW_RESTORE);
    sleep(ms(800));
    runner.shot("seen-restored");
    runner.check(
        "戻すと、何が起きたかが残っている",
        app.is_notified() && app.shows("に通知し"),
        app.status(),
    );

    job.restart();
    app.watch();
    app.push("範囲を変更");
    app.wait_open(Kind::Picker, 2 * SECOND);
    sleep(ms(400));
    win::drag((x + 10, y + 4), (x + w - 11, y + h - 5), || {});
    let watching = app.wait_state("監視中", 3 * SECOND);
    runner.check(
        "監視中に選び直すと、そのまま続ける",
        watching.is_some(),
        app.status(),
    );

    // 停止中に選んでも、必ず始まる。
    app.push("監視を停止");
    app.wait_state("", 2 * SECOND);
    app.push("範囲を変更");
    app.wait_open(Kind::Picker, 2 * SECOND);
    sleep(ms(400));
    win::drag((x, y), (x + w - 1, y + h - 1), || {});
    let watching = app.wait_state("監視中", 3 * SECOND);
    let back = wait_until(2 * SECOND, || win::foreground() == main);
    runner.check(
        "停止中に選んでも監視を始め、ウィンドウが戻る",
        watching.is_some() && back.is_some(),
        format!("{} {}", win::class_name(win::foreground()), app.status()),
    );
    drop(app);
    job.close();
}

/// 「監視を続ける」では、通知したあと基準を取り直して続け、自分のエフェクトを通知しない
pub fn keep_watching(runner: &mut Runner) {
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        after_detect: "continue",
        // 範囲に重なりやすいエフェクトを、取り込みに写る設定で出す。
        effects: if runner.composition { "\"flash\"" } else { "" },
        ..Default::default()
    };
    let app = runner.start("continue", &config);
    app.watch();
    job.finish();
    let notified = app.wait_notified(4 * SECOND);
    runner.check("通知する(1回目)", notified.is_some(), app.status());
    let again = app.wait_state("監視中", 12 * SECOND);
    runner.check(
        "エフェクトのあと監視に戻る",
        again.is_some(),
        format!("{again:?} {}", app.status()),
    );
    sleep(3 * SECOND);
    runner.check(
        "自分のエフェクトを通知しない",
        app.is_watching() && app.shows("1回目"),
        app.status(),
    );
    job.restart();
    // 回数は、エフェクトが終わって監視に戻ると出る。
    let notified = app.wait_shows("2回目", 16 * SECOND);
    runner.check("通知する(2回目)", notified.is_some(), app.status());
    sleep(ms(500));
    runner.shot("continue-second");
    drop(app);

    // 30秒ごとの繰り返しもオンなら、バナーを閉じるまで監視に戻らない。その間に止める。
    let config = Config {
        repeat: true,
        effects: "",
        ..config
    };
    let app = runner.start("continue-repeat", &config);
    app.watch();
    job.finish();
    let resting = app.wait_shows("バナーを閉じると、監視を再開します", 4 * SECOND);
    runner.check("監視を休むことを書く", resting.is_some(), app.status());
    app.push("監視を停止");
    let stopped = app.wait_shows("停止中", 2 * SECOND);
    runner.check("通知の直後に停止する", stopped.is_some(), app.status());
    // 隠してから出しても、今の範囲の絵がある。
    let main = app.main_window();
    win::show(main, SW_MINIMIZE);
    sleep(ms(300));
    win::show(main, SW_RESTORE);
    sleep(SECOND);
    let picture = || {
        let r = win::visible_rect(main);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        win::capture(r.left, r.top + h / 8, w, h / 3)
    };
    let after_notice = picture();
    app.watch();
    app.push("監視を停止");
    app.wait_shows("停止中", 2 * SECOND);
    sleep(SECOND);
    let usual = picture();
    usual.save(&runner.out.join("continue-stopped.bmp"));
    let difference = after_notice.difference(&usual);
    runner.check(
        "停止中は、今の範囲の絵だけを見せる",
        difference < 0.001,
        format!("違い {difference}"),
    );
    drop(app);
    job.close();
}

/// バナーのボタン。
#[derive(Clone, Copy)]
enum Button {
    Close,
    Again,
}

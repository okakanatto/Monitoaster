//! 監視先に、ほかのウィンドウや自分のウィンドウが重なったとき。

use std::thread::sleep;

use crate::app::{Config, Kind, Runner, SECOND, ms, open_job};
use crate::job::Job;
use crate::win;

/// すべて隠れている間は一時停止し、見えたら続ける。
pub fn cover(runner: &mut Runner) {
    let job = open_job();
    let region = job.text_region();
    let app = runner.start(
        "cover",
        &Config {
            region: Some(region),
            ..Default::default()
        },
    );
    app.watch();
    let cover = Job::open("別の作業", region.0 - 60, region.1 - 60, 300, 200);
    let covered = app.wait_shows("ほかのウィンドウに隠れています", 3 * SECOND);
    runner.check("隠れると一時停止する", covered.is_some(), app.status());
    sleep(ms(500));
    runner.shot("cover-paused");
    sleep(2 * SECOND);
    runner.check(
        "隠したウィンドウを変化とみなさない",
        app.state() == "一時停止中",
        app.status(),
    );
    job.finish();
    cover.close();
    let notified = app.wait_notified(4 * SECOND);
    runner.check("見えたら変化を通知する", notified.is_some(), app.status());
    drop(app);
    job.close();
}

/// 一部だけ隠れているなら、見えている所で続ける。
pub fn partial(runner: &mut Runner) {
    let job = open_job();
    let (x, y, w, h) = job.text_region();
    let app = runner.start(
        "partial",
        &Config {
            region: Some((x - 60, y - 30, w + 120, h + 60)),
            ..Default::default()
        },
    );
    app.watch();
    // 左の端だけに重ねる。
    let cover = Job::open("別の作業", x - 260, y - 120, 220, 300);
    let noticed = app.wait_shows("一部が隠れています", 3 * SECOND);
    sleep(2 * SECOND);
    runner.check(
        "一部が隠れても監視を続ける",
        noticed.is_some() && app.is_watching(),
        app.status(),
    );
    runner.shot("partial-hidden");
    cover.close();
    sleep(2 * SECOND);
    runner.check(
        "見えるようになっても通知しない",
        app.is_watching(),
        app.status(),
    );
    let cover = Job::open("別の作業", x - 260, y - 120, 220, 300);
    app.wait_shows("一部が隠れています", 3 * SECOND);
    job.finish();
    let notified = app.wait_notified(4 * SECOND);
    runner.check(
        "見えている所の変化を通知する",
        notified.is_some(),
        app.status(),
    );
    drop(app);
    cover.close();
    job.close();
}

/// 自分のウィンドウが範囲に重なっても、監視は止まらない。
pub fn own_window(runner: &mut Runner) {
    let job = open_job();
    let (x, y, w, h) = job.text_region();
    let app = runner.start(
        "own-window",
        &Config {
            region: Some((x - 60, y - 30, w + 120, h + 60)),
            ..Default::default()
        },
    );
    app.watch();
    // 右の端だけに重ねる。Wine では取り込みから除けないので、全体には重ねない。
    win::move_to(app.main_window(), x + w - 10, y - 200);
    sleep(3 * SECOND);
    runner.check(
        "自分のウィンドウが重なっても続ける",
        app.is_watching(),
        app.status(),
    );
    runner.shot("own-window");
    job.finish();
    let notified = app.wait_notified(4 * SECOND);
    runner.check(
        "重なったまま変化を通知する",
        notified.is_some(),
        app.status(),
    );
    drop(app);
    job.close();
}

/// 隣に並べたウィンドウは、重なりではない。見えないサイズ変更の枠が重なっていても同じ。
pub fn neighbor(runner: &mut Runner) {
    let job = open_job();
    let edge = win::visible_rect(job.hwnd()).right;
    let (_, y, w, h) = job.text_region();
    let config = Config {
        region: Some((edge - w, y, w, h)),
        ..Default::default()
    };
    let app = runner.start("neighbor", &config);
    let neighbor = Job::open("隣の作業", edge, y - 80, 360, 220);
    let gap = win::visible_rect(neighbor.hwnd()).left - edge;
    neighbor.move_by(-gap, 0);
    neighbor.activate();
    app.watch();
    sleep(2 * SECOND);
    runner.check(
        "ぴったり並べた隣を重なりとみなさない",
        app.is_watching() && !app.shows("隠れています"),
        app.status(),
    );
    job.finish();
    let notified = app.wait_notified(4 * SECOND);
    runner.check("隣で作業中に通知する", notified.is_some(), app.status());
    drop(app);
    neighbor.close();
    job.close();
}

/// ダイアログを出して無効になっているウィンドウも、監視先や重なりとして扱う。
pub fn disabled(runner: &mut Runner) {
    let behind = Job::open("後ろの作業", 20, win::screen_size().1 - 420, 460, 340);
    let job = open_job();
    let region = job.text_region();
    let config = Config {
        region: Some(region),
        ..Default::default()
    };
    let app = runner.start("disabled", &config);
    job.enable(false);
    app.watch();
    sleep(SECOND);
    job.enable(true);
    sleep(ms(1_500));
    runner.check(
        "無効だったウィンドウを監視し続ける",
        app.is_watching(),
        app.status(),
    );

    let cover = Job::open("別の作業", region.0 - 60, region.1 - 60, 300, 200);
    let covered = app.wait_state("一時停止中", 3 * SECOND);
    cover.enable(false);
    sleep(3 * SECOND);
    runner.check(
        "隠したウィンドウが無効になっても一時停止のまま",
        covered.is_some() && app.state() == "一時停止中",
        app.status(),
    );
    job.finish();
    cover.close();
    let notified = app.wait_notified(4 * SECOND);
    runner.check(
        "元の監視先の変化を通知する",
        notified.is_some(),
        app.status(),
    );
    drop(app);
    job.close();
    behind.close();
}

/// 続けて監視しているとき、自分のバナーが範囲の上に出入りしたことは通知しない。
pub fn own_banner(runner: &mut Runner) {
    let (sw, sh) = win::screen_size();
    // バナーより小さい範囲(すべて隠れる)と、大きい範囲(一部が隠れる)。
    for (name, region) in [
        ("own-banner", (sw / 2 - 80, 50, 160, 48)),
        ("wide-banner", (sw / 2 - 400, 30, 800, 320)),
    ] {
        let job = Job::open("ジョブ", sw / 2 - 450, -5, 900, 400);
        let config = Config {
            region: Some(region),
            after_detect: "continue",
            effects: "",
            ..Default::default()
        };
        let app = runner.start(name, &config);
        app.park_main_window(sh - 500);
        app.watch();
        job.finish();
        let notified = app.wait_notified(5 * SECOND);
        runner.check(
            &format!("{name}: 通知する"),
            notified.is_some(),
            app.status(),
        );
        // バナーは、操作があってから7秒で消える。消えたあとまで見る。
        sleep(ms(700));
        job.activate();
        let gone = app.wait_gone(Kind::Banner, 10 * SECOND);
        sleep(3 * SECOND);
        runner.check(
            &format!("{name}: 自分のバナーを通知しない"),
            gone.is_some() && app.is_watching() && app.shows("(1回目)"),
            app.status(),
        );
        drop(app);
        job.close();
    }
}

//! メインウィンドウと、アプリの起動・終了・使う資源。

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread::sleep;

use windows::Win32::UI::WindowsAndMessaging::SW_MINIMIZE;

use crate::app::{Config, Kind, Runner, SECOND, ms, open_job};
use crate::win::{self, wait_until};

/// メインウィンドウの見た目。停止中、監視中、設定のタブを写す。
pub fn appearance(runner: &mut Runner) {
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        ..Default::default()
    };
    let app = runner.start("window", &config);
    runner.check(
        "起動すると停止中で開く",
        app.state().is_empty() && app.shows("停止中") && app.shows("監視を開始"),
        app.status(),
    );
    let count = app.windows().iter().filter(|w| w.visible).count();
    runner.check("ほかに何も出さない", count == 1, format!("{count} 枚"));
    sleep(ms(800));
    runner.shot("window-0-stopped");
    let narrow = win::window_rect(app.main_window());
    for (i, tab) in ["監視", "エフェクト", "通知", "履歴", "全般"]
        .iter()
        .enumerate()
    {
        app.open_tab(tab);
        runner.shot(&format!("window-{}", i + 1));
    }
    let wide = win::window_rect(app.main_window());
    app.push("設定");
    sleep(ms(300));
    let back = win::window_rect(app.main_window());
    let width = |r: windows::Win32::Foundation::RECT| r.right - r.left;
    runner.check(
        "設定を開くと広がり、閉じると元に戻る",
        width(wide) > width(narrow) + 200 && width(back) == width(narrow),
        format!("{} {} {}", width(narrow), width(wide), width(back)),
    );
    app.push("監視を開始");
    let watching = app.wait_state("監視中", 2 * SECOND);
    runner.check("ボタンで監視を始める", watching.is_some(), app.status());
    sleep(ms(1_500));
    runner.check("監視した時間が進む", app.shows("監視中 0:01"), app.status());
    runner.shot("window-6-watching");
    app.push("監視を停止");
    let stopped = app.wait_state("", 2 * SECOND);
    runner.check("ボタンで監視を止める", stopped.is_some(), app.status());
    drop(app);
    job.close();
}

/// 停止中の絵は、ほかのアプリから戻ると今の画面に替わる。クリックすると、今の画面の色を選べる。
pub fn stopped_image(runner: &mut Runner) {
    let job = open_job();
    job.finish(); // 緑。設定の色も、はじめはこの緑。
    let config = Config {
        region: Some(job.text_region()),
        trigger: "color_in",
        ..Default::default()
    };
    let app = runner.start("stopped-image", &config);
    app.open_tab("監視");
    sleep(SECOND);
    job.restart(); // 白
    job.activate();
    // 絵は、メインウィンドウの上の端に、幅いっぱいに出る。文字のない、左の端の近くを押す。
    let window = win::window_rect(app.main_window());
    let px = |value: f64| (value * win::scale()) as i32;
    let at = (window.left + px(40.0), window.top + px(110.0));
    let has_color = |color: &str| app.config().contains(&format!("\"color\": \"{color}\""));
    // 初めのクリックは、ウィンドウを前に出すだけ。
    win::click(at.0, at.1);
    sleep(SECOND);
    runner.shot("stopped-image");
    runner.check(
        "前に出すだけのクリックでは、色を選ばない",
        has_color("#22aa44"),
        app.status(),
    );
    win::click(at.0, at.1);
    let picked = wait_until(3 * SECOND, || has_color("#ffffff"));
    runner.check(
        "停止中の絵から、今の画面の色を選べる",
        picked.is_some(),
        app.status(),
    );
    drop(app);
    job.close();
}

/// 保存できない場所なら、起動したときに分かる。使うことはできる。
pub fn readonly(runner: &mut Runner) {
    let set = |dir: &Path, on: bool| {
        let file = dir.join("monitoaster.json");
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(on);
        fs::set_permissions(&file, permissions).unwrap();
    };
    let app = runner.start_prepared("readonly", &Config::default(), |dir| set(dir, true));
    runner.check(
        "保存できないことを、起動したときに示す",
        app.shows("設定を保存できません"),
        app.status(),
    );
    // 変えて元に戻すと、書かなくて済む。それを「保存できた」と取り違えない。
    app.open_tab("全般");
    for _ in 0..2 {
        app.push("監視中は範囲に枠を表示する");
        sleep(SECOND);
    }
    runner.check(
        "設定を変えて元に戻しても、保存できないことを示し続ける",
        app.shows("設定を保存できません"),
        app.status(),
    );
    runner.shot("readonly");
    let dir = app.dir.clone();
    drop(app);
    set(&dir, false);
}

/// exe の隣に置かれた偽の DLL を読み込まない。読み込めば、壊れた DLL なので起動できない。
pub fn planted_dll(runner: &mut Runner) {
    if !runner.composition {
        // Wine は、この守り(DependentLoadFlags)を見ない。
        return;
    }
    let names = [
        "d2d1",
        "d3d11",
        "dcomp",
        "dwmapi",
        "dwrite",
        "dxgi",
        "winmm",
        "wtsapi32",
        "version",
        "uxtheme",
        "cryptbase",
        "textshaping",
        "profapi",
    ];
    let app = runner.start_prepared("planted", &Config::default(), |dir| {
        for name in names {
            fs::write(dir.join(format!("{name}.dll")), "偽の DLL").unwrap();
        }
    });
    runner.check(
        "隣に偽の DLL があっても起動する",
        app.shows("監視する範囲を選択してください"),
        app.status(),
    );
}

/// 既定では、閉じると終わる。「閉じても監視を続ける」なら隠れるだけで、もう一度起動すると出る。
pub fn closing(runner: &mut Runner) {
    let mut app = runner.start("closing", &Config::default());
    win::close(app.main_window());
    let ended = wait_until(5 * SECOND, || app.child.try_wait().unwrap().is_some());
    runner.check("閉じると終わる", ended.is_some(), format!("{ended:?}"));
    drop(app);

    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        keep_running: true,
        ..Default::default()
    };
    let mut app = runner.start("keep-running", &config);
    app.watch();
    win::close(app.main_window());
    let hidden = app.wait_gone(Kind::Main, 2 * SECOND);
    sleep(SECOND);
    runner.check(
        "設定すれば、閉じても続ける",
        hidden.is_some() && app.child.try_wait().unwrap().is_none() && app.is_watching(),
        app.state(),
    );
    let mut second = Command::new(&app.exe).spawn().unwrap();
    let ended = wait_until(5 * SECOND, || second.try_wait().unwrap().is_some());
    runner.check("2つ目はすぐ終わる", ended.is_some(), format!("{ended:?}"));
    let shown = app.wait_open(Kind::Main, 2 * SECOND);
    runner.check(
        "動いている方のウィンドウを出す",
        shown.is_some() && app.is_watching(),
        app.status(),
    );
    if ended.is_none() {
        let _ = second.kill();
    }
    let reply = win::announce_version(usize::MAX);
    let ended = wait_until(5 * SECOND, || app.child.try_wait().unwrap().is_some());
    runner.check(
        "新しい版が起動されたら、終わって譲る",
        ended.is_some() && reply == 2,
        format!("{ended:?} {reply}"),
    );
    drop(app);
    job.close();
}

fn mib(bytes: usize) -> f64 {
    bytes as f64 / 1048576.0
}

/// 停止中と監視中の、メモリと CPU。ウィンドウは見えたまま。
pub fn idle(runner: &mut Runner) {
    let job = open_job();
    let (x, y, ..) = job.text_region();
    let config = Config {
        region: Some((x - 60, y - 40, 280, 120)),
        ..Default::default()
    };
    let app = runner.start("idle", &config);
    // ほかの仕事と相乗りの仮想マシンでは、CPU の値が一時的に倍ほどになる。上限を超えたら測り直し、3回続けて超えたときだけ
    // 不合格にする。
    let mut check_cpu = |name: &str, limit: f64, seconds: u32| {
        let measure = || {
            let (.., start) = win::usage(app.child.id());
            sleep(seconds * SECOND);
            let (set, private, end) = win::usage(app.child.id());
            let cpu = (end - start).as_secs_f64() / f64::from(seconds) * 100.0;
            (mib(set), mib(private), cpu)
        };
        let mut measured = measure();
        for _ in 1..3 {
            if measured.2 >= limit {
                measured = measure();
            }
        }
        let (set, private, cpu) = measured;
        let detail =
            format!("作業セット {set:.1} MiB、プライベート {private:.1} MiB、CPU {cpu:.2}%");
        runner.check(name, cpu < limit, detail);
        set
    };
    check_cpu("停止中の CPU はほぼ 0", 0.5, 5);
    app.watch();
    sleep(SECOND);
    // ふだんは 1.5% ほど。
    check_cpu("監視中の CPU は 3% 未満", 3.0, 10);
    win::show(app.main_window(), SW_MINIMIZE);
    sleep(SECOND);
    let set = check_cpu("最小化して監視中の CPU は 1% 未満", 1.0, 10);
    runner.check(
        "監視中のメモリは 25MB 以下",
        !runner.composition || set <= 25.0,
        format!("作業セット {set:.1} MiB"),
    );
    drop(app);
    job.close();
}

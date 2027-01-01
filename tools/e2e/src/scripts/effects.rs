//! エフェクト。描ける環境(本物の Windows)でだけ確かめる。

use std::thread::sleep;
use std::time::Instant;

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_RIGHT, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::SW_MINIMIZE;

use crate::app::{Config, Kind, Runner, SECOND, ms, open_job};
use crate::win;

/// エフェクトの見た目。札の「再生」を順に押して、時間を追って写す。
pub fn every_kind(runner: &mut Runner) {
    if !runner.composition {
        return;
    }
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        intensity: "high",
        ..Default::default()
    };
    let app = runner.start("effects", &config);
    app.open_tab("エフェクト");
    let buttons: Vec<win::Found> = win::visible_children(app.main_window())
        .into_iter()
        .filter(|part| part.is_button() && part.text.ends_with(" 再生"))
        .collect();
    runner.check(
        "エフェクトが16ある",
        buttons.len() == 16,
        format!("{}", buttons.len()),
    );
    // Tab では「再生」を飛ばす。札からは、矢印キーで「再生」も順に回れる。
    let r = win::window_rect(app.main_window());
    win::click(r.left + 80, r.top + 12);
    let is_tile = |text: &str| text.ends_with(": オン") || text.ends_with(": オフ");
    let reached = (0..12).any(|_| {
        win::press(&[], VK_TAB);
        is_tile(&win::focused_text())
    });
    let mut played: Vec<String> = Vec::new();
    for _ in 0..buttons.len() * 2 {
        win::press(&[], VK_RIGHT);
        played.extend(Some(win::focused_text()).filter(|text| text.ends_with(" 再生")));
    }
    played.sort_unstable();
    played.dedup();
    runner.check(
        "矢印キーで、どの「再生」にも移れる",
        reached && played.len() == buttons.len(),
        format!("{} {played:?}", win::focused_text()),
    );
    for (i, button) in buttons.iter().enumerate() {
        let name = &button.text;
        win::push_button(button.hwnd);
        let shown = app.wait_open(Kind::Overlay, 2 * SECOND);
        runner.check(
            &format!("{name}: 表示する"),
            shown.is_some_and(|d| d < ms(500)),
            format!("{shown:?} {}", app.status()),
        );
        let start = Instant::now();
        for at in [300u64, 900, 1_800, 3_200] {
            sleep(ms(at).saturating_sub(start.elapsed()));
            runner.shot(&format!("effect-{:02}-{at:04}", i + 1));
        }
        let gone = app.wait_gone(Kind::Overlay, 9 * SECOND);
        let total = start.elapsed();
        runner.check(
            &format!("{name}: 8秒以内に終わる"),
            gone.is_some() && total < ms(8_600),
            format!("{total:?}"),
        );
    }
    drop(app);
    job.close();
}

/// 「画面共有に表示しない」なら、エフェクトもバナーも取り込みに写らない。
pub fn hidden_from_capture(runner: &mut Runner) {
    if !runner.composition {
        return;
    }
    let job = open_job();
    let config = Config {
        region: Some(job.text_region()),
        hide_from_capture: true,
        effects: "\"flash\"",
        intensity: "high",
        ..Default::default()
    };
    let app = runner.start("exclude", &config);
    let (w, h) = win::screen_size();
    app.watch();
    win::show(app.main_window(), SW_MINIMIZE);
    sleep(ms(1_500));
    job.finish();
    sleep(ms(200));
    // タスクバーの時計と通知は変わるので、画面の上の 3/4 だけを比べる。
    let area = h * 3 / 4;
    let before = win::capture(0, 0, w, area);
    let shown = app.wait_open(Kind::Overlay, 4 * SECOND);
    sleep(ms(700));
    let during = win::capture(0, 0, w, area);
    during.save(&runner.out.join("exclude-during.bmp"));
    let diff = before.difference(&during);
    runner.check(
        "エフェクトとバナーが取り込みに写らない",
        shown.is_some() && diff < 0.002,
        format!("違う画素 {:.3}%", diff * 100.0),
    );
    drop(app);
    job.close();
}

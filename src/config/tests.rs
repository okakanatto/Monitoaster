//! config の単体試験。ほかの試験で使う、設定の見本もここに置く。

#![forbid(unsafe_code)]

use super::*;
use crate::detect::{Detector, Frame};

/// 設定ファイルの例。範囲のほかは既定値。
pub const EXAMPLE: &str = r##"{
  "version": 1,
  "watches": [
    {
      "region": { "x": 1200, "y": 340, "w": 220, "h": 48 },
      "trigger": "change",
      "sensitivity": 3,
      "color": "#22aa44",
      "color_margin": 3,
      "hold_sec": 1.0,
      "still_sec": 10.0,
      "after_detect": "stop",
      "fixed_place": false
    }
  ],
  "effects": {
    "selected": ["toaster", "cracker", "confetti", "fireworks", "kusudama", "sakura"],
    "intensity": "normal",
    "reduce_flash": false
  },
  "notify": {
    "sound": { "enabled": true, "kind": "fanfare", "volume": 60, "wav_path": "" },
    "banner": { "enabled": true, "message": "" },
    "repeat_until_closed": false,
    "quiet_when_full_screen": true,
    "windows_notification": false
  },
  "general": {
    "show_frame": true,
    "hide_from_capture": true,
    "keep_running_when_closed": false,
    "hotkeys": { "pick_region": "Ctrl+Alt+R", "toggle_watch": "Ctrl+Alt+W" }
  }
}"##;

/// 例の設定。既定値と違うのは、範囲だけ。
pub fn example() -> Settings {
    let mut s = Settings::default();
    s.watch_mut().region = Some(Rect::new(1200, 340, 220, 48));
    s
}

/// すべての項目が既定値と違う設定。項目を取り違えたり、読み書きを忘れたりすると差が出る。
pub fn all_changed() -> Settings {
    Settings {
        watches: vec![Watch {
            region: Some(Rect::new(-1920, -5, 8, 65_535)),
            trigger: Trigger::ColorOut,
            sensitivity: 5,
            color: Rgb::new(1, 2, 3),
            color_margin: 1,
            hold_ms: 12_345,
            still_ms: 500,
            after_detect: AfterDetect::Continue,
            fixed_place: true,
        }],
        effects: Effects {
            selected: vec![EffectKind::Confetti, EffectKind::Neon],
            intensity: Level::High,
            reduce_flash: true,
        },
        notify: Notify {
            sound: Sound {
                enabled: false,
                kind: SoundKind::Wav,
                volume: 7,
                wav_path: r"C:\音\完了 1.wav".to_owned(),
            },
            banner: Banner {
                enabled: false,
                message: r#""終わり" \o/ 🎉"#.to_owned(),
            },
            repeat_until_closed: true,
            quiet_when_full_screen: false,
            windows_notification: true,
        },
        general: General {
            show_frame: false,
            hide_from_capture: false,
            keep_running_when_closed: true,
            hotkeys: HotKeys {
                pick_region: HotKey::new(true, false, true, b'K'),
                toggle_watch: None,
            },
        },
    }
}

/// 既定値は、設定を触らなくても、余計な通知と見落としが少ないものにする。
#[test]
fn defaults_suit_first_use() {
    let s = Settings::default();
    assert_eq!(s.watches.len(), 1);
    let w = s.watch();
    assert_eq!(w.region, None);
    assert_eq!(w.trigger, Trigger::Change);
    assert_eq!(w.after_detect, AfterDetect::Stop);
    assert!(!w.fixed_place);
    // 感度と似た色は、5段階のまん中。通知するまでの時間は 1秒、動きが止まったときは 10秒。
    assert_eq!((w.sensitivity, w.color_margin), (3, 3));
    assert_eq!((w.hold_ms, w.still_ms), (1_000, 10_000));
    // 閉じても監視を続けるのは、利用者が選んだときだけ。
    let (n, g) = (&s.notify, &s.general);
    assert!(!g.keep_running_when_closed && !n.windows_notification && !n.repeat_until_closed);
    assert!(g.show_frame && g.hide_from_capture && n.quiet_when_full_screen);
    assert!(n.sound.enabled && n.banner.enabled && !s.effects.reduce_flash);
    let key = |k: Option<HotKey>| k.map(|k| k.to_string()).unwrap_or_default();
    assert_eq!(key(g.hotkeys.pick_region), "Ctrl+Alt+R");
    assert_eq!(key(g.hotkeys.toggle_watch), "Ctrl+Alt+W");
}

/// メッセージが空欄なら、起きたことをそのまま書けるように `None` を返す。
#[test]
fn blank_message_is_none() {
    let mut s = Settings::default();
    for blank in ["", " ", "\u{3000}"] {
        s.notify.banner.message = blank.to_owned();
        assert_eq!(s.banner_message(), None);
    }
    s.notify.banner.message = " ジョブ完了 ".to_owned();
    assert_eq!(s.banner_message(), Some("ジョブ完了"));
}

/// 感度を上げるほど、少ない変化で届く。拡大率が高いほど、同じ文字でも多くの画素が要る。
#[test]
fn params_follow_the_sensitivity_and_the_dpi() {
    let mut watch = Settings::default().watch().clone();
    let needed = |w: &Watch, dpi| {
        let p = w.params(dpi);
        p.area_ratio * f64::from(p.full_pixels)
    };
    let mut before = f64::INFINITY;
    for step in STEPS {
        watch.sensitivity = step;
        assert!(needed(&watch, 96) < before, "{step}");
        before = needed(&watch, 96);
    }
    watch.sensitivity = 3;
    assert_eq!(needed(&watch, 96), 120.0);
    assert_eq!(needed(&watch, 192), 480.0);
    assert_eq!(watch.params(96).tolerance, TOLERANCE);
    // 段階の外の値が紛れ込んでも、端の段階になるだけ。
    watch.sensitivity = 0;
    assert_eq!(needed(&watch, 96), 1_000.0);
    watch.sensitivity = 99;
    assert_eq!(needed(&watch, 96), 20.0);
}

/// 色の条件では、似た色の広さを使い、感度は効かない。
#[test]
fn color_params_follow_the_margin() {
    let mut watch = all_changed().watch().clone();
    let strict = watch.params(96);
    assert_eq!(strict.color, [1, 2, 3]);
    assert_eq!(strict.hold_ms, 12_345);
    watch.color_margin = 5;
    assert!(watch.params(96).tolerance > strict.tolerance);
    let mut before = (0, u8::MAX);
    for step in 2..=5 {
        watch.color_margin = step;
        let tint = watch.params(96).tint.expect("色合いで見分ける");
        assert!(tint.spread > before.0 && tint.depth < before.1, "{step}");
        before = (tint.spread, tint.depth);
    }
    watch.sensitivity = 1;
    assert_eq!(watch.params(96).area_ratio, strict.area_ratio);
}

/// 「動きが止まったとき」の待ち時間は、ほかの条件と分けて持つ。
#[test]
fn still_has_its_own_hold() {
    let mut watch = Settings::default().watch().clone();
    *watch.hold_mut() = 3_000;
    watch.trigger = Trigger::Still;
    assert_eq!(watch.params(96).hold_ms, 10_000);
    *watch.hold_mut() = 30_000;
    watch.trigger = Trigger::ColorIn;
    assert_eq!((watch.hold(), watch.still_ms), (3_000, 30_000));
}

// ---- 既定の設定での判定 ----
//
// しきい値を、画面でよくある場面の大きさで確かめる。今の値を固定する試験なので、しきい値を変えたら、場面が
// 狙いどおりに変わったことを確かめて、数を直す。

/// 白い 400×300 の画面の左上から、横10画素ずつ、`count` 画素を `color` で塗ったもの。
fn painted(count: usize, color: [u8; 3]) -> Vec<u8> {
    const WIDTH: usize = 400;
    let mut pixels = vec![255; WIDTH * 300 * 4];
    for i in 0..count {
        let at = (i / 10 * WIDTH + i % 10) * 4;
        pixels[at..at + 3].copy_from_slice(&color);
    }
    pixels
}

/// 既定の設定で、`frames`(時刻と画像)を順に見せて、検知したか。
fn detects(trigger: Trigger, frames: impl IntoIterator<Item = (u64, Vec<u8>)>) -> bool {
    let mut settings = Settings::default();
    let watch = settings.watch_mut();
    watch.trigger = trigger;
    watch.color = Rgb::new(0, 0, 0);
    watch.hold_ms = 0;
    let params = watch.params(96);
    let mut detector = Detector::new();
    frames.into_iter().any(|(now, pixels)| {
        let frame = Frame {
            width: 400,
            height: 300,
            bgra: &pixels,
        };
        let reading = detector.feed(now, &frame, &[], &params, None);
        reading.expect("正しいコマ").fired
    })
}

/// 「画面が変化したとき」は、120画素が変われば通知する。「実行中」が「完了」になると140画素以上、数字が1つ変わると
/// 70画素まで変わる。
#[test]
fn a_changed_word_is_noticed_but_a_changed_digit_is_not() {
    for (count, expected) in [(70, false), (119, false), (120, true), (140, true)] {
        let frames = [(0, painted(0, [0; 3])), (300, painted(count, [0; 3]))];
        assert_eq!(detects(Trigger::Change, frames), expected, "{count} 画素");
    }
}

/// わずかな色の揺れ(圧縮された動画など)は変化とみなさない。薄い灰色の帯が出れば気付く。
#[test]
fn faint_differences_are_not_changes() {
    for (shade, expected) in [(231, false), (230, true)] {
        let frames = [(0, painted(0, [0; 3])), (300, painted(1_000, [shade; 3]))];
        assert_eq!(detects(Trigger::Change, frames), expected, "明るさ {shade}");
    }
}

/// 色の条件では、指定した色が20画素あれば、現れたとみなす。
#[test]
fn a_few_pixels_of_the_color_are_enough() {
    for (count, expected) in [(19, false), (20, true)] {
        let frames = [(0, painted(0, [0; 3])), (300, painted(count, [0; 3]))];
        assert_eq!(detects(Trigger::ColorIn, frames), expected, "{count} 画素");
    }
}

/// ゆっくり伸びる進捗バーは、通知するまでの時間(10秒)に3画素伸びれば、動いているとみなす。それより遅ければ、
/// 止まったとみなす。
#[test]
fn a_slow_progress_bar_is_still_moving() {
    for (ms_per_pixel, expected) in [(3_000, false), (3_600, true)] {
        // はじめに大きく動いてから、少しずつ伸びる。
        let bar = (1..200).map(|i| {
            (
                i * 300,
                painted(300 + (i * 300 / ms_per_pixel) as usize, [0; 3]),
            )
        });
        let frames = std::iter::once((0, painted(0, [0; 3]))).chain(bar);
        assert_eq!(
            detects(Trigger::Still, frames),
            expected,
            "1画素に {ms_per_pixel} ミリ秒"
        );
    }
}

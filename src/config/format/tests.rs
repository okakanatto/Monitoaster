//! config/format の単体試験。

#![forbid(unsafe_code)]

use super::*;
use crate::config::tests::{EXAMPLE, all_changed, example};
use serde_json::json;

fn parse_value(value: &Value) -> Result<Settings, LoadProblem> {
    parse(value.to_string().as_bytes())
}

/// `base` を書き出した JSON の1か所だけを置き換えて読む。
fn parse_with(base: &Settings, pointer: &str, value: Value) -> Settings {
    let mut root: Value = serde_json::from_str(&serialize(base)).unwrap();
    *root.pointer_mut(pointer).expect(pointer) = value;
    parse_value(&root).expect(pointer)
}

/// `base` を書き出した JSON から1か所を取り除いて読む。
fn parse_without(base: &Settings, pointer: &str) -> Settings {
    let mut root: Value = serde_json::from_str(&serialize(base)).unwrap();
    let (parent, key) = pointer.rsplit_once('/').unwrap();
    let parent = root.pointer_mut(parent).unwrap().as_object_mut().unwrap();
    parent.remove(key).expect(pointer);
    parse_value(&root).expect(pointer)
}

/// 空白を除いた JSON。字下げと改行の位置だけが違うものを比べる(例の文字列に空白はない)。
fn squash(json: &str) -> String {
    json.split_whitespace().collect()
}

/// どの項目も、受け付ける値に収まっている。
fn assert_in_range(s: &Settings) {
    assert_eq!(s.watches.len(), 1);
    let w = s.watch();
    assert!((1..=5).contains(&w.sensitivity) && (1..=5).contains(&w.color_margin));
    assert!(w.hold_ms <= 600_000 && w.still_ms <= 600_000);
    assert!(s.notify.sound.volume <= 100);
    if let Some(r) = w.region {
        assert!((8..=65_535).contains(&r.w) && (8..=65_535).contains(&r.h));
    }
    assert!(s.notify.banner.message.chars().count() <= 40);
    assert!(s.notify.sound.wav_path.chars().count() <= 1024);
    assert!(
        s.general.hotkeys.pick_region.is_none()
            || s.general.hotkeys.pick_region != s.general.hotkeys.toggle_watch
    );
}

/// 設定ファイルの例を読める。
#[test]
fn parses_the_example() {
    assert_eq!(parse(EXAMPLE.as_bytes()), Ok(example()));
}

/// 書き出す形は、例と、キーの名前も並び順も同じ。
#[test]
fn serializes_in_the_order_of_the_example() {
    let text = serialize(&example());
    assert_eq!(squash(&text), squash(EXAMPLE));
    // 人が読める字下げつきで、末尾は改行1つ。
    assert!(text.starts_with("{\n  \"version\": 1,\n  \"watches\": [\n"));
    assert!(text.ends_with("}\n") && !text.ends_with("\n\n"));
}

/// 書いて読むと元に戻る。
#[test]
fn round_trips() {
    let mut no_effects = Settings::default();
    no_effects.effects.selected.clear();
    no_effects.general.hotkeys.pick_region = None;
    let mut longest = Settings::default();
    longest.notify.banner.message = "🎉".repeat(MAX_MESSAGE_CHARS);
    longest.notify.sound.wav_path = "\\".repeat(MAX_PATH_CHARS);
    for s in [
        Settings::default(),
        example(),
        all_changed(),
        no_effects,
        longest,
    ] {
        assert_eq!(parse(serialize(&s).as_bytes()), Ok(s));
    }
}

/// 選択肢は、どれを選んでも元に戻る。
#[test]
fn round_trips_every_choice() {
    fn check<C: Choice>(set: impl Fn(&mut Settings, C)) {
        for choice in C::ALL {
            let mut s = all_changed();
            set(&mut s, *choice);
            assert_eq!(parse(serialize(&s).as_bytes()), Ok(s));
        }
    }
    check(|s, c| s.watch_mut().trigger = c);
    check(|s, c| s.watch_mut().after_detect = c);
    check(|s, c| s.effects.selected = vec![c]);
    check(|s, c| s.effects.intensity = c);
    check(|s, c| s.notify.sound.kind = c);
}

/// 1ms 単位の値は、小数で書いても誤差なく元に戻る。
#[test]
fn round_trips_every_step_without_drift() {
    for ms in HOLD_MS_RANGE.step_by(7).chain([600_000]) {
        let text = serde_json::to_string(&(f64::from(ms) / 1000.0)).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(Item(Some(&value)).seconds(HOLD_MS_RANGE), Some(ms));
    }
}

/// 設定の項目の場所(JSON ポインター)を、名前の順に並べたもの。別の試験がある `version` と範囲は除く。
fn items_in(value: &Value, at: &str) -> Vec<String> {
    let children: Vec<(String, &Value)> = match value {
        Value::Object(map) => map
            .iter()
            .map(|(key, v)| (format!("{at}/{key}"), v))
            .collect(),
        Value::Array(list) if at == "/watches" => vec![(format!("{at}/0"), &list[0])],
        _ => return vec![at.to_owned()],
    };
    let mut items: Vec<String> = children
        .iter()
        .flat_map(|(at, v)| items_in(v, at))
        .collect();
    items.retain(|item| item != "/version" && !item.starts_with("/watches/0/region"));
    items.sort_unstable();
    items
}

/// 項目が壊れている(型違い、範囲外、キーがない)ときは、その項目だけ既定値になる。
#[test]
fn broken_item_falls_back_alone() {
    type Reset = fn(&mut Settings, Settings);
    // 数の項目に共通の、型違いと極端な値。
    let not_numbers = || vec![json!(null), json!("24"), json!(true), json!([1]), json!({})];
    let huge = [
        json!(1e300),
        json!(-1e300),
        json!(u64::MAX),
        json!(i64::MIN),
    ];
    let numbers = |more: &[f64]| {
        let mut all = not_numbers();
        all.extend(huge.iter().cloned());
        all.extend(more.iter().map(|v| json!(v)));
        all
    };
    let integers = |more: &[i64]| {
        let mut all = numbers(&[24.5, 24.0]);
        all.extend(more.iter().map(|v| json!(v)));
        all
    };
    let choices = || {
        let mut all = not_numbers();
        all.extend([json!(0), json!(""), json!("LOW"), json!(" low"), json!("?")]);
        all
    };
    let bools = || {
        vec![
            json!(null),
            json!(0),
            json!(1),
            json!("true"),
            json!([true]),
        ]
    };
    let colors = || {
        vec![
            json!(null),
            json!(0x22aa44),
            json!("22aa44"),
            json!("#2a4"),
            json!("#22aa4g"),
            json!([34, 170, 68]),
        ]
    };

    let cases: Vec<(&str, Vec<Value>, Reset)> = vec![
        ("/watches/0/trigger", choices(), |s, d| {
            s.watch_mut().trigger = d.watch().trigger;
        }),
        (
            "/watches/0/sensitivity",
            integers(&[-1, 0, 6, 256]),
            |s, d| {
                s.watch_mut().sensitivity = d.watch().sensitivity;
            },
        ),
        ("/watches/0/color", colors(), |s, d| {
            s.watch_mut().color = d.watch().color;
        }),
        (
            "/watches/0/color_margin",
            integers(&[-1, 0, 6, 256]),
            |s, d| s.watch_mut().color_margin = d.watch().color_margin,
        ),
        (
            "/watches/0/hold_sec",
            numbers(&[-0.0001, -1.0, 600.001]),
            |s, d| s.watch_mut().hold_ms = d.watch().hold_ms,
        ),
        (
            "/watches/0/still_sec",
            numbers(&[-0.0001, -1.0, 600.001]),
            |s, d| s.watch_mut().still_ms = d.watch().still_ms,
        ),
        ("/watches/0/after_detect", choices(), |s, d| {
            s.watch_mut().after_detect = d.watch().after_detect;
        }),
        ("/watches/0/fixed_place", bools(), |s, d| {
            s.watch_mut().fixed_place = d.watch().fixed_place;
        }),
        (
            "/effects/selected",
            vec![
                json!(null),
                json!("neon"),
                json!({"neon": true}),
                json!(["ripple", 1]),
            ],
            |s, d| s.effects.selected = d.effects.selected,
        ),
        ("/effects/intensity", choices(), |s, d| {
            s.effects.intensity = d.effects.intensity;
        }),
        ("/effects/reduce_flash", bools(), |s, d| {
            s.effects.reduce_flash = d.effects.reduce_flash;
        }),
        ("/notify/sound/enabled", bools(), |s, d| {
            s.notify.sound.enabled = d.notify.sound.enabled;
        }),
        ("/notify/sound/kind", choices(), |s, d| {
            s.notify.sound.kind = d.notify.sound.kind;
        }),
        ("/notify/sound/volume", integers(&[-1, 101, 256]), |s, d| {
            s.notify.sound.volume = d.notify.sound.volume
        }),
        (
            "/notify/sound/wav_path",
            vec![
                json!(null),
                json!(1),
                json!("a".repeat(1025)),
                json!("C:\\a\n.wav"),
                json!("C:\\a.wav\0"),
            ],
            |s, d| s.notify.sound.wav_path = d.notify.sound.wav_path,
        ),
        ("/notify/banner/enabled", bools(), |s, d| {
            s.notify.banner.enabled = d.notify.banner.enabled;
        }),
        (
            "/notify/banner/message",
            vec![
                json!(null),
                json!(1),
                json!("あ".repeat(41)),
                json!("完了\n次"),
                json!("完了\u{7f}"),
                json!("完了\u{85}"),
            ],
            |s, d| s.notify.banner.message = d.notify.banner.message,
        ),
        ("/notify/repeat_until_closed", bools(), |s, d| {
            s.notify.repeat_until_closed = d.notify.repeat_until_closed;
        }),
        ("/notify/quiet_when_full_screen", bools(), |s, d| {
            s.notify.quiet_when_full_screen = d.notify.quiet_when_full_screen;
        }),
        ("/notify/windows_notification", bools(), |s, d| {
            s.notify.windows_notification = d.notify.windows_notification;
        }),
        ("/general/show_frame", bools(), |s, d| {
            s.general.show_frame = d.general.show_frame;
        }),
        ("/general/hide_from_capture", bools(), |s, d| {
            s.general.hide_from_capture = d.general.hide_from_capture;
        }),
        ("/general/keep_running_when_closed", bools(), |s, d| {
            s.general.keep_running_when_closed = d.general.keep_running_when_closed;
        }),
        (
            "/general/hotkeys/pick_region",
            vec![json!(null), json!(82), json!("Ctrl+"), json!("あ")],
            |s, d| s.general.hotkeys.pick_region = d.general.hotkeys.pick_region,
        ),
        (
            "/general/hotkeys/toggle_watch",
            vec![json!(null), json!(false), json!("Ctrl+Alt"), json!("R")],
            |s, d| s.general.hotkeys.toggle_watch = d.general.hotkeys.toggle_watch,
        ),
    ];
    let base = all_changed();
    // 項目を足したのに上の表に書き忘れると、ここで落ちる。
    let mut listed: Vec<&str> = cases.iter().map(|(pointer, ..)| *pointer).collect();
    listed.sort_unstable();
    let file: Value = serde_json::from_str(&serialize(&base)).unwrap();
    assert_eq!(listed, items_in(&file, ""));
    for (pointer, bad, reset) in cases {
        let mut expected = base.clone();
        reset(&mut expected, Settings::default());
        assert_ne!(expected, base, "{pointer}: 既定値と区別できない");
        assert_eq!(parse_without(&base, pointer), expected, "{pointer} がない");
        for value in bad {
            let got = parse_with(&base, pointer, value.clone());
            assert_eq!(got, expected, "{pointer} = {value}");
        }
    }
}

/// 上限と下限の値は受け付ける。
#[test]
fn range_ends_are_accepted() {
    type Get = fn(&Settings) -> u32;
    type Ends = [(Value, u32); 2];
    let cases: [(&str, Get, Ends); 5] = [
        (
            "/watches/0/sensitivity",
            |s| u32::from(s.watch().sensitivity),
            [(json!(1), 1), (json!(5), 5)],
        ),
        (
            "/watches/0/color_margin",
            |s| u32::from(s.watch().color_margin),
            [(json!(1), 1), (json!(5), 5)],
        ),
        (
            "/watches/0/hold_sec",
            |s| s.watch().hold_ms,
            [(json!(0), 0), (json!(600), 600_000)],
        ),
        (
            "/watches/0/still_sec",
            |s| s.watch().still_ms,
            [(json!(0), 0), (json!(600), 600_000)],
        ),
        (
            "/notify/sound/volume",
            |s| u32::from(s.notify.sound.volume),
            [(json!(0), 0), (json!(100), 100)],
        ),
    ];
    for (pointer, get, ends) in cases {
        for (value, expected) in ends {
            let got = parse_with(&Settings::default(), pointer, value.clone());
            assert_eq!(get(&got), expected, "{pointer} = {value}");
        }
    }
}

/// 細かすぎる小数は、1ms の単位に四捨五入する。
#[test]
fn decimals_are_rounded_to_the_unit() {
    let hold = |v| {
        parse_with(&Settings::default(), "/watches/0/hold_sec", v)
            .watch()
            .hold_ms
    };
    assert_eq!(hold(json!(1.2344)), 1234);
    assert_eq!(hold(json!(1.2346)), 1235);
    assert_eq!(hold(json!(0.0001)), 0);
}

/// 監視する範囲は、整数4つがそろって受け付ける値のときだけ使う。1つでも外れたら未選択にする。
#[test]
fn region_is_all_or_nothing() {
    let region = |v| {
        parse_with(&all_changed(), "/watches/0/region", v)
            .watch()
            .region
    };
    for (value, expected) in [
        (
            json!({"x": 0, "y": 0, "w": 8, "h": 8}),
            Rect::new(0, 0, 8, 8),
        ),
        (
            json!({"x": -1_000_000, "y": 1_000_000, "w": 65_535, "h": 512}),
            Rect::new(-1_000_000, 1_000_000, 65_535, 512),
        ),
    ] {
        assert_eq!(region(value), Some(expected));
    }
    for bad in [
        json!(null),
        json!([0, 0, 8, 8]),
        json!("0,0,8,8"),
        json!({}),
        json!({"x": 0, "y": 0, "w": 8}),
        json!({"x": 0, "y": 0, "w": 7, "h": 8}),
        json!({"x": 0, "y": 0, "w": 8, "h": 0}),
        json!({"x": 0, "y": 0, "w": -8, "h": 8}),
        json!({"x": 0, "y": 0, "w": 65_536, "h": 8}),
        json!({"x": 1_000_001, "y": 0, "w": 8, "h": 8}),
        json!({"x": 0, "y": -1_000_001, "w": 8, "h": 8}),
        json!({"x": i64::MAX, "y": i64::MIN, "w": u64::MAX, "h": 1e300}),
        json!({"x": 4_294_967_296_i64, "y": 0, "w": 8, "h": 8}),
        json!({"x": 0.5, "y": 0, "w": 8, "h": 8}),
        json!({"x": "0", "y": 0, "w": 8, "h": 8}),
    ] {
        assert_eq!(region(bad.clone()), None, "{bad}");
    }
}

/// 広すぎる範囲は未選択にする。大量のメモリを使わないように。
#[test]
fn huge_region_is_dropped() {
    let read = |w: i32, h: i32| {
        let value = json!({ "x": 0, "y": 0, "w": w, "h": h });
        parse_with(&all_changed(), "/watches/0/region", value)
            .watch()
            .region
    };
    assert_eq!(read(8192, 4096), Some(Rect::new(0, 0, 8192, 4096)));
    assert_eq!(read(8192, 4097), None);
    assert_eq!(read(65_535, 65_535), None);
}

/// 文字列は、上限ちょうどまで受け付ける。長さはバイトではなく文字で数える。
#[test]
fn strings_are_limited_in_chars() {
    let message = "あ".repeat(40);
    let s = parse_with(
        &all_changed(),
        "/notify/banner/message",
        json!(message.clone()),
    );
    assert_eq!(s.notify.banner.message, message);
    let path = "字".repeat(1024);
    let s = parse_with(
        &all_changed(),
        "/notify/sound/wav_path",
        json!(path.clone()),
    );
    assert_eq!(s.notify.sound.wav_path, path);
}

/// 選んだエフェクトは並び順をそろえ、重複と知らない名前を捨てる。
#[test]
fn selected_effects_are_normalized() {
    let selected = |v| {
        parse_with(&all_changed(), "/effects/selected", v)
            .effects
            .selected
    };
    assert_eq!(
        selected(json!([
            "neon", "lava", "cracker", 3, null, "neon", "Flash", "cracker"
        ])),
        [EffectKind::Cracker, EffectKind::Neon]
    );
    let mut reversed: Vec<_> = EffectKind::ALL.iter().map(|k| k.key()).collect();
    reversed.reverse();
    assert_eq!(selected(json!(reversed)), EffectKind::ALL);
}

/// 空の配列は「エフェクトなし」で、既定値にしない。
#[test]
fn empty_selection_means_no_effects() {
    let s = parse_with(&all_changed(), "/effects/selected", json!([]));
    assert!(s.effects.selected.is_empty());
}

/// 監視は先頭の1つだけを使い、使えるものがなければ既定値で1つ作る。
#[test]
fn exactly_one_watch_remains() {
    let first = json!({"sensitivity": 1});
    let s = parse_with(
        &all_changed(),
        "/watches",
        json!([first, {"sensitivity": 2}, 3]),
    );
    assert_eq!(s.watches.len(), 1);
    assert_eq!(s.watch().sensitivity, 1);
    // 先頭が壊れていても、後ろのもので埋めない。
    for bad in [
        json!(null),
        json!({"0": {"sensitivity": 2}}),
        json!("watch"),
        json!([]),
        json!([null, {"sensitivity": 2}]),
        json!([[{"sensitivity": 2}]]),
    ] {
        let s = parse_with(&all_changed(), "/watches", bad.clone());
        assert_eq!(s.watches, Settings::default().watches, "{bad}");
    }
}

/// まとまりごと壊れていても、ほかのまとまりは読む。
#[test]
fn broken_section_falls_back_alone() {
    let base = all_changed();
    for bad in [json!(null), json!([]), json!("x"), json!(1)] {
        let s = parse_with(&base, "/effects", bad.clone());
        assert_eq!(s.effects, Settings::default().effects);
        assert_eq!((&s.watches, &s.general), (&base.watches, &base.general));

        let s = parse_with(&base, "/general", bad.clone());
        assert_eq!(s.general, Settings::default().general);
        assert_eq!(s.effects, base.effects);

        let s = parse_with(&base, "/notify/sound", bad.clone());
        assert_eq!(s.notify.sound, Settings::default().notify.sound);
        assert_eq!(s.notify.banner, base.notify.banner);

        let s = parse_with(&base, "/general/hotkeys", bad);
        assert_eq!(
            s.general.hotkeys.pick_region,
            Settings::default().general.hotkeys.pick_region
        );
        assert!(s.general.keep_running_when_closed);
    }
    assert_eq!(parse(br#"{"version":1}"#), Ok(Settings::default()));
}

/// 未知のキーは、どこにあっても無視する。
#[test]
fn unknown_keys_are_ignored() {
    let mut root: Value = serde_json::from_str(&serialize(&all_changed())).unwrap();
    for pointer in [
        "",
        "/watches/0",
        "/watches/0/region",
        "/notify/sound",
        "/general/hotkeys",
    ] {
        let object = root.pointer_mut(pointer).unwrap().as_object_mut().unwrap();
        object.insert("future".to_owned(), json!({"tolerance": [1, 2]}));
    }
    assert_eq!(parse_value(&root), Ok(all_changed()));
}

/// ショートカットキーは空文字列で無効にできる。書き出すと空文字列に戻る。
#[test]
fn empty_hotkey_means_disabled() {
    let s = parse_with(
        &Settings::default(),
        "/general/hotkeys/pick_region",
        json!(""),
    );
    assert_eq!(s.general.hotkeys.pick_region, None);
    assert_eq!(
        s.general.hotkeys.toggle_watch,
        Settings::default().general.hotkeys.toggle_watch
    );
    assert!(serialize(&s).contains(r#""pick_region": """#));
}

/// 2つのショートカットキーが同じ組み合わせなら、後の方(監視を開始 / 停止)を無効にする。
#[test]
fn duplicate_hotkey_disables_the_second() {
    let keys = |pick: &str, toggle: &str| {
        let s = parse_with(
            &Settings::default(),
            "/general/hotkeys",
            json!({"pick_region": pick, "toggle_watch": toggle}),
        );
        (
            s.general.hotkeys.pick_region,
            s.general.hotkeys.toggle_watch,
        )
    };
    let (r, w) = (HotKey::parse("Ctrl+Alt+R"), HotKey::parse("Ctrl+Alt+W"));
    assert!(r.is_some() && w.is_some());
    assert_eq!(keys("Ctrl+Alt+W", "alt+ctrl+w"), (w, None));
    // 片方が既定値になった結果、同じになったとき。
    assert_eq!(keys("Ctrl+Alt+W", "?"), (w, None));
    assert_eq!(keys("?", "Ctrl+Alt+R"), (r, None));
    // 入れ替えるのは構わない。両方とも無効にもできる。
    assert_eq!(keys("Ctrl+Alt+W", "Ctrl+Alt+R"), (w, r));
    assert_eq!(keys("", ""), (None, None));
}

/// JSON として読めないもの、全体がオブジェクトでないものは壊れている。
#[test]
fn unreadable_text_is_broken() {
    let deep = "[".repeat(60_000);
    let deep_value = format!(
        r#"{{"version":1,"x":{}{}}}"#,
        "[".repeat(5000),
        "]".repeat(5000)
    );
    for bad in [
        "",
        " ",
        "\u{feff}",
        "null",
        "1",
        r#""version""#,
        r#"[{"version":1}]"#,
        r#"{"version":1"#,
        r#"{"version":1}}"#,
        r#"{"version":1,}"#,
        r#"{"version":1} // メモ"#,
        r#"{"version":NaN}"#,
        r#"{"version":1,"effects":{"banner":{"message":"\ud800"}}}"#,
        // 数として表せない大きさは、JSON を読む段階で弾かれる。
        r#"{"version":1,"watches":[{"hold_sec":1e400}]}"#,
        &deep,
        &deep_value,
    ] {
        let head: String = bad.chars().take(60).collect();
        assert_eq!(parse(bad.as_bytes()), Err(LoadProblem::Broken), "{head}");
    }
    // UTF-8 でないもの(UTF-16、Shift_JIS)。
    assert_eq!(parse(b"\xff\xfe{\0}\0"), Err(LoadProblem::Broken));
    assert_eq!(
        parse(b"{\"version\":1,\"x\":\"\x83W\x83\x87\"}"),
        Err(LoadProblem::Broken)
    );
}

/// `version` が 1 でなければ、中身が読めても使わない。
#[test]
fn other_versions_are_unknown() {
    for version in [
        json!(0),
        json!(2),
        json!(1.5),
        json!(-1),
        json!(1e300),
        json!("1"),
        json!(null),
        json!([1]),
    ] {
        let mut root: Value = serde_json::from_str(EXAMPLE).unwrap();
        root["version"] = version.clone();
        assert_eq!(
            parse_value(&root),
            Err(LoadProblem::UnknownVersion),
            "{version}"
        );
    }
    assert_eq!(parse(b"{}"), Err(LoadProblem::UnknownVersion));
}

/// 先頭に BOM があっても読める。
#[test]
fn byte_order_mark_is_skipped() {
    let text = format!("\u{feff}{EXAMPLE}");
    assert_eq!(parse(text.as_bytes()), Ok(example()));
}

/// 64KB ちょうどまでは読み、1バイトでも超えたら読まない。
#[test]
fn size_limit_is_inclusive() {
    let mut text = EXAMPLE.as_bytes().to_vec();
    text.resize(64 * 1024, b' ');
    assert_eq!(parse(&text), Ok(example()));
    text.push(b' ');
    assert_eq!(parse(&text), Err(LoadProblem::Broken));
}

/// どこが欠けても、どの1バイトが化けても、panic せず、どの項目も受け付ける値になる。
#[test]
fn damaged_text_never_panics() {
    let text = serialize(&all_changed()).into_bytes();
    // 末尾の改行と閉じかっこを除き、途中で切れたものは壊れている。
    for end in 0..text.len() - 2 {
        assert_eq!(parse(&text[..end]), Err(LoadProblem::Broken), "{end}");
    }
    for i in 0..text.len() {
        for byte in *b"\0-09eE.\"]}, \xff" {
            let mut damaged = text.clone();
            damaged[i] = byte;
            if let Ok(s) = parse(&damaged) {
                assert_in_range(&s);
            }
        }
    }
}

/// 書き出すときも文字列の上限を守り、次の起動で読めない大きさのファイルを作らない。
#[test]
fn oversized_strings_are_not_written() {
    let mut s = all_changed();
    s.notify.sound.wav_path = "あ".repeat(100_000);
    s.notify.banner.message = "1行目\n2行目".to_owned();
    let text = serialize(&s);
    assert!(text.len() as u64 <= MAX_FILE_BYTES);
    let mut expected = s;
    expected.notify.sound.wav_path.clear();
    expected.notify.banner.message.clear();
    assert_eq!(parse(text.as_bytes()), Ok(expected));
}

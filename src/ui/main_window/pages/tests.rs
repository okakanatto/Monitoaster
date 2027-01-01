//! ui/main_window/pages の単体試験。

#![forbid(unsafe_code)]

use super::*;
use crate::config::SaveError;
use crate::face::{Detail, Facts, face};
use crate::history::{CAPACITY, What};
use crate::session::{Cause, Detection, Outlook, PauseReason, State};
use crate::types::{ClockTime, Rect};
use crate::ui::parts::controls::{Button, Select};
use crate::ui::parts::panels::Line;

const DETECTION: Detection = Detection {
    at: ClockTime {
        hour: 9,
        minute: 5,
        second: 1,
    },
    elapsed_ms: 1_000,
    count: 1,
    cause: Cause::Met,
};

fn model(settings: Settings, state: State) -> Model {
    let face = face(&Facts {
        state,
        watch: settings.watch(),
        region_usable: true,
        elapsed_ms: Some(1_000),
        progress: None,
        partly_hidden: false,
        detection: Some(DETECTION),
        detected_by: settings.watch().trigger,
        outlook: Outlook::Over,
        quiet: false,
        missed: false,
        problem: None,
    });
    Model {
        settings,
        face,
        history: Vec::new(),
        remarks: Remarks::default(),
        page: None,
        licenses: false,
        editing_hotkey: None,
        refused_hotkey: None,
    }
}

/// いろいろな設定と状態の画面。
fn models() -> Vec<Model> {
    let mut all = Vec::new();
    let states = [
        State::Idle,
        State::Watching,
        State::Notified,
        State::Paused(PauseReason::Away),
    ];
    for state in states {
        for trigger in Trigger::ALL {
            for region in [None, Some(Rect::new(0, 0, 64, 32))] {
                let mut settings = Settings::default();
                settings.watch_mut().trigger = *trigger;
                settings.watch_mut().region = region;
                all.push(model(settings.clone(), state));
                for page in Page::ALL {
                    let mut open = model(settings.clone(), state);
                    open.page = Some(page);
                    all.push(open.clone());
                    // 問題がすべて起きていて、いちばん込み入った画面。
                    open.settings.notify.sound.kind = SoundKind::Wav;
                    open.remarks = Remarks {
                        taken_hotkeys: HotkeySlot::ALL.to_vec(),
                        save: Some(text::save_error(SaveError::NotWritable)),
                        wav: Some(WavError::NotFound),
                    };
                    open.history = vec![
                        Entry {
                            at: DETECTION.at,
                            what: What::Resumed,
                        };
                        CAPACITY
                    ];
                    all.push(open.clone());
                    open.licenses = true;
                    all.push(open);
                }
            }
        }
    }
    all
}

/// 部品は、ウィンドウの中に収まり、互いに重ならない(札の上の「再生」だけは重ねる)。
#[test]
fn items_stay_inside_and_apart() {
    for model in models() {
        let layout = Layout::of(&model);
        let pane = Rect::new(CLIENT.0, 0, PANE_W, CLIENT.1);
        let main = Rect::new(0, 0, CLIENT.0, CLIENT.1);
        for (i, (role, rect)) in layout.items.iter().enumerate() {
            let inside = |area: &Rect| rect.intersect(area) == Some(*rect);
            assert!(inside(&main) || inside(&pane), "{role:?} {rect:?}");
            for (other, at) in &layout.items[..i] {
                let on_tile = matches!((other, role), (Role::Play(_), Role::Effect(_)));
                assert!(
                    on_tile || rect.intersect(at).is_none(),
                    "{role:?} {rect:?} と {other:?} {at:?}"
                );
            }
        }
        for decor in &layout.decor {
            let (Decor::Line(rect)
            | Decor::SegmentBase(rect)
            | Decor::Field(rect, _)
            | Decor::Text(rect, _)
            | Decor::Note(rect, _)) = decor;
            assert_eq!(rect.intersect(&pane), Some(*rect), "{decor:?}");
        }
    }
}

/// どの部品も、どこかの画面で見える。作っていない部品を置こうとしない。
#[test]
fn every_role_appears_somewhere() {
    let all = Role::all();
    let mut seen = vec![false; all.len()];
    for model in models() {
        for (role, _) in Layout::of(&model).items {
            let index = all.iter().position(|r| *r == role);
            seen[index.unwrap_or_else(|| panic!("{role:?} は作られない"))] = true;
        }
    }
    for (role, seen) in all.iter().zip(seen) {
        assert!(seen, "{role:?} はどこにも出ない");
    }
}

/// 最初の画面は、範囲を選ぶボタン1つだけが大きい。
#[test]
fn first_screen_has_one_big_button() {
    let model = model(Settings::default(), State::Idle);
    let layout = Layout::of(&model);
    assert_eq!(layout.rect(Role::Primary).map(|r| r.w), Some(308));
    assert_eq!(layout.rect(Role::PickRegion), None);
    assert_eq!(Spec::of(Role::Primary, &model).spoken, "範囲を選択");
}

/// 読み上げる文字は、値まで含む。押す部品には必ず付いている。
#[test]
fn buttons_speak_their_value() {
    for model in models() {
        for (role, _) in Layout::of(&model).items {
            let spec = Spec::of(role, &model);
            let silent = matches!(
                role.class(),
                Class::Panel | Class::Slider | Class::Edit | Class::Text | Class::HotKey
            );
            assert!(silent || !spec.spoken.is_empty(), "{role:?}");
        }
    }
    let model = model(Settings::default(), State::Idle);
    let spoken = |role| Spec::of(role, &model).spoken;
    assert_eq!(spoken(Role::Switch(Switch::Sound)), "音を鳴らす: オン");
    assert_eq!(spoken(Role::List(List::Hold)), "通知するまでの時間: 1秒");
    assert_eq!(
        spoken(Role::List(List::Trigger)),
        "通知する条件: 画面が変化したとき"
    );
    assert_eq!(spoken(Role::Intensity(Level::Normal)), "標準: 選択中");
}

/// 赤い点と、赤い字で書く理由は、キーボードで移れる部品か、その欄の名前の読み上げでも分かる。
#[test]
fn problems_are_spoken() {
    let mut model = model(Settings::default(), State::Idle);
    let spoken = |model: &Model, role| Spec::of(role, model).spoken;
    assert_eq!(spoken(&model, Role::Settings), "設定");
    model.remarks.taken_hotkeys = vec![HotkeySlot::Pick];
    assert_eq!(spoken(&model, Role::Settings), "設定: 問題があります");
    let name = Role::HotKeyName(HotkeySlot::Pick);
    assert_eq!(
        spoken(&model, name),
        "範囲を選択: ほかのアプリで使用されています。"
    );
    model.page = Some(Page::Watch);
    assert_eq!(spoken(&model, Role::Settings), "設定: 開いています");
    let tab = Role::Tab(Page::General);
    assert_eq!(spoken(&model, tab), "全般: 問題があります");
    model.remarks.save = Some(text::save_error(SaveError::NotWritable));
    assert_eq!(spoken(&model, tab), "全般: 問題があります");
    model.page = Some(Page::General);
    let [what, next] = text::save_error(SaveError::NotWritable);
    assert_eq!(spoken(&model, tab), format!("全般: 選択中: {what}{next}"));

    let name = Role::InputName(Input::Wav);
    assert_eq!(spoken(&model, name), "ファイル");
    model.settings.notify.sound.kind = SoundKind::Wav;
    model.remarks.wav = Some(WavError::NotLocalPath);
    let reason = text::wav_error(WavError::NotLocalPath);
    assert_eq!(spoken(&model, name), format!("ファイル: {reason}"));
}

/// 色で監視するときは、どの色かを、選ぶ前にも監視中にも見せる。
#[test]
fn the_color_is_shown_next_to_the_condition() {
    let mut settings = Settings::default();
    settings.watch_mut().region = Some(Rect::new(0, 0, 64, 32));
    let color = settings.watch().color;
    for (trigger, expected) in [(Trigger::Change, None), (Trigger::ColorIn, Some(color))] {
        settings.watch_mut().trigger = trigger;
        let of = |role, state| Spec::of(role, &model(settings.clone(), state)).skin;
        let Skin::Select(Select { color, .. }) = of(Role::List(List::Trigger), State::Idle) else {
            panic!("条件の欄ではない");
        };
        assert_eq!(color, expected);
        let Skin::Line(Line { color, .. }) = of(Role::Detail(0), State::Watching) else {
            panic!("1行の文ではない");
        };
        assert_eq!(color, expected);
        // 問題の文には付けない。
        let mut model = model(settings.clone(), State::Watching);
        model.face.detail = Detail::Problem(text::flash_reduced());
        let Skin::Line(Line { color, .. }) = Spec::of(Role::Detail(0), &model).skin else {
            panic!("1行の文ではない");
        };
        assert_eq!(color, None);
    }
}

/// 監視する色を変えたら、条件の札も描き直す。描き直すかは、見た目の値が変わったかで決まる。
#[test]
fn changing_the_color_redraws_the_condition_tile() {
    let mut model = model(Settings::default(), State::Idle);
    let tile = |model: &Model| Spec::of(Role::Trigger(Trigger::ColorIn), model);
    let before = tile(&model);
    model.settings.watch_mut().color = Rgb::new(1, 2, 3);
    assert_ne!(tile(&model), before);
}

/// 問題があれば、「設定」と、そのタブに印を付ける。開いたら消え、欄の下に理由が出る。
#[test]
fn problems_lead_to_their_page() {
    let has_alarm = |role, model: &Model| {
        matches!(
            Spec::of(role, model).skin,
            Skin::Button(Button { alarm: true, .. }) | Skin::Tab { alarm: true, .. }
        )
    };
    let mut model = model(Settings::default(), State::Idle);
    assert!(!has_alarm(Role::Settings, &model));
    model.remarks.taken_hotkeys = vec![HotkeySlot::Toggle];
    assert!(has_alarm(Role::Settings, &model));
    model.page = Some(Page::Watch);
    assert!(has_alarm(Role::Tab(Page::General), &model));
    model.page = Some(Page::General);
    assert!(!has_alarm(Role::Tab(Page::General), &model));
    let row = |slot, model: &Model| match Spec::of(Role::HotKeyName(slot), model).skin {
        Skin::Row(row) => (row.note, row.alarm),
        other => panic!("{other:?}"),
    };
    assert_eq!(row(HotkeySlot::Pick, &model), ("", false));
    assert_eq!(row(HotkeySlot::Toggle, &model), (label::KEY_TAKEN, true));
    // 入力し直している間は、古い理由を出さない。
    model.editing_hotkey = Some(HotkeySlot::Toggle);
    assert_eq!(row(HotkeySlot::Toggle, &model), ("", false));
    // WAV を使わないなら、ファイルがなくても問題ではない。
    model.remarks = Remarks {
        wav: Some(WavError::NotFound),
        ..Default::default()
    };
    assert_eq!(model.problem_page(), None);
    model.settings.notify.sound.kind = SoundKind::Wav;
    assert_eq!(model.problem_page(), Some(Page::Notify));
}

/// タブは、Ctrl+Tab で端から端へ回る。
#[test]
fn tabs_wrap_around() {
    for page in Page::ALL {
        assert_eq!(page.next(false).next(true), page);
    }
    assert_eq!(Page::General.next(false), Page::Watch);
}

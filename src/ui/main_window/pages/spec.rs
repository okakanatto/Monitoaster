//! 部品の見た目と読み上げ方([`Spec`])を、画面に映すもの([`Model`])から決める。
//!
//! 部品を足したら、[`Spec::of`] に1行足す。中身を組み立てる関数は、下に [`Spec::of`] と同じ順で並べる。

#![forbid(unsafe_code)]

use super::super::fields::{Input, List, Switch};
use super::{Model, Page, Remark, Role};
use crate::config::{Settings, Watch};
use crate::face::{Detail, Face, Primary, Tone};
use crate::history::Entry;
use crate::hotkey::HotkeySlot;
use crate::text::{self, label};
use crate::types::{EffectKind, Rgb, Trigger};
use crate::ui::parts::controls::{Button, Row, Select, Trailing, Weight};
use crate::ui::parts::glyph::Glyph;
use crate::ui::parts::panels::{Headline, Line, LineTone};

/// 部品の見た目。
#[derive(Clone, Debug, PartialEq)]
pub enum Skin {
    /// 描くものがない(OS が描く部品、上半分)。
    Plain,
    /// ボタン。
    Button(Button),
    /// 名前と値を並べた欄。
    Select(Select),
    /// 設定の行。
    Row(Row),
    /// 横に並んだ切り替えの1つ。
    Segment { text: &'static str, on: bool },
    /// タブ。`alarm` なら、問題の印を付ける。
    Tab {
        text: &'static str,
        on: bool,
        alarm: bool,
    },
    /// 条件の札。色の条件では、絵に `color` を使う。
    Trigger {
        trigger: Trigger,
        color: Rgb,
        on: bool,
    },
    /// エフェクトの札。
    Effect { kind: EffectKind, on: bool },
    /// エフェクトの札の「再生」。
    Play(EffectKind),
    /// 直した方がよい問題。
    Remark(String),
    /// 見出し。
    Headline(Headline),
    /// 1行の文。
    Line(Line),
    /// 履歴。
    History(Vec<Entry>),
}

/// 部品1つの、見た目と読み上げ方。前と違うときだけ描き直す。
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    /// 見た目。
    pub skin: Skin,
    /// 読み上げる文字。
    pub spoken: String,
    /// 使えるか。
    pub enabled: bool,
}

impl Spec {
    /// 使える部品。
    fn new(skin: Skin, spoken: impl Into<String>) -> Self {
        Self {
            skin,
            spoken: spoken.into(),
            enabled: true,
        }
    }

    /// 今の画面での、`role` の見た目を決める。
    pub fn of(role: Role, model: &Model) -> Self {
        let Model { settings, face, .. } = model;
        let (watch, effects) = (settings.watch(), &settings.effects);
        let spec = match role {
            Role::Stage | Role::Dial(_) | Role::Input(_) | Role::HotKey(_) | Role::LicenseText => {
                Self::new(Skin::Plain, "")
            }
            Role::Headline => headline(face),
            Role::Detail(index) => detail(index, model),
            Role::Remark(remark) => remark_text(remark, model),
            Role::History => history(&model.history),

            Role::ChangeCondition => button(None, label::CHANGE_CONDITION, Weight::Link),
            Role::LessSensitive => button(None, label::LESS_SENSITIVE, Weight::Link),
            Role::PickRegion => button(Some(Glyph::Range), label::PICK_OTHER, Weight::Outline),
            Role::Primary => primary_button(face.primary),
            Role::Test => button(Some(Glyph::Bell), label::TEST, Weight::Bare),
            Role::Settings => settings_button(model),
            Role::ClosePane => close_button(),
            Role::PlaySound => button(Some(Glyph::Play), label::PLAY, Weight::Outline),
            Role::Licenses => {
                let text = if model.licenses {
                    label::CLOSE
                } else {
                    label::LICENSES
                };
                button(None, text, Weight::Outline)
            }

            Role::Tab(page) => tab(page, model),
            Role::Trigger(trigger) => trigger_tile(trigger, watch),
            Role::Effect(kind) => effect_tile(kind, effects.selected.contains(&kind)),
            Role::Play(kind) => play_badge(kind),
            Role::After(after) => {
                segment(text::after_detect_name(after), watch.after_detect == after)
            }
            Role::Intensity(level) => {
                segment(text::intensity_name(level), effects.intensity == level)
            }

            Role::List(List::Trigger) => trigger_select(model),
            Role::List(List::Color) => color_row(model),
            Role::List(List::Hold) => choice_row(label::HOLD, List::Hold.value(settings)),
            Role::List(List::SoundKind) => {
                choice_row(label::SOUND_KIND, List::SoundKind.value(settings))
            }
            Role::Switch(switch) => switch_row(switch, settings),
            Role::DialName(dial) => name_row(dial.name()),
            Role::InputName(Input::Wav) => wav_row(model),
            Role::InputName(Input::Message) => name_row(Input::Message.name()),
            Role::HotKeyName(slot) => hotkey_row(slot, model),
        };
        Self {
            enabled: is_enabled(role, settings),
            ..spec
        }
    }
}

/// 今の設定で意味がある部品か。ないものは灰色にする。
fn is_enabled(role: Role, settings: &Settings) -> bool {
    match role {
        Role::Dial(dial) | Role::DialName(dial) => dial.is_enabled(settings),
        Role::Input(input) | Role::InputName(input) => input.is_enabled(settings),
        Role::Switch(switch) => switch.is_enabled(settings),
        Role::List(List::SoundKind) | Role::PlaySound => settings.notify.sound.enabled,
        _ => true,
    }
}

// ---- 文 ------------------------------------------------------------------------------------

fn headline(face: &Face) -> Spec {
    let clock = face.elapsed.clone().unwrap_or_default();
    let spoken = format!("{} {clock}", face.headline);
    let headline = Headline {
        mark: face.has_mark.then_some(face.tone),
        text: face.headline.clone(),
        clock,
    };
    Spec::new(Skin::Headline(headline), spoken.trim_end())
}

/// 見出しの下の文。`index` は何行目か(0 が1行目)。
fn detail(index: usize, model: &Model) -> Spec {
    let face = &model.face;
    let (text, tone) = match (&face.detail, index) {
        (Detail::Lines(lines), i) => (lines[i].clone(), LineTone::Plain),
        (Detail::Problem(lines), i) => (lines[i].clone(), LineTone::Error),
        (Detail::TooEarly(first), 0) => (first.clone(), LineTone::Plain),
        (Detail::TooEarly(_), _) => (label::TOO_EARLY.to_owned(), LineTone::Small),
        // この間は、文の代わりに条件の選択を置く。
        (Detail::Condition, _) => (String::new(), LineTone::Plain),
    };
    // 監視中は、どの色を監視しているかを1行目の後ろに見せる。
    let color = model
        .chosen_color()
        .filter(|_| index == 0 && tone == LineTone::Plain && face.tone == Tone::Watching);
    let spoken = text.clone();
    Spec::new(Skin::Line(Line { text, tone, color }), spoken)
}

fn remark_text(remark: Remark, model: &Model) -> Spec {
    let text = match remark {
        Remark::Wav => model.wav_problem().unwrap_or_default().to_owned(),
        Remark::Save => model.remarks.save.clone().unwrap_or_default().join("\n"),
    };
    Spec::new(Skin::Remark(text.clone()), text)
}

fn history(entries: &[Entry]) -> Spec {
    let lines = entries.iter().map(|entry| {
        let (what, more) = text::history_entry(entry.what);
        format!("{} {what} {more}", text::clock(entry.at))
    });
    let spoken = lines.collect::<Vec<_>>().join("\n");
    Spec::new(Skin::History(entries.to_vec()), spoken)
}

// ---- ボタン --------------------------------------------------------------------------------

fn button(glyph: Option<Glyph>, text: &'static str, weight: Weight) -> Spec {
    let button = Button {
        glyph,
        text,
        weight,
        alarm: false,
    };
    Spec::new(Skin::Button(button), text)
}

fn primary_button(primary: Primary) -> Spec {
    let weight = match primary {
        Primary::Pick | Primary::Start | Primary::Again => Weight::Filled,
        Primary::Stop => Weight::Outline,
    };
    button(Some(Glyph::of_primary(primary)), primary.text(), weight)
}

/// 「設定」。閉じている間は、中に問題があれば印を付ける。
fn settings_button(model: &Model) -> Spec {
    let open = model.page.is_some();
    let button = Button {
        glyph: Some(Glyph::Settings),
        text: label::SETTINGS,
        weight: if open { Weight::Open } else { Weight::Bare },
        alarm: !open && model.problem_page().is_some(),
    };
    let name = if open {
        label::SETTINGS_OPEN
    } else {
        label::SETTINGS
    };
    let spoken = alarming(name.to_owned(), button.alarm);
    Spec::new(Skin::Button(button), spoken)
}

/// 設定を閉じる「×」。見た目は印だけなので、読み上げる文字を別に付ける。
fn close_button() -> Spec {
    let spec = button(Some(Glyph::Close), "", Weight::Bare);
    Spec {
        spoken: label::CLOSE.to_owned(),
        ..spec
    }
}

// ---- タブ、札、切り替え --------------------------------------------------------------------

fn tab(page: Page, model: &Model) -> Spec {
    let text = label::TABS[page.index()];
    let on = model.page == Some(page);
    let alarm = !on && model.problem_page() == Some(page);
    // 設定を保存できない理由は、どの欄のものでもない。出しているタブの名前に足して読み上げる。
    let save = model.remarks.save.as_ref().map(|lines| lines.concat());
    let save = save.filter(|_| on && page == Page::General);
    let name = alarming(chosen(text, on), alarm);
    let spoken = with_problem(&name, save.as_deref());
    Spec::new(Skin::Tab { text, on, alarm }, spoken)
}

fn trigger_tile(trigger: Trigger, watch: &Watch) -> Spec {
    let (color, on) = (watch.color, watch.trigger == trigger);
    let spoken = chosen(text::trigger_name(trigger), on);
    Spec::new(Skin::Trigger { trigger, color, on }, spoken)
}

fn effect_tile(kind: EffectKind, on: bool) -> Spec {
    let spoken = format!("{}: {}", text::effect_name(kind), on_or_off(on));
    Spec::new(Skin::Effect { kind, on }, spoken)
}

fn play_badge(kind: EffectKind) -> Spec {
    let spoken = format!("{} {}", text::effect_name(kind), label::PLAY);
    Spec::new(Skin::Play(kind), spoken)
}

fn segment(text: &'static str, on: bool) -> Spec {
    Spec::new(Skin::Segment { text, on }, chosen(text, on))
}

// ---- 値を選ぶ欄と、設定の行 ----------------------------------------------------------------

/// 停止中に、見出しの下に出す条件の選択。
fn trigger_select(model: &Model) -> Spec {
    let value = List::Trigger.value(&model.settings);
    let spoken = format!("{}: {value}", label::CONDITION);
    let color = model.chosen_color();
    // 色の見本を置くと、長い名前は入らない。
    let name = if color.is_some() {
        label::CONDITION_SHORT
    } else {
        label::CONDITION
    };
    Spec::new(Skin::Select(Select { name, value, color }), spoken)
}

fn choice_row(title: &'static str, value: String) -> Spec {
    let spoken = format!("{title}: {value}");
    Spec::new(Skin::Row(Row::new(title, Trailing::Choice(value))), spoken)
}

fn color_row(model: &Model) -> Spec {
    let settings = &model.settings;
    // 範囲がなければ、クリックする画像もない。
    let note = if model.face.primary == Primary::Pick {
        label::COLOR_NOTE_LATER
    } else {
        label::COLOR_NOTE
    };
    let color = Trailing::Color(settings.watch().color);
    let spoken = format!("{}: {}", label::COLOR, List::Color.value(settings));
    Spec::new(Skin::Row(Row::new(label::COLOR, color).note(note)), spoken)
}

fn switch_row(switch: Switch, settings: &Settings) -> Spec {
    let (title, note) = switch.name();
    let on = switch.is_on(settings);
    let spoken = format!("{title}: {}\n{note}", on_or_off(on));
    let row = Row::new(title, Trailing::Switch(on)).note(note);
    Spec::new(Skin::Row(row), spoken.trim_end())
}

/// すぐ後に置く、スライダーか入力欄の名前。
fn name_row(name: &'static str) -> Spec {
    Spec::new(Skin::Row(Row::new(name, Trailing::None)), name)
}

/// WAV ファイルの欄の名前。使えないファイルなら、理由も読み上げる。理由を書いた [`Remark::Wav`] には、フォーカスが
/// 移らないため。
fn wav_row(model: &Model) -> Spec {
    let name = Input::Wav.name();
    Spec {
        spoken: with_problem(name, model.wav_problem()),
        ..name_row(name)
    }
}

/// ショートカットキーの欄の名前。使えないキーなら、理由を下に赤い字で書く。
fn hotkey_row(slot: HotkeySlot, model: &Model) -> Spec {
    let title = match slot {
        HotkeySlot::Pick => label::SHORTCUT_PICK,
        HotkeySlot::Toggle => label::SHORTCUT_TOGGLE,
    };
    let problem = model.hotkey_problem(slot);
    let row = Row {
        alarm: problem.is_some(),
        ..Row::new(title, Trailing::None).note(problem.unwrap_or_default())
    };
    Spec::new(Skin::Row(row), with_problem(title, problem))
}

// ---- 読み上げ ------------------------------------------------------------------------------

fn on_or_off(on: bool) -> &'static str {
    if on { label::ON } else { label::OFF }
}

/// 欄やタブの名前の読み上げ。問題があれば、理由を足す。
fn with_problem(name: &str, problem: Option<&str>) -> String {
    match problem {
        Some(problem) => format!("{name}: {problem}"),
        None => name.to_owned(),
    }
}

/// 赤い点の付いた部品の読み上げ。問題があることを言葉で足す。
fn alarming(spoken: String, alarm: bool) -> String {
    if alarm {
        format!("{spoken}: {}", label::ALARM)
    } else {
        spoken
    }
}

/// 選べる部品の読み上げ。選んであることを言葉で足す。
fn chosen(text: &str, on: bool) -> String {
    if on {
        format!("{text}: {}", label::CHOSEN)
    } else {
        text.to_owned()
    }
}

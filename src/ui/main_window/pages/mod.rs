//! メインウィンドウの部品を、どこに、どんな見た目で置くか。
//!
//! 画面に映すもの([`Model`])だけから、置き場所([`Layout`])と見た目([`Spec`])を決める。コントロールには
//! 触れない。部品を作って動かすのは親のモジュール、描くのは [`parts`](crate::ui::parts)。

#![forbid(unsafe_code)]

mod layout;
mod spec;

use super::fields::{Dial, Input, List, Switch};
use crate::config::Settings;
use crate::face::Face;
use crate::history::Entry;
use crate::hotkey::HotkeySlot;
use crate::text::{self, Lines, label};
use crate::types::{AfterDetect, Choice, EffectKind, Level, Rgb, SoundKind, Trigger};
use crate::wavfile::WavError;

pub use self::layout::{CLIENT, Decor, Layout, PANE_W, STAGE};
pub use self::spec::{Skin, Spec};

/// 設定のタブ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Watch,
    Effects,
    Notify,
    History,
    General,
}

impl Page {
    /// 並び順([`label::TABS`] と同じ)。
    pub const ALL: [Self; 5] = [
        Self::Watch,
        Self::Effects,
        Self::Notify,
        Self::History,
        Self::General,
    ];

    fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }

    /// 次のタブ。`back` なら前。
    pub fn next(self, back: bool) -> Self {
        let step = if back { Self::ALL.len() - 1 } else { 1 };
        Self::ALL[(self.index() + step) % Self::ALL.len()]
    }
}

/// 部品の役割。1つの値が、1つのコントロールに当たる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// 上半分。
    Stage,
    /// 見出しと時計。
    Headline,
    /// 見出しの下の文。0 が1行目。
    Detail(usize),
    /// 「条件を変更」。
    ChangeCondition,
    /// 「感度を下げて再開」。
    LessSensitive,
    /// 「範囲を変更」。
    PickRegion,
    /// 右の大きいボタン。
    Primary,
    /// 「通知をテスト」。
    Test,
    /// 「設定」。
    Settings,
    /// 設定のタブ。
    Tab(Page),
    /// 設定を閉じる。
    ClosePane,
    /// 条件の札。
    Trigger(Trigger),
    /// スライダーの名前。読み上げるソフトは、すぐ後の部品の名前とみなす。
    DialName(Dial),
    /// スライダー。
    Dial(Dial),
    /// 押すと一覧が開く部品。条件の選択だけは、設定の中ではなく、停止中の見出しの下に置く。
    List(List),
    /// オンとオフの行。
    Switch(Switch),
    /// 「通知したあと」の切り替え。
    After(AfterDetect),
    /// エフェクトの札の「再生」。
    Play(EffectKind),
    /// エフェクトの札。
    Effect(EffectKind),
    /// 強さの切り替え。
    Intensity(Level),
    /// 音の「再生」。
    PlaySound,
    /// 入力欄の名前。
    InputName(Input),
    /// 入力欄。
    Input(Input),
    /// 直した方がよい問題。欄の下などに出す。
    Remark(Remark),
    /// 履歴。
    History,
    /// ショートカットキーの欄の名前と、使えない理由。
    HotKeyName(HotkeySlot),
    /// ショートカットキーの欄。
    HotKey(HotkeySlot),
    /// 「ライセンス」。
    Licenses,
    /// ライセンスの本文。
    LicenseText,
}

/// 直した方がよい問題の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remark {
    /// WAV ファイルを使えない。
    Wav,
    /// 設定を保存できない。
    Save,
}

/// 部品の種類。どのコントロールで作るかが決まる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// 押す部品。
    Button,
    /// 描くだけの部品。
    Panel,
    /// すぐ後の部品の名前。
    Name,
    /// スライダー。
    Slider,
    /// 1行の入力欄。
    Edit,
    /// 複数行の、読むだけの欄。
    Text,
    /// ショートカットキーの欄。
    HotKey,
}

impl Role {
    /// すべての部品。Tab キーで進む順。
    pub fn all() -> Vec<Self> {
        let mut all = vec![
            Self::Stage,
            Self::Headline,
            Self::Detail(0),
            Self::Detail(1),
            Self::List(List::Trigger),
            Self::ChangeCondition,
            Self::LessSensitive,
            Self::PickRegion,
            Self::Primary,
            Self::Test,
            Self::Settings,
        ];
        all.extend(Page::ALL.map(Self::Tab));
        all.push(Self::ClosePane);

        all.extend(Trigger::ALL.iter().map(|t| Self::Trigger(*t)));
        all.extend([
            Self::DialName(Dial::Sensitivity),
            Self::Dial(Dial::Sensitivity),
            Self::List(List::Color),
            Self::DialName(Dial::ColorMargin),
            Self::Dial(Dial::ColorMargin),
            Self::List(List::Hold),
        ]);
        all.extend(AfterDetect::ALL.iter().map(|a| Self::After(*a)));
        all.push(Self::Switch(Switch::FixedPlace));

        // 「再生」は札の上に重ねるので、札より先に作って手前に置く。
        for kind in EffectKind::ALL {
            all.extend([Self::Play(*kind), Self::Effect(*kind)]);
        }
        all.extend(Level::ALL.iter().map(|l| Self::Intensity(*l)));
        all.push(Self::Switch(Switch::ReduceFlash));

        all.extend([
            Self::Switch(Switch::Sound),
            Self::List(List::SoundKind),
            Self::PlaySound,
            Self::DialName(Dial::Volume),
            Self::Dial(Dial::Volume),
            Self::InputName(Input::Wav),
            Self::Input(Input::Wav),
            Self::Remark(Remark::Wav),
            Self::Switch(Switch::Banner),
            Self::InputName(Input::Message),
            Self::Input(Input::Message),
            Self::Switch(Switch::Repeat),
            Self::Switch(Switch::QuietWhenFullScreen),
            Self::Switch(Switch::WindowsNotification),
        ]);
        all.push(Self::History);
        all.push(Self::LicenseText);
        for slot in HotkeySlot::ALL {
            all.extend([Self::HotKeyName(slot), Self::HotKey(slot)]);
        }
        all.extend([
            Self::Switch(Switch::ShowFrame),
            Self::Switch(Switch::HideFromCapture),
            Self::Switch(Switch::KeepRunning),
            Self::Remark(Remark::Save),
            Self::Licenses,
        ]);
        all
    }

    /// 部品の種類。
    pub fn class(self) -> Class {
        match self {
            Self::Stage | Self::Headline | Self::Detail(_) | Self::Remark(_) | Self::History => {
                Class::Panel
            }
            Self::DialName(_) | Self::InputName(_) | Self::HotKeyName(_) => Class::Name,
            Self::Dial(_) => Class::Slider,
            Self::Input(_) => Class::Edit,
            Self::LicenseText => Class::Text,
            Self::HotKey(_) => Class::HotKey,
            _ => Class::Button,
        }
    }
}

/// 直した方がよい問題。app が調べて渡し、直るまで出し続ける。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Remarks {
    /// ほかのアプリが使っていて、登録できなかったショートカットキー。
    pub taken_hotkeys: Vec<HotkeySlot>,
    /// 設定を保存できない理由。
    pub save: Option<Lines>,
    /// WAV ファイルを使えない理由。
    pub wav: Option<WavError>,
}

/// 画面に映すもののすべて。同じ値からは、いつも同じ画面ができる。
#[derive(Clone, Debug)]
pub struct Model {
    /// 設定。
    pub settings: Settings,
    /// 状態の見た目。
    pub face: Face,
    /// 履歴。新しい順。
    pub history: Vec<Entry>,
    /// 問題。
    pub remarks: Remarks,
    /// 開いている設定のタブ。閉じていれば `None`。
    pub page: Option<Page>,
    /// ライセンスの本文を出しているか。
    pub licenses: bool,
    /// 入力中のショートカットキーの欄。
    pub editing_hotkey: Option<HotkeySlot>,
    /// 入力されたキーを使えない理由。
    pub refused_hotkey: Option<(HotkeySlot, &'static str)>,
}

impl Model {
    /// 利用者が指定した色。色で監視する条件のときだけ。
    fn chosen_color(&self) -> Option<Rgb> {
        let watch = self.settings.watch();
        watch.is_by_color().then_some(watch.color)
    }

    /// ショートカットキーの欄の下に出す問題。
    fn hotkey_problem(&self, slot: HotkeySlot) -> Option<&'static str> {
        if let Some((refused, reason)) = self.refused_hotkey
            && refused == slot
        {
            return Some(reason);
        }
        // 入力中は、app がショートカットキーの登録を外している。欄を離れると、登録し直した結果が届く。
        let taken = self.remarks.taken_hotkeys.contains(&slot);
        (taken && self.editing_hotkey != Some(slot)).then_some(label::KEY_TAKEN)
    }

    /// WAV ファイルを鳴らす設定なのに、そのファイルを使えない理由。
    pub fn wav_problem(&self) -> Option<&'static str> {
        let sound = &self.settings.notify.sound;
        let uses = sound.enabled && sound.kind == SoundKind::Wav;
        self.remarks.wav.filter(|_| uses).map(text::wav_error)
    }

    /// 直した方がよい問題のあるタブ。複数あれば、並びで先の方。
    pub fn problem_page(&self) -> Option<Page> {
        if self.wav_problem().is_some() {
            return Some(Page::Notify);
        }
        let has_bad_hotkey = HotkeySlot::ALL
            .into_iter()
            .any(|slot| self.hotkey_problem(slot).is_some());
        (has_bad_hotkey || self.remarks.save.is_some()).then_some(Page::General)
    }
}

#[cfg(test)]
mod tests;

//! 設定の項目: 名前、今の値、選べるもの、値の変え方。
//! 見た目を決める pages と、操作を受けるメインウィンドウが使う。コントロールには触れない。

#![forbid(unsafe_code)]

use crate::config::{HOLD_CHOICES, MAX_MESSAGE_CHARS, STEPS, Settings, VOLUME_RANGE};
use crate::text::{self, label};
use crate::types::{Choice, EffectKind, Rgb, SoundKind, Trigger};
use crate::wavfile;

/// オンとオフを切り替える項目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    FixedPlace,
    ReduceFlash,
    Sound,
    Banner,
    Repeat,
    QuietWhenFullScreen,
    WindowsNotification,
    ShowFrame,
    HideFromCapture,
    KeepRunning,
}

impl Switch {
    /// 名前と補足。
    pub fn name(self) -> (&'static str, &'static str) {
        match self {
            Self::FixedPlace => (label::FIXED, label::FIXED_NOTE),
            Self::ReduceFlash => (label::REDUCE_FLASH, ""),
            Self::Sound => (label::SOUND, ""),
            Self::Banner => (label::BANNER, ""),
            Self::Repeat => (label::REPEAT, ""),
            Self::QuietWhenFullScreen => (label::QUIET, ""),
            Self::WindowsNotification => (label::WINDOWS_NOTICE, label::WINDOWS_NOTICE_NOTE),
            Self::ShowFrame => (label::SHOW_FRAME, ""),
            Self::HideFromCapture => (label::HIDE_FROM_CAPTURE, ""),
            Self::KeepRunning => (label::KEEP_RUNNING, label::KEEP_RUNNING_NOTE),
        }
    }

    /// 値の場所。読む場所と書き換える場所が食い違わないよう、並べて書く。
    fn place(self) -> SwitchPlace {
        let at = |read, edit| SwitchPlace { read, edit };
        match self {
            Self::FixedPlace => at(
                |s| s.watch().fixed_place,
                |s| &mut s.watch_mut().fixed_place,
            ),
            Self::ReduceFlash => at(|s| s.effects.reduce_flash, |s| &mut s.effects.reduce_flash),
            Self::Sound => at(|s| s.notify.sound.enabled, |s| &mut s.notify.sound.enabled),
            Self::Banner => at(
                |s| s.notify.banner.enabled,
                |s| &mut s.notify.banner.enabled,
            ),
            Self::Repeat => at(
                |s| s.notify.repeat_until_closed,
                |s| &mut s.notify.repeat_until_closed,
            ),
            Self::QuietWhenFullScreen => at(
                |s| s.notify.quiet_when_full_screen,
                |s| &mut s.notify.quiet_when_full_screen,
            ),
            Self::WindowsNotification => at(
                |s| s.notify.windows_notification,
                |s| &mut s.notify.windows_notification,
            ),
            Self::ShowFrame => at(|s| s.general.show_frame, |s| &mut s.general.show_frame),
            Self::HideFromCapture => at(
                |s| s.general.hide_from_capture,
                |s| &mut s.general.hide_from_capture,
            ),
            Self::KeepRunning => at(
                |s| s.general.keep_running_when_closed,
                |s| &mut s.general.keep_running_when_closed,
            ),
        }
    }

    /// オンか。
    pub fn is_on(self, s: &Settings) -> bool {
        (self.place().read)(s)
    }

    /// 切り替える。
    pub fn flip(self, s: &mut Settings) {
        let value = (self.place().edit)(s);
        *value = !*value;
    }

    /// 今の設定で意味があるか。なければ灰色にする。
    pub fn is_enabled(self, s: &Settings) -> bool {
        match self {
            // 閉じるバナーがなければ、繰り返しを止める相手がない。
            Self::Repeat => s.notify.banner.enabled,
            _ => true,
        }
    }
}

/// 設定の中の、オンとオフの値1つの場所。
struct SwitchPlace {
    read: fn(&Settings) -> bool,
    edit: fn(&mut Settings) -> &mut bool,
}

/// 一覧から1つ選ぶ項目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Trigger,
    Color,
    Hold,
    SoundKind,
}

impl List {
    /// 選べるものの名前と、今選んであるか。
    pub fn choices(self, s: &Settings) -> Vec<(String, bool)> {
        let watch = s.watch();
        match self {
            Self::Trigger => names(text::trigger_name, watch.trigger),
            Self::SoundKind => names(text::sound_name, s.notify.sound.kind),
            Self::Hold => HOLD_CHOICES
                .iter()
                .map(|ms| (text::hold_name(*ms), *ms == watch.hold()))
                .collect(),
            Self::Color => text::COLORS
                .iter()
                .map(|(name, [r, g, b])| ((*name).to_owned(), Rgb::new(*r, *g, *b) == watch.color))
                .collect(),
        }
    }

    /// 今の値の名前。
    pub fn value(self, s: &Settings) -> String {
        match self {
            Self::Trigger => text::trigger_name(s.watch().trigger).to_owned(),
            Self::SoundKind => text::sound_name(s.notify.sound.kind).to_owned(),
            Self::Hold => text::hold_name(s.watch().hold()),
            Self::Color => self
                .choices(s)
                .into_iter()
                .find_map(|(name, on)| on.then_some(name))
                // 画像から選んだ色には、名前がない。
                .unwrap_or_else(|| s.watch().color.to_hex()),
        }
    }

    /// `index` 番目を選ぶ。
    pub fn apply(self, index: usize, s: &mut Settings) {
        match self {
            Self::Trigger => store(&mut s.watch_mut().trigger, Trigger::ALL.get(index)),
            Self::SoundKind => store(&mut s.notify.sound.kind, SoundKind::ALL.get(index)),
            Self::Hold => store(s.watch_mut().hold_mut(), HOLD_CHOICES.get(index)),
            Self::Color => {
                let color = text::COLORS
                    .get(index)
                    .map(|(_, [r, g, b])| Rgb::new(*r, *g, *b));
                store(&mut s.watch_mut().color, color.as_ref());
            }
        }
    }
}

fn names<C: Choice>(name: fn(C) -> &'static str, now: C) -> Vec<(String, bool)> {
    C::ALL
        .iter()
        .map(|c| (name(*c).to_owned(), *c == now))
        .collect()
}

fn store<T: Copy>(target: &mut T, value: Option<&T>) {
    if let Some(value) = value {
        *target = *value;
    }
}

/// スライダーで決める項目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dial {
    Sensitivity,
    ColorMargin,
    Volume,
}

impl Dial {
    /// いちばん大きい位置(いちばん小さい位置は 0)と、PageUp / PageDown で動く量。
    pub fn range(self) -> (u16, u16) {
        match self {
            Self::Sensitivity | Self::ColorMargin => (u16::from(STEPS.end() - STEPS.start()), 1),
            Self::Volume => (u16::from(*VOLUME_RANGE.end()), 10),
        }
    }

    /// 名前。
    pub fn name(self) -> &'static str {
        match self {
            Self::Sensitivity => label::SENSITIVITY,
            Self::ColorMargin => label::COLOR_MARGIN,
            Self::Volume => label::VOLUME,
        }
    }

    /// 両端の言葉。
    pub fn ends(self) -> [&'static str; 2] {
        match self {
            Self::Sensitivity => label::SENSITIVITY_ENDS,
            Self::ColorMargin => label::COLOR_MARGIN_ENDS,
            Self::Volume => ["", ""],
        }
    }

    /// 今の位置。
    pub fn position(self, s: &Settings) -> i32 {
        i32::from(match self {
            Self::Sensitivity => s.watch().sensitivity - STEPS.start(),
            Self::ColorMargin => s.watch().color_margin - STEPS.start(),
            Self::Volume => s.notify.sound.volume,
        })
    }

    /// 位置を設定に入れる。範囲の外なら何もしない。
    pub fn apply(self, position: i32, s: &mut Settings) {
        let Ok(position) = u8::try_from(position) else {
            return;
        };
        let step = position.saturating_add(*STEPS.start());
        match self {
            Self::Sensitivity if STEPS.contains(&step) => s.watch_mut().sensitivity = step,
            Self::ColorMargin if STEPS.contains(&step) => s.watch_mut().color_margin = step,
            Self::Volume if VOLUME_RANGE.contains(&position) => s.notify.sound.volume = position,
            _ => {}
        }
    }

    /// 今の設定で意味があるか。
    pub fn is_enabled(self, s: &Settings) -> bool {
        self != Self::Volume || s.notify.sound.enabled
    }
}

/// 文字を打つ項目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Message,
    Wav,
}

impl Input {
    /// 名前。
    pub fn name(self) -> &'static str {
        match self {
            Self::Message => label::MESSAGE,
            Self::Wav => label::WAV,
        }
    }

    /// 今の値。
    pub fn value(self, s: &Settings) -> &str {
        match self {
            Self::Message => &s.notify.banner.message,
            Self::Wav => &s.notify.sound.wav_path,
        }
    }

    /// 空のときに薄く出す文字。
    pub fn hint(self, s: &Settings) -> &'static str {
        match self {
            // 空のままなら、起きたことをそのまま書く。
            Self::Message => text::happened(s.watch().trigger, crate::session::Cause::Met),
            Self::Wav => label::WAV_HINT,
        }
    }

    /// 打った文字を設定に入れる。
    pub fn apply(self, input: &str, s: &mut Settings) {
        match self {
            Self::Message => {
                // 制御文字(表から貼ったタブなど)は空白にする。残すと、次に設定を読むとき、文が消える。
                // 欄の上限で、絵文字が半分だけ入ることがある(U+FFFD になって届く)。
                let whole = input.chars().filter(|c| *c != char::REPLACEMENT_CHARACTER);
                let clean = whole.map(|c| if c.is_control() { ' ' } else { c });
                s.notify.banner.message = clean.take(MAX_MESSAGE_CHARS).collect();
            }
            // 使えるパスかは、ファイルを読むときに確かめる。打っている途中のパスも、ここでは覚える。
            Self::Wav => s.notify.sound.wav_path = wavfile::clean_input(input).to_owned(),
        }
    }

    /// 今の設定で意味があるか。メッセージは、バナーのほかに Windows の通知やくす玉にも出るので、
    /// いつも変えられる。
    pub fn is_enabled(self, s: &Settings) -> bool {
        self != Self::Wav || s.notify.sound.enabled
    }
}

/// エフェクトを選ぶ、外す。並びはいつも [`EffectKind::ALL`] の順。
pub fn flip_effect(kind: EffectKind, s: &mut Settings) {
    let chosen = &mut s.effects.selected;
    let add = !chosen.contains(&kind);
    *chosen = EffectKind::ALL
        .iter()
        .copied()
        .filter(|k| if *k == kind { add } else { chosen.contains(k) })
        .collect();
}

/// 余計な通知のあとに、感度を下げて直せるか。
///
/// 「動きが止まったとき」では、下げると小さな動きを数えなくなり、かえって早く通知するので、勧めない。
pub fn can_lower_sensitivity(s: &Settings) -> bool {
    s.watch().trigger == Trigger::Change && s.watch().sensitivity > *STEPS.start()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 感度を下げて直せるのは、「画面が変化したとき」だけ。いちばん低ければ、もう下げられない。
    #[test]
    fn lowering_sensitivity_is_offered_only_when_it_helps() {
        let mut s = Settings::default();
        for trigger in Trigger::ALL {
            s.watch_mut().trigger = *trigger;
            assert_eq!(can_lower_sensitivity(&s), *trigger == Trigger::Change);
        }
        s.watch_mut().trigger = Trigger::Change;
        s.watch_mut().sensitivity = *STEPS.start();
        assert!(!can_lower_sensitivity(&s));
    }

    const SWITCHES: [Switch; 10] = [
        Switch::FixedPlace,
        Switch::ReduceFlash,
        Switch::Sound,
        Switch::Banner,
        Switch::Repeat,
        Switch::QuietWhenFullScreen,
        Switch::WindowsNotification,
        Switch::ShowFrame,
        Switch::HideFromCapture,
        Switch::KeepRunning,
    ];

    /// 切り替えは、その項目だけを変え、もう一度押すと元に戻る。
    #[test]
    fn switches_flip_one_setting() {
        let default = Settings::default();
        for switch in SWITCHES {
            let mut s = default.clone();
            switch.flip(&mut s);
            assert_ne!(s, default, "{switch:?}");
            for other in SWITCHES {
                let changed = other.is_on(&s) != other.is_on(&default);
                assert_eq!(changed, other == switch, "{switch:?} {other:?}");
            }
            switch.flip(&mut s);
            assert_eq!(s, default);
        }
    }

    /// 一覧は、どれを選んでも印がそれに付き、名前もそれになる。ない番号では変わらない。
    #[test]
    fn lists_select_what_was_chosen() {
        for list in [List::Trigger, List::Color, List::Hold, List::SoundKind] {
            let mut s = Settings::default();
            for index in 0..list.choices(&s).len() {
                list.apply(index, &mut s);
                let items = list.choices(&s);
                let chosen: Vec<_> = (0..items.len()).filter(|i| items[*i].1).collect();
                assert_eq!(chosen, [index], "{list:?}");
                assert_eq!(list.value(&s), items[index].0);
            }
            let before = s.clone();
            list.apply(99, &mut s);
            assert_eq!(s, before);
        }
    }

    /// 通知するまでの時間は、「動きが止まったとき」と、ほかの条件とで分けて覚える。
    #[test]
    fn hold_belongs_to_the_condition() {
        let mut s = Settings::default();
        List::Hold.apply(2, &mut s);
        List::Trigger.apply(Trigger::Still.index(), &mut s);
        assert_eq!(List::Hold.value(&s), "10秒");
        List::Trigger.apply(Trigger::Change.index(), &mut s);
        assert_eq!(List::Hold.value(&s), "3秒");
    }

    /// スライダーは、端から端まで設定と往復する。範囲の外は無視する。
    #[test]
    fn dials_round_trip() {
        for dial in [Dial::Sensitivity, Dial::ColorMargin, Dial::Volume] {
            let mut s = Settings::default();
            let max = i32::from(dial.range().0);
            for position in 0..=max {
                dial.apply(position, &mut s);
                assert_eq!(dial.position(&s), position, "{dial:?}");
            }
            for wrong in [-1, max + 1, 1_000] {
                dial.apply(wrong, &mut s);
                assert_eq!(dial.position(&s), max);
            }
        }
    }

    /// 打った文字のうち、保存できないものは直して入れる。
    #[test]
    fn inputs_are_cleaned() {
        let mut s = Settings::default();
        Input::Message.apply(&format!("ビルド\t完了{}", "長".repeat(99)), &mut s);
        let message = Input::Message.value(&s);
        assert!(message.starts_with("ビルド 完了長"));
        assert_eq!(message.chars().count(), MAX_MESSAGE_CHARS);
        Input::Message.apply("完了\u{fffd}", &mut s);
        assert_eq!(Input::Message.value(&s), "完了");
        Input::Wav.apply(" \"C:\\音\\完了.wav\" ", &mut s);
        assert_eq!(Input::Wav.value(&s), "C:\\音\\完了.wav");
    }

    /// エフェクトは、押すたびに選ばれたり外れたりし、並びは一覧の順のまま。すべて外せる。
    #[test]
    fn effects_toggle_in_order() {
        let mut s = Settings::default();
        s.effects.selected.clear();
        for kind in EffectKind::ALL.iter().rev() {
            flip_effect(*kind, &mut s);
        }
        assert_eq!(s.effects.selected, EffectKind::ALL);
        for kind in EffectKind::ALL {
            flip_effect(*kind, &mut s);
        }
        assert!(s.effects.selected.is_empty());
    }
}

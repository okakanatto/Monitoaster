//! 設定。app が起動時に読み、変わるたびに保存する。ui が変え、detect の判定の設定もここから作る。
//!
//! - このファイル: 設定の型、既定値、受け付ける値の範囲
//! - `format`: 設定ファイルの形。文字列から読み、文字列に書く
//! - `store`: 設定ファイルの読み込みと保存。アプリの中で、ファイルに書くのはここだけ
//!
//! 設定ファイルは、壊れていたり書き換えられたりするので信頼しない。大きさに上限を設け、型と範囲を検証し、
//! 合わない項目は既定値にする。壊れていても起動する。OS に依存しない。

#![forbid(unsafe_code)]

mod format;
mod store;

use std::ops::RangeInclusive;

use crate::detect::{Params, Tint};
use crate::hotkey::{HotKey, HotkeySlot};
use crate::types::{AfterDetect, EffectKind, Level, Rect, Rgb, SoundKind, Trigger};

pub use format::LoadProblem;
pub use store::{SaveError, Store};

/// バナーのメッセージの長さの上限(文字)。
pub const MAX_MESSAGE_CHARS: usize = 40;

/// WAV ファイルのパスの長さの上限(文字)。
pub const MAX_PATH_CHARS: usize = 1024;

/// 「感度」と「似た色」の段階。まん中が既定。
pub const STEPS: RangeInclusive<u8> = 1..=5;

/// 通知するまでの時間として受け付ける値(ミリ秒)。画面では [`HOLD_CHOICES`] から選ぶ。
pub const HOLD_MS_RANGE: RangeInclusive<u32> = 0..=600_000;

/// 通知するまでの時間の選択肢(ミリ秒)。
pub const HOLD_CHOICES: [u32; 7] = [0, 1_000, 3_000, 10_000, 30_000, 60_000, 300_000];

/// 音量として受け付ける値(%)。
pub const VOLUME_RANGE: RangeInclusive<u8> = 0..=100;

/// バナーを閉じるまで繰り返し通知するときの間隔(ミリ秒)。
pub const REPEAT_MS: u32 = 30_000;

/// エフェクトで中心に使う色。
pub const ACCENT: Rgb = Rgb::new(0xff, 0xd4, 0x00);

/// 感度の段階ごとの、通知に要る変化の量(0.1% 単位)。低い方から。
///
/// 100% は「範囲の画素数」か [`FULL_PIXELS`] の少ない方なので、大きな範囲でも小さな変化で届く。
/// まん中の段階は、拡大率100%で120画素。標準の大きさ(9pt)の文字では、「実行中」が「完了」になると
/// 140〜300画素、数字が1つ変わると30〜70画素が変わるので、その間に置く。
const SENSITIVITY_PERMILLE: [u16; 5] = [100, 35, 12, 5, 2];

/// 指定した色の条件で、現れた・消えたとみなす量(0.1% 単位)。拡大率100%で20画素。標準の大きさの色付きの文字が
/// 2つあれば届く。
const COLOR_PERMILLE: u16 = 2;

/// 変化の量が100%になる画素数(拡大率100%のとき)。約100×100画素。
const FULL_PIXELS: u32 = 10_000;

/// 「同じ色」とみなす差(各成分)。圧縮された動画や、文字の縁のにじみの揺れを無視できる大きさ。
const TOLERANCE: u8 = 24;

/// 「似た色」の段階ごとの、指定した色とみなす差(各成分)。厳しい方から。[`TINTS`] が `None` の段階と、
/// 色合いで見分けられない色(白、黒、灰色、薄い色)で使う。
const COLOR_TOLERANCE: [u8; 5] = [12, 20, 32, 52, 76];

/// 「似た色」の段階ごとの、色合いの幅。いちばん厳しい段階では、色合いではなく、色そのもので見分ける。
///
/// まん中の段階は、よくある「成功」の緑(明るいものも暗いものも)や、縁のにじんだ小さな文字に届く。
/// 2つ目の数は、画素の鮮やかさの下限(指定色の鮮やかさに対する %)。鮮やかな指定色だけに効く。それほど鮮やかでない色では、
/// 黒や白の文字と取り違えないための下限(detect/color.rs)の方が大きい。
const TINTS: [Option<Tint>; 5] = [None, tint(26, 55), tint(60, 36), tint(75, 34), tint(92, 33)];

const fn tint(spread: u8, depth: u8) -> Option<Tint> {
    Some(Tint { spread, depth })
}

/// 設定のすべて。
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// 監視。今は常にちょうど1つ。あとで増やせるように、設定ファイルでも配列にしてある。
    pub watches: Vec<Watch>,
    pub effects: Effects,
    pub notify: Notify,
    pub general: General,
}

/// 監視1つ分の設定。画面の「監視」のタブ。
#[derive(Clone, Debug, PartialEq)]
pub struct Watch {
    /// 範囲。未選択なら `None`。
    pub region: Option<Rect>,
    /// 通知する条件。
    pub trigger: Trigger,
    /// 感度([`STEPS`])。大きいほど、小さな変化でも通知する。
    pub sensitivity: u8,
    /// 指定した色。
    pub color: Rgb,
    /// 「似た色」([`STEPS`])。大きいほど、離れた色も含める。
    pub color_margin: u8,
    /// 通知するまでの時間(ミリ秒)。「動きが止まったとき」以外の条件で使う。
    pub hold_ms: u32,
    /// 「動きが止まったとき」の、通知するまでの時間(ミリ秒)。途中で一瞬止まる処理が多く、長めに要るので分ける。
    pub still_ms: u32,
    /// 通知したあとの動き。
    pub after_detect: AfterDetect,
    /// ウィンドウを追わず、画面の同じ位置を監視する。
    pub fixed_place: bool,
}

/// エフェクトの設定。画面の「エフェクト」のタブ。
#[derive(Clone, Debug, PartialEq)]
pub struct Effects {
    /// 選んだエフェクト。重複なし、[`EffectKind`] の並び順。空ならエフェクトなし。
    pub selected: Vec<EffectKind>,
    pub intensity: Level,
    /// 点滅を減らす。
    pub reduce_flash: bool,
}

/// エフェクトのほかの、通知の設定。画面の「通知」のタブ。
#[derive(Clone, Debug, PartialEq)]
pub struct Notify {
    pub sound: Sound,
    pub banner: Banner,
    /// バナーを閉じるまで繰り返す([`REPEAT_MS`] ごと)。
    pub repeat_until_closed: bool,
    /// 全画面表示中は、音とエフェクトをオフにする。
    pub quiet_when_full_screen: bool,
    /// Windows の通知も表示する。
    pub windows_notification: bool,
}

/// 音の設定。
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub enabled: bool,
    pub kind: SoundKind,
    /// 音量(%)。合成した音にだけ効く。
    pub volume: u8,
    /// WAV ファイルのパス([`SoundKind::Wav`] のとき使う)。使う前に wavfile で確かめる。
    pub wav_path: String,
}

/// バナーの設定。
#[derive(Clone, Debug, PartialEq)]
pub struct Banner {
    pub enabled: bool,
    /// メッセージ([`MAX_MESSAGE_CHARS`] 文字まで)。空なら、起きたことをそのまま書く。
    pub message: String,
}

/// アプリ全体の設定。画面の「全般」のタブ。
#[derive(Clone, Debug, PartialEq)]
pub struct General {
    /// 監視中は範囲に枠を表示する。
    pub show_frame: bool,
    /// 画面共有や録画に表示しない。
    pub hide_from_capture: bool,
    /// ウィンドウを閉じても監視を続ける。
    pub keep_running_when_closed: bool,
    pub hotkeys: HotKeys,
}

/// ショートカットキー。`None` なら無効。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeys {
    /// 範囲を選択する。
    pub pick_region: Option<HotKey>,
    /// 監視を開始・停止する。
    pub toggle_watch: Option<HotKey>,
}

impl HotKeys {
    pub fn get(&self, slot: HotkeySlot) -> Option<HotKey> {
        match slot {
            HotkeySlot::Pick => self.pick_region,
            HotkeySlot::Toggle => self.toggle_watch,
        }
    }

    pub fn get_mut(&mut self, slot: HotkeySlot) -> &mut Option<HotKey> {
        match slot {
            HotkeySlot::Pick => &mut self.pick_region,
            HotkeySlot::Toggle => &mut self.toggle_watch,
        }
    }
}

impl Settings {
    /// 監視。今は1つだけなので、その1つを返す。
    pub fn watch(&self) -> &Watch {
        &self.watches[0]
    }

    /// 監視。今は1つだけなので、その1つを返す。
    pub fn watch_mut(&mut self) -> &mut Watch {
        &mut self.watches[0]
    }

    /// バナーに出すメッセージ。空欄(空白だけも含む)なら `None`。
    pub fn banner_message(&self) -> Option<&str> {
        let message = self.notify.banner.message.trim();
        (!message.is_empty()).then_some(message)
    }
}

/// 既定値。範囲は未選択。
impl Default for Settings {
    fn default() -> Self {
        Self {
            watches: vec![Watch {
                region: None,
                trigger: Trigger::Change,
                sensitivity: 3,
                color: Rgb::new(0x22, 0xaa, 0x44),
                color_margin: 3,
                hold_ms: 1_000,
                still_ms: 10_000,
                after_detect: AfterDetect::Stop,
                fixed_place: false,
            }],
            effects: Effects {
                selected: vec![
                    EffectKind::Toaster,
                    EffectKind::Cracker,
                    EffectKind::Confetti,
                    EffectKind::Fireworks,
                    EffectKind::Kusudama,
                    EffectKind::Sakura,
                ],
                intensity: Level::Normal,
                reduce_flash: false,
            },
            notify: Notify {
                sound: Sound {
                    enabled: true,
                    kind: SoundKind::Fanfare,
                    volume: 60,
                    wav_path: String::new(),
                },
                banner: Banner {
                    enabled: true,
                    message: String::new(),
                },
                repeat_until_closed: false,
                quiet_when_full_screen: true,
                windows_notification: false,
            },
            general: General {
                show_frame: true,
                hide_from_capture: true,
                keep_running_when_closed: false,
                hotkeys: HotKeys {
                    pick_region: HotKey::new(true, true, false, b'R'),
                    toggle_watch: HotKey::new(true, true, false, b'W'),
                },
            },
        }
    }
}

impl Watch {
    /// 判定(detect)に渡す値に直す。`dpi` は範囲のあるモニターの DPI。同じ文字でも、拡大率が高いほど多くの
    /// 画素が変わるので、変化の量が同じになるように合わせる。
    pub fn params(&self, dpi: u32) -> Params {
        let by_color = self.is_by_color();
        let index = |step: u8| usize::from(step.clamp(1, 5)) - 1;
        let permille = if by_color {
            COLOR_PERMILLE
        } else {
            SENSITIVITY_PERMILLE[index(self.sensitivity)]
        };
        let tolerance = if by_color {
            COLOR_TOLERANCE[index(self.color_margin)]
        } else {
            TOLERANCE
        };
        let scale = u64::from(dpi.clamp(96, 960));
        Params {
            trigger: self.trigger,
            tolerance,
            area_ratio: f64::from(permille) / 1000.0,
            full_pixels: (u64::from(FULL_PIXELS) * scale * scale / (96 * 96)) as u32,
            hold_ms: self.hold(),
            color: [self.color.r, self.color.g, self.color.b],
            tint: TINTS[index(self.color_margin)].filter(|_| by_color),
        }
    }

    /// 色を指定する条件か。
    pub fn is_by_color(&self) -> bool {
        matches!(self.trigger, Trigger::ColorIn | Trigger::ColorOut)
    }

    /// 今の条件での、通知するまでの時間(ミリ秒)。
    pub fn hold(&self) -> u32 {
        match self.trigger {
            Trigger::Still => self.still_ms,
            Trigger::Change | Trigger::ColorIn | Trigger::ColorOut => self.hold_ms,
        }
    }

    /// [`Self::hold`] の値を書き換えるための参照。
    pub fn hold_mut(&mut self) -> &mut u32 {
        match self.trigger {
            Trigger::Still => &mut self.still_ms,
            Trigger::Change | Trigger::ColorIn | Trigger::ColorOut => &mut self.hold_ms,
        }
    }
}

#[cfg(test)]
mod tests;

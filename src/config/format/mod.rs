//! 設定ファイルの形(JSON)。文字列から設定を読み([`parse`])、設定を文字列にする([`serialize`])。
//!
//! 項目を足すときは、型(mod.rs)、読む所(`read`)、書く所(`…Out`)の3か所を直す。忘れると、
//! 試験 `round_trips` が見つける。ファイルには触れない。

#![forbid(unsafe_code)]

use std::ops::RangeInclusive;

use serde::Serialize;
use serde_json::Value;

use super::{
    Effects, General, HOLD_MS_RANGE, MAX_MESSAGE_CHARS, MAX_PATH_CHARS, Notify, STEPS, Settings,
    VOLUME_RANGE, Watch,
};
use crate::hotkey::HotKey;
use crate::types::{Choice, EffectKind, MIN_REGION_SIZE, Rect, Rgb};

/// 設定ファイルの大きさの上限(バイト)。これを超えるファイルは使わず、既定値で起動する。
///
/// 上限+1バイトまで読んで、超えたかを見る。先に大きさを調べても、そのあとで増えることがあるため。
pub const MAX_FILE_BYTES: u64 = 64 * 1024;

/// 設定ファイルの形の番号。形を変えて古い版で読めなくなるときに上げる。
const VERSION: u32 = 1;

/// 監視する範囲の、左上の座標として受け付ける値。Windows の画面の座標は、これよりずっと狭い。
const REGION_POS_RANGE: RangeInclusive<i32> = -1_000_000..=1_000_000;

/// 監視する範囲の、幅と高さとして受け付ける値。下限は、画面で選べる最小の大きさ。
const REGION_SIZE_RANGE: RangeInclusive<i32> = MIN_REGION_SIZE..=65_535;

/// 監視する範囲の、画素数の上限。4K の画面4枚分ほど。これがないと、壊れた設定で大量のメモリを使う。
const MAX_REGION_PIXELS: i64 = 1 << 25;

/// 設定ファイルを使わず、既定値で起動した理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadProblem {
    /// 大きすぎる、壊れている。
    Broken,
    /// ファイルはあるのに開けない(ほかのプログラムが使っているなど)。中身は無事かもしれないので、
    /// 上書きしない。
    Unreadable,
    /// 知らない `version`。新しい版のファイルかもしれないので、上書きしない。
    UnknownVersion,
}

/// 設定の文字列を読む。壊れた項目は、その項目だけ既定値にする。
///
/// 全体が JSON のオブジェクトでなければ `Err(Broken)`、`version` が 1 でなければ
/// `Err(UnknownVersion)`。`version` がないものも、中身を保証できないので知らない版として扱う。
///
/// 先頭の BOM は読み飛ばす(メモ帳などで書き換えても読めるように)。
pub fn parse(text: &[u8]) -> Result<Settings, LoadProblem> {
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(LoadProblem::Broken);
    }
    let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
    let root: Value = serde_json::from_slice(text).map_err(|_| LoadProblem::Broken)?;
    if !root.is_object() {
        return Err(LoadProblem::Broken);
    }
    let root = Item(Some(&root));
    if root.get("version").number() != Some(f64::from(VERSION)) {
        return Err(LoadProblem::UnknownVersion);
    }

    let mut settings = Settings::default();
    // 使う監視は先頭の1つだけ。なければ、既定値のままの1つを使う。
    settings
        .watch_mut()
        .read(Item(root.get("watches").0.and_then(|w| w.get(0))));
    settings.effects.read(root.get("effects"));
    settings.notify.read(root.get("notify"));
    settings.general.read(root.get("general"));
    Ok(settings)
}

/// JSON の中の1項目。キーがない、親がオブジェクトでないときは `None`。
///
/// 値を読む関数は、型か範囲が合わなければ `None` を返すか、渡された変数を既定値のまま残す。
#[derive(Clone, Copy)]
struct Item<'a>(Option<&'a Value>);

impl<'a> Item<'a> {
    fn get(self, key: &str) -> Self {
        Self(self.0.and_then(|v| v.get(key)))
    }

    fn number(self) -> Option<f64> {
        self.0?.as_f64()
    }

    fn text(self) -> Option<&'a str> {
        self.0?.as_str()
    }

    /// 整数。小数点つきの数や、文字列の数字は受け付けない。
    fn integer<T: TryFrom<i64> + PartialOrd>(self, range: RangeInclusive<T>) -> Option<T> {
        let value = T::try_from(self.0?.as_i64()?).ok()?;
        range.contains(&value).then_some(value)
    }

    /// 秒の数を、ミリ秒に直す(四捨五入)。`range` はミリ秒の範囲。
    ///
    /// 範囲は四捨五入する前の値で確かめる(-0.0001 秒を 0 秒として受け付けないように)。
    fn seconds(self, range: RangeInclusive<u32>) -> Option<u32> {
        let ms = self.number()? * 1000.0;
        // 範囲の中と分かった値だけを整数に直すので、端で切り詰められることはない。
        (f64::from(*range.start())..=f64::from(*range.end()))
            .contains(&ms)
            .then(|| ms.round() as u32)
    }

    fn color(self) -> Option<Rgb> {
        Rgb::from_hex(self.text()?)
    }

    fn read_bool(self, out: &mut bool) {
        read(out, self.0.and_then(Value::as_bool));
    }

    fn read_choice<C: Choice>(self, out: &mut C) {
        read(out, self.text().and_then(C::from_key));
    }

    /// 自由に書ける文字列。長すぎるもの、制御文字を含むものは既定値にする。
    fn read_text(self, out: &mut String, max_chars: usize) {
        let text = self.text().filter(|t| is_acceptable(t, max_chars));
        read(out, text.map(str::to_owned));
    }

    /// 空文字列なら無効(`None`)。読めなければ既定値のまま。
    fn read_hotkey(self, out: &mut Option<HotKey>) {
        if let Some(text) = self.text() {
            if text.trim().is_empty() {
                *out = None;
            } else if let Some(key) = HotKey::parse(text) {
                *out = Some(key);
            }
        }
    }
}

/// 読めた値だけを書き込む。読めなければ `out` は既定値のまま。
fn read<T>(out: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *out = value;
    }
}

/// 長さが `max_chars` 文字以内で、制御文字(改行など)を含まない文字列か。
///
/// 合わないものは、途中で切り詰めずに捨てる。切れた文言やパスは、利用者が書いたものと別の意味になるため。
fn is_acceptable(text: &str, max_chars: usize) -> bool {
    text.chars().count() <= max_chars && !text.chars().any(char::is_control)
}

/// 書き出す文字列。読めない形のものは空にする(64KB を超えるファイルを作らないため)。
fn checked(text: &str, max_chars: usize) -> &str {
    if is_acceptable(text, max_chars) {
        text
    } else {
        ""
    }
}

impl Watch {
    fn read(&mut self, item: Item) {
        self.region = read_region(item.get("region"));
        item.get("trigger").read_choice(&mut self.trigger);
        read(
            &mut self.sensitivity,
            item.get("sensitivity").integer(STEPS),
        );
        read(&mut self.color, item.get("color").color());
        read(
            &mut self.color_margin,
            item.get("color_margin").integer(STEPS),
        );
        read(
            &mut self.hold_ms,
            item.get("hold_sec").seconds(HOLD_MS_RANGE),
        );
        read(
            &mut self.still_ms,
            item.get("still_sec").seconds(HOLD_MS_RANGE),
        );
        item.get("after_detect").read_choice(&mut self.after_detect);
        item.get("fixed_place").read_bool(&mut self.fixed_place);
    }
}

/// 監視する範囲。1つでも型や値が合わないものがあるか、広すぎれば、全体を未選択にする。一部だけを
/// 既定値で補うと、違う場所を監視してしまうため。
fn read_region(item: Item) -> Option<Rect> {
    let region = Rect::new(
        item.get("x").integer(REGION_POS_RANGE)?,
        item.get("y").integer(REGION_POS_RANGE)?,
        item.get("w").integer(REGION_SIZE_RANGE)?,
        item.get("h").integer(REGION_SIZE_RANGE)?,
    );
    (i64::from(region.w) * i64::from(region.h) <= MAX_REGION_PIXELS).then_some(region)
}

impl Effects {
    fn read(&mut self, item: Item) {
        read(&mut self.selected, read_effects(item.get("selected")));
        item.get("intensity").read_choice(&mut self.intensity);
        item.get("reduce_flash").read_bool(&mut self.reduce_flash);
    }
}

impl Notify {
    fn read(&mut self, item: Item) {
        let sound = item.get("sound");
        sound.get("enabled").read_bool(&mut self.sound.enabled);
        sound.get("kind").read_choice(&mut self.sound.kind);
        read(
            &mut self.sound.volume,
            sound.get("volume").integer(VOLUME_RANGE),
        );
        sound
            .get("wav_path")
            .read_text(&mut self.sound.wav_path, MAX_PATH_CHARS);

        let banner = item.get("banner");
        banner.get("enabled").read_bool(&mut self.banner.enabled);
        banner
            .get("message")
            .read_text(&mut self.banner.message, MAX_MESSAGE_CHARS);

        for (key, out) in [
            ("repeat_until_closed", &mut self.repeat_until_closed),
            ("quiet_when_full_screen", &mut self.quiet_when_full_screen),
            ("windows_notification", &mut self.windows_notification),
        ] {
            item.get(key).read_bool(out);
        }
    }
}

/// 選んだエフェクト。重複と知らない名前を除き、[`EffectKind`] の並び順にする。
///
/// 空の配列は「エフェクトなし」として受け取る。何か書いてあるのに1つも読めないときは、利用者が
/// なしを選んだわけではないので、壊れた項目とみなす。
fn read_effects(item: Item) -> Option<Vec<EffectKind>> {
    let listed = item.0?.as_array()?;
    let known: Vec<EffectKind> = EffectKind::ALL
        .iter()
        .copied()
        .filter(|kind| listed.iter().any(|v| v.as_str() == Some(kind.key())))
        .collect();
    (listed.is_empty() || !known.is_empty()).then_some(known)
}

impl General {
    fn read(&mut self, item: Item) {
        for (key, out) in [
            ("show_frame", &mut self.show_frame),
            ("hide_from_capture", &mut self.hide_from_capture),
            (
                "keep_running_when_closed",
                &mut self.keep_running_when_closed,
            ),
        ] {
            item.get(key).read_bool(out);
        }

        let hotkeys = item.get("hotkeys");
        hotkeys
            .get("pick_region")
            .read_hotkey(&mut self.hotkeys.pick_region);
        hotkeys
            .get("toggle_watch")
            .read_hotkey(&mut self.hotkeys.toggle_watch);
        // 同じ組み合わせは2つ目を登録できないので、後の方を無効にする。
        if self.hotkeys.toggle_watch == self.hotkeys.pick_region {
            self.hotkeys.toggle_watch = None;
        }
    }
}

/// 設定ファイルに書く文字列(人が読める字下げつきの JSON、末尾に改行)。
///
/// 長すぎる文字列と制御文字を含む文字列は空にして書く。書いたファイルが大きさの上限を超えると、
/// 次の起動で設定がすべて既定値に戻ってしまうため。
pub fn serialize(settings: &Settings) -> String {
    // 書き出しに失敗するのは文字列でないキーを持つ表だけで、この形にはない。
    let mut text = serde_json::to_string_pretty(&FileOut::from(settings)).unwrap_or_default();
    text.push('\n');
    text
}

/// 設定ファイルの形。フィールドの並び順が、そのままファイルの並び順になる。
#[derive(Serialize)]
struct FileOut<'a> {
    version: u32,
    watches: Vec<WatchOut>,
    effects: EffectsOut,
    notify: NotifyOut<'a>,
    general: GeneralOut,
}

#[derive(Serialize)]
struct WatchOut {
    region: Option<RegionOut>,
    trigger: &'static str,
    sensitivity: u8,
    color: String,
    color_margin: u8,
    hold_sec: f64,
    still_sec: f64,
    after_detect: &'static str,
    fixed_place: bool,
}

#[derive(Serialize)]
struct RegionOut {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

#[derive(Serialize)]
struct EffectsOut {
    selected: Vec<&'static str>,
    intensity: &'static str,
    reduce_flash: bool,
}

#[derive(Serialize)]
struct NotifyOut<'a> {
    sound: SoundOut<'a>,
    banner: BannerOut<'a>,
    repeat_until_closed: bool,
    quiet_when_full_screen: bool,
    windows_notification: bool,
}

#[derive(Serialize)]
struct SoundOut<'a> {
    enabled: bool,
    kind: &'static str,
    volume: u8,
    wav_path: &'a str,
}

#[derive(Serialize)]
struct BannerOut<'a> {
    enabled: bool,
    message: &'a str,
}

#[derive(Serialize)]
struct GeneralOut {
    show_frame: bool,
    hide_from_capture: bool,
    keep_running_when_closed: bool,
    hotkeys: HotKeysOut,
}

#[derive(Serialize)]
struct HotKeysOut {
    pick_region: String,
    toggle_watch: String,
}

impl<'a> From<&'a Settings> for FileOut<'a> {
    fn from(s: &'a Settings) -> Self {
        Self {
            version: VERSION,
            watches: s.watches.iter().map(WatchOut::from).collect(),
            effects: EffectsOut::from(&s.effects),
            notify: NotifyOut::from(&s.notify),
            general: GeneralOut::from(&s.general),
        }
    }
}

impl From<&Watch> for WatchOut {
    fn from(w: &Watch) -> Self {
        Self {
            region: w.region.map(|Rect { x, y, w, h }| RegionOut { x, y, w, h }),
            trigger: w.trigger.key(),
            sensitivity: w.sensitivity,
            color: w.color.to_hex(),
            color_margin: w.color_margin,
            hold_sec: f64::from(w.hold_ms) / 1000.0,
            still_sec: f64::from(w.still_ms) / 1000.0,
            after_detect: w.after_detect.key(),
            fixed_place: w.fixed_place,
        }
    }
}

impl From<&Effects> for EffectsOut {
    fn from(e: &Effects) -> Self {
        Self {
            selected: e.selected.iter().map(|kind| kind.key()).collect(),
            intensity: e.intensity.key(),
            reduce_flash: e.reduce_flash,
        }
    }
}

impl<'a> From<&'a Notify> for NotifyOut<'a> {
    fn from(n: &'a Notify) -> Self {
        Self {
            sound: SoundOut {
                enabled: n.sound.enabled,
                kind: n.sound.kind.key(),
                volume: n.sound.volume,
                wav_path: checked(&n.sound.wav_path, MAX_PATH_CHARS),
            },
            banner: BannerOut {
                enabled: n.banner.enabled,
                message: checked(&n.banner.message, MAX_MESSAGE_CHARS),
            },
            repeat_until_closed: n.repeat_until_closed,
            quiet_when_full_screen: n.quiet_when_full_screen,
            windows_notification: n.windows_notification,
        }
    }
}

impl From<&General> for GeneralOut {
    fn from(g: &General) -> Self {
        let text = |key: Option<HotKey>| key.map(|k| k.to_string()).unwrap_or_default();
        Self {
            show_frame: g.show_frame,
            hide_from_capture: g.hide_from_capture,
            keep_running_when_closed: g.keep_running_when_closed,
            hotkeys: HotKeysOut {
                pick_region: text(g.hotkeys.pick_region),
                toggle_watch: text(g.hotkeys.toggle_watch),
            },
        }
    }
}

#[cfg(test)]
mod tests;

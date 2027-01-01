//! 画面に出す文言のすべて。ui、face、app などは、文言を自分で持たず、ここから取る。
//!
//! 言葉の決まり:
//!
//! - 使う語は、範囲、監視、通知、感度、エフェクト、バナー、停止中、監視中、一時停止中。同じものを別の語で
//!   呼ばない。
//! - ボタンは「〜を〜」(範囲を選択、監視を開始)。切り替えは「〜する」で、オンのときの動きを書く。
//!   どちらも句点を付けない。見出し(状態と、起きたこと)にも付けない。
//! - 説明、状態、エラーは「です・ます」で、句点を付ける。起きたことと、次にどうなるかを書く。
//! - 仕組みの言葉と内部の数値を出さない。避ける語は、下の単体テストにある。
//!
//! OS に依存しない。

#![forbid(unsafe_code)]

use crate::config::{LoadProblem, SaveError};
use crate::health::Trouble;
use crate::history::What;
use crate::session::{Cause, Detection, PauseReason};
use crate::types::{AfterDetect, ClockTime, EffectKind, Level, SoundKind, Trigger};
use crate::wavfile::WavError;

/// アプリの名前。
pub const APP_NAME: &str = "Monitoaster";

/// 2行までの文。1行は全角22字まで(メインウィンドウの幅に入る長さ)。
pub type Lines = [String; 2];

pub fn lines(first: &str, second: &str) -> Lines {
    [first.to_owned(), second.to_owned()]
}

// ---- 条件 ----

/// 通知する条件の名前。
pub fn trigger_name(t: Trigger) -> &'static str {
    match t {
        Trigger::Change => "画面が変化したとき",
        Trigger::Still => "動きが止まったとき",
        Trigger::ColorIn => "指定した色が表示されたとき",
        Trigger::ColorOut => "指定した色が消えたとき",
    }
}

/// 通知したときの見出し。起きたことをそのまま書く。
pub fn happened(t: Trigger, cause: Cause) -> &'static str {
    match (cause, t) {
        (Cause::Closed, _) => "ウィンドウが閉じました",
        (Cause::Met, Trigger::Change) => "画面が変化しました",
        (Cause::Met, Trigger::Still) => "動きが止まりました",
        (Cause::Met, Trigger::ColorIn) => "色が表示されました",
        (Cause::Met, Trigger::ColorOut) => "色が消えました",
    }
}

/// 監視中の説明。何が起きると通知するか。
pub fn will_notify(t: Trigger) -> &'static str {
    match t {
        Trigger::Change => "画面が変化すると通知します。",
        Trigger::Still => "動きが止まると通知します。",
        Trigger::ColorIn => "指定した色が表示されると通知します。",
        Trigger::ColorOut => "指定した色が消えると通知します。",
    }
}

/// 条件の前提がまだそろっていないときの説明。前提のない条件では空。
pub fn not_yet(t: Trigger) -> &'static str {
    match t {
        Trigger::Change => "",
        Trigger::Still => "画面が動き始めるのを待っています。",
        Trigger::ColorIn => "表示中の色がいったん消えるのを待っています。",
        Trigger::ColorOut => "指定した色が表示されるのを待っています。",
    }
}

/// 条件がそろい始めて、続くかを確かめている間の見出し。
pub fn happening(t: Trigger) -> &'static str {
    match t {
        Trigger::Change => "変化しています",
        Trigger::Still => "動きが止まっています",
        Trigger::ColorIn => "色が表示されています",
        Trigger::ColorOut => "色が消えています",
    }
}

/// 続くかを確かめている間の説明。
pub fn until_notified(t: Trigger, hold_ms: u32) -> String {
    let what = match t {
        Trigger::Change => "変化",
        Trigger::Still => "動きが止まった状態",
        Trigger::ColorIn => "色が表示された状態",
        Trigger::ColorOut => "色が消えた状態",
    };
    format!("{what}が{}続くと通知します。", hold_name(hold_ms))
}

/// グラフの線の説明。
pub fn graph_line(t: Trigger) -> &'static str {
    match t {
        Trigger::Change | Trigger::ColorIn => "点線を超えると通知します。",
        Trigger::Still | Trigger::ColorOut => "点線を下回ると通知します。",
    }
}

/// 通知するまでの時間の名前。
pub fn hold_name(ms: u32) -> String {
    match (ms / 60_000, ms % 60_000) {
        (0, 0) => "すぐ".to_owned(),
        (minutes, 0) => format!("{minutes}分"),
        (0, _) => format!("{}秒", seconds(ms)),
        (minutes, rest) => format!("{minutes}分{}秒", seconds(rest)),
    }
}

/// 秒。端数は、要る桁だけを書く。
fn seconds(ms: u32) -> String {
    let text = format!("{}.{:03}", ms / 1000, ms % 1000);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// 通知したあとの動きの名前。
pub fn after_detect_name(a: AfterDetect) -> &'static str {
    match a {
        AfterDetect::Stop => "監視を停止",
        AfterDetect::Continue => "監視を続ける",
    }
}

// ---- 選択肢の名前 ----

/// エフェクトの名前。
pub fn effect_name(k: EffectKind) -> &'static str {
    match k {
        EffectKind::Toaster => "トースター",
        EffectKind::Cracker => "クラッカー",
        EffectKind::Confetti => "紙吹雪",
        EffectKind::Fireworks => "花火",
        EffectKind::Kusudama => "くす玉",
        EffectKind::Sakura => "桜吹雪",
        EffectKind::Balloons => "風船",
        EffectKind::Bubbles => "シャボン玉",
        EffectKind::Coins => "コイン",
        EffectKind::Hearts => "ハート",
        EffectKind::Stamp => "スタンプ",
        EffectKind::Meteor => "流れ星",
        EffectKind::Snow => "雪",
        EffectKind::Spotlight => "スポットライト",
        EffectKind::Flash => "フラッシュ",
        EffectKind::Neon => "ネオン",
    }
}

/// 音の種類の名前。
pub fn sound_name(k: SoundKind) -> &'static str {
    match k {
        SoundKind::Pop => "クラッカー",
        SoundKind::Fanfare => "ファンファーレ",
        SoundKind::Chime => "チャイム",
        SoundKind::DrumRoll => "ドラムロール",
        SoundKind::Beep => "電子音",
        SoundKind::Wav => "WAVファイル",
    }
}

/// エフェクトの強さの名前。
pub fn intensity_name(l: Level) -> &'static str {
    match l {
        Level::Low => "弱",
        Level::Normal => "標準",
        Level::High => "強",
    }
}

/// 名前で選べる色。まだ画面に出ていない色も選べるようにする。
pub const COLORS: [(&str, [u8; 3]); 6] = [
    ("赤", [0xdc, 0x35, 0x45]),
    ("オレンジ", [0xf2, 0x7d, 0x16]),
    ("黄", [0xf5, 0xc5, 0x18]),
    ("緑", [0x28, 0xa7, 0x45]),
    ("青", [0x1f, 0x6f, 0xeb]),
    ("紫", [0x8b, 0x5c, 0xd6]),
];

// ---- 時間 ----

/// 長さ。`45秒` / `12分34秒` / `1時間5分`。端数は切り捨てる。
pub fn duration(ms: u64) -> String {
    let total = ms / 1000;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}時間{minutes}分")
    } else if minutes > 0 {
        format!("{minutes}分{seconds}秒")
    } else {
        format!("{seconds}秒")
    }
}

/// 進んでいく時計。`0:05` / `12:34` / `1:42:08`。
pub fn stopwatch(ms: u64) -> String {
    let total = ms / 1000;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// 時刻。`14:32:10`。
pub fn clock(t: ClockTime) -> String {
    format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)
}

/// 範囲の大きさ。`340 × 128`。
pub fn size_label(w: i32, h: i32) -> String {
    format!("{w} × {h}")
}

// ---- 状態 ----

/// 範囲が未選択のときの見出し。
pub const NO_REGION: &str = "監視する範囲を選択してください";

/// [`NO_REGION`] の説明。何をするアプリかを、最初の画面で伝える。
pub fn no_region_detail() -> Lines {
    lines(
        "選択した範囲の表示が変わると、",
        "音とエフェクトで通知します。",
    )
}

/// 前に選んだ範囲が、画面の外にある。
pub const REGION_OFF_SCREEN: &str = "範囲が画面の外にあります";

/// [`REGION_OFF_SCREEN`] の説明。
pub const PICK_AGAIN: &str = "範囲を選択し直してください。";

// 状態の名前。見出しと、ウィンドウの題名に使う。
pub const STOPPED: &str = "停止中";
pub const WATCHING: &str = "監視中";
pub const PAUSED: &str = "一時停止中";

/// 範囲の一部だけが隠れているときの説明。
pub const PARTLY_HIDDEN: &str = "一部が隠れています。見える部分を監視中です。";

/// 画面のロックやディスプレイの構成の変更で、監視できない間があったときの説明。
pub const MISSED_WHILE_AWAY: &str = "監視できなかった時間があります。";

/// 一時停止の理由と、どうすれば再開するか。
pub fn pause_lines(r: PauseReason) -> Lines {
    let (reason, next) = match r {
        PauseReason::Window(Trouble::Covered) => (
            "範囲がほかのウィンドウに隠れています。",
            "見えるようになると、自動で再開します。",
        ),
        PauseReason::Window(Trouble::Minimized) => (
            "ウィンドウが最小化されています。",
            "元に戻すと、自動で再開します。",
        ),
        PauseReason::Window(Trouble::OtherDesktop) => (
            "ウィンドウが別のデスクトップにあります。",
            "切り替えると、自動で再開します。",
        ),
        PauseReason::Window(Trouble::Moved) => (
            "ウィンドウを移動しています。",
            "移動が終わると、自動で再開します。",
        ),
        PauseReason::Window(Trouble::Resized) => (
            "ウィンドウのサイズを変更しています。",
            "変更が終わると、自動で再開します。",
        ),
        PauseReason::Window(Trouble::OutOfWindow) => (
            "ウィンドウが小さくなり、範囲が見えません。",
            "大きくすると、自動で再開します。",
        ),
        PauseReason::Window(Trouble::OffScreen) => (
            "範囲が画面の外に出ました。",
            "画面の中に戻ると、自動で再開します。",
        ),
        PauseReason::Window(Trouble::Unreadable) => {
            ("画面を読み取れません。", "読み取れると、自動で再開します。")
        }
        // スリープや、リモートデスクトップの切断でもここに来る。
        PauseReason::Away => (
            "画面のロックやスリープで中断しました。",
            "元に戻ると、自動で再開します。",
        ),
        PauseReason::Returning => ("まもなく再開します。", ""),
        PauseReason::DisplayChanged => ("画面の構成が変わりました。", "まもなく再開します。"),
    };
    lines(reason, next)
}

/// 通知したあとの説明。`stopped` は、監視も終わったか。
pub fn notified(d: &Detection, stopped: bool) -> String {
    let at = clock(d.at);
    if stopped {
        format!("{at}に通知し、監視を停止しました。")
    } else {
        format!("{at}に通知しました。")
    }
}

/// 全画面表示中なので、音とエフェクトを出さなかったときの説明。
pub const QUIET: &str = "全画面表示中のため、バナーだけ表示しました。";

/// バナーを閉じるまで繰り返し通知している間の説明。その間は監視を休んでいる。
pub const CLOSE_TO_RESUME: &str = "バナーを閉じると、監視を再開します。";

/// 通知したあとも監視を続けているときの、前の通知の説明。
pub fn last_notified(d: &Detection) -> String {
    format!("前回の通知: {} ({}回目)", clock(d.at), d.count)
}

/// ウィンドウの題名。タスクバーでも状態が分かるように、状態を先に書く。
pub fn window_title(state: &str) -> String {
    if state.is_empty() {
        APP_NAME.to_owned()
    } else {
        format!("{state} - {APP_NAME}")
    }
}

/// 履歴の1件の、題と補足。補足がなければ空。
pub fn history_entry(what: What) -> (&'static str, String) {
    match what {
        What::Started => ("監視を開始しました", String::new()),
        What::Stopped => ("監視を停止しました", String::new()),
        What::Notified(headline, ms) => (headline, format!("監視時間 {}", duration(ms))),
        What::Paused(reason) => {
            let [reason, _] = pause_lines(reason);
            ("監視を一時停止しました", reason)
        }
        What::Resumed => ("監視を再開しました", String::new()),
    }
}

// ---- 通知 ----

/// Windows の通知1件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// 題。
    pub title: String,
    /// 本文。
    pub body: String,
}

/// バナーの2行目。`14:32:10 (監視時間 12分34秒)`。続けて監視するときは `14:32:10 (3回目、監視時間 12分34秒)`。
pub fn banner_detail(d: &Detection, after: AfterDetect) -> String {
    let count = match after {
        AfterDetect::Stop => String::new(),
        AfterDetect::Continue => format!("{}回目、", d.count),
    };
    let time = duration(d.elapsed_ms);
    format!("{} ({count}監視時間 {time})", clock(d.at))
}

/// テストのバナーの2行目。
pub const BANNER_TEST: &str = "これはテストです。";

// ---- エラー ----

/// エフェクトを描画できなかったときの説明。
pub fn effects_unavailable() -> Lines {
    lines("エフェクトを表示できません。", "バナーで通知します。")
}

/// 通知の手段がすべてオフなので、「通知をテスト」を押しても何も起きないときの説明。
pub fn nothing_enabled() -> Lines {
    lines(
        "通知がすべてオフになっています。",
        "設定でオンにしてください。",
    )
}

/// 「点滅を減らす」がオンなので、フラッシュの「再生」を押しても何も出さなかったときの説明。
pub fn flash_reduced() -> Lines {
    lines(
        "フラッシュは表示されません。",
        "点滅を減らす設定がオンになっています。",
    )
}

/// WAV ファイルを使えない理由。欄のすぐ下に出す。
pub fn wav_error(e: WavError) -> &'static str {
    match e {
        WavError::Empty => "ファイルを指定してください。",
        WavError::NotLocalPath => "C:\\ などから始まる場所を指定してください。",
        WavError::Network => "ネットワーク上のファイルは使用できません。",
        WavError::Link => "この場所のファイルは使用できません。",
        WavError::NotWav => "WAV形式のファイルを指定してください。",
        WavError::NotFound => "ファイルを開けません。",
        WavError::TooLarge => "5MBを超えるファイルは使用できません。",
        WavError::Unplayable => "この形式のWAVファイルは使用できません。",
    }
}

/// WAV ファイルを鳴らせず、代わりの音を鳴らしたときの説明。
pub fn wav_unplayable(e: WavError) -> Lines {
    lines("音のファイルを再生できません。", wav_error(e))
}

/// 設定ファイルを使わず、既定値で起動した理由。
pub fn load_problem(p: LoadProblem) -> Lines {
    match p {
        LoadProblem::Broken => lines("設定を読み込めませんでした。", "初期設定で起動しました。"),
        LoadProblem::Unreadable => lines(
            "設定ファイルを開けませんでした。",
            "変更した設定は保存されません。",
        ),
        LoadProblem::UnknownVersion => lines(
            "設定ファイルのバージョンが違います。",
            "変更した設定は保存されません。",
        ),
    }
}

/// 設定を保存できない理由。
pub fn save_error(e: SaveError) -> Lines {
    let reason = match e {
        SaveError::NotWritable => "フォルダーに書き込めません。",
        SaveError::ReadOnly => "設定ファイルが読み取り専用です。",
        SaveError::Unreadable => "設定ファイルを開けませんでした。",
        SaveError::UnknownVersion => "設定ファイルのバージョンが違います。",
    };
    lines("設定を保存できません。", reason)
}

// ---- いつも同じ文字 ----

/// ボタン、項目の名前、補足。
pub mod label {
    /// 範囲がないときの、いちばん大きいボタン。
    pub const PICK: &str = "範囲を選択";
    /// 範囲があるときに、「監視を開始」の左に出すボタン。
    pub const PICK_OTHER: &str = "範囲を変更";
    pub const START: &str = "監視を開始";
    pub const STOP: &str = "監視を停止";
    pub const AGAIN: &str = "もう一度監視";
    pub const TEST: &str = "通知をテスト";
    pub const SETTINGS: &str = "設定";
    /// 設定を開いている間の「設定」。読み上げに使う。
    pub const SETTINGS_OPEN: &str = "設定: 開いています";
    pub const CLOSE: &str = "閉じる";

    /// 停止中の画面に出す、条件の選択。
    pub const CONDITION: &str = "通知する条件";
    pub const CONDITION_SHORT: &str = "条件";
    /// 通知したあとの画面に出す。早すぎた、関係のない変化だった、などのときに直せるように。
    pub const TOO_EARLY: &str = "不要な通知の場合:";
    pub const CHANGE_CONDITION: &str = "条件を変更";
    pub const LESS_SENSITIVE: &str = "感度を下げて再開";

    /// グラフの両端。
    pub const MINUTE_AGO: &str = "1分前";
    pub const NOW: &str = "現在";

    /// 設定のタブ。
    pub const TABS: [&str; 5] = ["監視", "エフェクト", "通知", "履歴", "全般"];

    pub const SENSITIVITY: &str = "感度";
    pub const SENSITIVITY_ENDS: [&str; 2] = ["低", "高"];
    pub const SENSITIVITY_NOTE: &str = "高くすると、小さな変化でも通知します。";
    /// 条件が「動きが止まったとき」の場合の、[`SENSITIVITY_NOTE`]。
    pub const SENSITIVITY_NOTE_STILL: &str = "高くすると、小さな動きが続く間は通知しません。";
    pub const COLOR: &str = "色";
    pub const COLOR_NOTE: &str = "左の画像をクリックして選ぶこともできます。";
    /// 範囲が未選択で、まだ画像がないときの、[`COLOR_NOTE`]。
    pub const COLOR_NOTE_LATER: &str = "範囲を選択すると、画像から色を選べます。";
    pub const COLOR_MARGIN: &str = "似た色";
    pub const COLOR_MARGIN_ENDS: [&str; 2] = ["含めない", "含める"];
    pub const HOLD: &str = "通知するまでの時間";
    pub const AFTER: &str = "通知したあと";
    pub const FIXED: &str = "画面の同じ位置を監視する";
    pub const FIXED_NOTE: &str = "オフのときは、ウィンドウと一緒に範囲も移動します。";

    pub const EFFECTS_NOTE: &str = "選択したエフェクトから、毎回ランダムに表示します。";
    pub const NO_EFFECTS_NOTE: &str = "エフェクトは表示されません。";
    pub const INTENSITY: &str = "強さ";
    pub const REDUCE_FLASH: &str = "点滅を減らす";
    /// エフェクトや音を、1つだけ試すボタン。
    pub const PLAY: &str = "再生";

    pub const SOUND: &str = "音を鳴らす";
    pub const SOUND_KIND: &str = "種類";
    pub const VOLUME: &str = "音量";
    pub const WAV: &str = "ファイル";
    pub const WAV_HINT: &str = "ファイルをここにドラッグ";
    pub const BANNER: &str = "バナーを表示する";
    pub const MESSAGE: &str = "メッセージ";
    pub const REPEAT: &str = "バナーを閉じるまで30秒ごとに通知する";
    pub const QUIET: &str = "全画面表示中は音とエフェクトをオフにする";
    pub const WINDOWS_NOTICE: &str = "Windowsの通知も表示する";
    pub const WINDOWS_NOTICE_NOTE: &str = "タスクバーの右端の「^」の中にアイコンを表示します。";

    pub const NO_HISTORY: &str = "履歴はありません。";
    pub const HISTORY_NOTE: &str = "履歴は、アプリを終了すると削除されます。";

    pub const SHORTCUTS: &str = "ショートカットキー";
    pub const SHORTCUT_PICK: &str = "範囲を選択";
    pub const SHORTCUT_TOGGLE: &str = "監視を開始 / 停止";
    /// ショートカットキーの欄のすぐ下。
    pub const KEY_TAKEN: &str = "ほかのアプリで使用されています。";
    pub const KEY_REFUSED: &str = "このキーは使用できません。";
    pub const KEY_ALONE: &str = "Ctrl+Altと一緒に押してください。";
    pub const KEY_CLASH: &str = "もう一方と同じキーは使用できません。";
    pub const SHOW_FRAME: &str = "監視中は範囲に枠を表示する";
    pub const HIDE_FROM_CAPTURE: &str = "エフェクトやバナーを画面共有に表示しない";
    pub const KEEP_RUNNING: &str = "Monitoasterを閉じても監視を続ける";
    pub const KEEP_RUNNING_NOTE: &str = "タスクバーの右端の「^」の中にアイコンを表示します。\n終了するには、アイコンを右クリックします。";
    pub const VERSION: &str = concat!("バージョン ", env!("CARGO_PKG_VERSION"));
    pub const LICENSES: &str = "ライセンス";
    pub const SETTINGS_FILE: &str = "設定ファイル: ";

    /// スイッチの値。読み上げに使う。
    pub const ON: &str = "オン";
    pub const OFF: &str = "オフ";
    /// 赤い点の意味。読み上げに使う。
    pub const ALARM: &str = "問題があります";
    /// 選んであるもの。読み上げに使う。
    pub const CHOSEN: &str = "選択中";

    /// タスクバーの右端のアイコンのメニュー。
    pub const MENU_OPEN: &str = "開く";
    pub const MENU_EXIT: &str = "終了";

    /// 範囲の選択中の案内。1行ずつ。
    pub const PICK_GUIDE: [&str; 3] = [
        "監視する範囲をドラッグして選択してください。",
        "ウィンドウをクリックすると、全体を選択します。Escキーでキャンセルします。",
        "矢印キーで移動し、スペースキーで始点を、Enterキーで範囲を決めることもできます。",
    ];
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Choice;

    const AT: ClockTime = ClockTime {
        hour: 14,
        minute: 2,
        second: 9,
    };

    /// 監視を始めて12分34秒後の、14:02:09 の通知。
    const DETECTION: Detection = Detection {
        at: AT,
        elapsed_ms: 754_999,
        count: 3,
        cause: Cause::Met,
    };

    const TROUBLES: [Trouble; 8] = [
        Trouble::Covered,
        Trouble::Minimized,
        Trouble::OtherDesktop,
        Trouble::Moved,
        Trouble::Resized,
        Trouble::OutOfWindow,
        Trouble::OffScreen,
        Trouble::Unreadable,
    ];

    fn pause_reasons() -> Vec<PauseReason> {
        let mut all: Vec<_> = TROUBLES.into_iter().map(PauseReason::Window).collect();
        all.extend([
            PauseReason::Away,
            PauseReason::Returning,
            PauseReason::DisplayChanged,
        ]);
        all
    }

    /// 範囲の選択の案内とグラフの説明も、文なので句点で終える。
    #[test]
    fn guides_end_with_a_period() {
        let graph = Trigger::ALL.iter().map(|t| graph_line(*t));
        for text in graph.chain(label::PICK_GUIDE) {
            assert!(text.ends_with('。'), "{text}");
        }
    }

    /// 繰り返しの間隔を変えたら、文言も変える。
    #[test]
    fn repeat_label_tells_the_interval() {
        let seconds = crate::config::REPEAT_MS / 1_000;
        assert!(label::REPEAT.contains(&format!("{seconds}秒ごと")));
    }

    /// 全角を1、半角を0.5と数えた長さ。
    fn width(text: &str) -> f32 {
        text.chars()
            .map(|c| if c.is_ascii() { 0.5 } else { 1.0 })
            .sum()
    }

    /// メインウィンドウの2行に出す文のすべて。
    fn all_lines() -> Vec<String> {
        let mut all = vec![
            PICK_AGAIN.to_owned(),
            PARTLY_HIDDEN.to_owned(),
            MISSED_WHILE_AWAY.to_owned(),
            QUIET.to_owned(),
            CLOSE_TO_RESUME.to_owned(),
            notified(&DETECTION, true),
            notified(&DETECTION, false),
            last_notified(&DETECTION),
        ];
        for t in Trigger::ALL {
            all.push(will_notify(*t).to_owned());
            all.push(not_yet(*t).to_owned());
            for hold in crate::config::HOLD_CHOICES {
                all.push(until_notified(*t, hold));
            }
        }
        for two in [
            no_region_detail(),
            effects_unavailable(),
            nothing_enabled(),
            flash_reduced(),
        ] {
            all.extend(two);
        }
        for reason in pause_reasons() {
            all.extend(pause_lines(reason));
        }
        for e in [
            WavError::Empty,
            WavError::NotLocalPath,
            WavError::Network,
            WavError::Link,
            WavError::NotWav,
            WavError::NotFound,
            WavError::TooLarge,
            WavError::Unplayable,
        ] {
            all.extend(wav_unplayable(e));
        }
        for p in [
            LoadProblem::Broken,
            LoadProblem::Unreadable,
            LoadProblem::UnknownVersion,
        ] {
            all.extend(load_problem(p));
        }
        for e in [
            SaveError::NotWritable,
            SaveError::ReadOnly,
            SaveError::Unreadable,
            SaveError::UnknownVersion,
        ] {
            all.extend(save_error(e));
        }
        all
    }

    /// 説明とエラーは、メインウィンドウの1行に収まる長さで、句点で終わる。
    #[test]
    fn detail_lines_fit_and_end_with_a_period() {
        for line in all_lines() {
            if line.is_empty() || line.ends_with('、') || line.starts_with("前回の通知: ") {
                continue;
            }
            assert!(width(&line) <= 22.0, "{line}: {}", width(&line));
            assert!(line.ends_with('。'), "{line}");
        }
    }

    /// 見出しは、印と時計の分を残した幅に収まり、句点を付けない。
    #[test]
    fn headlines_fit() {
        for t in Trigger::ALL {
            for cause in [Cause::Met, Cause::Closed] {
                let text = happened(*t, cause);
                assert!(width(text) <= 13.0 && !text.ends_with('。'), "{text}");
            }
            assert!(width(happening(*t)) <= 10.0, "{}", happening(*t));
        }
        assert!(width(NO_REGION) <= 15.0);
    }

    /// 造語、仕組みの言葉、中黒でのつなぎを、文言に使わない。
    #[test]
    fn words_to_avoid_do_not_appear() {
        let source = include_str!("text.rs");
        let shown = source.split("#[cfg(test)]").next().unwrap_or_default();
        let avoid = [
            "区画",
            "きっかけ",
            "見張",
            "演出",
            "判定",
            "常駐",
            "トレイ",
            "文言",
            "画素",
            "継続",
            "許容差",
            "しきい値",
            "試す",
            "検知",
            "・",
        ];
        for line in shown.lines() {
            let text: String = line.split('"').skip(1).step_by(2).collect();
            for word in avoid {
                assert!(!text.contains(word), "{word}: {text}");
            }
        }
    }

    /// 長さは、大きい単位から2つまで。
    #[test]
    fn durations() {
        for (ms, expected) in [
            (0, "0秒"),
            (45_999, "45秒"),
            (60_000, "1分0秒"),
            (754_000, "12分34秒"),
            (3_900_000, "1時間5分"),
            (90_061_000, "25時間1分"),
        ] {
            assert_eq!(duration(ms), expected);
        }
    }

    /// 進んでいく時計は、1時間までは分と秒だけ。
    #[test]
    fn stopwatch_grows_with_hours() {
        for (ms, expected) in [
            (0, "0:00"),
            (5_999, "0:05"),
            (754_000, "12:34"),
            (6_128_000, "1:42:08"),
        ] {
            assert_eq!(stopwatch(ms), expected);
        }
    }

    /// 通知するまでの時間。選択肢にない値(手で書いた設定)も読める形にする。
    #[test]
    fn hold_names() {
        for (ms, expected) in [
            (0, "すぐ"),
            (1_000, "1秒"),
            (2_500, "2.5秒"),
            (30_000, "30秒"),
            (60_000, "1分"),
            (90_000, "1分30秒"),
            (300_000, "5分"),
        ] {
            assert_eq!(hold_name(ms), expected);
        }
    }

    /// バナーの2行目。1回で終わるなら監視時間、続けるなら何回目か。
    #[test]
    fn banner_details() {
        let show = |after| banner_detail(&DETECTION, after);
        assert_eq!(show(AfterDetect::Stop), "14:02:09 (監視時間 12分34秒)");
        assert_eq!(
            show(AfterDetect::Continue),
            "14:02:09 (3回目、監視時間 12分34秒)"
        );
    }

    /// 題名は、状態を先に書く。
    #[test]
    fn window_titles() {
        assert_eq!(window_title(""), "Monitoaster");
        assert_eq!(window_title(WATCHING), "監視中 - Monitoaster");
    }

    /// 名前で選べるものは、どれも名前が違う。
    #[test]
    fn names_are_distinct() {
        fn distinct(names: impl Iterator<Item = &'static str>) {
            let names: Vec<_> = names.collect();
            for (i, name) in names.iter().enumerate() {
                assert!(!name.is_empty() && !names[i + 1..].contains(name), "{name}");
            }
        }
        distinct(EffectKind::ALL.iter().map(|k| effect_name(*k)));
        distinct(SoundKind::ALL.iter().map(|k| sound_name(*k)));
        distinct(Level::ALL.iter().map(|l| intensity_name(*l)));
        distinct(Trigger::ALL.iter().map(|t| trigger_name(*t)));
        distinct(COLORS.iter().map(|(name, _)| *name));
        distinct(label::TABS.into_iter());
    }
}

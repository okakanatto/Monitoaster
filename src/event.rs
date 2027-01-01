//! 出来事(画面の操作、監視の結果、OS からの通知など)の種類と、それを app に届けるチャネル。
//!
//! 送る側は [`EventSender::send`] で入れるだけにし、hub がまとめて取り出して app に渡す。状態を変えるのは
//! app だけ。ウィンドウプロシージャの中で状態を変えると、処理が入れ子になって、出来事を取りこぼしたり順番が
//! 入れ替わったりするため(platform/window の先頭の説明)。

#![forbid(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::UI::WindowsAndMessaging::WM_APP;

use crate::config::Settings;
use crate::face::Primary;
use crate::judge::Report;
use crate::platform::{PostTarget, TargetWindow};
use crate::sample::Sample;
use crate::types::{EffectKind, Rect};

/// 出来事が入ったことを hub に伝えるメッセージ。
pub const WM_EVENTS: u32 = WM_APP + 1;

/// 出来事。送り手ごとに分ける。
#[derive(Debug)]
pub enum Event {
    /// メインウィンドウの操作。
    Window(WindowEvent),
    /// タスクバーの右端のアイコンの操作。
    Tray(TrayEvent),
    /// 範囲の選択の結果。
    Pick(PickEvent),
    /// バナーのボタン。
    Banner(BannerEvent),
    /// 監視ワーカーから。
    Watch(WatchEvent),
    /// エフェクトのスレッドから。
    Effects(EffectsEvent),
    /// OS から。
    System(SystemEvent),
}

/// メインウィンドウの操作。
#[derive(Debug)]
pub enum WindowEvent {
    /// 設定を変えた。変えたあとの設定のすべて。
    Settings(Box<Settings>),
    /// 大きいボタン。押したときに書いてあった働きを持つ。届くまでに状態が変わっても、ボタンの文字と違うことを
    /// しないため。
    Primary(Primary),
    /// 「通知をテスト」。
    Test,
    /// エフェクトの「再生」。
    PlayEffect(EffectKind),
    /// 音の「再生」。
    PlaySound,
    /// 設定を開いていないときの Esc。通知を見たことにして、バナーを閉じる。
    Dismiss,
    /// 閉じるボタン。終了するか、隠して続けるかは設定による。
    Close,
    /// 表示された(true)、隠れた(false。最小化を含む)。プレビューを続けるかの判断に使う。
    Visible(bool),
    /// 見えたまま、動いたか大きさが変わった。監視する範囲に重なっているかが変わりうる。
    Moved,
    /// ほかのアプリから戻ったか、設定を開いた。停止中なら、前に取り込んだままの絵を、今の画面に替える。
    LookedAt,
    /// ショートカットキーの欄に入った(true)、出た(false)。入っている間は登録を外す。
    HotkeyEditing(bool),
}

/// バナーのボタン。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerEvent {
    /// 左のボタン(もう一度監視、監視を停止)。
    Primary(Primary),
    /// 「閉じる」。
    Close,
    /// ボタンのほかを押した。変わった所を見られるよう、ウィンドウを開く。
    Open,
    /// 時間が過ぎて、自分で消えた。
    Gone,
}

/// タスクバーの右端のアイコンの操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// ウィンドウを開く。クリック、キーボードでの決定、通知のクリック、メニューの「開く」。
    Open,
    /// メニューの、監視を始める・止める。
    Primary(Primary),
    /// メニューの「終了」。
    Quit,
}

/// 範囲の選択の結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickEvent {
    Picked {
        /// 選んだ範囲。
        region: Rect,
        /// ウィンドウをクリックして選んだのなら、そのウィンドウ。範囲の中心に別のウィンドウが重なっていても、
        /// これを監視する。
        window: Option<TargetWindow>,
    },
    Cancelled,
}

/// 監視ワーカーから。
#[derive(Debug)]
pub enum WatchEvent {
    /// 1回分の結果。プレビューとグラフに使う。画面の内容を含むので、使い終わったらすぐ捨てる。
    Sample(Box<Sample>),
    /// 監視中に起きたこと。
    Report {
        /// どの監視についての報告か([`crate::watch::Watcher::begin`] が返す番号)。今の監視の番号と違えば、
        /// 遅れて届いた古い報告なので無視する。
        generation: u64,
        report: Report,
    },
}

/// エフェクトのスレッドから。`id` は [`crate::render::play`] に渡した番号。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectsEvent {
    /// 終わった(途中で止めたときも)。スレッドはもう何も描かない。
    Finished {
        /// エフェクトの番号。
        id: u64,
    },
    /// 描画の準備に失敗した。このあと `Finished` も届く。
    Unavailable {
        /// エフェクトの番号。
        id: u64,
    },
}

/// OS から。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemEvent {
    /// ショートカットキー「範囲を選択」。
    HotkeyPick,
    /// ショートカットキー「監視を開始 / 停止」。
    HotkeyToggle,
    /// エフェクトを出している間の Esc。
    HotkeyEscape,
    /// 画面ロック、スリープ、リモートデスクトップの切断に入った(true)、戻った(false)。
    Away(bool),
    /// ディスプレイ構成が変わった(続けて何度も届くことがある)。
    DisplayChanged,
    /// もう1つ起動された。ウィンドウを前面に出す。
    SecondInstance,
    /// 新しい版が起動された。終了して、新しい版に譲る。
    Superseded,
    /// エクスプローラーが作り直された。タスクバーの右端のアイコンを出し直す。
    TaskbarCreated,
    /// [`crate::hub::Hub::set_timer`] の時刻になった。
    Timer,
    /// Windows の終了やログオフ。すぐに片付ける。
    EndSession,
}

/// 出来事を app に送る。複製して、画面の処理やスレッドに渡す。
#[derive(Clone, Debug)]
pub struct EventSender {
    tx: Sender<Event>,
    hub: PostTarget,
    /// [`WM_EVENTS`] を送ってあり、まだ受け取られていない。同じメッセージを溜めないため。
    pending: Arc<AtomicBool>,
}

/// 出来事を取り出す側。hub が持つ。
#[derive(Debug)]
pub struct EventReceiver {
    rx: Receiver<Event>,
    pending: Arc<AtomicBool>,
}

/// `hub` に [`WM_EVENTS`] を送る送り口と、取り出し口を作る。
pub fn event_channel(hub: PostTarget) -> (EventSender, EventReceiver) {
    let (tx, rx) = channel();
    let pending = Arc::new(AtomicBool::new(false));
    let sender = EventSender {
        tx,
        hub,
        pending: Arc::clone(&pending),
    };
    (sender, EventReceiver { rx, pending })
}

impl EventSender {
    /// 出来事を入れ、hub を起こす。app がもう終わっていれば捨てる。
    pub fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() && !self.pending.swap(true, Ordering::AcqRel) {
            self.hub.post(WM_EVENTS);
        }
    }
}

impl EventReceiver {
    /// [`WM_EVENTS`] を受け取ったことにする。[`Self::next`] で取り出す前に呼ぶ。
    ///
    /// 先に `pending` を戻すので、取り出している間に出来事が入ると、[`WM_EVENTS`] がもう一度届く。
    pub fn acknowledge(&self) {
        self.pending.store(false, Ordering::Release);
    }

    /// 次の出来事。なければ `None`。
    pub fn next(&self) -> Option<Event> {
        self.rx.try_recv().ok()
    }
}

//! アプリ全体の組み立て。`main` が [`run`] を呼ぶ。
//!
//! 画面・監視・OS からの出来事([`Event`])を受けて(`on_` で始まる関数)状態機械(session)に渡し(`input`)、
//! 返ってきた指示を画面・音・監視に伝える(`perform`)。最後に、画面を今の状態に合わせる(`refresh`)。判断は OS に
//! 依存しないモジュール(session、face、effects など)に任せ、ここには「だれに何を伝えるか」だけを書く。出来事は
//! 中継ウィンドウ(hub)が1つずつ渡すので、処理は入れ子にならない。
//!
//! まとまった仕事は、別のファイルに分けてある。
//!
//! - alert: 通知の音、エフェクト、バナーを出し、止める。
//! - picking: 範囲の選択に入ってから、終わるまで。
//! - settings: 設定の変更を、関係する相手に伝えて保存する。

#![forbid(unsafe_code)]

mod alert;
mod picking;
mod settings;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use self::alert::{Abandoned, Alerter, Occasion, Outcome};
use self::picking::Picking;
use self::settings::options;
use crate::config::{Settings, Store};
use crate::detect::Progress;
use crate::event::{
    BannerEvent, EffectsEvent, Event, PickEvent, SystemEvent, TrayEvent, WatchEvent, WindowEvent,
};
use crate::face::{Face, Facts, Primary, Tone, face};
use crate::health::Trouble;
use crate::history::{History, What};
use crate::hub::{self, Hub};
use crate::icon::IconKind;
use crate::judge::Report;
use crate::platform::{self, Instance, InstanceLock, Reply, TargetWindow};
use crate::sample::Sample;
use crate::session::{
    Action, Detection, FADE_SETTLE_MS, Input, Outlook, PauseReason, Session, State, WorkerAction,
};
use crate::text::{self, Lines};
use crate::types::{EffectKind, MonitorInfo, Rect, Trigger};
use crate::ui::{FrameTone, MainWindow, RegionFrame, Remarks, Tray, TrayView, View};
use crate::watch::Watcher;
use crate::wavfile::WavError;

/// 多重起動の検出に使うミューテックスの名前。ログオンセッションの中だけで見える。
const INSTANCE_MUTEX_NAME: &str = "Local\\Monitoaster-24E6DD02-4A51-4532-8102-0437BDC2448E";

/// ディスプレイ構成の変化が落ち着いたとみなすまでの時間(ミリ秒)。
const DISPLAY_SETTLE_MS: u64 = 2_000;

/// 一時停止したとき、範囲に枠を出しておく時間(ミリ秒)。
const PAUSED_FRAME_MS: u32 = 3_000;

/// メインウィンドウの影が届く幅(拡大率100%のとき)。下向きの影がいちばん長い。
const MAIN_WINDOW_SHADOW: i32 = 48;

/// 前の起動が片付けを終えるのを待つ回数と間隔。合わせて10秒。アイコンを消すとき、応答しない
/// エクスプローラーを数秒待つことがあるため。
const INSTANCE_RETRIES: u32 = 100;
const INSTANCE_RETRY_INTERVAL: Duration = Duration::from_millis(100);

/// 監視した時間の表示を進める間隔(ミリ秒)。ウィンドウが見えている間だけ進める。
const CLOCK_INTERVAL_MS: u64 = 1_000;

/// アプリを動かす。終了を選ぶまで戻らない。
pub fn run() {
    // 偽の DLL を読み込まされないよう、ほかの処理より先に、検索先を System32 に限る。限れなければ
    // 起動しない(Windows 10 以降では失敗しない)。
    if platform::restrict_dll_search().is_err() {
        return;
    }
    // Windows のエラー報告に、取り込んだ画面が入らないようにする。できなくても起動は続ける。
    let _ = platform::exclude_heap_from_error_reports();
    let Startup::Run(_instance_lock) = become_only_instance() else {
        return;
    };

    let slot: Rc<RefCell<Option<App>>> = Rc::default();
    let inner = Rc::clone(&slot);
    let hub = Hub::create(move |event| {
        if let Ok(mut app) = inner.try_borrow_mut()
            && let Some(app) = app.as_mut()
        {
            app.handle(event);
        }
    });
    let Ok(app) = hub.and_then(App::new) else {
        return;
    };
    let dialog = app.window.window();
    *slot.borrow_mut() = Some(app);
    platform::run_message_loop(Some(dialog));
    // hub の処理が slot を持ち、slot の App が hub を持つ。この輪をここで切らないと、どちらも片付かない。
    let app = slot.borrow_mut().take();
    if let Some(mut app) = app {
        app.save_now();
    }
}

/// 起動してよいか。
enum Startup {
    /// 起動する。終わるまでロックを持ち続けて、次の起動に気付けるようにする。
    ///
    /// すでに動いているかどうかを確かめられなかったときは、ロックなしで起動する。起動しないより、2つ動く方が
    /// 害が小さい。
    Run(Option<InstanceLock>),
    /// もう動いているので、起動しない。
    Quit,
}

/// すでに動いていれば、そちらを前面に出す。動いているのが古い版なら、終わってもらってから起動する。
///
/// 返事がなければ、相手が終了の途中かもしれないので、少しの間は待つ。
fn become_only_instance() -> Startup {
    for _ in 0..INSTANCE_RETRIES {
        match platform::acquire_instance(INSTANCE_MUTEX_NAME) {
            Ok(Instance::First(lock)) => return Startup::Run(Some(lock)),
            Ok(Instance::AlreadyRunning) => {
                if hub::wake_running_instance() == Some(Reply::Shown) {
                    return Startup::Quit;
                }
                std::thread::sleep(INSTANCE_RETRY_INTERVAL);
            }
            Err(_) => return Startup::Run(None),
        }
    }
    Startup::Quit
}

/// 起動してからの時間で時刻を表す時計。app の中の時刻は、すべてこれで計る。
#[derive(Clone, Copy)]
struct Clock(Instant);

impl Clock {
    fn start() -> Self {
        Self(Instant::now())
    }

    /// 起動してからの経過ミリ秒。
    fn now(self) -> u64 {
        u64::try_from(self.0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// 範囲を囲む枠の見た目。変わったときだけ作り直す。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameLook {
    region: Rect,
    tone: FrameTone,
}

/// アプリの持ち物。
///
/// フィールドは上から順に捨てられる。`watcher` から下は、終了するときに片付く順に並べてある。`hub` のウィンドウは
/// ほかのものが使うので、最後に置く。
struct App {
    clock: Clock,

    // 設定
    settings: Settings,
    store: Store,
    save_at: Option<u64>,
    /// 変えた条件を監視に伝える時刻。
    retarget_at: Option<u64>,
    /// 直した方がよい問題。直るまで、設定の欄の下に出す。
    remarks: Remarks,
    /// ショートカットキーの入力欄を使っている。その間は登録を外す。
    editing_hotkey: bool,

    // 状態と、通知の記録
    session: Session,
    history: History,
    /// 直近の通知のときの条件。
    detected_by: Trigger,
    /// 直近の通知で、全画面表示中などのため、音とエフェクトを出さなかった。
    quiet: bool,
    /// 直近の問題。次の操作まで、状態の下に出す。
    problem: Option<Lines>,

    // 今の監視
    /// 番号。前の監視から遅れて届いた報告を見分ける。
    generation: Option<u64>,
    /// クリックして選ばれたばかりのウィンドウ。監視を始めるときに、監視ワーカーに渡す。
    picked: Option<TargetWindow>,
    /// 直近の判定の進み具合。
    progress: Option<Progress>,
    partly_hidden: bool,
    /// 監視を始めたときのディスプレイ構成。変わったかどうかを、これと比べる。
    monitors: Vec<MonitorInfo>,
    display_settle_at: Option<u64>,

    // メインウィンドウ
    window_visible: bool,
    /// 出している絵は、条件を満たしたときのもの。通知したあとなら、通知した瞬間の絵。
    has_evidence: bool,

    watcher: Watcher,
    window: MainWindow,
    tray: Tray,
    picking: Option<Picking>,
    frame: Option<(FrameLook, RegionFrame)>,
    alerter: Alerter,
    hub: Hub,
}

impl App {
    fn new(hub: Hub) -> platform::Result<Self> {
        let (store, settings, load_problem) = Store::open_beside_exe();
        let events = hub.sender();
        let view = View {
            face: face(&facts_when_stopped(&settings)),
            history: Vec::new(),
            remarks: Remarks::default(),
        };
        let window = MainWindow::create(events.clone(), &settings, &view, store.path())?;
        let tray = Tray::create(
            events.clone(),
            TrayView {
                shown: false,
                icon: IconKind::Idle,
                tooltip: text::APP_NAME.to_owned(),
                primary: None,
            },
        )?;
        let watcher = Watcher::spawn(events.clone()).map_err(platform::Error::from)?;
        let clock = Clock::start();
        let mut app = Self {
            clock,
            save_at: None,
            retarget_at: None,
            remarks: Remarks::default(),
            editing_hotkey: false,
            session: Session::new(options(&settings)),
            history: History::default(),
            detected_by: settings.watch().trigger,
            quiet: false,
            problem: None,
            generation: None,
            picked: None,
            progress: None,
            partly_hidden: false,
            monitors: platform::monitors(),
            display_settle_at: None,
            window_visible: false,
            has_evidence: false,
            settings,
            store,
            watcher,
            window,
            tray,
            picking: None,
            frame: None,
            alerter: Alerter::new(clock, events),
            hub,
        };
        app.register_hotkeys();
        app.check_wav();
        let writable = app.store.check_writable();
        app.show_save_result(writable);
        // 読み込めなかったことを優先して出す。保存できないことは、全般タブにも出し続ける。
        app.problem = load_problem.map(text::load_problem).or(app.problem.take());
        app.retarget();
        app.refresh();
        // 範囲に重なる所に出すと、監視する所を隠してしまう。
        if let Some(region) = app.usable_region() {
            app.window.move_beside(region);
        }
        app.window.show();
        Ok(app)
    }

    fn now(&self) -> u64 {
        self.clock.now()
    }

    /// 出来事を1つ処理し、画面を今の状態に合わせる。
    fn handle(&mut self, event: Event) {
        match event {
            // 1秒に何度も来る。映すだけで状態は変わらないので、refresh はしない。
            Event::Watch(WatchEvent::Sample(sample)) => {
                self.on_sample(*sample);
                return;
            }
            Event::Window(event) => self.on_window(event),
            Event::Tray(event) => self.on_tray(event),
            Event::Pick(event) => self.on_pick(event),
            Event::Banner(event) => self.on_banner(event),
            Event::Watch(WatchEvent::Report { generation, report }) => {
                self.on_report(generation, report);
            }
            Event::Effects(event) => self.on_effects(event),
            Event::System(event) => self.on_system(event),
        }
        self.refresh();
    }

    // ---- 出来事ごとの処理 ----------------------------------------------------------------

    /// 監視の結果をウィンドウに映す。前の監視から遅れて届いたものは捨てる。
    fn on_sample(&mut self, sample: Sample) {
        // 条件を満たしたときの絵は、ウィンドウが隠れていても取っておき、通知のあとで開いたときに見せる。
        let is_evidence = sample.hit && sample.image.is_some();
        if sample.generation != self.generation || !(self.window_visible || is_evidence) {
            return;
        }
        self.has_evidence = is_evidence;
        if sample.generation.is_some() {
            self.progress = Some(sample.progress);
            self.partly_hidden = !sample.hidden.is_empty();
        }
        self.window.set_sample(Some(sample));
        self.show_state();
    }

    /// ウィンドウが隠れている間は、取り込んだ画面を持ち続けないよう、絵を捨てる。通知した瞬間の絵だけは残す。
    fn forget_image(&mut self) {
        if !(self.has_evidence && self.session.state() == State::Notified) {
            self.has_evidence = false;
            self.window.set_sample(None);
        }
    }

    fn on_window(&mut self, event: WindowEvent) {
        // 操作したら、前の問題は消す。操作ではない出来事は除く。
        if !matches!(
            event,
            WindowEvent::Visible(_)
                | WindowEvent::Moved
                | WindowEvent::LookedAt
                | WindowEvent::HotkeyEditing(_)
                | WindowEvent::Close
        ) {
            self.problem = None;
        }
        match event {
            WindowEvent::Settings(settings) => self.change_settings(*settings),
            WindowEvent::Primary(primary) => self.primary(primary, false),
            WindowEvent::Test => self.test(),
            WindowEvent::PlayEffect(kind) => self.play_effect(kind),
            WindowEvent::PlaySound => {
                let played = self.alerter.play_sound(&self.settings.notify.sound);
                self.show_sound_result(played);
            }
            WindowEvent::Dismiss => self.dismiss(),
            WindowEvent::Close => {
                if self.settings.general.keep_running_when_closed {
                    self.window.hide();
                } else {
                    self.quit();
                }
            }
            WindowEvent::Visible(visible) => {
                self.window_visible = visible;
                if visible {
                    platform::stop_flashing_taskbar(self.window.window());
                    if self.session.state() == State::Notified && !self.has_evidence {
                        self.watcher.refresh();
                    }
                } else {
                    self.progress = None;
                    self.forget_image();
                }
                self.watcher.set_preview(visible);
            }
            // 範囲に重なったかは、handle が最後に呼ぶ refresh が見る。
            WindowEvent::Moved => {}
            WindowEvent::LookedAt => {
                if self.session.state() == State::Idle {
                    self.watcher.refresh();
                }
            }
            WindowEvent::HotkeyEditing(editing) => {
                self.editing_hotkey = editing;
                self.register_hotkeys();
            }
        }
    }

    fn on_tray(&mut self, event: TrayEvent) {
        match event {
            TrayEvent::Open => self.open_window(),
            TrayEvent::Primary(primary) => self.primary(primary, true),
            TrayEvent::Quit => self.quit(),
        }
    }

    fn on_banner(&mut self, event: BannerEvent) {
        match event {
            // バナーが出ている間に設定を変えて、監視はもう終わっている。閉じるだけにする。
            BannerEvent::Primary(Primary::Stop)
                if self.session.state() == State::Notified
                    && self.session.outlook() == Outlook::Over =>
            {
                self.dismiss();
            }
            BannerEvent::Primary(primary) => self.primary(primary, false),
            BannerEvent::Close => self.dismiss(),
            BannerEvent::Open => self.open_window(),
            // 次のバナーを出したあとに、前のバナーのものが届くことがある。
            BannerEvent::Gone if self.alerter.banner_is_shown() => {}
            BannerEvent::Gone => self.alerter.close_banner(),
        }
    }

    /// 監視中に起きたことを処理する。前の監視から遅れて届いたものは捨てる。
    fn on_report(&mut self, generation: u64, report: Report) {
        if self.generation != Some(generation) {
            return;
        }
        match report {
            Report::Fired => {
                let at = platform::local_time().clock;
                self.input(Input::Fired { at });
            }
            Report::Closed => {
                let at = platform::local_time().clock;
                self.input(Input::Closed { at });
            }
            Report::Trouble(trouble) => self.input(Input::WindowTrouble(trouble)),
            // ウィンドウと一緒に動いた先を覚える。次に始めるときも、ウィンドウの今の場所を監視できる。
            Report::Strayed(region) => self.set_region(region),
            Report::Recovered { moved_to } => {
                if let Some(region) = moved_to {
                    self.set_region(region);
                }
                self.input(Input::WindowRecovered);
            }
        }
    }

    /// 描画のスレッドからの出来事を処理する。前のエフェクトから遅れて届いたものは捨てる。
    fn on_effects(&mut self, event: EffectsEvent) {
        match event {
            EffectsEvent::Unavailable { id } if self.alerter.is_current(id) => {
                self.miss_effects(self.alerter.unseen());
            }
            EffectsEvent::Finished { id } if self.alerter.is_current(id) => {
                self.alerter.finish_effects(&self.hub);
                self.input(Input::EffectsFinished);
            }
            _ => {}
        }
    }

    fn on_system(&mut self, event: SystemEvent) {
        match event {
            SystemEvent::HotkeyPick => self.open_picker(),
            SystemEvent::HotkeyToggle => self.toggle(),
            // 範囲の選択の途中なら、画面の案内どおりに選択を取り消す。
            SystemEvent::HotkeyEscape if self.picking.is_some() => {
                self.on_pick(PickEvent::Cancelled);
            }
            SystemEvent::HotkeyEscape => self.dismiss(),
            SystemEvent::Away(away) => {
                self.alerter.set_away(away);
                self.input(Input::Away(away));
                if !away && self.session.state() == State::Idle {
                    // ロック中は取り込めなかった、停止中の絵を取り直す。
                    self.watcher.refresh();
                }
            }
            SystemEvent::DisplayChanged => {
                // 色数の変更などでも届くので、並びが同じなら何もしない。
                let same = same_layout(&platform::monitors(), &self.monitors);
                if !same || self.display_settle_at.is_some() {
                    self.input(Input::DisplayChanged);
                    self.display_settle_at = Some(self.now() + DISPLAY_SETTLE_MS);
                }
            }
            SystemEvent::SecondInstance => self.open_window(),
            SystemEvent::Superseded => self.quit(),
            SystemEvent::TaskbarCreated => self.tray.recreate(),
            SystemEvent::Timer => self.on_timer(),
            SystemEvent::EndSession => {
                self.save_now();
                self.alerter.stop(&self.hub);
            }
        }
    }

    fn on_timer(&mut self) {
        let now = self.now();
        let is_due = |at: Option<u64>| at.is_some_and(|at| now >= at);
        if is_due(self.display_settle_at) {
            self.display_settle_at = None;
            self.monitors = platform::monitors();
            // 画面の外だった範囲が見えるようになったら絵を出し、外に出たら消す。
            self.retarget();
            let usable = self.usable_region().is_some();
            self.input(Input::DisplaySettled { usable });
        }
        if let Some(Abandoned { unseen }) = self.alerter.stop_late_effects(now, &self.hub) {
            // 終わったことにして先へ進む。
            self.input(Input::EffectsFinished);
            self.miss_effects(unseen);
        }
        self.alerter.silence_when_due(now);
        if is_due(self.retarget_at) {
            self.retarget();
        }
        if is_due(self.save_at) {
            self.save_now();
            self.check_wav();
        }
        if is_due(self.session.next_deadline()) {
            self.input(Input::Tick);
        }
    }

    // ---- 操作 ------------------------------------------------------------------------------

    /// ボタンとメニューに書いてあることをする。`from_menu` は、タスクバーの右端のアイコンのメニューから選んだか。
    fn primary(&mut self, primary: Primary, from_menu: bool) {
        if self.picking.is_some() {
            // 選択画面の覆いが基準の画像に写らないように、先に選択を閉じる。
            self.on_pick(PickEvent::Cancelled);
        }
        platform::stop_flashing_taskbar(self.window.window());
        match primary {
            Primary::Pick => self.open_picker(),
            Primary::Stop => self.input(Input::Stop),
            Primary::Start | Primary::Again => {
                // 監視できる範囲がなければ、選んでもらう。
                if self.usable_region().is_some() {
                    // 閉じたばかりのメニューや、これから閉じるバナーが、取り込みに写りうるか。
                    let is_fading = from_menu
                        || (self.alerter.banner_is_shown()
                            && !self.settings.general.hide_from_capture);
                    let settle_ms = if is_fading { FADE_SETTLE_MS } else { 0 };
                    self.input(Input::Start { settle_ms });
                } else {
                    self.open_picker();
                }
            }
        }
    }

    /// ショートカットキー「監視を開始 / 停止」。いつも、大きいボタンと同じことをする。
    fn toggle(&mut self) {
        self.primary(self.face().primary, false);
    }

    /// 利用者が通知を見た。エフェクトと音を止め、バナーを閉じる。
    fn dismiss(&mut self) {
        // テストのバナーは session が知らないので、ここで閉じる。input が次の通知を出すこともあるので、先に行う。
        self.alerter.close_banner();
        platform::stop_flashing_taskbar(self.window.window());
        self.input(Input::Dismiss);
    }

    /// メインウィンドウを開く。通知のあとなら、利用者が通知を見たことになる。
    fn open_window(&mut self) {
        // 選択中なら、元のウィンドウを前面に戻さずに閉じる。戻すと、自分が前面を取り直せないことがある。
        let picking = self.picking.take();
        self.window.show();
        if picking.is_some() {
            drop(picking);
            self.input(Input::PickCancelled);
        }
        self.dismiss();
    }

    fn quit(&mut self) {
        // 画面に残らないようにエフェクトを止める。残りの片付けは、メッセージループを抜けてから行う。
        if let Some(picking) = &self.picking {
            picking.mute();
        }
        self.alerter.stop(&self.hub);
        self.hub.retire();
        platform::post_quit(0);
    }

    /// 設定の「再生」。エフェクトを1つだけ見せる。
    fn play_effect(&mut self, kind: EffectKind) {
        if kind == EffectKind::Flash && self.settings.effects.reduce_flash {
            self.problem = Some(text::flash_reduced());
            return;
        }
        self.input(Input::TrialStarted);
        let occasion = self.trial();
        let outcome = self
            .alerter
            .play_effect(kind, &occasion, &self.settings, &self.hub);
        self.show_outcome(outcome);
    }

    /// 「通知をテスト」。今の設定での通知を、そのまま1回出す。
    fn test(&mut self) {
        let Settings {
            effects, notify, ..
        } = &self.settings;
        let any_enabled = notify.sound.enabled
            || notify.banner.enabled
            || notify.windows_notification
            || !effects.selected.is_empty();
        if !any_enabled {
            self.problem = Some(text::nothing_enabled());
            return;
        }
        self.input(Input::TrialStarted);
        let occasion = self.trial();
        // 通知したばかりのバナーは、テストのもので置き換えない。
        let keep_banner = self.session.state() == State::Notified && self.alerter.banner_is_shown();
        let outcome = self
            .alerter
            .test(&occasion, keep_banner, &self.settings, &self.hub);
        self.show_outcome(outcome);
        self.notify_windows(&occasion);
    }

    // ---- 状態機械の指示 ------------------------------------------------------------------

    /// 状態機械に出来事を渡し、返ってきた指示を順に行う。
    fn input(&mut self, input: Input) {
        let before = self.session.state();
        let actions = self.session.handle(self.now(), input);
        let after = self.session.state();
        // 「監視を続ける」では、通知の少しあとに自分で監視に戻る。音を鳴らせなかった理由などを読めるように残す。
        let rejoined = (before, after) == (State::Notified, State::Watching)
            && matches!(input, Input::Tick | Input::EffectsFinished);
        if after != before && !rejoined {
            self.problem = None;
        }
        if after != State::Watching {
            self.progress = None;
            self.partly_hidden = false;
        }
        if !self.window_visible {
            self.forget_image();
        }
        for action in actions {
            self.perform(action);
        }
        if before != State::Idle && after == State::Idle {
            // 通知した瞬間の絵が残っていたら、今の範囲の絵に替える。
            self.watcher.refresh();
        }
        if let Some(what) = noteworthy(before, after, input) {
            self.history.push(platform::local_time().clock, what);
        }
    }

    fn perform(&mut self, action: Action) {
        match action {
            Action::Worker(action) => self.instruct_worker(action),
            Action::Alert(detection) => self.alert(detection),
            Action::Repeat => self.repeat_alert(),
            Action::StopEffects => self.alerter.stop(&self.hub),
            Action::CloseBanner => self.alerter.close_seen_banner(),
        }
    }

    fn instruct_worker(&mut self, action: WorkerAction) {
        match action {
            WorkerAction::Begin { delay_ms, renewal } => {
                self.monitors = platform::monitors();
                self.generation = self
                    .target()
                    .map(|target| self.watcher.begin(target, delay_ms, renewal, self.picked));
            }
            WorkerAction::End => {
                self.generation = None;
                // 監視中だけ許していた画面の外の範囲を、取り込みの対象に残さない。end より先に伝えないと、その間に
                // 一度取り込まれてしまう。
                self.retarget();
                self.watcher.end();
            }
            WorkerAction::SuspendAndDropImages => self.watcher.suspend_and_drop_images(),
            WorkerAction::Suspend => self.watcher.suspend(),
            WorkerAction::Proceed => self.watcher.proceed(),
        }
    }

    // ---- 通知 ------------------------------------------------------------------------------

    /// 検知を通知し、履歴に残す。
    fn alert(&mut self, detection: Detection) {
        self.detected_by = self.settings.watch().trigger;
        let occasion = self.occasion(detection);
        let what = What::Notified(occasion.headline(), detection.elapsed_ms);
        self.history.push(detection.at, what);

        self.quiet = self.should_be_quiet();
        let outcome = self
            .alerter
            .alert(&occasion, self.quiet, &self.settings, &self.hub);
        self.show_outcome(outcome);
        self.notify_windows(&occasion);
        // ウィンドウが前面にあるときは光らない。
        platform::flash_taskbar(self.window.window());
    }

    /// 直近の通知を、もう一度出す。
    fn repeat_alert(&mut self) {
        // 繰り返すのは検知したあとだけなので、必ずある。
        let Some(detection) = self.session.last_detection() else {
            return;
        };
        self.quiet = self.should_be_quiet();
        let occasion = self.occasion(detection);
        let outcome = self
            .alerter
            .repeat(&occasion, self.quiet, &self.settings, &self.hub);
        self.show_outcome(outcome);
    }

    /// 直近の通知で伝えること。あとで条件を変えても、通知したときの条件で書く。
    fn occasion(&self, detection: Detection) -> Occasion {
        Occasion::detected(self.detected_by, detection, self.session.outlook())
    }

    /// テストで伝えること。
    fn trial(&self) -> Occasion {
        Occasion::trial(self.settings.watch().trigger)
    }

    /// Windows の通知を出す。
    fn notify_windows(&mut self, occasion: &Occasion) {
        if self.settings.notify.windows_notification {
            self.tray.notify(&occasion.notice(&self.settings));
        }
    }

    /// 発表中か全画面表示中なので、音とエフェクトを出さずに通知するか。
    fn should_be_quiet(&self) -> bool {
        self.settings.notify.quiet_when_full_screen && platform::is_presenting_or_full_screen()
    }

    /// 出せなかったものがあれば、理由を画面に書く。
    fn show_outcome(&mut self, outcome: Outcome) {
        if let Some(played) = outcome.sound {
            self.show_sound_result(played);
        }
        if outcome.effects_missed {
            self.problem = Some(text::effects_unavailable());
        }
    }

    fn show_sound_result(&mut self, played: Result<(), WavError>) {
        // 鳴らせたのなら、前に鳴らせなかった理由を消す。
        self.remarks.wav = played.err();
        if let Some(error) = self.remarks.wav {
            self.problem = Some(text::wav_unplayable(error));
        }
    }

    /// 始めたエフェクトを出せなかった。理由を画面に書く。まだ見ていない通知 `unseen` があれば、代わりに伝える。
    fn miss_effects(&mut self, unseen: Option<Occasion>) {
        self.problem = Some(text::effects_unavailable());
        if let Some(unseen) = unseen {
            // 監視がこのあとどうなるかは、通知のあとで設定を変えると変わる。
            let occasion = unseen.with_outlook(self.session.outlook());
            self.alerter.stand_in(&occasion, &self.settings);
        }
    }

    // ---- 画面を今の状態に合わせる --------------------------------------------------------

    fn refresh(&mut self) {
        self.show_state();
        self.update_frame();
        // 影も含めて範囲に重なっている間だけ、自分のウィンドウを取り込みから除く。重なっても監視が止まらず、
        // 影の変化を画面の変化と取り違えない。見えなくなったときは、消えていく途中の姿が写らないよう、
        // そのままにする。
        if let Some(window) = self.window.visible_rect() {
            let shadow = platform::scale_for_dpi(MAIN_WINDOW_SHADOW, self.window.window().dpi());
            let region = self.settings.watch().region;
            let overlap = region.and_then(|region| window.inflate(shadow).intersect(&region));
            self.window.set_excluded_from_capture(overlap.is_some());
        }
        self.hub.set_timer(self.next_wake(self.now()));
    }

    /// 今の状態の見た目。
    fn face(&self) -> Face {
        face(&Facts {
            state: self.session.state(),
            watch: self.settings.watch(),
            region_usable: self.usable_region().is_some(),
            elapsed_ms: self.session.elapsed_ms(self.now()),
            progress: self.progress,
            partly_hidden: self.partly_hidden,
            detection: self.session.last_detection(),
            detected_by: self.detected_by,
            outlook: self.session.outlook(),
            quiet: self.quiet,
            missed: self.session.missed_while_away(),
            problem: self.problem.as_ref(),
        })
    }

    /// 状態を、メインウィンドウとタスクバーの右端のアイコンに映す。
    fn show_state(&mut self) {
        let face = self.face();
        self.tray.update(TrayView {
            // ウィンドウを隠したときの戻り口と、Windows の通知の出どころ。どちらも使わなければ出さない。
            shown: self.settings.general.keep_running_when_closed
                || self.settings.notify.windows_notification,
            icon: match face.tone {
                Tone::Stopped => IconKind::Idle,
                Tone::Watching => IconKind::Watching,
                Tone::Paused => IconKind::Paused,
                Tone::Notified => IconKind::Notified,
            },
            tooltip: face.title.clone(),
            primary: (face.primary != Primary::Pick).then_some(face.primary),
        });
        self.window.set_view(View {
            face,
            history: self.history.entries().copied().collect(),
            remarks: self.remarks.clone(),
        });
    }

    /// 範囲を囲む枠を、今の状態に合わせる。
    fn update_frame(&mut self) {
        let look = self.frame_look();
        if self.frame.as_ref().map(|(shown, _)| *shown) == look {
            return;
        }
        // 前の枠を先に消す。枠を出せなくても、状態はメインウィンドウとタスクバーで分かる。
        self.frame = None;
        let Some(look) = look else {
            return;
        };
        let monitors = platform::monitors();
        let hide = self.settings.general.hide_from_capture;
        // 一時停止中の枠は、範囲を隠しているウィンドウの上に出る。邪魔にならないよう、少しで消す。
        let ms = (look.tone == FrameTone::Paused).then_some(PAUSED_FRAME_MS);
        if let Ok(frame) = RegionFrame::show(look.region, look.tone, ms, &monitors, hide) {
            self.frame = Some((look, frame));
        }
    }

    /// 枠の見た目。出さないなら `None`。
    fn frame_look(&self) -> Option<FrameLook> {
        // 選択の途中に残っていると、選択の案内や矩形と紛らわしい。
        if !self.settings.general.show_frame || self.picking.is_some() {
            return None;
        }
        let region = self.usable_region()?;
        let tone = match self.session.state() {
            State::Watching => FrameTone::Watching,
            State::Notified if self.alerter.is_showing() => FrameTone::Notified,
            // 動いている間は、範囲がまだ前の位置を指している。画面の外に出たら、範囲のあった所にはもう何もない。
            State::Paused(PauseReason::Window(
                Trouble::Moved | Trouble::Resized | Trouble::OffScreen,
            )) => return None,
            State::Paused(_) => FrameTone::Paused,
            State::Idle | State::Notified => return None,
        };
        Some(FrameLook { region, tone })
    }

    /// 次に起こしてもらうまでのミリ秒。することがなければ `None`。停止中に CPU を使わないため。
    fn next_wake(&self, now: u64) -> Option<u32> {
        let clock = self
            .session
            .elapsed_ms(now)
            .filter(|_| self.window_visible && self.session.state() == State::Watching)
            .map(|elapsed| now + CLOCK_INTERVAL_MS - elapsed % CLOCK_INTERVAL_MS);
        let next = [
            self.session.next_deadline(),
            self.display_settle_at,
            self.alerter.next_deadline(),
            self.save_at,
            self.retarget_at,
            clock,
        ]
        .into_iter()
        .flatten()
        .min()?;
        Some(u32::try_from(next.saturating_sub(now)).unwrap_or(u32::MAX))
    }
}

/// 起動した直後の見た目を決めるための値。
fn facts_when_stopped(settings: &Settings) -> Facts<'_> {
    Facts {
        state: State::Idle,
        watch: settings.watch(),
        region_usable: true,
        elapsed_ms: None,
        progress: None,
        partly_hidden: false,
        detection: None,
        detected_by: settings.watch().trigger,
        outlook: Outlook::Over,
        quiet: false,
        missed: false,
        problem: None,
    }
}

/// 状態の変化のうち、履歴に残すもの。通知は `alert` が残すので、ここでは返さない。
fn noteworthy(before: State, after: State, input: Input) -> Option<What> {
    let is_moving = |state| {
        matches!(
            state,
            State::Paused(PauseReason::Window(Trouble::Moved | Trouble::Resized))
        )
    };
    match (before, after) {
        // 始め直したときは、状態が変わらないことがある。
        (_, State::Watching) if matches!(input, Input::Start { .. }) => Some(What::Started),
        (State::Paused(_), State::Watching) => Some(What::Resumed),
        // 戻った直後の待ちは、離席の続きとして扱う。
        (_, State::Paused(PauseReason::Returning)) => None,
        // ウィンドウを動かしている間の短い中断は残さない。
        (_, State::Paused(reason)) if before != after && !is_moving(after) => {
            Some(What::Paused(reason))
        }
        (State::Watching | State::Paused(_), State::Idle) => Some(What::Stopped),
        (State::Notified, State::Idle) if input == Input::Stop => Some(What::Stopped),
        _ => None,
    }
}

/// ディスプレイの並びが同じか。列挙の順番と、タスクバーを除いた作業領域の違いは見ない。
fn same_layout(a: &[MonitorInfo], b: &[MonitorInfo]) -> bool {
    let alike =
        |m: &MonitorInfo, n: &MonitorInfo| (m.rect, m.dpi, m.primary) == (n.rect, n.dpi, n.primary);
    a.len() == b.len() && a.iter().all(|m| b.iter().any(|n| alike(m, n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(rect: Rect, primary: bool) -> MonitorInfo {
        MonitorInfo {
            rect,
            work: rect,
            dpi: 96,
            primary,
        }
    }

    /// 履歴には、始めた・止めた・一時停止した・再開したことだけを残す。ウィンドウを動かしたことは残さない。
    #[test]
    fn history_keeps_what_matters() {
        let (idle, watching, detected) = (State::Idle, State::Watching, State::Notified);
        let paused = |trouble| State::Paused(PauseReason::Window(trouble));
        let (covered, moved) = (paused(Trouble::Covered), paused(Trouble::Moved));
        let away = State::Paused(PauseReason::Away);
        let returning = State::Paused(PauseReason::Returning);
        let start = Input::Start { settle_ms: 0 };
        for (before, after, input, expected) in [
            (idle, watching, start, Some(What::Started)),
            (watching, watching, start, Some(What::Started)),
            (detected, watching, start, Some(What::Started)),
            (detected, watching, Input::Tick, None),
            (watching, watching, Input::Tick, None),
            (
                watching,
                covered,
                Input::WindowTrouble(Trouble::Covered),
                Some(What::Paused(PauseReason::Window(Trouble::Covered))),
            ),
            (covered, covered, Input::Tick, None),
            (watching, moved, Input::WindowTrouble(Trouble::Moved), None),
            // 実際に残すかは history が決める(一時停止を残してあるときだけ)。
            (moved, watching, Input::WindowRecovered, Some(What::Resumed)),
            (away, returning, Input::Away(false), None),
            (
                covered,
                watching,
                Input::WindowRecovered,
                Some(What::Resumed),
            ),
            (watching, idle, Input::Stop, Some(What::Stopped)),
            (covered, idle, Input::Stop, Some(What::Stopped)),
            (idle, idle, Input::Stop, None),
        ] {
            assert_eq!(
                noteworthy(before, after, input),
                expected,
                "{before:?} {after:?}"
            );
        }
    }

    /// 並びが同じかは、列挙の順番と作業領域によらない。位置・拡大率・主モニターの違いは見る。
    #[test]
    fn same_layout_ignores_order_and_work_area() {
        let left = monitor(Rect::new(0, 0, 1920, 1080), true);
        let right = monitor(Rect::new(1920, 0, 1280, 1024), false);
        let both = [left, right];
        assert!(same_layout(&both, &[right, left]));
        let work = Rect::new(0, 0, 1920, 1040);
        assert!(same_layout(&both, &[MonitorInfo { work, ..left }, right]));

        assert!(!same_layout(&both, &[left]));
        assert!(!same_layout(&[left], &both));
        let rect = Rect::new(1920, 56, 1280, 1024);
        assert!(!same_layout(&both, &[left, MonitorInfo { rect, ..right }]));
        assert!(!same_layout(
            &both,
            &[left, MonitorInfo { dpi: 120, ..right }]
        ));
        let primary = false;
        assert!(!same_layout(
            &both,
            &[MonitorInfo { primary, ..left }, right]
        ));
    }
}

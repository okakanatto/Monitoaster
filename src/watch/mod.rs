//! 監視ワーカー。範囲の取り込みと判定を別のスレッドで回し、結果を app に送る。app が [`Watcher`] で動かす。
//!
//! 画面から範囲だけを BGRA のバッファに取り込み(GDI の BitBlt)、[`crate::judge`] に渡す。することがない
//! ときは、指示を待って眠る。監視していないときは、頼まれたときに絵を1回取り込むだけで、繰り返さない。
//!
//! 取り込んだ画面はメモリの中だけで扱い、ファイル・クリップボード・ログに出さない。監視を止めたら捨てる。

#![forbid(unsafe_code)]

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::detect::{Frame, Progress};
use crate::event::{Event, EventSender, WatchEvent};
use crate::graph::{Bar, Graph};
use crate::health::Tracker;
use crate::judge::{
    Judge, Renewal, Report, Sight, Step, Target, shrink, shrink_step, trim_to_screens,
};
use crate::marks::Marker;
use crate::platform::{
    self, ScreenCapture, TargetWindow, is_own_desktop_active, own_covers, screens,
};
use crate::sample::{Image, Sample};
use crate::types::Rect;

/// メインウィンドウに見せる絵の大きさの上限(画素)。これより大きな範囲は間引いて送る。
const IMAGE_MAX: (u32, u32) = (1280, 720);

/// 監視していないときに、絵を取り込むまでの待ち(ミリ秒)。選択画面の覆いや、ウィンドウの開く動きが
/// 写らないようにする。
const IDLE_SETTLE_MS: u64 = 300;

/// 確認1回にかかった時間の、少なくとも何倍の間隔を空けるか。20倍なら、CPU の使用は1コアの約5%に収まる。
const REST_RATIO: u128 = 20;

/// [`REST_RATIO`] のために延ばす間隔の上限(ミリ秒)。
const MAX_INTERVAL_MS: u64 = 1_000;

/// 監視ワーカーへの指示。働きは、[`Watcher`] の対応する関数の説明にある。
#[derive(Debug)]
enum Command {
    Begin(Begin),
    End,
    SuspendAndDropImages,
    Suspend,
    Proceed,
    Retarget(Option<Target>),
    Preview(bool),
    Refresh,
}

/// [`Watcher::begin`] の引数と、監視の番号。
#[derive(Debug)]
struct Begin {
    generation: u64,
    target: Target,
    delay_ms: u32,
    renewal: Option<Renewal>,
    picked: Option<TargetWindow>,
}

/// 監視ワーカーの操作口。捨てるとスレッドを止めて、終わるのを待つ。
#[derive(Debug)]
pub struct Watcher {
    /// 捨てるとスレッドが終わる。[`Drop`] で先に捨てるために `Option` にしている。
    commands: Option<Sender<Command>>,
    thread: Option<JoinHandle<()>>,
    generation: u64,
}

impl Watcher {
    /// スレッドを始める。指示があるまで、何も取り込まない。
    pub fn spawn(events: EventSender) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        let thread = std::thread::Builder::new()
            .name("watch".into())
            .spawn(move || Worker::new(events).run(&rx))?;
        Ok(Self {
            commands: Some(tx),
            thread: Some(thread),
            generation: 0,
        })
    }

    fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            // スレッドが終わっているのは、このアプリが終わるときだけ。
            let _ = commands.send(command);
        }
    }

    /// 監視を始める。監視先のウィンドウを決め、`delay_ms` だけ待ってから、基準(比べる元の画像)を取り込む。
    ///
    /// 前の監視は終わる。返す番号が、以後の報告([`WatchEvent`])に付く。`renewal` があれば、監視先の
    /// ウィンドウと、グラフの棒などを前の監視から引き継ぐ。
    ///
    /// `picked` は、クリックして選ばれたウィンドウ。なければ、前に同じ範囲で監視していたウィンドウ、それもなければ
    /// 範囲の中心にあるウィンドウを監視する。
    pub fn begin(
        &mut self,
        target: Target,
        delay_ms: u32,
        renewal: Option<Renewal>,
        picked: Option<TargetWindow>,
    ) -> u64 {
        self.generation += 1;
        self.send(Command::Begin(Begin {
            generation: self.generation,
            target,
            delay_ms,
            renewal,
            picked,
        }));
        self.generation
    }

    /// 監視をやめ、基準と取り込んだ画面を捨てる。
    ///
    /// 絵が要れば、今の範囲を1回取り込んで送る。ただし検知して終わったのなら、検知したときの絵を
    /// メインウィンドウが持っているので、送らない。
    pub fn end(&mut self) {
        self.send(Command::End);
    }

    /// 基準と取り込んだ画面を捨てて休む。監視先のウィンドウは見続ける。
    pub fn suspend_and_drop_images(&mut self) {
        self.send(Command::SuspendAndDropImages);
    }

    /// 判定を休む。基準は保つ。監視先のウィンドウは見続け、絵も送り続ける。
    pub fn suspend(&mut self) {
        self.send(Command::Suspend);
    }

    /// 同じ基準で判定を続ける。
    pub fn proceed(&mut self) {
        self.send(Command::Proceed);
    }

    /// 設定が変わった。監視中なら、次の確認から効く。条件が変わったら、基準を取り直す。
    ///
    /// 範囲がなければ、`target` は `None`。監視していないときに範囲が変わったら、絵を1回取り込んで送る。
    pub fn retarget(&mut self, target: Option<Target>) {
        self.send(Command::Retarget(target));
    }

    /// 絵と結果([`Sample`])が要るかを伝える。メインウィンドウが見えている間だけ真にする。
    ///
    /// 要らない間も、検知したコマだけは送る。あとで開いたときに、何を検知したかを見せるため。
    pub fn set_preview(&mut self, wanted: bool) {
        self.send(Command::Preview(wanted));
    }

    /// 監視していないときの絵を、1回取り直して送る。監視中は何もしない。
    pub fn refresh(&mut self) {
        self.send(Command::Refresh);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // 送り口を捨てると、スレッドは待ちから抜けて終わる。
        self.commands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// 監視1回分の状態。
struct Watch {
    generation: u64,
    judge: Judge,
    /// 監視先のウィンドウ。画面の同じ位置を監視しているときは `None`。
    window: Option<TargetWindow>,
    /// この時刻より前には、ウィンドウも画面も見ない(フォーカスが戻るのを待つなど)。
    ready_at: u64,
    /// 次に確認する時刻。
    next: u64,
    shown: Shown,
    graph: Graph,
}

/// 監視先のウィンドウと、選んであった範囲。次に同じ範囲で始めるとき、同じウィンドウを監視するために覚える。
#[derive(Clone, Copy, Debug)]
struct Chosen {
    region: Rect,
    window: TargetWindow,
    tracker: Tracker,
}

/// 直近に判定した結果のうち、画面に見せるもの。
#[derive(Clone, Debug, Default)]
struct Shown {
    value: f64,
    hit: bool,
    marks: Vec<Rect>,
}

/// スレッドの中身。時刻は、スレッドを始めてからの経過ミリ秒で持つ。
struct Worker {
    events: EventSender,
    clock: Instant,
    target: Option<Target>,
    /// 絵と結果が要るか。メインウィンドウが見えている間だけ真。
    preview: bool,
    watch: Option<Watch>,
    /// 前の監視が見ていたウィンドウ。監視を終えると画像は捨てるが、これだけは覚えておく。
    chosen: Option<Chosen>,
    /// 監視していないときに、絵を取り込む時刻。
    idle_at: Option<u64>,
    /// 検知して終わった監視の絵を、メインウィンドウが見せている。頼まれるまで、新しい絵で置き換えない。
    has_evidence: bool,
    capture: Option<ScreenCapture>,
}

/// スレッドが眠りから覚めた理由。
enum Wake {
    Command(Command),
    /// 仕事をする時刻になった。
    Work,
    /// 操作口が捨てられた。
    Quit,
}

impl Worker {
    fn new(events: EventSender) -> Self {
        Self {
            events,
            clock: Instant::now(),
            target: None,
            preview: false,
            watch: None,
            chosen: None,
            idle_at: None,
            has_evidence: false,
            capture: None,
        }
    }

    fn now(&self) -> u64 {
        u64::try_from(self.clock.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// 指示を待ち、時刻になったら仕事をする。操作口が捨てられたら終わる。
    fn run(mut self, commands: &Receiver<Command>) {
        loop {
            match self.wait(commands) {
                Wake::Command(command) => self.apply(command),
                Wake::Work => self.work(),
                Wake::Quit => return,
            }
        }
    }

    /// 指示が来るか、仕事の時刻になるまで眠る。仕事が遅れ続けていても、届いている指示を先に返す。
    fn wait(&self, commands: &Receiver<Command>) -> Wake {
        let Some(at) = self.next_wake() else {
            return commands.recv().map_or(Wake::Quit, Wake::Command);
        };
        let ms = at.saturating_sub(self.now());
        match commands.recv_timeout(Duration::from_millis(ms)) {
            Ok(command) => Wake::Command(command),
            Err(RecvTimeoutError::Timeout) => Wake::Work,
            Err(RecvTimeoutError::Disconnected) => Wake::Quit,
        }
    }

    /// 次に仕事をする時刻。なければ、指示が来るまで眠る。
    fn next_wake(&self) -> Option<u64> {
        // 検知したあとも、監視先のウィンドウは見続ける(「監視を続ける」で戻るときに要る)。
        self.watch.as_ref().map(|w| w.next).or(self.idle_at)
    }

    fn apply(&mut self, command: Command) {
        let now = self.now();
        match command {
            Command::Begin(begin) => self.begin(begin),
            Command::End => self.end(),
            Command::SuspendAndDropImages => {
                if let Some(watch) = &mut self.watch {
                    watch.judge.suspend_and_drop_images();
                    watch.shown = Shown::default();
                    self.capture = None;
                }
            }
            Command::Suspend => {
                if let Some(watch) = &mut self.watch {
                    watch.judge.suspend();
                }
            }
            Command::Proceed => {
                if let Some(watch) = &mut self.watch {
                    watch.judge.proceed();
                    watch.next = now.max(watch.ready_at);
                }
            }
            Command::Retarget(target) => self.retarget(target),
            Command::Preview(wanted) => self.set_preview(wanted),
            Command::Refresh => {
                self.has_evidence = false;
                self.show_soon();
            }
        }
    }

    fn begin(&mut self, begin: Begin) {
        let Begin {
            generation,
            target,
            delay_ms,
            renewal,
            picked,
        } = begin;
        let ready_at = self.now().saturating_add(u64::from(delay_ms));
        let previous = self.watch.take();
        if let Some(previous) = &previous {
            self.remember(previous);
        }
        if let Some(window) = picked {
            self.chosen = Some(Chosen::new(window, target.region));
        }
        self.capture = None;
        self.idle_at = None;
        self.has_evidence = false;
        self.target = Some(target.clone());
        let (judge, window, graph) = match (renewal, previous) {
            // 同じ所の監視に、自分で戻る。判定も、監視先のウィンドウも、前のものを続けて使う。
            (Some(renewal), Some(mut old)) if old.judge.continues_as(&target) => {
                old.judge.restart(target, renewal, screens());
                (old.judge, old.window, old.graph)
            }
            (renewal, previous) => {
                let chosen = self.choose(&target);
                let mut judge = Judge::new(target, chosen.map(|c| c.tracker), screens());
                if let Some(renewal) = renewal {
                    judge.renew(renewal);
                }
                // 範囲を選び直していても、「監視を続ける」なら、棒は続きに足す。
                let old = previous.filter(|_| renewal.is_some());
                let graph = old.map(|old| old.graph).unwrap_or_default();
                (judge, chosen.map(|c| c.window), graph)
            }
        };
        self.watch = Some(Watch {
            generation,
            judge,
            window,
            ready_at,
            next: ready_at,
            shown: Shown::default(),
            graph,
        });
    }

    fn end(&mut self) {
        if let Some(watch) = self.watch.take() {
            self.remember(&watch);
            self.capture = None;
            self.has_evidence = watch.judge.is_over();
            self.show_soon();
        }
    }

    fn set_preview(&mut self, wanted: bool) {
        let opened = wanted && !self.preview;
        self.preview = wanted;
        if opened {
            self.show_soon();
        } else if !wanted {
            self.idle_at = None;
        }
    }

    /// 終わる監視が見ていたウィンドウを覚える。
    ///
    /// 画面の同じ位置を監視していたなら、前に覚えたウィンドウは、まだそこにあるときだけ残す。動いていたら、
    /// 監視していたのは別のものなので忘れ、次に始めるときは、そこに今あるものを追う。
    fn remember(&mut self, watch: &Watch) {
        let region = watch.judge.reported_region();
        self.chosen = match (watch.window, watch.judge.tracker()) {
            (Some(window), Some(tracker)) => Some(Chosen {
                region,
                window,
                tracker,
            }),
            _ => (self.chosen.and_then(Chosen::check))
                .filter(|chosen| chosen.tracker.region() == region),
        };
    }

    /// 監視先のウィンドウと、その中での範囲の位置を決める。画面の同じ位置を監視するなら `None`。
    fn choose(&self, target: &Target) -> Option<Chosen> {
        if target.fixed {
            return None;
        }
        let region = target.region;
        let known = self.chosen.filter(|chosen| chosen.region == region);
        known.and_then(Chosen::check).or_else(|| {
            // 覚えたウィンドウが使えなければ、範囲の中心にあるもの。
            Some(Chosen::new(TargetWindow::at(region)?, region))
        })
    }

    /// 監視していなければ、[`IDLE_SETTLE_MS`] 後に絵を1回取り込む。
    fn show_soon(&mut self) {
        let idle = self.watch.is_none() && self.target.is_some();
        if idle && self.preview && !self.has_evidence {
            self.idle_at = Some(self.now().saturating_add(IDLE_SETTLE_MS));
        }
    }

    fn retarget(&mut self, target: Option<Target>) {
        let old = std::mem::replace(&mut self.target, target);
        let Some(target) = self.target.clone() else {
            self.idle_at = None;
            self.has_evidence = false;
            return;
        };
        if let Some(mut watch) = self.watch.take() {
            self.retarget_watch(&mut watch, target);
            self.watch = Some(watch);
            return;
        }
        let same_region = old.as_ref().is_some_and(|old| old.region == target.region);
        let same_fixed = old.is_some_and(|old| old.fixed == target.fixed);
        if !same_region {
            self.has_evidence = false;
        }
        // ウィンドウを追うかどうかが変わっても、見せる所が変わる。検知したときの絵は残す。
        if !same_region || !same_fixed {
            self.show_soon();
        }
    }

    /// 監視中に設定が変わった。
    fn retarget_watch(&mut self, watch: &mut Watch, target: Target) {
        let before = watch.judge.target();
        let measured = |t: &Target| (t.params.trigger, t.params.color);
        if measured(before) != measured(&target) {
            // 判定を休んでいる間も、前の条件や色で数えた結果を見せない。
            watch.shown = Shown::default();
        }
        let refollow = before.fixed != target.fixed;
        watch.judge.retarget(target);
        if refollow {
            self.remember(watch);
            let chosen = self.choose(watch.judge.target());
            watch.window = chosen.map(|c| c.window);
            watch.judge.switch_tracker(chosen.map(|c| c.tracker));
        }
    }

    /// 時刻になった仕事を1つする。
    fn work(&mut self) {
        match self.watch.take() {
            Some(mut watch) => {
                self.work_watch(&mut watch);
                self.watch = Some(watch);
            }
            None => self.work_idle(),
        }
    }

    /// 監視の1回分。ウィンドウの様子を見て、よければ取り込んで判定し、結果を送る。
    fn work_watch(&mut self, watch: &mut Watch) {
        let (now, started) = (self.now(), Instant::now());
        let was_over = watch.judge.is_over();
        let mut reports = Vec::new();
        let (image, bar) = match watch.check(now, &mut reports) {
            Step::Judge => self.grab_and_judge(watch, now, &mut reports),
            Step::Retry => {
                if grab(&mut self.capture, watch.judge.region()).is_some() {
                    watch.judge.capture_recovered(&mut reports);
                }
                // 判定を再開するまでは使わないので、取り込んだ画面を持たない。
                self.capture = None;
                watch.shown.rest();
                (None, Some(Bar::PAUSED))
            }
            Step::Rest => {
                watch.shown.rest();
                let closed = reports.contains(&Report::Closed);
                let bar = if closed { Bar::CLOSED } else { Bar::PAUSED };
                (self.look_only(&watch.judge), Some(bar))
            }
        };
        if let Some(bar) = bar {
            watch.graph.push(now, bar);
        }
        // 検知したあとは送らない。検知したときの絵と印を、画面に残すため。
        let just_over = !was_over && watch.judge.is_over();
        if just_over || (self.preview && !was_over) {
            self.send(watch.sample(image));
        }
        let generation = watch.generation;
        for report in reports {
            let event = WatchEvent::Report { generation, report };
            self.events.send(Event::Watch(event));
        }
        let interval = u64::from(watch.judge.interval_ms()).max(rest_for(started.elapsed()));
        watch.next = next_time(watch.next, interval, self.now());
    }

    /// 取り込んで判定する。絵と、グラフに足す棒を返す。コマを使えなかったときは、どちらもない(前のまま)。
    fn grab_and_judge(
        &mut self,
        watch: &mut Watch,
        now: u64,
        reports: &mut Vec<Report>,
    ) -> (Option<Image>, Option<Bar>) {
        let region = watch.judge.region();
        let Some(pixels) = grab(&mut self.capture, region) else {
            watch.judge.capture_failed(reports);
            watch.shown.rest();
            return (None, Some(Bar::PAUSED));
        };
        // 取り込んでいる間に、最小化、隠しているものの移動、画面の切り替えがあったコマは使わない。
        let sight = look(watch.window.as_mut(), region);
        if !watch.judge.accepts_frame(&sight) {
            return (None, None);
        }
        if !is_own_desktop_active() {
            watch.judge.check_skipped();
            return (None, None);
        }
        let frame = frame_of(region, pixels);
        let step = shrink_step(frame.width, frame.height, IMAGE_MAX);
        // 検知するかもしれないコマでは、メインウィンドウが隠れていても、数えた所を集めておく。
        let wants_marks = self.preview || watch.judge.is_due(now);
        let mut marker = wants_marks.then(|| Marker::new(step));
        let Some(reading) = watch.judge.feed(now, &frame, marker.as_mut(), reports) else {
            return (None, None);
        };
        watch.shown = Shown {
            value: reading.value,
            hit: reading.hit,
            marks: marker.map(|m| m.rects()).unwrap_or_default(),
        };
        let threshold = watch.judge.target().params.area_ratio;
        let bar = Bar::measured(reading.value, threshold, reading.fired);
        let image = (self.preview || reading.fired).then(|| image_of(&frame, step));
        (image, Some(bar))
    }

    /// 判定を休んでいる間の、見せるだけの絵。問題が起きて止まっているときと、検知したあとは、取り込まない。
    fn look_only(&mut self, judge: &Judge) -> Option<Image> {
        // UAC の確認画面などが出ている間は、取り込んでも当てにならない。
        if !self.preview || judge.is_paused() || judge.is_over() || !is_own_desktop_active() {
            return None;
        }
        let region = judge.region();
        let frame = frame_of(region, grab(&mut self.capture, region)?);
        let step = shrink_step(frame.width, frame.height, IMAGE_MAX);
        Some(image_of(&frame, step))
    }

    /// 監視していないときの絵を、1回取り込んで送る。
    fn work_idle(&mut self) {
        self.idle_at = None;
        let Some(target) = &self.target else {
            return;
        };
        // 画面をロックしているときなど。見えるようになったら、app が [`Watcher::refresh`] で頼み直す。
        if !is_own_desktop_active() {
            return;
        }
        // 今始めたら監視する所を見せる。ウィンドウが動いていれば、その先。隠れている所も示す。
        let mut chosen = self.choose(target);
        let region = chosen.map_or(target.region, |Chosen { tracker, .. }| {
            trim_to_screens(&tracker.region(), tracker.anchor(), &screens())
        });
        if !region.is_on_screen(&screens()) {
            // 画面の外に出ている。今の絵のままにしておく。
            return;
        }
        let Sight { window, covers } = look(chosen.as_mut().map(|c| &mut c.window), region);
        if window.is_some_and(|window| !window.is_shown()) {
            // 最小化されているときなど。そこに見えている別のものを、監視先の絵として見せない。
            return;
        }
        let Some(pixels) = grab(&mut self.capture, region) else {
            return;
        };
        let frame = frame_of(region, pixels);
        let step = shrink_step(frame.width, frame.height, IMAGE_MAX);
        let covers = covers.iter().filter_map(|cover| cover.intersect(&region));
        let hidden = covers.map(|c| c.offset(region.x.saturating_neg(), region.y.saturating_neg()));
        let sample = Sample {
            generation: None,
            value: 0.0,
            progress: Progress {
                hold_ms: target.params.hold_ms,
                ..Progress::default()
            },
            hit: false,
            image: Some(image_of(&frame, step)),
            marks: Vec::new(),
            hidden: hidden.map(|rect| in_image(&rect, step)).collect(),
            graph: Vec::new(),
        };
        // 次に取り込むのがいつか分からないので、取り込んだ画面を持ち続けない。
        self.capture = None;
        self.send(sample);
    }

    fn send(&self, sample: Sample) {
        let event = WatchEvent::Sample(Box::new(sample));
        self.events.send(Event::Watch(event));
    }
}

impl Watch {
    /// ウィンドウの様子を見て、取り込んで判定してよいかを決める。
    fn check(&mut self, now: u64, reports: &mut Vec<Report>) -> Step {
        if !is_own_desktop_active() {
            // UAC の確認画面などが出ていて、範囲が見えない。ウィンドウの様子も判断しない。
            self.judge.check_skipped();
            return Step::Rest;
        }
        if self.judge.is_paused() {
            // モニターの並びのせいで止まっているのかもしれないので、調べ直す。
            self.judge.set_screens(screens());
        }
        let sight = look(self.window.as_mut(), self.judge.region());
        self.judge.check(now, sight, reports)
    }

    fn sample(&self, image: Option<Image>) -> Sample {
        let Rect { w, h, .. } = self.judge.region();
        let step = shrink_step(w.unsigned_abs(), h.unsigned_abs(), IMAGE_MAX);
        let hidden = self.judge.hidden().iter();
        Sample {
            generation: Some(self.generation),
            value: self.shown.value,
            progress: self.judge.progress(),
            hit: self.shown.hit,
            image,
            marks: self.shown.marks.clone(),
            hidden: hidden.map(|rect| in_image(rect, step)).collect(),
            graph: self.graph.bars(),
        }
    }
}

impl Shown {
    /// 判定を休んでいる。数えていないので、印は消す。
    fn rest(&mut self) {
        self.hit = false;
        self.marks.clear();
    }
}

impl Chosen {
    /// `region` を監視するときの監視先を、`window` にする。
    fn new(mut window: TargetWindow, region: Rect) -> Self {
        let tracker = Tracker::new(&window.snapshot(), region);
        Self {
            region,
            window,
            tracker,
        }
    }

    /// 今も使えるなら、今の様子に合わせて返す。閉じたか、非表示になってそこに別のアプリがあれば `None`。
    ///
    /// 監視していない間に動いていても、そのウィンドウの同じ所を監視する。最小化されているか、非表示でそこに
    /// 何もなければ、戻るのを待つ。
    fn check(mut self) -> Option<Self> {
        let now = self.window.snapshot();
        let center = self.region.center();
        let is_replaced =
            || (platform::app_windows().iter()).any(|(_, c)| c.visible.contains(center));
        if !now.exists || (self.window.is_hidden() && is_replaced()) {
            return None;
        }
        self.tracker.catch_up(&now);
        Some(self)
    }
}

/// 監視先のウィンドウの様子と、範囲を隠しているものを見る。
fn look(window: Option<&mut TargetWindow>, region: Rect) -> Sight {
    let Some(window) = window else {
        return Sight {
            window: None,
            covers: own_covers(region),
        };
    };
    let snapshot = window.snapshot();
    let covers = if snapshot.is_shown() {
        window.covers(region)
    } else {
        Vec::new()
    };
    Sight {
        window: Some(snapshot),
        covers,
    }
}

/// 確認1回に `cost` かかったときに、空ける間隔(ミリ秒)。
fn rest_for(cost: Duration) -> u64 {
    let wanted = cost.as_micros() * REST_RATIO / 1_000;
    u64::try_from(wanted).map_or(MAX_INTERVAL_MS, |ms| ms.min(MAX_INTERVAL_MS))
}

/// 次に確認する時刻。前の予定から `interval` 後。もう過ぎていたら、今から数える(遅れた分を取り返さない)。
fn next_time(previous: u64, interval: u64, now: u64) -> u64 {
    let next = previous.saturating_add(interval);
    if next > now {
        next
    } else {
        now.saturating_add(interval)
    }
}

/// 範囲を取り込む。大きさが変わったら、取り込み先を作り直す。失敗したら `None`。
fn grab(capture: &mut Option<ScreenCapture>, region: Rect) -> Option<&[u8]> {
    let fits = |c: &ScreenCapture| c.width() == region.w && c.height() == region.h;
    if !capture.as_ref().is_some_and(fits) {
        *capture = None;
        *capture = ScreenCapture::new(region.w, region.h).ok();
    }
    capture.as_mut()?.capture(region.x, region.y).ok()
}

fn frame_of(region: Rect, pixels: &[u8]) -> Frame<'_> {
    // 幅と高さは ScreenCapture::new が正の数だと確かめている。
    Frame {
        width: region.w.unsigned_abs(),
        height: region.h.unsigned_abs(),
        bgra: pixels,
    }
}

/// 縦横とも `step` 画素おきに間引いた絵。
fn image_of(frame: &Frame, step: u32) -> Image {
    let (width, height, pixels) = shrink(frame, step);
    Image {
        width: i32::try_from(width).unwrap_or(0),
        height: i32::try_from(height).unwrap_or(0),
        pixels,
    }
}

/// 取り込んだ画像の中の矩形を、`step` 画素おきに間引いた絵の座標に直す。少しでもかかる画素を含める。
fn in_image(rect: &Rect, step: u32) -> Rect {
    let step = i32::try_from(step).unwrap_or(i32::MAX).max(1);
    let (left, top) = (rect.x.div_euclid(step), rect.y.div_euclid(step));
    let up = |v: i32| v.saturating_add(step - 1).div_euclid(step);
    Rect::new(left, top, up(rect.right()) - left, up(rect.bottom()) - top)
}

#[cfg(test)]
mod tests;

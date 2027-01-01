//! 中継ウィンドウ(見えないトップレベルのウィンドウ)。OS からのメッセージを出来事([`Event`])にし、ほかの
//! 出来事と一緒に、1つずつ app に渡す。app が作って持つ。
//!
//! 画面ロック・スリープ・ディスプレイ構成の変更・Windows の終了は、トップレベルのウィンドウにしか
//! 届かないので、メッセージ専用のウィンドウ(HWND_MESSAGE)にはしない。あとから起動した2つ目の
//! Monitoaster は、クラス名でこのウィンドウを探し、前面に出すように頼む。

#![forbid(unsafe_code)]

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use windows::Win32::UI::WindowsAndMessaging::{
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, WM_DISPLAYCHANGE, WM_ENDSESSION,
    WM_HOTKEY, WM_POWERBROADCAST, WM_TIMER, WM_WTSSESSION_CHANGE, WS_EX_TOOLWINDOW, WS_POPUP,
    WTS_CONSOLE_CONNECT, WTS_CONSOLE_DISCONNECT, WTS_REMOTE_CONNECT, WTS_REMOTE_DISCONNECT,
    WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};

use crate::event::{Event, EventReceiver, EventSender, SystemEvent, WM_EVENTS, event_channel};
use crate::hotkey::{HotKey, HotkeySlot};
use crate::platform::{self, Message, Reply, Result, Window, WindowClass, WindowSpec};

/// 中継ウィンドウのクラス名。多重起動の2つ目が、この名前で探す。
const CLASS_NAME: &str = "Monitoaster.Hub";

/// 受け渡しのウィンドウのクラス名。働きは [`Hub`] の説明にある。
const QUEUE_CLASS_NAME: &str = "Monitoaster.Queue";

/// 予約した時刻に届くタイマーの番号。
const TIMER_ID: usize = 1;

/// ホットキーの番号。中継ウィンドウに登録するすべてを並べ、重ならないようにする。
const PICK_ID: i32 = 1;
const TOGGLE_ID: i32 = 2;
const ESCAPE_ID: i32 = 3;

fn hotkey_id(slot: HotkeySlot) -> i32 {
    match slot {
        HotkeySlot::Pick => PICK_ID,
        HotkeySlot::Toggle => TOGGLE_ID,
    }
}

/// 離席とみなす理由。どれか1つでもあれば離席(ロックしたままスリープから戻ることがある)。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Away {
    locked: bool,
    disconnected: bool,
    suspended: bool,
}

impl Away {
    fn any(self) -> bool {
        self.locked || self.disconnected || self.suspended
    }

    /// OS のメッセージを反映する。関係のないものなら何もしない。
    fn update(&mut self, message: &Message) {
        let code = u32::try_from(message.wparam()).unwrap_or(0);
        match message.id() {
            WM_WTSSESSION_CHANGE => match code {
                WTS_SESSION_LOCK => self.locked = true,
                WTS_SESSION_UNLOCK => self.locked = false,
                WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => self.disconnected = true,
                WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => self.disconnected = false,
                _ => {}
            },
            WM_POWERBROADCAST => match code {
                PBT_APMSUSPEND => self.suspended = true,
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => self.suspended = false,
                _ => {}
            },
            _ => {}
        }
    }
}

/// 溜まった出来事を取り出して、app に渡す。
struct Dispatcher<F> {
    receiver: EventReceiver,
    /// app の処理。渡している間は借用したままなので、入れ子の呼び出しを見分けられる。
    handler: RefCell<F>,
}

impl<F: FnMut(Event)> Dispatcher<F> {
    /// 溜まっている出来事をすべて渡し、最後に `last` を渡す。渡している途中に入れ子で呼ばれたら、何もせずに
    /// 偽を返す。
    ///
    /// 渡している間に届いた WM_EVENTS は、処理の入れ子を避けるために捨てられる。取りこぼさないよう、届いた印を
    /// 消したあとに、もう一度空なのを確かめてから終わる。
    fn deliver(&self, last: Option<Event>) -> bool {
        let Ok(mut handler) = self.handler.try_borrow_mut() else {
            return false;
        };
        loop {
            self.receiver.acknowledge();
            let mut delivered = false;
            while let Some(event) = self.receiver.next() {
                delivered = true;
                handler(event);
            }
            if !delivered {
                break;
            }
        }
        if let Some(event) = last {
            handler(event);
        }
        true
    }
}

/// 中継ウィンドウと、受け渡しのウィンドウ。捨てると、ホットキーと通知の登録を外して破棄する。
///
/// 中継ウィンドウは OS からのメッセージを出来事として溜めるだけで、取り出して app に渡すのは受け渡しの
/// ウィンドウが行う。分けるのは、app がトレイなどの返事を待っている間にも、OS からのメッセージが入れ子で
/// 届くため。1枚だと、処理の途中なので受け取れずに消えてしまう(platform/window の説明を参照)。
#[derive(Debug)]
pub struct Hub {
    window: Window,
    queue: Window,
    events: EventSender,
    retired: bool,
}

impl Hub {
    /// 作る。`handler` は出来事を1つずつ受け取る(ほかのウィンドウの処理の外で呼ばれる)。
    ///
    /// `handler` の中でウィンドウを作ったり壊したりしてよい。`handler` を呼んでいる間に入った出来事は、
    /// 戻ったあとに続けて渡す。
    pub fn create(handler: impl FnMut(Event) + 'static) -> Result<Self> {
        let class = WindowClass::register(CLASS_NAME)?;
        let queue_class = WindowClass::register(QUEUE_CLASS_NAME)?;
        let hidden = WindowSpec {
            ex_style: WS_EX_TOOLWINDOW,
            style: WS_POPUP,
            ..Default::default()
        };
        // 送り口を作るには受け渡しのウィンドウが要り、その処理は取り出し口を使う。空の入れ物を渡し、あとで入れる。
        let dispatcher = Rc::new(OnceCell::new());
        let inner = Rc::clone(&dispatcher);
        let queue = platform::create_window(queue_class, &hidden, move |_, message| {
            if message.id() != WM_EVENTS {
                return None;
            }
            let dispatcher: &Dispatcher<_> = inner.get()?;
            dispatcher.deliver(None);
            Some(0)
        })?;
        let (events, receiver) = event_channel(queue.into());
        // OnceCell は空なので必ず入る。
        let _ = dispatcher.set(Dispatcher {
            receiver,
            handler: RefCell::new(handler),
        });

        let sender = events.clone();
        let mut away = Away::default();
        let created = platform::create_window(class, &hidden, move |window, message| {
            on_message(window, &message, &sender, &mut away, |last| {
                dispatcher.get().is_some_and(|d| d.deliver(Some(last)))
            })
        });
        let window = match created {
            Ok(window) => window,
            Err(error) => {
                let _ = queue.destroy();
                return Err(error);
            }
        };
        // 失敗しても、ロックで一時停止中にならないだけで使える。ロック中は画面が切り替わるので、判定は休む。
        let _ = platform::register_session_notification(window);
        platform::accept_requests_from_lower_privilege(window);
        Ok(Self {
            window,
            queue,
            events,
            retired: false,
        })
    }

    /// 終了を決めたら呼ぶ。ホットキーと通知の登録を外し、中継ウィンドウをなくす。
    ///
    /// 片付けの間にもう一度起動されたとき、2つ目が、もう動いていると思って起動をやめるのを防ぐ。
    pub fn retire(&mut self) {
        if std::mem::replace(&mut self.retired, true) {
            return;
        }
        for id in [PICK_ID, TOGGLE_ID, ESCAPE_ID] {
            platform::unregister_hotkey(self.window, id);
        }
        platform::unregister_session_notification(self.window);
        let _ = self.window.destroy();
    }

    /// 出来事の送り口。
    pub fn sender(&self) -> EventSender {
        self.events.clone()
    }

    /// `delay_ms` 後に [`SystemEvent::Timer`] を1回送る。前の予約は置き換える。`None` なら取り消す。
    pub fn set_timer(&self, delay_ms: Option<u32>) {
        match delay_ms {
            // 作れなかったら(資源の不足)、予約なしになる。次の出来事で予約し直される。
            Some(ms) => drop(self.window.set_timer(TIMER_ID, ms.max(1))),
            None => drop(self.window.kill_timer(TIMER_ID)),
        }
    }

    /// ホットキーを登録し直す。`None` なら外すだけ。登録できなければ偽(ほかのアプリが使用中)。
    pub fn set_hotkey(&self, slot: HotkeySlot, key: Option<HotKey>) -> bool {
        let id = hotkey_id(slot);
        platform::unregister_hotkey(self.window, id);
        key.is_none_or(|key| platform::register_hotkey(self.window, id, key).is_ok())
    }

    /// Esc のホットキーを登録する、または外す。登録している間は、ほかのアプリに Esc が届かないので、エフェクトの
    /// 間だけにする。登録できなければ偽。
    pub fn set_escape(&self, enabled: bool) -> bool {
        platform::unregister_hotkey(self.window, ESCAPE_ID);
        !enabled || platform::register_escape(self.window, ESCAPE_ID).is_ok()
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.retire();
        let _ = self.queue.destroy();
    }
}

/// 中継ウィンドウのメッセージ処理。`deliver_now` は、溜まっている出来事に続けて渡したものを、その場で
/// app に渡す。app が処理の途中なら偽を返す。
fn on_message(
    window: Window,
    message: &Message,
    events: &EventSender,
    away: &mut Away,
    deliver_now: impl Fn(Event) -> bool,
) -> Option<isize> {
    let send = |event| events.send(Event::System(event));
    match message.id() {
        WM_HOTKEY => {
            match i32::try_from(message.wparam()) {
                Ok(PICK_ID) => send(SystemEvent::HotkeyPick),
                Ok(TOGGLE_ID) => send(SystemEvent::HotkeyToggle),
                Ok(ESCAPE_ID) => send(SystemEvent::HotkeyEscape),
                _ => {}
            }
            Some(0)
        }
        WM_DISPLAYCHANGE => {
            send(SystemEvent::DisplayChanged);
            Some(0)
        }
        WM_WTSSESSION_CHANGE | WM_POWERBROADCAST => {
            let before = away.any();
            away.update(message);
            if away.any() != before {
                send(SystemEvent::Away(away.any()));
            }
            // WM_POWERBROADCAST では、1 が「承知した」を表す。
            Some(1)
        }
        WM_ENDSESSION if message.wparam() != 0 => {
            // 返したあとは、いつ終了させられてもおかしくないので、溜めずに今すぐ片付ける。
            if !deliver_now(Event::System(SystemEvent::EndSession)) {
                // app の処理の途中。それが終わりしだい渡る。
                send(SystemEvent::EndSession);
            }
            Some(0)
        }
        WM_TIMER if message.timer_id() == Some(TIMER_ID) => {
            // SetTimer は繰り返し届くので、1回で止める。
            let _ = window.kill_timer(TIMER_ID);
            send(SystemEvent::Timer);
            Some(0)
        }
        id if id != 0 && id == platform::taskbar_created_message() => {
            send(SystemEvent::TaskbarCreated);
            Some(0)
        }
        id if id != 0 && id == platform::show_request_message() => {
            let (event, reply) = if message.wparam() > platform::version() {
                (SystemEvent::Superseded, Reply::Leaving)
            } else {
                (SystemEvent::SecondInstance, Reply::Shown)
            };
            send(event);
            Some(reply as isize)
        }
        _ => None,
    }
}

/// 動いている Monitoaster に、ウィンドウを前面に出すように頼む。こちらが新しい版なら、終わって譲ってもらう。
/// 見つからなければ `None`。
pub fn wake_running_instance() -> Option<Reply> {
    platform::request_show(CLASS_NAME, platform::version())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 送った出来事は順番どおりに届く。渡している間に送ったものも、続けて届く(取りこぼさない)。
    /// ホットキーと予約は、登録と取り消しができる。
    #[test]
    fn delivers_events_in_order_including_nested_ones() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let sender: Rc<OnceCell<EventSender>> = Rc::default();
        let window: Rc<OnceCell<Window>> = Rc::default();
        let (seen, nested, own) = (Rc::clone(&log), Rc::clone(&sender), Rc::clone(&window));
        let mut hub = Hub::create(move |event| {
            let Event::System(event) = event else {
                return;
            };
            seen.borrow_mut().push(event);
            if event == SystemEvent::DisplayChanged {
                let sender = nested.get().expect("送り口");
                sender.send(Event::System(SystemEvent::HotkeyPick));
                // 渡している途中にメッセージが届いても失われないこと。
                assert!(platform::pump_pending());
                sender.send(Event::System(SystemEvent::HotkeyToggle));
            }
            if event == SystemEvent::HotkeyEscape {
                // 送られたメッセージは、今の処理の途中で、その場で届く。
                let hub = *own.get().expect("中継ウィンドウ");
                platform::send_for_test(hub, WM_DISPLAYCHANGE, 0);
                platform::send_for_test(hub, WM_POWERBROADCAST, PBT_APMSUSPEND as usize);
                platform::send_for_test(hub, WM_ENDSESSION, 1);
            }
        })
        .expect("中継ウィンドウ");
        sender.set(hub.sender()).expect("送り口");
        window.set(hub.window).expect("中継ウィンドウ");

        hub.sender()
            .send(Event::System(SystemEvent::DisplayChanged));
        hub.sender()
            .send(Event::System(SystemEvent::TaskbarCreated));
        assert!(platform::pump_pending());
        assert_eq!(
            log.take(),
            [
                SystemEvent::DisplayChanged,
                SystemEvent::TaskbarCreated,
                SystemEvent::HotkeyPick,
                SystemEvent::HotkeyToggle,
            ]
        );

        // 届いた印が残ったままだと、ここで送ったものが届かなくなる。
        hub.sender()
            .send(Event::System(SystemEvent::SecondInstance));
        assert!(platform::pump_pending());
        assert_eq!(log.take(), [SystemEvent::SecondInstance]);

        // 2つ目の起動からの頼みが届く。新しい版からなら、譲る。
        let newer = platform::version() + 1;
        for (version, reply, event) in [
            (0, Reply::Shown, SystemEvent::SecondInstance),
            (newer - 1, Reply::Shown, SystemEvent::SecondInstance),
            (newer, Reply::Leaving, SystemEvent::Superseded),
        ] {
            assert_eq!(platform::request_show(CLASS_NAME, version), Some(reply));
            assert!(platform::pump_pending());
            assert_eq!(log.take(), [event]);
        }

        hub.set_timer(Some(1));
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(platform::pump_pending());
        assert_eq!(log.take(), [SystemEvent::Timer]);

        assert!(hub.set_escape(true));
        assert!(hub.set_escape(false));
        assert!(hub.set_hotkey(HotkeySlot::Pick, None));
        // app の処理の途中(トレイの返事を待つ間など)に OS から届いたメッセージも、失われない。
        hub.sender().send(Event::System(SystemEvent::HotkeyEscape));
        assert!(platform::pump_pending());
        // DisplayChanged を受けた処理は、上のとおり2つ送る。
        assert_eq!(
            log.take(),
            [
                SystemEvent::HotkeyEscape,
                SystemEvent::DisplayChanged,
                SystemEvent::Away(true),
                SystemEvent::EndSession,
                SystemEvent::HotkeyPick,
                SystemEvent::HotkeyToggle,
            ]
        );

        hub.retire();
        assert_eq!(wake_running_instance(), None);
        // 片付けを始めたあとも、残っている出来事は渡せる。
        hub.sender().send(Event::System(SystemEvent::Timer));
        assert!(platform::pump_pending());
        assert_eq!(log.take(), [SystemEvent::Timer]);
        drop(hub);
    }
}

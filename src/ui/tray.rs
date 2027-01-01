//! タスクバーの右端のアイコンと、そのメニュー、Windows の通知。app が作る。
//!
//! 既定では出さない。「Monitoasterを閉じても監視を続ける」か「Windowsの通知も表示する」をオンにした
//! ときだけ出す([`TrayView::shown`])。

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;

use windows::Win32::UI::WindowsAndMessaging::{WM_APP, WS_EX_TOOLWINDOW, WS_POPUP};

use crate::event::{Event, EventSender, TrayEvent};
use crate::face::Primary;
use crate::icon::{self, IconKind};
use crate::platform::{
    self, BASE_DPI, Icon, IconSizes, MenuItem, Message, Result, TrayAction, TrayIcon, Window,
    WindowClass, WindowSpec,
};
use crate::text::{Notice, label};
use crate::types::{MonitorInfo, Point};

/// アイコンが操作されると、OS がこのウィンドウに送るメッセージ。
const WM_TRAY: u32 = WM_APP + 1;

/// このウィンドウの中でアイコンを区別する番号。
const ICON_ID: u32 = 1;

/// アイコンとメニューに見せるもの。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayView {
    /// アイコンを出すか。
    pub shown: bool,
    /// 絵の種類。監視の状態で変わる。
    pub icon: IconKind,
    /// マウスを重ねたときの文字。
    pub tooltip: String,
    /// メニューの「監視を開始」か「監視を停止」。範囲が未選択なら `None` にして、項目を出さない。
    pub primary: Option<Primary>,
}

/// タスクバーの右端のアイコン。捨てると消す。
#[derive(Debug)]
pub struct Tray {
    /// 出していなければ `None`。持ち主の `window` より先に消す。
    icon: Option<TrayIcon>,
    image: Icon,
    /// 通知に添える、アプリの絵。
    notice_image: Icon,
    window: Window,
    /// メニューを出すときに、ウィンドウの処理が読む。
    view: Rc<RefCell<TrayView>>,
}

impl Tray {
    /// 作る。アイコンは [`TrayView::shown`] のときだけ出す。エクスプローラーが動いていなければ、
    /// エラーにせず、動き出したときの [`Self::recreate`] で出す。
    pub fn create(events: EventSender, view: TrayView) -> Result<Self> {
        let class = WindowClass::register("Monitoaster.Tray")?;
        let image = draw_icon(view.icon, icon_sizes().small)?;
        let notice_image = draw_icon(IconKind::App, icon_sizes().large)?;
        let view = Rc::new(RefCell::new(view));
        let shared = Rc::clone(&view);
        let window = platform::create_window(
            class,
            &WindowSpec {
                ex_style: WS_EX_TOOLWINDOW,
                style: WS_POPUP,
                ..Default::default()
            },
            move |window, message| on_message(window, &message, &events, &shared),
        )?;
        let mut tray = Self {
            icon: None,
            image,
            notice_image,
            window,
            view,
        };
        tray.recreate();
        Ok(tray)
    }

    /// 見せるものを変える。前と同じなら何もしない。
    pub fn update(&mut self, view: TrayView) {
        let old = self.view.replace(view.clone());
        if old.icon != view.icon
            && let Ok(image) = draw_icon(view.icon, icon_sizes().small)
        {
            self.image = image;
        }
        if old.shown != view.shown {
            self.recreate();
        } else if (old.icon != view.icon || old.tooltip != view.tooltip)
            && let Some(icon) = &self.icon
        {
            // 失敗するのはエクスプローラーがないとき。作り直されたときの recreate で追い付く。
            let _ = icon.set(&view.tooltip, &self.image);
        }
    }

    /// Windows の通知を1件出す。音は鳴らさない(効果音は audio が鳴らす)。
    pub fn notify(&mut self, notice: &Notice) {
        if let Some(icon) = &self.icon {
            // 出せなくても、バナーとウィンドウで分かる。
            let _ = icon.notify(&notice.title, &notice.body, &self.notice_image);
        }
    }

    /// アイコンを出し直す([`crate::event::SystemEvent::TaskbarCreated`] のとき)。
    pub fn recreate(&mut self) {
        // 前のものを消してから足す(同じ番号では足せないため)。
        self.icon = None;
        let view = self.view.borrow();
        if view.shown {
            let tip = &view.tooltip;
            self.icon = TrayIcon::add(self.window, ICON_ID, WM_TRAY, tip, &self.image).ok();
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.icon = None;
        let _ = self.window.destroy();
    }
}

/// アイコンの大きさ。タスクバーの右端は、主モニター(左上が原点)にある。
fn icon_sizes() -> IconSizes {
    let primary = MonitorInfo::at(&platform::monitors(), Point::default()).map(|m| m.dpi);
    platform::icon_sizes(primary.unwrap_or(BASE_DPI))
}

fn draw_icon(kind: IconKind, size: u32) -> Result<Icon> {
    Icon::from_bgra(size, &icon::render(kind, size))
}

fn on_message(
    window: Window,
    message: &Message,
    events: &EventSender,
    view: &RefCell<TrayView>,
) -> Option<isize> {
    if message.id() != WM_TRAY {
        return None;
    }
    let send = |event| events.send(Event::Tray(event));
    match platform::tray_action(message) {
        Some(TrayAction::Select) => send(TrayEvent::Open),
        Some(TrayAction::Menu(at)) => {
            // メニューを出している間に update が書き換えられるよう、借用を残さない。
            let commands = commands(view.borrow().primary);
            let items = menu_items(&commands);
            let chosen = platform::show_menu(window, &items, 1, at);
            let chosen = chosen.and_then(|id| commands.get(usize::from(id) - 1));
            if let Some((_, event)) = chosen {
                send(*event);
            }
        }
        None => {}
    }
    Some(0)
}

/// メニューの項目。先頭は、アイコンをクリックしたときと同じ働き(太字)。
fn commands(primary: Option<Primary>) -> Vec<(&'static str, TrayEvent)> {
    let mut all = vec![(label::MENU_OPEN, TrayEvent::Open)];
    all.extend(primary.map(|primary| (primary.text(), TrayEvent::Primary(primary))));
    all.push((label::MENU_EXIT, TrayEvent::Quit));
    all
}

/// メニューに渡す形にする。番号は、並びの順に 1 から。
fn menu_items(commands: &[(&'static str, TrayEvent)]) -> Vec<MenuItem> {
    let mut items = Vec::new();
    for (id, (text, event)) in (1..).zip(commands) {
        if *event == TrayEvent::Quit {
            items.push(MenuItem::Separator);
        }
        items.push(MenuItem::Command {
            id,
            text: (*text).to_owned(),
            checked: false,
        });
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    /// メニューは「開く」「監視を開始・停止」「終了」だけ。範囲がなければ、始める項目を出さない。
    #[test]
    fn menu_is_short() {
        let names = |primary| -> Vec<String> {
            menu_items(&commands(primary))
                .into_iter()
                .map(|item| match item {
                    MenuItem::Command { text, .. } => text,
                    MenuItem::Separator => "-".into(),
                })
                .collect()
        };
        assert_eq!(names(None), ["開く", "-", "終了"]);
        assert_eq!(
            names(Some(Primary::Stop)),
            ["開く", "監視を停止", "-", "終了"]
        );
    }
}

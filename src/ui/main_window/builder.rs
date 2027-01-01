//! メインウィンドウの部品(コントロールと、描くだけの子ウィンドウ)を作る。始めに1回だけ使う。
//!
//! どれも非表示で作る。置く場所と見た目は、あとで [`Ui::refresh`] が決める。

#![forbid(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use windows::Win32::UI::Controls::TBS_NOTICKS;
use windows::Win32::UI::WindowsAndMessaging::{
    BS_OWNERDRAW, DLGC_STATIC, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY,
    WINDOW_STYLE, WM_GETDLGCODE, WM_PAINT, WS_CHILD, WS_CLIPSIBLINGS, WS_GROUP, WS_TABSTOP,
    WS_VSCROLL,
};

use super::fields::Input;
use super::pages::{Class, Model, Page, Role, Spec};
use super::{Item, LateUi, Ui};
use crate::config::{MAX_MESSAGE_CHARS, MAX_PATH_CHARS};
use crate::platform::{
    self, CommonControl, Control, ControlClass, Dc, DoubleClick, KeyHook, Look, PostTarget, Result,
    Window, WindowClass, WindowSpec,
};
use crate::text::label;
use crate::types::{AfterDetect, Choice, EffectKind, Level, Rect, Trigger};

/// 大きいボタンの番号(IDOK)。Enter がどのボタンを押すかを、OS がこの番号で決める。
pub(super) const ID_PRIMARY: u16 = 1;

/// ほかの部品の番号の始まり。Esc の番号(IDCANCEL = 2)と重ならないようにする。
const FIRST_ID: u16 = 100;

/// 部品を作るのに使うもの。
pub(super) struct Builder<'a> {
    /// 親になるメインウィンドウ。
    pub(super) window: Window,
    /// 描くだけの部品のクラス。
    pub(super) panel: WindowClass,
    /// 部品の処理から [`Ui`] を使うための置き場。
    pub(super) ui: &'a LateUi,
    /// 始めの画面。読み上げる文字を決めるのに使う。
    pub(super) model: &'a Model,
    /// ライセンスの本文の先頭に書く、設定ファイルの場所。
    pub(super) settings_path: &'a Path,
}

impl Builder<'_> {
    /// すべての部品を、[`Role::all`] の順に作る。作った順に、Tab キーで進む。
    pub(super) fn items(&self) -> Result<Vec<Item>> {
        let create = |(index, role)| {
            Ok(Item {
                role,
                control: self.create(role, index)?,
                spec: RefCell::default(),
                rect: Cell::default(),
                shown: Cell::new(false),
            })
        };
        Role::all().into_iter().enumerate().map(create).collect()
    }

    /// `index` は [`Ui::items`] での位置。
    fn create(&self, role: Role, index: usize) -> Result<Control> {
        let id = match role {
            Role::Primary => ID_PRIMARY,
            _ => FIRST_ID + u16::try_from(index).unwrap_or(0),
        };
        match role.class() {
            Class::Button => self.button(role, id, index),
            Class::Name => self.name(role, id, index),
            Class::Slider => self.slider(role, id, index),
            Class::HotKey => self.hotkey_field(id),
            Class::Edit => self.edit(role, id),
            Class::Text => self.license_text(id),
            Class::Panel => self.panel(role, index),
        }
    }

    /// 部品を描くときに呼ぶ処理。
    fn painter(&self, index: usize) -> impl FnMut(&mut Dc, Rect, Look) + 'static {
        let ui = Rc::clone(self.ui);
        move |dc, area, look| {
            if let Some(ui) = ui.get() {
                ui.draw(index, dc, area, look);
            }
        }
    }

    fn button(&self, role: Role, id: u16, index: usize) -> Result<Control> {
        // 札の上の「再生」は、Tab では飛ばし、札から矢印キーで移る。
        let stop = match role {
            Role::Play(_) => WINDOW_STYLE(0),
            _ => WS_TABSTOP,
        };
        let style = WINDOW_STYLE(BS_OWNERDRAW as u32) | stop | group(role);
        let button = self.control(ControlClass::Button, id, &self.spoken(role), style)?;
        // 大きいボタンは、押すと「停止」に変わる。2回目まで数えると、始めてすぐ止まる。
        let double_click = match role {
            Role::Primary => DoubleClick::PressesOnce,
            _ => DoubleClick::PressesTwice,
        };
        button.skin(double_click, self.painter(index))?;
        Ok(button)
    }

    fn name(&self, role: Role, id: u16, index: usize) -> Result<Control> {
        let name = self.control(ControlClass::Static, id, &self.spoken(role), WS_GROUP)?;
        name.skin(DoubleClick::PressesOnce, self.painter(index))?;
        Ok(name)
    }

    fn slider(&self, role: Role, id: u16, index: usize) -> Result<Control> {
        let style = WINDOW_STYLE(TBS_NOTICKS) | WS_TABSTOP | WS_GROUP;
        let slider = self.common_control(CommonControl::Trackbar, id, style)?;
        if let Role::Dial(dial) = role {
            let (max, page) = dial.range();
            slider.set_slider_range(max, page);
        }
        slider.skin(DoubleClick::PressesOnce, self.painter(index))?;
        Ok(slider)
    }

    fn hotkey_field(&self, id: u16) -> Result<Control> {
        let style = WS_TABSTOP | WS_GROUP;
        let field = self.common_control(CommonControl::HotKey, id, style)?;
        field.remove_edge();
        field.hook_keys(KeyHook::HotKey)?;
        Ok(field)
    }

    fn edit(&self, role: Role, id: u16) -> Result<Control> {
        let style = WINDOW_STYLE(ES_AUTOHSCROLL as u32) | WS_TABSTOP | WS_GROUP;
        let edit = self.control(ControlClass::Edit, id, "", style)?;
        edit.hook_keys(KeyHook::TabOnly)?;
        edit.limit_text(match role {
            Role::Input(Input::Message) => MAX_MESSAGE_CHARS,
            _ => MAX_PATH_CHARS,
        });
        Ok(edit)
    }

    fn license_text(&self, id: u16) -> Result<Control> {
        let style = WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32);
        let style = style | WS_VSCROLL | WS_TABSTOP | WS_GROUP;
        let text = license_text(self.settings_path);
        let edit = self.control(ControlClass::Edit, id, &text, style)?;
        edit.hook_keys(KeyHook::ReadOnlyText)?;
        Ok(edit)
    }

    /// 描くだけの部品を作る。
    fn panel(&self, role: Role, index: usize) -> Result<Control> {
        let ui = Rc::clone(self.ui);
        let spec = WindowSpec {
            style: WS_CHILD | WS_CLIPSIBLINGS,
            parent: Some(self.window),
            ..Default::default()
        };
        let window = platform::create_window(self.panel, &spec, move |window, message| {
            // キーボードで移れない、ただの文字として扱わせる。
            if message.id() == WM_GETDLGCODE {
                return Some(DLGC_STATIC as isize);
            }
            let ui = ui.get()?;
            if role == Role::Stage {
                return ui.on_stage(window, &message);
            }
            (message.id() == WM_PAINT).then(|| {
                platform::paint(window, |dc, client| {
                    ui.draw(index, dc, client, Look::default());
                });
                0
            })
        })?;
        Ok(window.into())
    }

    /// 見えない子ウィンドウを作る。`message` が届いたら `run` を呼ぶためだけに使う。
    pub(super) fn receiver(
        &self,
        message: u32,
        run: impl Fn(&Ui, Window) + 'static,
    ) -> Result<PostTarget> {
        let ui = Rc::clone(self.ui);
        let spec = WindowSpec {
            style: WS_CHILD,
            parent: Some(self.window),
            ..Default::default()
        };
        let window = platform::create_window(self.panel, &spec, move |window, received| {
            (received.id() == message).then(|| {
                if let Some(ui) = ui.get() {
                    run(ui, window);
                }
                0
            })
        })?;
        Ok(window.into())
    }

    /// 読み上げる文字。
    fn spoken(&self, role: Role) -> String {
        Spec::of(role, self.model).spoken
    }

    fn control(
        &self,
        class: ControlClass,
        id: u16,
        title: &str,
        style: WINDOW_STYLE,
    ) -> Result<Control> {
        let spec = WindowSpec {
            style: style | WS_CLIPSIBLINGS,
            title,
            parent: Some(self.window),
            ..Default::default()
        };
        platform::create_control(class, id, &spec).map(Control::from)
    }

    fn common_control(
        &self,
        class: CommonControl,
        id: u16,
        style: WINDOW_STYLE,
    ) -> Result<Control> {
        let spec = WindowSpec {
            style: style | WS_CLIPSIBLINGS,
            parent: Some(self.window),
            ..Default::default()
        };
        platform::create_common_control(class, id, &spec)
    }
}

/// 組の先頭の部品なら `WS_GROUP`。矢印キーで移れるのは、同じ組の中だけ。
fn group(role: Role) -> WINDOW_STYLE {
    let first = match role {
        Role::Tab(page) => page == Page::ALL[0],
        Role::Trigger(trigger) => trigger == Trigger::ALL[0],
        Role::After(after) => after == AfterDetect::ALL[0],
        Role::Intensity(level) => level == Level::ALL[0],
        // エフェクトの札と「再生」は、合わせて1つの組。
        Role::Play(kind) => kind == EffectKind::ALL[0],
        Role::Effect(_) => false,
        _ => true,
    };
    if first { WS_GROUP } else { WINDOW_STYLE(0) }
}

/// ライセンスの欄の本文。先頭に、設定ファイルの場所を書く。
pub(super) fn license_text(settings_path: &Path) -> String {
    let licenses = include_str!("../../../assets/licenses.txt");
    let file = label::SETTINGS_FILE;
    let text = format!("{file}{}\n\n", settings_path.display());
    // 入力欄の改行は CRLF だけ。
    (text + &unwrap(licenses)).replace('\n', "\r\n")
}

/// 段落の途中の改行をつなぐ。欄の幅で折り返すので、残すと行の長さがばらばらになる。
pub(super) fn unwrap(text: &str) -> String {
    let mut out = String::new();
    let mut last = "";
    for line in text.lines() {
        // 字下げした行は、1行で1つ。
        if last.is_empty() || line.is_empty() || line.starts_with(' ') {
            out.push('\n');
        } else if last.is_ascii() {
            out.push(' ');
        }
        out.push_str(line);
        last = line;
    }
    out.trim_start().to_owned()
}

//! メインウィンドウに届くメッセージと、利用者の操作を受ける。
//!
//! 部品の見た目は書き換えず、画面に映すもの([`Model`](super::pages::Model))を変えて
//! [`Ui::refresh_soon`] を呼ぶ(理由は親のモジュールの説明)。app が決めることは、[`WindowEvent`] で頼む。

#![forbid(unsafe_code)]

use windows::Win32::Graphics::Gdi::COLOR_WINDOW;
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, DC_HASDEFID, DM_GETDEFID, EN_CHANGE, EN_KILLFOCUS, EN_SETFOCUS, IDCANCEL,
    MA_ACTIVATEANDEAT, SC_MINIMIZE, SPI_SETNONCLIENTMETRICS, WM_ACTIVATE, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DPICHANGED, WM_DROPFILES, WM_ERASEBKGND, WM_HSCROLL,
    WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_PAINT, WM_SETCURSOR, WM_SETFOCUS, WM_SETTINGCHANGE,
    WM_SHOWWINDOW, WM_SYSCOLORCHANGE, WM_SYSCOMMAND, WM_THEMECHANGED, WM_WINDOWPOSCHANGED,
};

use super::builder::ID_PRIMARY;
use super::fields::{Input, List, flip_effect};
use super::pages::{Page, Role};
use super::{Item, Ui, WM_CHOOSE};
use crate::config::STEPS;
use crate::event::WindowEvent;
use crate::face::Primary;
use crate::platform::{self, Align, Command, MenuItem, Message, WM_SWITCH_TAB, Window};
use crate::types::SoundKind;
use crate::wavfile;

impl Ui {
    // ---- 上半分 ----------------------------------------------------------------------------

    /// 絵をクリックして色を選べるか。うっかり変えないよう、色の設定と、監視する範囲の絵の両方が
    /// 見えているときだけ(範囲を選んでもらうときは、代わりに選び方の絵を出している)。
    pub(super) fn picks_color(&self) -> bool {
        let model = self.model.borrow();
        model.page == Some(Page::Watch)
            && model.settings.watch().is_by_color()
            && model.face.primary != Primary::Pick
            && self.stage.borrow().has_image()
    }

    /// 上半分のメッセージ処理。
    pub(super) fn on_stage(&self, window: Window, message: &Message) -> Option<isize> {
        match message.id() {
            WM_PAINT => {
                self.paint_stage(window);
                Some(0)
            }
            // ウィンドウを前に出すために押しただけのときは、色を選んだことにしない。
            WM_MOUSEACTIVATE if platform::foreground_window() != Some(self.window.id()) => {
                Some(MA_ACTIVATEANDEAT as isize)
            }
            WM_SETCURSOR if self.picks_color() => {
                platform::set_cross_cursor();
                Some(1)
            }
            WM_LBUTTONDOWN if self.picks_color() => {
                let at = message.mouse_pos();
                let color = self.stage.borrow().color_at(&self.style.borrow(), at);
                if let Some(color) = color {
                    self.change(|s| s.watch_mut().color = color);
                }
                Some(0)
            }
            _ => None,
        }
    }

    // ---- メッセージ ------------------------------------------------------------------------

    /// メインウィンドウのメッセージ処理。コントロールは書き換えず、[`Self::refresh_soon`] に任せる。
    ///
    /// `None` を返すと、OS の既定の処理に回る。
    pub(super) fn on_message(&self, message: &Message) -> Option<isize> {
        match message.id() {
            WM_PAINT => self.paint(),
            WM_ERASEBKGND => return Some(1),
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => return self.on_control_color(message),
            WM_COMMAND => self.on_command(message.command()?),
            WM_HSCROLL => self.on_scroll(self.item_of(message.scrolled_control()?.into())?),
            WM_DROPFILES => self.on_drop(message.dropped_file()?),
            WM_SWITCH_TAB => self.switch_tab(message.wparam() != 0),
            WM_CLOSE => self.send(WindowEvent::Close),
            WM_SETFOCUS => self.restore_focus(),
            WM_DPICHANGED => {
                let _ = self.window.move_to(message.suggested_rect()?);
                self.restyle_soon();
            }
            // IsDialogMessage が、Enter で押すボタンを決めるために聞いてくる。
            DM_GETDEFID => return Some(((DC_HASDEFID << 16) | u32::from(ID_PRIMARY)) as isize),

            // ここから下は、OS の既定の処理にも回す。
            WM_WINDOWPOSCHANGED => {
                self.on_position_changed();
                return None;
            }
            // 別のウィンドウに移る(下位が 0)か、隠れる。最小化では WM_ACTIVATE より先にフォーカスが
            // 外れるので、下の WM_SYSCOMMAND で覚える。
            WM_ACTIVATE | WM_SHOWWINDOW if message.wparam() & 0xFFFF == 0 => {
                self.remember_focus();
                return None;
            }
            // 別のウィンドウから戻った。
            WM_ACTIVATE => {
                self.send(WindowEvent::LookedAt);
                return None;
            }
            WM_SYSCOMMAND if message.wparam() & 0xFFF0 == SC_MINIMIZE as usize => {
                self.remember_focus();
                return None;
            }
            WM_SETTINGCHANGE => {
                if u32::try_from(message.wparam()) == Ok(SPI_SETNONCLIENTMETRICS.0) {
                    self.restyle_soon();
                }
                return None;
            }
            WM_SYSCOLORCHANGE => {
                for item in &self.items {
                    item.control.refresh_system_colors();
                }
                self.on_theme_changed();
                return None;
            }
            WM_THEMECHANGED => {
                self.on_theme_changed();
                return None;
            }
            _ => return None,
        }
        Some(0)
    }

    /// 入力欄などの、文字と背景の色の問い合わせに答える。
    fn on_control_color(&self, message: &Message) -> Option<isize> {
        let value = message.lparam().cast_unsigned();
        let item = self.items.iter().find(|i| i.control.value() == value)?;
        let theme = self.style.borrow().theme;
        let color = if item.control.is_enabled() {
            theme.text
        } else {
            theme.edge
        };
        Some(platform::control_color(message, color, COLOR_WINDOW))
    }

    /// スライダーが動いた。
    fn on_scroll(&self, item: &Item) {
        if let Role::Dial(dial) = item.role
            && !self.refreshing.get()
        {
            self.change(|s| dial.apply(item.control.slider(), s));
            item.control.invalidate();
        }
    }

    /// 位置、大きさ、見えているかのどれかが変わった。
    fn on_position_changed(&self) {
        let visible = self.is_visible();
        if self.told_visible.replace(visible) != visible {
            self.send(WindowEvent::Visible(visible));
            // 最小化されていた間の変化に、大きさを合わせる。
            if visible {
                self.refresh_soon();
            }
        } else if visible {
            self.send(WindowEvent::Moved);
        }
    }

    /// ハイコントラストの切り替えなどで、色の組が変わった。
    fn on_theme_changed(&self) {
        self.caption.forget();
        self.restyle_soon();
    }

    /// ウィンドウに戻ったときに同じ所から続けられるように、フォーカスのある部品を覚える。
    fn remember_focus(&self) {
        if let Some(item) = self.focused() {
            self.last_focus.set(Some(item.control));
        }
    }

    /// [`Self::remember_focus`] で覚えた部品か、その代わりになる部品に、フォーカスを戻す。
    fn restore_focus(&self) {
        let last = self.last_focus.get();
        match last.and_then(|control| self.item_of(control)) {
            Some(item) if item.can_focus() => item.control.set_focus(),
            Some(item) => self.focus(self.stand_in(item)),
            None => self.focus(Role::Primary),
        }
        // 入力欄の縁の色を変える。欄からの EN_SETFOCUS は、この処理の入れ子になって届かない。
        self.window.invalidate();
    }

    /// 部品とキーの操作。
    pub(super) fn on_command(&self, command: Command) {
        let code = u32::from(command.code);
        // 反映の途中で入れ子に届いた「変わった」は、利用者の操作ではない。
        if self.refreshing.get() && code != EN_KILLFOCUS {
            return;
        }
        // Esc は IDCANCEL、Enter は IDOK(大きいボタンの番号)として届く。
        if i32::from(command.id) == IDCANCEL.0 {
            self.step_back();
            return;
        }
        let item = if command.id == ID_PRIMARY {
            // 自前で描くボタンは、フォーカスがあっても、OS が Enter で押すボタンとみなさない。
            // いつも大きいボタンの番号で届くので、フォーカスのある部品に直す。
            self.focused().or_else(|| self.find(Role::Primary))
        } else {
            command.control.and_then(|c| self.item_of(c.into()))
        };
        let Some(item) = item else {
            return;
        };
        if command.id == ID_PRIMARY && item.is_typed() {
            self.commit_typed();
            return;
        }
        match item.role {
            Role::Input(input) => self.on_input(input, code, item),
            Role::HotKey(slot) => self.on_hotkey(slot, code, item),
            role if code == BN_CLICKED => self.on_click(role),
            _ => {}
        }
    }

    /// 入力欄からの通知。`code` は通知の番号(`EN_CHANGE` など)。
    fn on_input(&self, input: Input, code: u32, item: &Item) {
        match code {
            EN_CHANGE => {
                let typed = item.control.text();
                self.change(|s| input.apply(&typed, s));
            }
            // 縁の色を変える。欄を離れたときは、使う形に直した値も映す。
            EN_SETFOCUS | EN_KILLFOCUS => {
                self.window.invalidate();
                self.refresh_soon();
            }
            _ => {}
        }
    }

    /// 入力中の欄の値を確定する(Enter)。使う形に直した値を、欄にも映す。
    fn commit_typed(&self) {
        self.pending.commit.set(true);
        self.model.borrow_mut().refused_hotkey = None;
        self.refresh_soon();
    }

    /// 開いているものを、1つ閉じる(Esc)。なければ、通知を閉じる。バナーはフォーカスを持たないので、キーボード
    /// では、ここから閉じる。
    pub(super) fn step_back(&self) {
        let (licenses, page) = {
            let model = self.model.borrow();
            (model.licenses, model.page)
        };
        if licenses {
            self.model.borrow_mut().licenses = false;
            self.refresh_soon();
        } else if page.is_some() {
            self.open(None);
        } else {
            self.send(WindowEvent::Dismiss);
        }
    }

    /// 設定を開いていれば、隣のタブに移る(Ctrl+Tab)。`back` なら前のタブ。
    fn switch_tab(&self, back: bool) {
        let page = self.model.borrow().page;
        if let Some(page) = page {
            self.open(Some(page.next(back)));
        }
    }

    /// 部品が押された。
    pub(super) fn on_click(&self, role: Role) {
        match role {
            Role::Primary => {
                let primary = self.model.borrow().face.primary;
                self.send(WindowEvent::Primary(primary));
            }
            Role::PickRegion => self.send(WindowEvent::Primary(Primary::Pick)),
            Role::Test => self.send(WindowEvent::Test),
            Role::ChangeCondition => {
                let trigger = self.model.borrow().settings.watch().trigger;
                self.open(Some(Page::Watch));
                self.pending.focus.set(Some(Role::Trigger(trigger)));
            }
            Role::LessSensitive => self.lower_sensitivity(),
            Role::Settings => {
                let open = self.model.borrow().page.is_none();
                self.open(open.then(|| self.first_page()));
            }
            Role::ClosePane => self.open(None),
            Role::Tab(page) => self.open(Some(page)),
            Role::List(list) => {
                self.chooser.list.set(Some(list));
                self.chooser.target.post(WM_CHOOSE);
            }
            Role::Trigger(trigger) => self.change(|s| s.watch_mut().trigger = trigger),
            Role::Switch(switch) => self.change(|s| switch.flip(s)),
            Role::After(after) => self.change(|s| s.watch_mut().after_detect = after),
            Role::Effect(kind) => self.change(|s| flip_effect(kind, s)),
            Role::Play(kind) => self.send(WindowEvent::PlayEffect(kind)),
            Role::Intensity(level) => self.change(|s| s.effects.intensity = level),
            Role::PlaySound => self.send(WindowEvent::PlaySound),
            Role::Licenses => {
                let mut model = self.model.borrow_mut();
                model.licenses = !model.licenses;
                drop(model);
                self.refresh_soon();
            }
            // 押す部品ではない。部品を足したときに書き忘れないよう、すべて並べる。
            Role::Stage
            | Role::Headline
            | Role::Detail(_)
            | Role::Remark(_)
            | Role::History
            | Role::DialName(_)
            | Role::Dial(_)
            | Role::InputName(_)
            | Role::Input(_)
            | Role::HotKeyName(_)
            | Role::HotKey(_)
            | Role::LicenseText => {}
        }
    }

    /// 感度を1段階下げて、監視をやり直す。
    fn lower_sensitivity(&self) {
        self.change(|s| {
            let sensitivity = &mut s.watch_mut().sensitivity;
            *sensitivity = sensitivity.saturating_sub(1).max(*STEPS.start());
        });
        self.send(WindowEvent::Primary(Primary::Again));
    }

    /// 「設定」で最初に見せるタブ。問題があれば、そのタブ。
    fn first_page(&self) -> Page {
        self.model.borrow().problem_page().unwrap_or(Page::Watch)
    }

    /// 一覧を開き、選ばれたものを設定に入れる。閉じるまで戻らない。`window` は見えない子ウィンドウ。
    pub(super) fn choose(&self, window: Window) {
        let Some(list) = self.chooser.list.take() else {
            return;
        };
        let item = self.find(Role::List(list));
        let Some(anchor) = item.and_then(|item| item.control.screen_rect()) else {
            return;
        };
        // 設定の行から開く一覧は、値のある右側に揃える。
        let align = match list {
            List::Trigger => Align::Left,
            List::Color | List::Hold | List::SoundKind => Align::Right,
        };
        let choices = list.choices(&self.model.borrow().settings);
        let items: Vec<MenuItem> = (1..)
            .zip(choices)
            .map(|(id, (text, checked))| MenuItem::Command { id, text, checked })
            .collect();
        let Some(id) = platform::show_dropdown(window, &items, anchor, align) else {
            if anchor.contains(platform::cursor_pos()) {
                // 同じ部品をもう一度押して閉じたとき、また開かないようにする。
                platform::discard_press();
            }
            return;
        };
        self.change(|s| list.apply(usize::from(id) - 1, s));
        // 色の条件を選んだら、どの色かを続けて選べるように、設定を開く。
        if list == List::Trigger && self.model.borrow().settings.watch().is_by_color() {
            self.open(Some(Page::Watch));
        }
    }

    /// ドロップされたファイルを使う。音の種類を WAV ファイルに切り替えてパスを入れ、その欄を見せる。
    pub(super) fn on_drop(&self, path: &str) {
        self.change(|s| {
            s.notify.sound.enabled = true;
            s.notify.sound.kind = SoundKind::Wav;
            s.notify.sound.wav_path = wavfile::clean_input(path).to_owned();
        });
        // パスの欄に入力中でも、ドロップされたものに書き換える。
        self.pending.commit.set(true);
        self.open(Some(Page::Notify));
    }
}

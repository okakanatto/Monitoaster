//! メインウィンドウ。上半分は監視している範囲の絵とグラフ、下半分は状態と2つの大きいボタン。
//! 「設定」を押すと右に広がり、設定の項目が出る。
//!
//! 画面は [`Model`] だけで決まる。操作されたら、設定の写しを変えて app に送るだけにし、コントロールへの
//! 反映は [`Ui::refresh`] の1か所で行う。前と違う部品だけを書き換えるので、何度呼んでもちらつかない。
//!
//! - [`pages`] 部品の一覧と、置き場所、見た目
//! - [`fields`] 設定の項目の、名前と値の変え方
//! - [`stage`] 上半分に描く絵とグラフ
//! - [`builder`] 部品を作る
//! - [`paint`] 下地と部品を描く
//! - [`messages`] 届くメッセージと、利用者の操作を受ける
//! - [`position`] ウィンドウの位置と大きさ
//! - [`hotkeys`] ショートカットキーの欄
//!
//! # 反映を後回しにする理由
//!
//! コントロールの文字などを変えると、その場で親に問い合わせが来る(`WM_CTLCOLORSTATIC` など)。
//! メインウィンドウのメッセージ処理の中で変えると、その問い合わせは入れ子になって処理に届かず
//! (platform/window の「メッセージ処理の決まり」)、違う色で描かれてしまう。そこで、見えない
//! 子ウィンドウに [`WM_REFRESH`] を送るだけにし、その子の処理の中で反映する。選択肢の一覧も、
//! 開いている間ずっと戻らないので、別の見えない子ウィンドウの処理から開く。

#![forbid(unsafe_code)]

mod builder;
mod fields;
mod hotkeys;
mod messages;
mod pages;
mod paint;
mod position;
mod stage;

use std::cell::{Cell, OnceCell, RefCell};
use std::path::Path;
use std::rc::Rc;

use windows::Win32::UI::WindowsAndMessaging::{
    SW_RESTORE, SW_SHOW, SW_SHOWNA, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WINDOW_STYLE, WM_APP,
    WS_CAPTION, WS_CLIPCHILDREN, WS_EX_ACCEPTFILES, WS_MINIMIZEBOX, WS_SYSMENU,
};

use self::builder::Builder;
use self::fields::List;
use self::hotkeys::keys_of;
use self::pages::{Class, Decor, Layout, Model, Page, Role, Spec};
use self::paint::Caption;
use self::position::{Position, work_area};
use self::stage::Stage;
use super::parts::theme::Style;
use crate::config::Settings;
use crate::event::{Event, EventSender, WindowEvent};
use crate::face::Face;
use crate::history::Entry;
use crate::platform::{self, Control, PostTarget, Result, Window, WindowClass, WindowSpec};
use crate::sample::Sample;
use crate::text;
use crate::types::Rect;

pub use self::pages::Remarks;

/// [`Ui::refresh`] を頼むメッセージ。見えない子ウィンドウに送る。
const WM_REFRESH: u32 = WM_APP + 1;

/// 一覧を開くことを頼むメッセージ。もう1つの見えない子ウィンドウに送る。
const WM_CHOOSE: u32 = WM_APP + 2;

/// メインウィンドウのスタイル。大きさは変えられない。
const STYLE: WINDOW_STYLE =
    WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0);

/// 枠を含めた大きさの目安(96 DPI)。設定を開いた大きさで、画面に収まるかを見る。枠は、左右を合わせて16、
/// タイトルバーと下を合わせて40と見ておく。
const OUTER: (i32, i32) = (pages::CLIENT.0 + pages::PANE_W + 16, pages::CLIENT.1 + 40);

/// 画面に映すもののうち、設定のほかに app が渡すもの。
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// 状態の見た目。
    pub face: Face,
    /// 履歴。新しい順。
    pub history: Vec<Entry>,
    /// 直した方がよい問題。
    pub remarks: Remarks,
}

/// メインウィンドウ。アプリが終わるまで1つを使い続ける。
#[derive(Debug)]
pub struct MainWindow {
    ui: Rc<Ui>,
}

/// ウィンドウクラス。1つのプロセスで1回だけ登録する。
#[derive(Clone, Copy, Debug)]
struct Classes {
    window: WindowClass,
    panel: WindowClass,
}

impl Classes {
    fn register() -> Result<Self> {
        Ok(Self {
            // 背景は、どちらも自分で塗る。
            window: WindowClass::register("Monitoaster.Main")?,
            panel: WindowClass::register("Monitoaster.Panel")?,
        })
    }
}

impl MainWindow {
    /// 非表示で作る。`settings_path` は、ライセンスの本文の先頭に出す設定ファイルの場所。
    pub fn create(
        events: EventSender,
        settings: &Settings,
        view: &View,
        settings_path: &Path,
    ) -> Result<Self> {
        Self::create_in(Classes::register()?, events, settings, view, settings_path)
    }

    fn create_in(
        classes: Classes,
        events: EventSender,
        settings: &Settings,
        view: &View,
        settings_path: &Path,
    ) -> Result<Self> {
        platform::init_common_controls()?;
        // 部品を作り終えるまでは空で、メッセージ処理は何もしない。
        let late: LateUi = Rc::default();
        let inner = Rc::clone(&late);
        let window = platform::create_window(
            classes.window,
            &WindowSpec {
                ex_style: WS_EX_ACCEPTFILES,
                style: STYLE,
                title: text::APP_NAME,
                ..Default::default()
            },
            move |_, message| inner.get()?.on_message(&message),
        )?;
        let model = Model {
            settings: settings.clone(),
            face: view.face.clone(),
            history: view.history.clone(),
            remarks: view.remarks.clone(),
            page: None,
            licenses: false,
            editing_hotkey: None,
            refused_hotkey: None,
        };
        match Ui::build(window, classes.panel, &late, events, model, settings_path) {
            Ok(ui) => {
                let ui = Rc::new(ui);
                // OnceCell は空なので必ず入る。
                let _ = late.set(Rc::clone(&ui));
                platform::hide_focus_until_keyboard(window);
                ui.refresh();
                Ok(Self { ui })
            }
            Err(error) => {
                let _ = window.destroy();
                Err(error)
            }
        }
    }

    /// ウィンドウ。メッセージループが、Tab や Enter などのキーの処理に使う。
    pub fn window(&self) -> Window {
        self.ui.window
    }

    /// 表示して前面に出す。最小化されていたら戻す。
    pub fn show(&self) {
        let ui = &self.ui;
        ui.decide_position();
        let minimized = platform::is_minimized(ui.window);
        ui.window.show(if minimized { SW_RESTORE } else { SW_SHOW });
        ui.return_to_screen();
        ui.window.set_foreground();
    }

    /// 隠す前の重なり順のまま出す。前面のウィンドウは変えない。
    pub fn show_behind(&self) {
        self.ui.window.show(SW_SHOWNA);
        self.ui.return_to_screen();
    }

    /// 隠す。
    pub fn hide(&self) {
        self.ui.window.hide();
    }

    /// 表示されているか(最小化されていれば偽)。
    #[cfg(test)]
    pub fn is_visible(&self) -> bool {
        self.ui.is_visible()
    }

    /// 監視する `region` を自分が隠さないよう、重ならない、いちばん近い所へ動かす。
    ///
    /// 重なっていないか、空いている所がなければ動かない。最初に出す前に呼ぶと、そこが最初の位置になる。
    pub fn move_beside(&self, region: Rect) {
        self.ui.decide_position();
        self.ui.move_beside(region);
    }

    /// 画面の取り込みに写らないようにするか。監視する範囲に重なっても監視を続けられるよう、app が使う。
    pub fn set_excluded_from_capture(&self, excluded: bool) {
        let ui = &self.ui;
        if ui.excluded.replace(excluded) != excluded {
            let affinity = if excluded {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            // 失敗しても、重なった所が「隠れている」とみなされるだけ。
            let _ = ui.window.set_display_affinity(affinity);
        }
    }

    /// 今の位置と大きさ。見えていなければ `None`。
    pub fn visible_rect(&self) -> Option<Rect> {
        self.ui
            .is_visible()
            .then(|| self.ui.window.window_rect().ok())
            .flatten()
    }

    /// app が変えた範囲を映す。ほかの設定には触れない。利用者が変えたばかりで、まだ app に届いていないことがある。
    pub fn set_region(&self, region: Rect) {
        self.ui.model.borrow_mut().settings.watch_mut().region = Some(region);
        self.ui.refresh();
    }

    /// 状態、履歴、問題の表示を変える。前と同じ部分は描き直さない。
    pub fn set_view(&self, view: View) {
        {
            let mut model = self.ui.model.borrow_mut();
            if model.face == view.face
                && model.history == view.history
                && model.remarks == view.remarks
            {
                return;
            }
            model.face = view.face;
            model.history = view.history;
            model.remarks = view.remarks;
        }
        self.ui.refresh();
    }

    /// 監視の結果を絵とグラフに映す。`None` なら消し、持っている絵も捨てる。
    pub fn set_sample(&self, sample: Option<Sample>) {
        let ui = &self.ui;
        match sample {
            Some(sample) => ui.stage.borrow_mut().show(sample),
            None => ui.stage.borrow_mut().clear(),
        }
        ui.redraw(Role::Stage);
    }
}

impl Drop for MainWindow {
    fn drop(&mut self) {
        // 子ウィンドウと、処理が持つ値も一緒に片付く。
        let _ = self.ui.window.destroy();
    }
}

/// メッセージ処理から [`Ui`] を使うための置き場。部品を作り終えるまで空。
type LateUi = Rc<OnceCell<Rc<Ui>>>;

/// 部品1つのコントロールと、今の様子。
#[derive(Debug)]
struct Item {
    role: Role,
    control: Control,
    /// 今の見た目。
    spec: RefCell<Option<Spec>>,
    /// 今置いてある場所(物理ピクセル)。
    rect: Cell<Rect>,
    shown: Cell<bool>,
}

impl Item {
    /// フォーカスを置けるか(見えていて、灰色でない)。
    fn can_focus(&self) -> bool {
        self.shown.get() && self.control.is_enabled()
    }

    /// 文字が値や本文そのものの部品か。読み上げる文字を、別に付けない。
    fn is_typed(&self) -> bool {
        matches!(self.role.class(), Class::Edit | Class::Text | Class::HotKey)
    }
}

/// メインウィンドウの中身。[`MainWindow`] とメッセージ処理が共有する。
///
/// 部品を変えると、その場で部品の描画や通知の処理が呼ばれ、それも [`Ui`] を使う。二重に借りないよう、
/// `RefCell` を借りたまま、部品を変えたり、フォーカスを移したりしないこと。
#[derive(Debug)]
struct Ui {
    window: Window,
    events: EventSender,
    style: RefCell<Style>,
    model: RefCell<Model>,
    stage: RefCell<Stage>,
    items: Vec<Item>,
    /// 下地に描いてあるもの。
    decor: RefCell<Vec<Decor>>,

    /// 反映している最中か。自分で変えたコントロールからの「変わった」を、操作と取り違えないため。
    refreshing: Cell<bool>,
    pending: Pending,
    chooser: Chooser,
    position: Position,
    caption: Caption,
    /// 別のウィンドウに移る前にフォーカスのあった部品。
    last_focus: Cell<Option<Control>>,
    /// 画面の取り込みに写らないようにしてあるか。
    excluded: Cell<bool>,
    /// 最後に伝えた [`WindowEvent::Visible`]。
    told_visible: Cell<bool>,
}

/// 反映([`Ui::refresh`])の予約。
#[derive(Debug)]
struct Pending {
    /// [`WM_REFRESH`] の宛先と、送ってあるか。
    target: PostTarget,
    posted: Cell<bool>,
    /// 次の反映で、寸法とフォントも決め直す(拡大率、フォント、色の組が変わったとき)。
    restyle: Cell<bool>,
    /// 次の反映で、入力中の欄も今の設定で書き直す(Enter で値を確定したとき)。
    commit: Cell<bool>,
    /// 次の反映で、フォーカスを移す先。まだ出していない部品には、先に移せない。
    focus: Cell<Option<Role>>,
}

/// 選択肢の一覧を開く頼み。
#[derive(Debug)]
struct Chooser {
    /// [`WM_CHOOSE`] の宛先。
    target: PostTarget,
    /// これから開く一覧。
    list: Cell<Option<List>>,
}

impl Ui {
    fn build(
        window: Window,
        panel: WindowClass,
        late: &LateUi,
        events: EventSender,
        model: Model,
        settings_path: &Path,
    ) -> Result<Self> {
        let style = Style::new(window.dpi(), OUTER, work_area(window))?;
        let builder = Builder {
            window,
            panel,
            ui: late,
            model: &model,
            settings_path,
        };
        let items = builder.items()?;
        let pending = Pending {
            target: builder.receiver(WM_REFRESH, |ui, _| ui.refresh())?,
            posted: Cell::new(false),
            restyle: Cell::new(true),
            commit: Cell::new(false),
            focus: Cell::new(None),
        };
        let chooser = Chooser {
            target: builder.receiver(WM_CHOOSE, Self::choose)?,
            list: Cell::new(None),
        };
        Ok(Self {
            window,
            events,
            style: RefCell::new(style),
            model: RefCell::new(model),
            stage: RefCell::default(),
            items,
            decor: RefCell::default(),
            refreshing: Cell::new(false),
            pending,
            chooser,
            position: Position::default(),
            caption: Caption::default(),
            last_focus: Cell::new(None),
            excluded: Cell::new(false),
            told_visible: Cell::new(false),
        })
    }

    fn send(&self, event: WindowEvent) {
        self.events.send(Event::Window(event));
    }

    fn find(&self, role: Role) -> Option<&Item> {
        self.items.iter().find(|item| item.role == role)
    }

    fn item_of(&self, control: Control) -> Option<&Item> {
        self.items.iter().find(|item| item.control == control)
    }

    fn focused(&self) -> Option<&Item> {
        self.items.iter().find(|item| item.control.has_focus())
    }

    fn redraw(&self, role: Role) {
        if let Some(item) = self.find(role) {
            item.control.invalidate();
        }
    }

    // ---- 映すものを変える ------------------------------------------------------------------

    /// 利用者の操作で設定を変える。変わったら app に送る。
    fn change(&self, edit: impl FnOnce(&mut Settings)) {
        let mut settings = self.model.borrow().settings.clone();
        edit(&mut settings);
        if settings != self.model.borrow().settings {
            self.model.borrow_mut().settings = settings.clone();
            self.send(WindowEvent::Settings(Box::new(settings)));
            self.refresh_soon();
        }
    }

    /// 設定のタブを開く。`None` なら閉じる。
    fn open(&self, page: Option<Page>) {
        let before = {
            let mut model = self.model.borrow_mut();
            model.licenses = false;
            std::mem::replace(&mut model.page, page)
        };
        if before.is_none() && page.is_some() {
            self.send(WindowEvent::LookedAt);
        }
        self.refresh_soon();
    }

    // ---- 反映 ------------------------------------------------------------------------------

    /// あとで [`Self::refresh`] を呼ぶ。メインウィンドウの処理の中から使う。
    fn refresh_soon(&self) {
        if !self.pending.posted.replace(true) {
            self.pending.target.post(WM_REFRESH);
        }
    }

    /// あとで、寸法とフォントも決め直して [`Self::refresh`] を呼ぶ。
    fn restyle_soon(&self) {
        self.pending.restyle.set(true);
        self.refresh_soon();
    }

    /// 画面を、今の設定と状態に合わせる。
    fn refresh(&self) {
        self.pending.posted.set(false);
        if self.refreshing.replace(true) {
            return;
        }
        // 写しを使う。コントロールを変えると入れ子でメッセージが届き、その処理も model を使うため。
        let model = self.model.borrow().clone();
        // 最小化されている間は、どのモニターにあるのかも、位置と大きさも分からない。戻ったときに合わせる。
        if !platform::is_minimized(self.window) {
            if self.pending.restyle.take() {
                self.update_style();
            }
            self.resize(model.page.is_some());
        }
        let focused = self.focused();
        let commit = self.pending.commit.take();
        for item in &self.items {
            self.update_look(item, &model);
            self.update_value(item, &model, commit);
        }
        self.arrange(Layout::of(&model));
        if self.window.text() != model.face.title {
            let _ = self.window.set_text(&model.face.title);
        }
        self.show_tone(model.face.tone);
        // 使っていた部品が消えたり灰色になったりしたら、キーボードで続けられる所へ移す。
        if let Some(item) = focused
            && !item.can_focus()
        {
            self.focus(self.stand_in(item));
        }
        if let Some(role) = self.pending.focus.take() {
            self.focus(role);
        }
        self.refreshing.set(false);
    }

    /// 今の拡大率に合わせて、フォントと寸法を決め直す。
    fn update_style(&self) {
        let Ok(style) = Style::new(self.window.dpi(), OUTER, work_area(self.window)) else {
            // フォントを作れないほど資源が足りない。前のまま使い続ける。
            return;
        };
        for item in &self.items {
            match item.role.class() {
                Class::Edit | Class::HotKey => item.control.set_font(&style.base),
                Class::Text => item.control.set_font(&style.small),
                _ => {}
            }
        }
        // 前のフォントは、どの部品も使わなくなったここで消える。
        drop(self.style.replace(style));
        platform::redraw_all(self.window);
    }

    /// 部品の見た目、読み上げる文字、使えるかを合わせる。
    fn update_look(&self, item: &Item, model: &Model) {
        let spec = Spec::of(item.role, model);
        let old = item.spec.replace(Some(spec.clone()));
        if old.as_ref() == Some(&spec) {
            return;
        }
        let control = item.control;
        // 打ち込む欄の文字は値なので、ここでは変えない。
        if !item.is_typed() && old.map(|old| old.spoken).as_ref() != Some(&spec.spoken) {
            control.set_text(&spec.spoken);
        }
        if control.is_enabled() != spec.enabled {
            control.set_enabled(spec.enabled);
        }
        control.invalidate();
    }

    /// スライダーと入力欄の値を合わせる。`commit` なら、入力中の欄も書き換える。
    fn update_value(&self, item: &Item, model: &Model, commit: bool) {
        let (control, settings) = (item.control, &model.settings);
        match item.role {
            // 監視の色や進み具合は Spec に入らないので、いつも描き直す。
            Role::Stage => control.invalidate(),
            Role::Dial(dial) => {
                let position = dial.position(settings);
                if control.slider() != position {
                    control.set_slider(position);
                    control.invalidate();
                }
            }
            Role::Input(input) => {
                control.set_hint(input.hint(settings));
                // 入力の途中では書き換えない。欄を離れたら、直した値を映す。
                let typing = control.has_focus();
                if !typing || commit {
                    let value = input.value(settings);
                    if control.text() != value {
                        control.set_text(value);
                    }
                    if typing {
                        control.select_all();
                    }
                }
            }
            Role::HotKey(slot) => {
                // 欄を離れたことは、フォーカスが移ったあとに届く。処理し終えるまでは書き換えない。
                let typing = control.has_focus() || model.editing_hotkey == Some(slot);
                let keys = keys_of(settings.general.hotkeys.get(slot));
                if (!typing || commit) && control.keys() != keys {
                    control.set_keys(keys);
                }
            }
            _ => {}
        }
    }

    /// 部品と下地を、決めた場所に置く。
    fn arrange(&self, layout: Layout) {
        let style = self.style.borrow();
        let places: Vec<Option<Rect>> = self
            .items
            .iter()
            .map(|item| layout.rect(item.role).map(|rect| style.rect(rect)))
            .collect();
        drop(style);
        // 隠してから出す(重なって見える瞬間を作らない)。
        for (item, place) in self.items.iter().zip(&places) {
            if place.is_none() && item.shown.replace(false) {
                item.control.set_visible(false);
            }
        }
        for (item, place) in self.items.iter().zip(&places) {
            if let Some(rect) = place {
                if item.rect.replace(*rect) != *rect {
                    item.control.move_to(*rect);
                }
                if !item.shown.replace(true) {
                    item.control.set_visible(true);
                }
            }
        }
        if *self.decor.borrow() != layout.decor {
            self.decor.replace(layout.decor);
            self.window.invalidate();
        }
    }

    /// 使えなくなった部品の代わりに、フォーカスを置く所。設定の中のものなら、設定の中に残す。
    fn stand_in(&self, item: &Item) -> Role {
        let in_pane = item.rect.get().x >= self.style.borrow().px(pages::CLIENT.0);
        match self.model.borrow().page {
            _ if !in_pane => Role::Primary,
            Some(page) => Role::Tab(page),
            None => Role::Settings,
        }
    }

    fn focus(&self, role: Role) {
        if let Some(item) = self.find(role) {
            item.control.set_focus();
        }
    }

    fn is_visible(&self) -> bool {
        self.window.is_visible() && !platform::is_minimized(self.window)
    }
}

#[cfg(test)]
mod tests;

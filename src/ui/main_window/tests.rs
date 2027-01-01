//! ui/main_window の単体試験。

#![forbid(unsafe_code)]

use std::sync::LazyLock;

use windows::Win32::UI::WindowsAndMessaging::{BN_CLICKED, SW_MINIMIZE, WM_ACTIVATE, WM_SETFOCUS};

use super::builder::{ID_PRIMARY, license_text, unwrap};
use super::fields::Input;
use super::pages::{Remark, Skin};
use super::stage::tests::sample;
use super::*;
use crate::event::{EventReceiver, event_channel};
use crate::face::{Facts, Primary, face};
use crate::health::Trouble;
use crate::hotkey::{HotKey, HotkeySlot};
use crate::platform::{Command, Keys};
use crate::sample::Image;
use crate::session::{Outlook, PauseReason, State};
use crate::text::label;
use crate::types::{SoundKind, Trigger};
use crate::ui::parts::controls::{self, Button, Select};
use crate::ui::parts::panels::{self, Headline, Line};
use crate::wavfile::WavError;

/// ウィンドウクラスは1つのプロセスで1回しか登録できないので、試験どうしで使い回す。
static CLASSES: LazyLock<Classes> = LazyLock::new(|| Classes::register().expect("登録"));

fn view(settings: &Settings, state: State) -> View {
    let face = face(&Facts {
        state,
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
    });
    View {
        face,
        history: Vec::new(),
        remarks: Remarks::default(),
    }
}

/// 範囲を選んである設定。
fn chosen() -> Settings {
    let mut settings = Settings::default();
    settings.watch_mut().region = Some(Rect::new(1, 2, 220, 48));
    settings
}

fn open(settings: &Settings) -> (MainWindow, EventReceiver) {
    let spec = WindowSpec::default();
    let hub = platform::create_window(CLASSES.panel, &spec, |_, _| None).expect("宛先");
    let (events, receiver) = event_channel(hub.into());
    let path = Path::new(r"C:\Tools\monitoaster.json");
    let view = view(settings, State::Idle);
    let window = MainWindow::create_in(*CLASSES, events, settings, &view, path).expect("作成");
    (window, receiver)
}

/// 1×1 の黒い絵。
fn one_pixel() -> Image {
    Image {
        width: 1,
        height: 1,
        pixels: vec![0; 4],
    }
}

/// 届いた出来事。後回しにした反映も済ませる。
fn received(receiver: &EventReceiver) -> Vec<WindowEvent> {
    platform::pump_pending();
    std::iter::from_fn(|| receiver.next())
        .filter_map(|event| match event {
            Event::Window(event) => Some(event),
            _ => None,
        })
        .collect()
}

/// 届いた設定。
fn settings_in(events: Vec<WindowEvent>) -> Vec<Settings> {
    events
        .into_iter()
        .filter_map(|event| match event {
            WindowEvent::Settings(settings) => Some(*settings),
            _ => None,
        })
        .collect()
}

/// 設定を、操作を経ずに入れ替えて映す。
fn set_settings(window: &MainWindow, settings: &Settings) {
    window.ui.model.borrow_mut().settings = settings.clone();
    window.ui.refresh();
}

fn item(window: &MainWindow, role: Role) -> &Item {
    window.ui.find(role).expect("部品")
}

/// 大きいボタンは、書いてあるとおりのことを app に頼む。状態が変わると、文字もすることも変わる。
#[test]
fn primary_button_does_what_it_says() {
    let (window, receiver) = open(&Settings::default());
    let press = || {
        window.ui.on_click(Role::Primary);
        received(&receiver).pop()
    };
    let text = || item(&window, Role::Primary).control.text();
    assert_eq!(text(), label::PICK);
    assert!(matches!(press(), Some(WindowEvent::Primary(Primary::Pick))));
    assert!(!item(&window, Role::PickRegion).shown.get());

    let settings = chosen();
    set_settings(&window, &settings);
    window.set_view(view(&settings, State::Idle));
    assert_eq!(text(), label::START);
    assert!(item(&window, Role::PickRegion).shown.get());
    assert!(matches!(
        press(),
        Some(WindowEvent::Primary(Primary::Start))
    ));

    let covered = State::Paused(PauseReason::Window(Trouble::Covered));
    for state in [State::Watching, covered] {
        window.set_view(view(&settings, state));
        assert_eq!(text(), label::STOP);
        assert!(matches!(press(), Some(WindowEvent::Primary(Primary::Stop))));
    }
    assert_eq!(window.window().text(), "一時停止中 - Monitoaster");
}

/// 利用者が変えた設定は送る。変わらなければ送らない。app が範囲を変えたときは、送らずに映すだけで、利用者が変えた
/// ばかりの設定は残す。
#[test]
fn settings_are_sent_only_when_the_user_changes_them() {
    let (window, receiver) = open(&chosen());
    let ui = &window.ui;
    ui.open(Some(Page::Watch));
    received(&receiver);
    ui.on_click(Role::Trigger(Trigger::ColorIn));
    let sent = settings_in(received(&receiver));
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].watch().trigger, Trigger::ColorIn);
    // 色の条件の部品に入れ替わる。
    assert!(item(&window, Role::List(List::Color)).shown.get());
    ui.on_click(Role::Trigger(Trigger::ColorIn));
    assert!(received(&receiver).is_empty());

    let moved = Rect::new(5, 6, 220, 48);
    window.set_region(moved);
    assert!(received(&receiver).is_empty());
    assert_eq!(ui.model.borrow().settings.watch().region, Some(moved));
    let card = item(&window, Role::Trigger(Trigger::ColorIn)).control;
    assert!(card.text().ends_with(": 選択中"));
}

/// 打った文字はそのつど送り、欄は打っている間は書き換えない。離れたら、使う形に直す。
#[test]
fn typing_is_sent_as_it_goes() {
    let (window, receiver) = open(&chosen());
    window.show();
    window.ui.open(Some(Page::Notify));
    received(&receiver);
    let message = item(&window, Role::Input(Input::Message)).control;
    message.set_focus();
    message.set_text(" できた ");
    let sent = settings_in(received(&receiver));
    assert_eq!(sent.len(), 1);
    assert_eq!(message.text(), " できた ");
    item(&window, Role::Test).control.set_focus();
    received(&receiver);
    assert_eq!(message.text(), sent[0].notify.banner.message);
}

/// 使えないキーは、設定に入れず、欄の名前の下に理由を出す。
#[test]
fn unusable_shortcuts_are_refused_with_a_reason() {
    let (window, receiver) = open(&chosen());
    let ui = &window.ui;
    let reason = || ui.model.borrow().refused_hotkey.map(|(_, reason)| reason);
    let (a, tab) = (0x41, 0x09);
    let keys = |alt, vk| Keys {
        alt,
        vk,
        ..Keys::default()
    };
    ui.set_hotkey(HotkeySlot::Pick, keys(false, a));
    assert_eq!(reason(), Some(label::KEY_ALONE));
    ui.set_hotkey(HotkeySlot::Pick, keys(true, tab));
    assert_eq!(reason(), Some(label::KEY_REFUSED));
    let taken = Settings::default().general.hotkeys.toggle_watch;
    ui.set_hotkey(HotkeySlot::Pick, keys_of(taken));
    assert_eq!(reason(), Some(label::KEY_CLASH));
    assert!(received(&receiver).is_empty());
    let fresh = HotKey::parse("Ctrl+Shift+F5");
    ui.set_hotkey(HotkeySlot::Pick, keys_of(fresh));
    assert_eq!(reason(), None);
    let sent = settings_in(received(&receiver));
    assert_eq!(sent[0].general.hotkeys.pick_region, fresh);
}

/// 表示、最小化、非表示で、見えているかを変わったときだけ伝える。
#[test]
fn visibility_is_reported_when_it_changes() {
    let (window, receiver) = open(&chosen());
    let visible = || -> Vec<bool> {
        received(&receiver)
            .into_iter()
            .filter_map(|event| match event {
                WindowEvent::Visible(visible) => Some(visible),
                _ => None,
            })
            .collect()
    };
    window.show();
    window.show();
    assert!(window.is_visible());
    assert_eq!(visible(), [true]);
    window.window().show(SW_MINIMIZE);
    assert!(!window.is_visible() && window.visible_rect().is_none());
    assert_eq!(visible(), [false]);
    window.show();
    assert!(window.is_visible());
    assert_eq!(visible(), [true]);
    window.hide();
    assert_eq!(visible(), [false]);
    window.show_behind();
    assert_eq!(visible(), [true]);
}

/// 隠れている間にモニターを外したときのように、画面の外に残っていたら、出すときに画面の中へ戻す。つかめる所に残って
/// いれば、動かさない。
#[test]
fn shown_window_is_within_reach() {
    let (window, _receiver) = open(&chosen());
    window.show();
    let home = window.visible_rect().expect("位置");
    let work = position::work_area(window.window());
    let at = |x, y| Rect { x, y, ..home };
    for behind in [false, true] {
        for (place, expected) in [
            (at(work.right() + 400, home.y), home),
            (at(home.x, work.bottom() + 400), home),
            // タイトルバーの下だけが見えている。
            (at(home.x, work.y - 60), home),
            // タイトルバーが半分見えている。
            (at(home.x, work.y - 15), at(home.x, work.y - 15)),
            (
                at(work.right() - 120, home.y),
                at(work.right() - 120, home.y),
            ),
        ] {
            window.hide();
            window.window().move_to(place).expect("移動");
            if behind {
                window.show_behind();
            } else {
                window.show();
            }
            let shown = window.visible_rect();
            assert_eq!(shown, Some(expected), "前面に出さない {behind} {place:?}");
        }
    }
    window.window().show(SW_MINIMIZE);
    window.show();
    assert!(window.visible_rect().is_some());
}

/// 映すのをやめたら、絵を捨てる。
#[test]
fn clearing_the_sample_drops_the_image() {
    let (window, _receiver) = open(&chosen());
    window.set_sample(Some(sample(Some(one_pixel()))));
    assert!(window.ui.stage.borrow().has_image());
    window.set_sample(None);
    assert!(!window.ui.stage.borrow().has_image());
}

/// 絵から色を選べるのは、監視する範囲の絵が見えているときだけ。前の絵が残っているだけでは選べない。
#[test]
fn colors_are_picked_only_from_the_visible_image() {
    let mut settings = chosen();
    settings.watch_mut().trigger = Trigger::ColorIn;
    let (window, _receiver) = open(&settings);
    window.ui.model.borrow_mut().page = Some(Page::Watch);
    window.set_sample(Some(sample(Some(one_pixel()))));
    let mut shown = view(&settings, State::Idle);
    window.set_view(shown.clone());
    assert!(window.ui.picks_color());
    shown.face.primary = Primary::Pick;
    window.set_view(shown);
    assert!(!window.ui.picks_color());
}

/// 「設定」は開くと右に広がり、Esc で1つずつ閉じて、元の大きさと位置に戻る。
#[test]
fn settings_pane_opens_and_closes() {
    let (window, receiver) = open(&chosen());
    window.show();
    received(&receiver);
    let ui = &window.ui;
    let before = window.visible_rect().expect("位置");
    ui.on_click(Role::Settings);
    received(&receiver);
    let wide = window.visible_rect().expect("位置");
    assert!(wide.w > before.w && wide.h == before.h);
    ui.on_click(Role::Tab(Page::General));
    ui.on_click(Role::Licenses);
    received(&receiver);
    assert!(item(&window, Role::LicenseText).shown.get());
    ui.step_back();
    received(&receiver);
    assert!(!item(&window, Role::LicenseText).shown.get());
    assert!(item(&window, Role::Licenses).shown.get());
    ui.step_back();
    received(&receiver);
    assert!(!item(&window, Role::Licenses).shown.get());
    assert_eq!(window.visible_rect(), Some(before));
    // 閉じるものがなければ、通知を閉じる。
    ui.step_back();
    assert!(matches!(received(&receiver)[..], [WindowEvent::Dismiss]));
}

/// 監視する範囲に重なっていたら、画面の中で、重ならない所へよける。大きさは変えない。
#[test]
fn steps_aside_from_the_region() {
    let (window, receiver) = open(&chosen());
    window.show();
    let rect = || window.visible_rect().expect("見えている");
    let before = rect();
    window.move_beside(Rect::new(before.x - 50, before.y + 60, 100, 100));
    received(&receiver);
    let after = rect();
    assert_eq!((after.w, after.h), (before.w, before.h));
    assert!(after.x >= before.x + 50 && after.y == before.y, "{after:?}");
    // もう重なっていなければ、動かない。
    window.move_beside(Rect::new(after.x - 200, after.y, 100, 100));
    assert_eq!(rect(), after);
}

/// 最小化されている間は、どのモニターにあるか分からないので、寸法を決め直すのを、戻るまで待つ。
#[test]
fn style_waits_until_the_window_is_restored() {
    let (window, receiver) = open(&chosen());
    window.show();
    let ui = &window.ui;
    ui.window.show(SW_MINIMIZE);
    ui.restyle_soon();
    received(&receiver);
    assert!(ui.pending.restyle.get());
    window.show();
    received(&receiver);
    assert!(!ui.pending.restyle.get());
}

/// 設定の中の部品が消えても、フォーカスは設定の中に残す。「監視を停止」に移ると、次の Enter で止まる。
#[test]
fn focus_stays_in_the_settings() {
    let (window, receiver) = open(&chosen());
    window.show();
    window.ui.open(Some(Page::Watch));
    received(&receiver);
    let focused = || window.ui.focused().map(|item| item.role);
    item(&window, Role::List(List::Hold)).control.set_focus();
    window.ui.open(Some(Page::General));
    received(&receiver);
    assert_eq!(focused(), Some(Role::Tab(Page::General)));
    // 別のウィンドウに移っている間に消えたときも同じ。
    let gone = item(&window, Role::List(List::Hold)).control;
    item(&window, Role::Primary).control.set_focus();
    window.ui.last_focus.set(Some(gone));
    platform::send_for_test(window.window(), WM_SETFOCUS, 0);
    assert_eq!(focused(), Some(Role::Tab(Page::General)));
    window.ui.open(None);
    received(&receiver);
    assert_eq!(focused(), Some(Role::Settings));
}

/// 「条件を変更」を押すと、設定を開き、今の条件の札から続けられる。
#[test]
fn change_condition_leads_to_the_condition() {
    let mut settings = chosen();
    settings.watch_mut().trigger = Trigger::Still;
    let (window, receiver) = open(&settings);
    window.show();
    received(&receiver);
    window.ui.on_click(Role::ChangeCondition);
    received(&receiver);
    let focused = window.ui.focused().map(|item| item.role);
    assert_eq!(focused, Some(Role::Trigger(Trigger::Still)));
}

/// ほかのアプリから戻ったときと、設定を開いたときに、停止中の絵を取り直してもらう。タブを移ったときは頼まない。
#[test]
fn a_fresh_image_is_asked_for() {
    let (window, receiver) = open(&chosen());
    window.show();
    received(&receiver);
    let asks = || {
        let events = received(&receiver);
        let asks = events.iter().filter(|e| matches!(e, WindowEvent::LookedAt));
        asks.count()
    };
    platform::send_for_test(window.window(), WM_ACTIVATE, 1);
    assert_eq!(asks(), 1);
    platform::send_for_test(window.window(), WM_ACTIVATE, 0);
    assert_eq!(asks(), 0);
    window.ui.open(Some(Page::Watch));
    assert_eq!(asks(), 1);
    window.ui.open(Some(Page::General));
    window.ui.open(None);
    assert_eq!(asks(), 0);
}

/// 最小化している間に設定を閉じても、戻したときに元の大きさと位置になる。
#[test]
fn closing_while_minimized_keeps_the_place() {
    let (window, receiver) = open(&chosen());
    window.show();
    received(&receiver);
    let before = window.visible_rect().expect("位置");
    window.ui.open(Some(Page::Watch));
    received(&receiver);
    window.window().show(SW_MINIMIZE);
    window.ui.open(None);
    received(&receiver);
    window.show();
    received(&receiver);
    assert_eq!(window.visible_rect(), Some(before));
}

/// 段落の途中の改行だけをつなぐ。
#[test]
fn license_paragraphs_are_joined() {
    let text = "一行目、\n二行目\n\nfirst\nsecond\n    (c) A\n    (c) B\n";
    assert_eq!(
        unwrap(text),
        "一行目、二行目\n\nfirst second\n    (c) A\n    (c) B"
    );
    let whole = license_text(Path::new("x.json"));
    assert!(whole.contains("any person obtaining a copy of this software"));
    assert!(!whole.contains("\n\n"));
}

/// Enter は、フォーカスのあるボタンを押す。ないときは大きいボタン。
#[test]
fn enter_presses_the_focused_button() {
    let (window, receiver) = open(&chosen());
    window.show();
    received(&receiver);
    let enter = || {
        window.ui.on_command(Command {
            id: ID_PRIMARY,
            code: u16::try_from(BN_CLICKED).expect("番号"),
            control: None,
        });
        received(&receiver).pop()
    };
    item(&window, Role::Test).control.set_focus();
    assert!(matches!(enter(), Some(WindowEvent::Test)));
    item(&window, Role::Primary).control.set_focus();
    assert!(matches!(
        enter(),
        Some(WindowEvent::Primary(Primary::Start))
    ));
}

/// ドロップしたファイルは、音の種類を WAV ファイルに変えて使う。入力中の欄も書き換える。
#[test]
fn dropped_file_becomes_the_sound() {
    let (window, receiver) = open(&chosen());
    window.show();
    received(&receiver);
    window.ui.on_drop(r"C:\a.wav");
    received(&receiver);
    let wav = item(&window, Role::Input(Input::Wav));
    assert!(wav.shown.get());
    assert_eq!(wav.control.text(), r"C:\a.wav");
    wav.control.set_focus();
    wav.control.set_text(r"C:\half");
    window.ui.on_drop(r"C:\b.wav");
    received(&receiver);
    assert_eq!(wav.control.text(), r"C:\b.wav");
    let sound = window.ui.model.borrow().settings.notify.sound.clone();
    assert!(sound.enabled && sound.kind == SoundKind::Wav);
}

/// 文字はどれも、置いた場所に収まる(収まらないと「…」になる)。
#[test]
fn texts_fit() {
    let (window, receiver) = open(&chosen());
    let ui = &window.ui;
    let mut settings = chosen();
    settings.notify.sound.kind = SoundKind::Wav;
    let watching = State::Watching;
    let mut by_color = chosen();
    by_color.watch_mut().trigger = Trigger::ColorIn;
    let mut by_stillness = chosen();
    by_stillness.watch_mut().trigger = Trigger::Still;
    for (settings, state) in [
        (Settings::default(), State::Idle),
        (chosen(), State::Idle),
        (by_color, State::Idle),
        (by_stillness, State::Notified),
        (settings.clone(), watching),
        (settings.clone(), State::Notified),
    ] {
        set_settings(&window, &settings);
        window.set_view(View {
            remarks: Remarks {
                taken_hotkeys: HotkeySlot::ALL.to_vec(),
                save: Some(text::save_error(crate::config::SaveError::UnknownVersion)),
                wav: Some(WavError::NotLocalPath),
            },
            ..view(&settings, state)
        });
        for page in Page::ALL.map(Some).into_iter().chain([None]) {
            ui.open(page);
            received(&receiver);
            for item in ui.items.iter().filter(|item| item.shown.get()) {
                check_room(ui, item);
            }
        }
    }
    assert!(item(&window, Role::Remark(Remark::Wav)).is_used());
}

impl Item {
    fn is_used(&self) -> bool {
        self.rect.get() != Rect::default()
    }
}

/// 部品の文字が、部品の幅と高さに収まるか。
fn check_room(ui: &Ui, item: &Item) {
    let style = ui.style.borrow();
    let room = item.rect.get();
    // `texts` を上から積む。`taken` は、文字のほかに要る幅(96 DPI)。
    let check = |texts: &[(&platform::Font, &str)], taken: i32| {
        let mut height = 0;
        for (font, text) in texts {
            for line in text.lines() {
                let (w, h) = font.measure(line);
                let space = room.w - style.px(taken);
                assert!(w <= space, "{:?} {line}: 幅 {w} > {space}", item.role);
                // 字の上下には余白がある。フォントによって違うので、8分の1までは、はみ出してもよい。
                height += h - h / 8;
            }
        }
        let space = room.h;
        assert!(height <= space, "{:?}: 高さ {height} > {space}", item.role);
    };
    let spec = item.spec.borrow();
    match spec.as_ref().map(|spec| &spec.skin) {
        Some(Skin::Button(Button { glyph, text, .. })) => {
            check(&[(&style.bold, text)], if glyph.is_some() { 24 } else { 0 });
        }
        Some(Skin::Line(Line { text, tone, .. })) => {
            let small = *tone == panels::LineTone::Small;
            let font = if small { &style.small } else { &style.base };
            check(&[(font, text)], 0);
        }
        Some(Skin::Remark(text)) => check(&[(&style.small, text)], 0),
        Some(Skin::Headline(Headline { mark, text, clock })) => {
            let mark = if mark.is_some() { style.px(28) } else { 0 };
            let (text, clock) = (style.title.measure(text), style.clock.measure(clock));
            let (w, h) = (mark + text.0 + clock.0, text.1.max(clock.1));
            assert!(w <= room.w && h <= room.h, "見出し: {w} × {h} > {room:?}");
        }
        Some(Skin::Select(Select { name, value, color })) => {
            let swatch = if color.is_some() {
                controls::SWATCH + 6
            } else {
                0
            };
            let (name, value) = (style.small.measure(name), style.base.measure(value));
            let w = name.0 + value.0 + style.px(48 + swatch);
            let h = name.1.max(value.1);
            assert!(w <= room.w && h <= room.h, "{:?}", item.role);
        }
        Some(Skin::Segment { text, .. } | Skin::Tab { text, .. }) => {
            check(&[(&style.bold, text)], 4);
        }
        Some(Skin::Effect { kind, .. }) => {
            check(&[(&style.small, text::effect_name(*kind))], 2);
        }
        Some(Skin::Row(row)) => {
            let trailing = match &row.trailing {
                controls::Trailing::Switch(_) => 40,
                controls::Trailing::Choice(_) => 90,
                controls::Trailing::Color(_) => 62,
                controls::Trailing::None => 0,
            };
            let taken = trailing + 2 * controls::ROW_PAD + 8;
            check(&[(&style.base, row.title), (&style.small, row.note)], taken);
        }
        _ => {}
    }
}

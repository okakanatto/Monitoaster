//! 部品の置き場所([`Layout`])を、画面に映すもの([`Model`])から決める。座標は 96 DPI での長さ。
//!
//! どの画面も、上の端から下へ積む。1つの高さや間を変えると、その下がすべてずれる。「履歴」と
//! 「全般」のタブの、下の方に置くものだけは、上端(`FOOT_Y`)を決めてある。「エフェクト」と「通知」の
//! タブは、下の端([`CLIENT`])までほとんど余りがない。はみ出しと重なりは試験が見つける。
//! 長さは見た目で決めた。

#![forbid(unsafe_code)]

use super::super::fields::{Dial, Input, List, Switch, can_lower_sensitivity};
use super::{Model, Page, Remark, Role};
use crate::face::{Detail, Primary};
use crate::hotkey::HotkeySlot;
use crate::text::label;
use crate::types::{AfterDetect, Choice, EffectKind, Level, Rect, SoundKind, Trigger};

/// クライアント領域の大きさ。設定を閉じているとき。
pub const CLIENT: (i32, i32) = (340, 388);

/// 設定の幅。開くと、この分だけ右に広がる。
pub const PANE_W: i32 = 400;

/// 上半分(状態の色の面)。
pub const STAGE: Rect = Rect::new(0, 0, CLIENT.0, 214);

/// 設定のタブの高さ。下の端に線を引く。
const TABS_H: i32 = 36;

/// 設定の中に置くものの、上端、左端、右端、幅。
const TOP: i32 = TABS_H + 6;
const LEFT: i32 = CLIENT.0 + 16;
const RIGHT: i32 = CLIENT.0 + PANE_W - 16;
const WIDTH: i32 = RIGHT - LEFT;

/// 設定の行の左端と幅。カーソルを載せると付く地の分だけ、左右に広げる。
const ROW_X: i32 = LEFT - 8;
const ROW_W: i32 = RIGHT + 8 - ROW_X;

/// 設定の行の高さ。補足の付く行は、これより高くする。
const ROW_H: i32 = 38;

/// 行の右側に置く部品の幅(左端を揃える)と高さ、行の上端からの距離。
const CONTROL_W: i32 = 190;
const CONTROL_H: i32 = 30;
const CONTROL_Y: i32 = (ROW_H - CONTROL_H) / 2;

/// パスやメッセージの入力欄の幅。
const LONG_FIELD_W: i32 = 264;

/// 小さな文字の、1行の高さ。
const NOTE_H: i32 = 18;

/// コントロールにせず、ウィンドウの下地に描くもの。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decor {
    /// 区切りの線。
    Line(Rect),
    /// 横に並んだ切り替えの台。
    SegmentBase(Rect),
    /// 入力欄の縁。
    Field(Rect, Role),
    /// ふつうの文字。
    Text(Rect, &'static str),
    /// 小さな文字。
    Note(Rect, &'static str),
}

/// 部品の置き場所。今は見せない部品は入らない。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// 部品。
    pub items: Vec<(Role, Rect)>,
    /// 下地。
    pub decor: Vec<Decor>,
}

impl Layout {
    /// 今の画面での置き場所を決める。
    pub fn of(model: &Model) -> Self {
        let mut layout = Self::default();
        layout.main(model);
        if let Some(page) = model.page {
            layout.tabs();
            match page {
                Page::Watch => layout.watch(model),
                Page::Effects => layout.effects(model),
                Page::Notify => layout.notify(model),
                Page::History => layout.history(model),
                Page::General => layout.general(model),
            }
        }
        layout
    }

    /// 部品の場所。見せないなら `None`。
    pub fn rect(&self, role: Role) -> Option<Rect> {
        self.items
            .iter()
            .find_map(|(r, rect)| (*r == role).then_some(*rect))
    }

    fn put(&mut self, role: Role, x: i32, y: i32, w: i32, h: i32) {
        self.items.push((role, Rect::new(x, y, w, h)));
    }

    /// 左側。いつも見える。上から、絵とグラフ、見出し、2行の文、大きいボタン、下端のボタン。
    fn main(&mut self, model: &Model) {
        const X: i32 = 16;
        const W: i32 = CLIENT.0 - X * 2;
        const HEADLINE_H: i32 = 32;
        const LINE_H: i32 = 20;
        const BIG_H: i32 = 42;

        self.items.push((Role::Stage, STAGE));
        let headline_y = STAGE.bottom() + 8;
        self.put(Role::Headline, X, headline_y, W, HEADLINE_H);

        let first_y = headline_y + HEADLINE_H + 2;
        let second_y = first_y + LINE_H;
        match &model.face.detail {
            // 2行分の高さの中に、1つだけ置く。
            Detail::Condition => self.put(Role::List(List::Trigger), X, first_y + 4, W, 34),
            Detail::Lines(_) | Detail::Problem(_) => {
                self.put(Role::Detail(0), X, first_y, W, LINE_H);
                self.put(Role::Detail(1), X, second_y, W, LINE_H);
            }
            // 2行目は、短い文のあとに、文の中の操作を並べる。
            Detail::TooEarly(_) => {
                self.put(Role::Detail(0), X, first_y, W, LINE_H);
                self.put(Role::Detail(1), X, second_y, 106, LINE_H);
                self.put(Role::ChangeCondition, X + 110, second_y, 72, LINE_H);
                if can_lower_sensitivity(&model.settings) {
                    self.put(Role::LessSensitive, X + 192, second_y, 114, LINE_H);
                }
            }
        }

        let big_y = second_y + LINE_H + 8;
        if model.face.primary == Primary::Pick {
            self.put(Role::Primary, X, big_y, W, BIG_H);
        } else {
            self.put(Role::PickRegion, X, big_y, 134, BIG_H);
            self.put(Role::Primary, X + 142, big_y, W - 142, BIG_H);
        }

        let foot_y = big_y + BIG_H + 7;
        self.put(Role::Test, 8, foot_y, 126, 28);
        self.put(Role::Settings, CLIENT.0 - 8 - 78, foot_y, 78, 28);
    }

    fn tabs(&mut self) {
        let mut x = ROW_X;
        for (page, name) in Page::ALL.iter().zip(label::TABS) {
            // 全角1字を14として、左右に余白を付ける。
            let w = i32::try_from(name.chars().count()).unwrap_or(0) * 14 + 24;
            self.put(Role::Tab(*page), x, 2, w, TABS_H - 2);
            x += w;
        }
        self.put(Role::ClosePane, RIGHT - 20, 5, 28, 28);
        self.decor
            .push(Decor::Line(Rect::new(CLIENT.0, TABS_H, PANE_W, 1)));
    }

    /// 横いっぱいの行を置き、下の端を返す。
    fn row(&mut self, role: Role, y: i32, h: i32) -> i32 {
        self.put(role, ROW_X, y, ROW_W, h);
        y + h
    }

    /// 行の間に区切りの線を引き、次の行の上端を返す。
    fn divider(&mut self, y: i32) -> i32 {
        const GAP: i32 = 7;
        self.decor
            .push(Decor::Line(Rect::new(LEFT, y + GAP, WIDTH, 1)));
        y + GAP * 2
    }

    /// 名前、スライダー、両端の言葉を置き、下の端を返す。
    fn dial(&mut self, dial: Dial, y: i32, h: i32) -> i32 {
        let [low, high] = dial.ends();
        // 小さな文字の全角1字を12として、つまみとの間を足す。
        let room = |text: &str| match i32::try_from(text.chars().count()).unwrap_or(0) {
            0 => 0,
            n => n * 12 + 4,
        };
        let (before, after) = (room(low), room(high));
        // 2字以上の言葉を置くときは、つまみの動く幅が狭くならないように、左へ広げる。
        let w = CONTROL_W + if before > 20 { 40 } else { 0 };
        let (x, top) = (RIGHT - w, y + (h - CONTROL_H) / 2);
        self.put(Role::DialName(dial), ROW_X, y, x - ROW_X, h);
        self.put(
            Role::Dial(dial),
            x + before,
            top,
            w - before - after,
            CONTROL_H,
        );
        if before > 0 {
            let ends = [
                Decor::Note(Rect::new(x, top, before, CONTROL_H), low),
                Decor::Note(Rect::new(RIGHT - after + 4, top, after, CONTROL_H), high),
            ];
            self.decor.extend(ends);
        }
        y + h
    }

    /// 横に並んだ切り替えを、台([`Decor::SegmentBase`])の中に等しい幅で置く。
    fn segments<const N: usize>(&mut self, roles: [Role; N], base: Rect) {
        let inner = base.inflate(-2);
        let count = i32::try_from(N).unwrap_or(1).max(1);
        let mut x = inner.x;
        for (i, role) in (1..).zip(roles) {
            let right = inner.x + inner.w * i / count;
            self.put(role, x, inner.y, right - x, inner.h);
            x = right;
        }
        self.decor.push(Decor::SegmentBase(base));
    }

    /// 名前と入力欄を置き、下の端を返す。`role` は入力欄の方。
    fn field(&mut self, name: Role, role: Role, y: i32, w: i32) -> i32 {
        let frame = Rect::new(RIGHT - w, y + CONTROL_Y, w, CONTROL_H);
        self.put(name, ROW_X, y, frame.x - ROW_X - 4, ROW_H);
        // 欄の文字は上に寄るので、縁のまん中に来る高さで置く。
        self.put(role, frame.x + 9, frame.y + 6, w - 18, CONTROL_H - 11);
        self.decor.push(Decor::Field(frame, role));
        y + ROW_H
    }

    fn watch(&mut self, model: &Model) {
        const TILE: (i32, i32) = (180, 46);
        const GAP: (i32, i32) = (8, 6);
        let note = Rect::new(LEFT, TOP, 200, NOTE_H);
        self.decor.push(Decor::Note(note, label::CONDITION));
        let mut y = note.bottom() + 2;
        for row in Trigger::ALL.chunks(2) {
            for (i, trigger) in (0..).zip(row) {
                let x = LEFT + i * (TILE.0 + GAP.0);
                self.put(Role::Trigger(*trigger), x, y, TILE.0, TILE.1);
            }
            y += TILE.1 + GAP.1;
        }

        if model.settings.watch().is_by_color() {
            y = self.row(Role::List(List::Color), y, 48);
            y = self.dial(Dial::ColorMargin, y, ROW_H);
        } else {
            y = self.dial(Dial::Sensitivity, y, 32);
            let note = Rect::new(LEFT, y, WIDTH, 16);
            let text = match model.settings.watch().trigger {
                Trigger::Still => label::SENSITIVITY_NOTE_STILL,
                _ => label::SENSITIVITY_NOTE,
            };
            self.decor.push(Decor::Note(note, text));
            y = note.bottom() + 6;
        }
        y = self.row(Role::List(List::Hold), y, ROW_H);

        let name = Rect::new(LEFT, y, 120, ROW_H);
        self.decor.push(Decor::Text(name, label::AFTER));
        let after = [AfterDetect::Stop, AfterDetect::Continue].map(Role::After);
        let base = Rect::new(RIGHT - CONTROL_W, y + CONTROL_Y, CONTROL_W, CONTROL_H);
        self.segments(after, base);
        self.row(Role::Switch(Switch::FixedPlace), y + ROW_H, 50);
    }

    fn effects(&mut self, model: &Model) {
        const TILE: (i32, i32) = (86, 60);
        const GAP: i32 = 8;
        const FOOT_H: i32 = 32;
        let note = Rect::new(LEFT, TOP, WIDTH, NOTE_H);
        let text = if model.settings.effects.selected.is_empty() {
            label::NO_EFFECTS_NOTE
        } else {
            label::EFFECTS_NOTE
        };
        self.decor.push(Decor::Note(note, text));
        let mut y = note.bottom() + 4;
        for row in EffectKind::ALL.chunks(4) {
            for (i, kind) in (0..).zip(row) {
                let x = LEFT + i * (TILE.0 + GAP);
                self.put(Role::Play(*kind), x + 5, y + 5, 20, 20);
                self.put(Role::Effect(*kind), x, y, TILE.0, TILE.1);
            }
            y += TILE.1 + GAP;
        }

        y += 8;
        let name = Rect::new(LEFT, y, 40, FOOT_H);
        self.decor.push(Decor::Text(name, label::INTENSITY));
        let levels = [Level::Low, Level::Normal, Level::High].map(Role::Intensity);
        let base = Rect::new(name.right(), y + 1, 150, CONTROL_H);
        self.segments(levels, base);
        let x = base.right() + 16;
        let w = ROW_X + ROW_W - x;
        self.put(Role::Switch(Switch::ReduceFlash), x, y, w, FOOT_H);
    }

    fn notify(&mut self, model: &Model) {
        let mut y = self.row(Role::Switch(Switch::Sound), TOP, ROW_H);
        let play_x = RIGHT - 80;
        self.put(Role::List(List::SoundKind), ROW_X, y, play_x - ROW_X, ROW_H);
        self.put(Role::PlaySound, play_x, y + CONTROL_Y, 80, CONTROL_H);
        y += ROW_H;
        if model.settings.notify.sound.kind == SoundKind::Wav {
            let (name, edit) = (Role::InputName(Input::Wav), Role::Input(Input::Wav));
            y = self.field(name, edit, y, LONG_FIELD_W);
            if model.wav_problem().is_some() {
                // 欄のすぐ下に寄せる。
                let (x, w) = (RIGHT - LONG_FIELD_W, LONG_FIELD_W);
                self.put(Role::Remark(Remark::Wav), x, y - 3, w, 16);
                y += 12;
            }
        } else {
            y = self.dial(Dial::Volume, y, ROW_H);
        }

        y = self.divider(y);
        y = self.row(Role::Switch(Switch::Banner), y, ROW_H);
        let (name, edit) = (Role::InputName(Input::Message), Role::Input(Input::Message));
        y = self.field(name, edit, y, LONG_FIELD_W);

        y = self.divider(y);
        y = self.row(Role::Switch(Switch::Repeat), y, 34);
        y = self.row(Role::Switch(Switch::QuietWhenFullScreen), y, 34);
        self.row(Role::Switch(Switch::WindowsNotification), y, 44);
    }

    fn history(&mut self, model: &Model) {
        const FOOT_Y: i32 = 358;
        if model.history.is_empty() {
            let rect = Rect::new(LEFT, TOP + 6, WIDTH, 20);
            self.decor.push(Decor::Text(rect, label::NO_HISTORY));
        } else {
            self.put(Role::History, LEFT, TOP, WIDTH, FOOT_Y - 12 - TOP);
        }
        let note = Rect::new(LEFT, FOOT_Y, WIDTH, NOTE_H);
        self.decor.push(Decor::Note(note, label::HISTORY_NOTE));
    }

    fn general(&mut self, model: &Model) {
        const FOOT_Y: i32 = 350;
        let version = Rect::new(LEFT, FOOT_Y, 200, 28);
        self.decor.push(Decor::Note(version, label::VERSION));
        self.put(Role::Licenses, RIGHT - 100, FOOT_Y, 100, 28);
        if model.licenses {
            let y = TOP + 4;
            self.put(Role::LicenseText, LEFT, y, WIDTH, FOOT_Y - 10 - y);
            return;
        }

        let note = Rect::new(LEFT, TOP, 200, NOTE_H);
        self.decor.push(Decor::Note(note, label::SHORTCUTS));
        let mut y = note.bottom();
        for slot in HotkeySlot::ALL {
            y = self.field(Role::HotKeyName(slot), Role::HotKey(slot), y, 150);
        }

        y = self.divider(y);
        y = self.row(Role::Switch(Switch::ShowFrame), y, ROW_H);
        y = self.row(Role::Switch(Switch::HideFromCapture), y, ROW_H);
        y = self.row(Role::Switch(Switch::KeepRunning), y, 60);
        if model.remarks.save.is_some() {
            self.put(Role::Remark(Remark::Save), LEFT, y + 14, WIDTH, 36);
        }
    }
}

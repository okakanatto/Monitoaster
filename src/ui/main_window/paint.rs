//! メインウィンドウの描画: 下地、部品、上半分と、タイトルバーとアイコンの色。
//! 部品ごとの描き方は [`parts`](crate::ui::parts) にある。

#![forbid(unsafe_code)]

use std::cell::{Cell, RefCell};

use super::Ui;
use super::fields::Input;
use super::pages::{CLIENT, Decor, Role, Skin};
use super::stage::Scene;
use crate::face::{Primary, Tone};
use crate::icon::{self, IconKind};
use crate::platform::{self, Align, CaptionColors, Dc, Icon, Look, Window};
use crate::types::Rect;
use crate::ui::parts::controls::FieldState;
use crate::ui::parts::theme::Style;
use crate::ui::parts::{controls, panels, tiles};

/// タイトルバーとアイコン。状態の色を映す。
#[derive(Debug, Default)]
pub(super) struct Caption {
    /// 映してある状態と、そのときの DPI。まだ映していないか、色の組が変わったときは `None`。
    shown: Cell<Option<(Tone, u32)>>,
    /// タイトルバーとタスクバーのアイコン。使っている間、生かしておく。
    icons: RefCell<Option<[Icon; 2]>>,
}

impl Caption {
    /// 次の [`Ui::show_tone`] で、状態が同じでも映し直す。
    pub(super) fn forget(&self) {
        self.shown.set(None);
    }
}

impl Ui {
    /// 下地の色、線、文字と、入力欄の縁を描く。
    pub(super) fn paint(&self) {
        let style = self.style.borrow();
        let theme = style.theme;
        platform::paint(self.window, |dc, client| {
            dc.fill(client, theme.back);
            // 設定の面と、その左端の線。閉じている間は、ウィンドウの外になる。
            let pane = style.px(CLIENT.0);
            dc.fill(Rect::new(pane, 0, client.w - pane, client.h), theme.card);
            let line = style.px(1).max(1);
            dc.fill(Rect::new(pane, 0, line, client.h), theme.line);
            let decor = self.decor.borrow();
            dc.shapes(|p| {
                for decor in decor.iter() {
                    match decor {
                        Decor::SegmentBase(rect) => {
                            controls::segment_base(p, style.rect(*rect), &style);
                        }
                        Decor::Field(rect, role) => {
                            let state = self.field_state(*role);
                            controls::field(p, style.rect(*rect), &style, state);
                        }
                        Decor::Line(_) | Decor::Text(..) | Decor::Note(..) => {}
                    }
                }
            });
            for decor in decor.iter() {
                paint_decor(dc, &style, decor);
            }
        });
    }

    /// 入力欄の様子。`role` は入力欄の部品。
    fn field_state(&self, role: Role) -> FieldState {
        if self.find(role).is_some_and(|item| item.control.has_focus()) {
            FieldState::Focused
        } else if role == Role::Input(Input::Wav) && self.model.borrow().wav_problem().is_some() {
            FieldState::Wrong
        } else {
            FieldState::Normal
        }
    }

    /// `index` 番目の部品を描く。
    pub(super) fn draw(&self, index: usize, dc: &mut Dc, area: Rect, look: Look) {
        let style = self.style.borrow();
        let (theme, item) = (style.theme, &self.items[index]);
        if let Role::Dial(_) = item.role {
            controls::slider(dc, area, &style, item.control.slider_places(), look);
            return;
        }
        // 左側の部品は、下地の色の上に置いてある。
        let back = if item.rect.get().x < style.px(CLIENT.0) {
            theme.back
        } else {
            theme.card
        };
        let spec = item.spec.borrow();
        let Some(spec) = spec.as_ref() else {
            dc.fill(area, back);
            return;
        };
        match &spec.skin {
            Skin::Plain => dc.fill(area, back),
            Skin::Button(button) => controls::button(dc, area, &style, button, back, look),
            Skin::Select(select) => controls::select(dc, area, &style, select, look),
            Skin::Row(row) => controls::row(dc, area, &style, row, look),
            Skin::Segment { text, on } => controls::segment(dc, area, &style, text, *on, look),
            Skin::Tab { text, on, alarm } => {
                controls::tab(dc, area, &style, text, *on, look);
                if *alarm {
                    controls::alarm_dot(dc, area, &style);
                }
            }
            Skin::Trigger { trigger, color, on } => {
                tiles::trigger_tile(dc, area, &style, *trigger, *color, *on, look);
            }
            Skin::Effect { kind, on } => tiles::effect_tile(dc, area, &style, *kind, *on, look),
            Skin::Play(kind) => {
                // 札の場所を、この部品の座標に直して渡す。
                let tile = self.find(Role::Effect(*kind)).map(|i| i.rect.get());
                let own = item.rect.get();
                let tile = tile.map_or(area, |t| t.offset(-own.x, -own.y));
                tiles::play_badge(dc, area, tile, &style, *kind, look);
            }
            Skin::Headline(headline) => panels::headline(dc, area, &style, headline),
            Skin::Line(line) => panels::line(dc, area, &style, line),
            Skin::Remark(text) => panels::remark(dc, area, &style, text),
            Skin::History(entries) => panels::history(dc, area, &style, entries),
        }
    }

    /// 上半分を描く。`window` は上半分のウィンドウ。
    pub(super) fn paint_stage(&self, window: Window) {
        let (style, model) = (self.style.borrow(), self.model.borrow());
        let region = model.settings.watch().region;
        let scene = Scene {
            tone: model.face.tone,
            size: region
                .filter(|_| model.face.primary != Primary::Pick)
                .map(|r| (r.w, r.h)),
            graph: model.face.graph,
            filling: model.face.filling,
        };
        let stage = self.stage.borrow();
        platform::paint(window, |dc, client| stage.paint(dc, client, &style, &scene));
    }

    /// 状態の色を、タイトルバーとアイコンに映す。
    pub(super) fn show_tone(&self, tone: Tone) {
        let now = Some((tone, self.window.dpi()));
        if self.caption.shown.replace(now) == now {
            return;
        }
        let theme = self.style.borrow().theme;
        let colors = theme.stage_colors(tone);
        // ハイコントラストでは、OS の色のままにする。
        let colors = (!theme.plain).then_some(CaptionColors {
            back: colors.back,
            text: colors.ink,
        });
        platform::set_caption_colors(self.window, colors);

        let sizes = platform::icon_sizes(self.window.dpi());
        let draw = |size| Icon::from_bgra(size, &window_icon(tone, size));
        if let (Ok(small), Ok(large)) = (draw(sizes.small), draw(sizes.large)) {
            platform::set_window_icons(self.window, &small, &large);
            // 前のアイコンは、使わなくなったここで消える。
            self.caption.icons.replace(Some([small, large]));
        }
    }
}

/// 下地の文字と線を描く。切り替えの台と入力欄の縁は、[`Ui::paint`] が先に描いてある。
fn paint_decor(dc: &Dc, style: &Style, decor: &Decor) {
    let theme = &style.theme;
    match decor {
        Decor::Line(rect) => {
            let mut rect = style.rect(*rect);
            rect.h = rect.h.max(1);
            dc.fill(rect, theme.line);
        }
        Decor::Text(rect, text) => {
            let rect = style.rect(*rect);
            dc.text(text, rect, &style.base, theme.text, Align::Left);
        }
        Decor::Note(rect, text) => {
            let rect = style.rect(*rect);
            dc.text(text, rect, &style.small, theme.muted, Align::Left);
        }
        Decor::SegmentBase(_) | Decor::Field(..) => {}
    }
}

/// タイトルバーとタスクバーのアイコンの絵。監視していないときは、状態の印を重ねない。
fn window_icon(tone: Tone, size: u32) -> Vec<u8> {
    let badge = match tone {
        Tone::Stopped => return icon::render(IconKind::App, size),
        Tone::Watching => IconKind::Watching,
        Tone::Paused => IconKind::Paused,
        Tone::Notified => IconKind::Notified,
    };
    icon::render_badged(badge, size)
}

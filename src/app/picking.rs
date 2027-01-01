//! 範囲の選択に入ってから、終わるまで。選択の間は、自分のウィンドウを隠して、終わったら元のとおりに戻す。

#![forbid(unsafe_code)]

use super::App;
use crate::event::PickEvent;
use crate::platform::{self, WindowId};
use crate::session::{Input, PICK_SETTLE_MS};
use crate::ui::RegionPicker;

/// 進行中の範囲の選択。
pub(super) struct Picking {
    /// 捨てると画面から消える。
    picker: RegionPicker,
    main_window: Before,
    /// 選択に入る前に前面にあったウィンドウ。
    previous: Option<WindowId>,
}

/// 選択に入る前の、メインウィンドウの様子。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    /// 隠れていた。
    Hidden,
    /// 見えていたが、ほかのアプリを使っていた。
    Behind,
    /// 前面にあった。
    InFront,
}

impl Picking {
    /// 終了するので、もう何も送らないようにする。
    pub(super) fn mute(&self) {
        self.picker.mute();
    }
}

impl App {
    /// 範囲の選択に入る。選択中なら取り消す。
    pub(super) fn open_picker(&mut self) {
        if self.picking.is_some() {
            self.on_pick(PickEvent::Cancelled);
            return;
        }
        let previous = platform::working_window();
        let main_window = if !self.window_visible {
            Before::Hidden
        } else if platform::foreground_window() == Some(self.window.window().id()) {
            Before::InFront
        } else {
            Before::Behind
        };
        // 選びたいものの上に重なっていることがあるので、隠す。
        if main_window != Before::Hidden {
            self.window.hide();
        }
        // 枠が残っていると、選択の案内や矩形と紛らわしい。
        self.frame = None;
        let monitors = platform::monitors();
        self.input(Input::PickOpened);
        // バナーは選択の案内と重なって押せなくなるので、片付ける。選択に入ったことを先に伝える。逆だと、
        // 「監視を続ける」の設定では、片付けたところで監視に戻ってしまう。
        self.dismiss();
        let region = self.settings.watch().region;
        match RegionPicker::open(&monitors, region, self.hub.sender()) {
            Ok(picker) => {
                self.picking = Some(Picking {
                    picker,
                    main_window,
                    previous,
                });
            }
            Err(_) => {
                if main_window != Before::Hidden {
                    self.window.show();
                }
                self.input(Input::PickCancelled);
            }
        }
    }

    /// 範囲の選択が終わった。選択中でなければ何もしない。
    pub(super) fn on_pick(&mut self, event: PickEvent) {
        let Some(picking) = self.picking.take() else {
            return;
        };
        let Picking {
            picker,
            main_window,
            previous,
        } = picking;
        // 選択画面の覆いを先に消す。
        drop(picker);
        let region = match event {
            PickEvent::Picked { region, window } => {
                self.picked = window;
                region.fit_on_screen(&platform::screens())
            }
            PickEvent::Cancelled => None,
        };
        if let Some(region) = region {
            self.problem = None;
            self.set_region(region);
            if main_window != Before::Hidden {
                // 選んだ所を、自分のウィンドウで隠さない。
                self.window.move_beside(region);
            }
        }
        if main_window == Before::InFront {
            self.window.show();
        } else {
            if main_window == Before::Behind {
                self.window.show_behind();
            }
            // ほかのアプリを使っている途中でショートカットキーを押したのなら、そのアプリに戻す。
            if let Some(previous) = previous {
                previous.restore_foreground();
            }
        }
        // 範囲を選んだら、どこから選んでも必ず始める。
        self.input(if region.is_some() {
            Input::Start {
                settle_ms: PICK_SETTLE_MS,
            }
        } else {
            Input::PickCancelled
        });
        self.picked = None;
    }
}

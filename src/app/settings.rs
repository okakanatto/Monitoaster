//! 設定の変更を、関係する相手に伝えて保存する。
//!
//! 設定が変わる道は2つある。利用者がメインウィンドウで変えたとき([`App::change_settings`])と、app が範囲を変えた
//! とき([`App::set_region`])。どちらも、続けて変わることがあるので、少し待ってからまとめて保存する。直した方が
//! よい問題(保存できない、WAV ファイルを使えない、ショートカットキーを登録できない)は [`App::remarks`] に入れ、
//! 直るまで設定の欄の下に出す。

#![forbid(unsafe_code)]

use super::App;
use crate::audio;
use crate::config::{self, SaveError, Settings};
use crate::hotkey::HotkeySlot;
use crate::judge::Target;
use crate::platform::{self, BASE_DPI};
use crate::session::Options;
use crate::text;
use crate::types::{MonitorInfo, Rect, SoundKind};

/// 設定を変えてから保存するまでの時間(ミリ秒)。スライダーを動かしている間に何度も書かないため。
const SAVE_DELAY_MS: u64 = 500;

/// 監視中に条件を変えてから、監視に伝えるまでの時間(ミリ秒)。スライダーの途中の値で判定しないため。
const RETARGET_DELAY_MS: u64 = 300;

impl App {
    /// メインウィンドウで設定を変えた。
    pub(super) fn change_settings(&mut self, mut settings: Settings) {
        // 範囲はここでは変えない。app が変えた直後(追従など)に、行き違いで届いた古い範囲に戻さないため。
        settings.watch_mut().region = self.settings.watch().region;
        let old = std::mem::replace(&mut self.settings, settings);
        if old.general.hotkeys != self.settings.general.hotkeys {
            self.register_hotkeys();
        }
        if old.notify.sound != self.settings.notify.sound {
            self.remarks.wav = None;
        }
        if old.notify.banner.enabled && !self.settings.notify.banner.enabled {
            self.alerter.close_banner();
        }
        if old.general.hide_from_capture != self.settings.general.hide_from_capture {
            // 捨てておくと、refresh が新しい設定で作り直す。
            self.frame = None;
        }
        let now = self.now();
        self.session.set_options(now, options(&self.settings));
        if old.watch() != self.settings.watch() {
            self.retarget_at = Some(now + RETARGET_DELAY_MS);
        }
        self.save_at = Some(now + SAVE_DELAY_MS);
    }

    /// app が範囲を変えた(範囲の選択、ウィンドウの追従)。メインウィンドウにも映す。
    pub(super) fn set_region(&mut self, region: Rect) {
        self.settings.watch_mut().region = Some(region);
        self.window.set_region(region);
        self.retarget();
        self.save_at = Some(self.now() + SAVE_DELAY_MS);
    }

    /// 設定してある範囲。少しでも画面の外に出ていれば `None`。
    pub(super) fn usable_region(&self) -> Option<Rect> {
        let region = self.settings.watch().region?;
        region.is_on_screen(&platform::screens()).then_some(region)
    }

    /// 監視ワーカーに伝える、監視の対象と条件。範囲を選んでいなければ `None`。
    pub(super) fn target(&self) -> Option<Target> {
        let watch = self.settings.watch();
        let region = watch.region?;
        let dpi =
            MonitorInfo::at(&platform::monitors(), region.center()).map_or(BASE_DPI, |m| m.dpi);
        Some(Target {
            region,
            params: watch.params(dpi),
            fixed: watch.fixed_place,
        })
    }

    /// 監視の対象と条件を、監視ワーカーに伝える。
    pub(super) fn retarget(&mut self) {
        self.retarget_at = None;
        // 監視中は、範囲が画面の外にはみ出しても監視先を手放さない。監視の側が取り込みを休み、中に戻ったら続ける。
        // 監視していないときは、画面の外の範囲を取り込まない。写るものが決まらず、壊れた設定では巨大なこともある。
        let usable = self.generation.is_some() || self.usable_region().is_some();
        let target = self.target().filter(|_| usable);
        if target.is_none() {
            self.window.set_sample(None);
        }
        self.watcher.retarget(target);
    }

    /// 待たずに保存する。保存できなくても使い続けられる。理由は全般タブに出す。
    pub(super) fn save_now(&mut self) {
        self.save_at = None;
        let mut result = self.store.save(&self.settings);
        if result.is_ok() && self.remarks.save.is_some() {
            // 中身が前と同じで、書かずに済んだだけかもしれない。書けるかどうかを確かめる。
            result = self.store.check_writable();
        }
        self.show_save_result(result);
    }

    /// 保存できたか(できるか)を、全般タブに出す。できなくなったときは、状態の下にも出す。
    pub(super) fn show_save_result(&mut self, result: Result<(), SaveError>) {
        let remark = result.err().map(text::save_error);
        if remark.is_some() && remark != self.remarks.save {
            self.problem.clone_from(&remark);
        }
        self.remarks.save = remark;
    }

    /// WAV ファイルが使えるかを確かめ、使えなければ欄の下に理由を出す。
    pub(super) fn check_wav(&mut self) {
        let sound = &self.settings.notify.sound;
        self.remarks.wav = (sound.enabled && sound.kind == SoundKind::Wav)
            .then(|| audio::check_wav(&sound.wav_path).err())
            .flatten();
    }

    /// ショートカットキーを登録し直す。入力欄を使っている間は外しておく。
    pub(super) fn register_hotkeys(&mut self) {
        if self.editing_hotkey {
            for slot in HotkeySlot::ALL {
                self.hub.set_hotkey(slot, None);
            }
            return;
        }
        let keys = &self.settings.general.hotkeys;
        let is_taken = |slot: &HotkeySlot| !self.hub.set_hotkey(*slot, keys.get(*slot));
        self.remarks.taken_hotkeys = HotkeySlot::ALL.into_iter().filter(is_taken).collect();
    }
}

/// 設定から、状態機械が使うものを取り出す。
pub(super) fn options(settings: &Settings) -> Options {
    let notify = &settings.notify;
    Options {
        after_detect: settings.watch().after_detect,
        // 閉じるバナーがなければ、繰り返しを止められない。
        repeat_every_ms: (notify.repeat_until_closed && notify.banner.enabled)
            .then_some(config::REPEAT_MS),
    }
}

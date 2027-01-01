//! 「全般」のタブの、ショートカットキーの欄。打たれたキーを確かめて、設定に入れる。
//!
//! 欄に入っている間は、app がショートカットキーの登録を外す。外さないと、登録してあるキーを打っても欄に
//! 届かない。

#![forbid(unsafe_code)]

use windows::Win32::UI::WindowsAndMessaging::{EN_CHANGE, EN_KILLFOCUS, EN_SETFOCUS, EN_UPDATE};

use super::{Item, Ui};
use crate::event::WindowEvent;
use crate::hotkey::{HotKey, HotkeySlot};
use crate::platform::Keys;
use crate::text::label;

impl Ui {
    /// 欄からの通知。`code` は通知の番号で、`EN_CHANGE` のほかの意味は [`crate::platform::KeyHook::HotKey`] にある。
    pub(super) fn on_hotkey(&self, slot: HotkeySlot, code: u32, item: &Item) {
        match code {
            EN_SETFOCUS => {
                self.model.borrow_mut().editing_hotkey = Some(slot);
                self.window.invalidate();
                self.send(WindowEvent::HotkeyEditing(true));
            }
            EN_KILLFOCUS => {
                let mut model = self.model.borrow_mut();
                // 使えないキーや修飾キーだけなら、前の設定に戻る。
                model.refused_hotkey = None;
                model.editing_hotkey = None;
                drop(model);
                self.window.invalidate();
                self.send(WindowEvent::HotkeyEditing(false));
            }
            EN_CHANGE => {
                let keys = item.control.keys();
                // 次のキーを押し始めると、いったん空になり、修飾キーだけになる。続きを待つ。
                if keys.vk != 0 {
                    self.set_hotkey(slot, keys);
                }
            }
            // BackSpace か Delete で消した。
            EN_UPDATE => {
                self.model.borrow_mut().refused_hotkey = None;
                self.change(|s| *s.general.hotkeys.get_mut(slot) = None);
            }
            _ => return,
        }
        self.refresh_soon();
    }

    /// 打たれたキーを設定に入れる。使えなければ、理由を欄の下に出す。
    pub(super) fn set_hotkey(&self, slot: HotkeySlot, keys: Keys) {
        let key = HotKey::new(keys.ctrl, keys.alt, keys.shift, keys.vk);
        let is_used_by_another = || {
            let hotkeys = self.model.borrow().settings.general.hotkeys;
            let mut others = HotkeySlot::ALL.into_iter().filter(|other| *other != slot);
            others.any(|other| hotkeys.get(other) == key)
        };
        let refused = match key {
            None if needs_modifiers(keys) => Some(label::KEY_ALONE),
            None => Some(label::KEY_REFUSED),
            Some(_) if is_used_by_another() => Some(label::KEY_CLASH),
            Some(_) => None,
        };
        self.model.borrow_mut().refused_hotkey = refused.map(|reason| (slot, reason));
        if refused.is_none() {
            self.change(|s| *s.general.hotkeys.get_mut(slot) = key);
        }
    }
}

/// Ctrl も Alt も押していないために使えないキーか。Ctrl だけでは使えないキー(Ctrl+C など)もあるので、
/// 両方を足して確かめる。
fn needs_modifiers(keys: Keys) -> bool {
    !keys.ctrl && !keys.alt && HotKey::new(true, true, keys.shift, keys.vk).is_some()
}

/// ショートカットキーを、欄に入れる形にする。
pub(super) fn keys_of(key: Option<HotKey>) -> Keys {
    key.map_or(Keys::default(), |key| Keys {
        ctrl: key.ctrl,
        alt: key.alt,
        shift: key.shift,
        vk: key.vk(),
    })
}

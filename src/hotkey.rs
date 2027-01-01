//! ショートカットキー(Win32 のホットキー)の表記の読み書きと、使えるキーの検証。
//!
//! 設定ファイルでは `Ctrl+Alt+R` の形で書く。仮想キーコードは Win32 のものだが、OS には依存しない。
//! 登録は platform が RegisterHotKey で行う。ほかのキー入力まで読めてしまうフックは使わない。
//!
//! 使えるキーは A〜Z、0〜9 と、`NAMED_KEYS` の F1〜F24・特殊キー。記号のキーは、キーボードの配列で
//! 位置と文字が変わるので入れない。Esc はエフェクトを止める操作に、PrintScreen は画面の写しに使うので入れない。

#![forbid(unsafe_code)]

// 仮想キーコード(Win32 の VK_*)のうち、判定で使うもの。
const VK_TAB: u8 = 0x09;
const VK_PAUSE: u8 = 0x13;
const VK_DELETE: u8 = 0x2E;
const VK_F1: u8 = 0x70;
const VK_F4: u8 = 0x73;
const VK_F12: u8 = 0x7B;
const VK_F24: u8 = 0x87;

/// 英数字のほかに使えるキーと、その名前。[`HotKey`] の表示にはこの名前を使う。
const NAMED_KEYS: &[(u8, &str)] = &[
    (0x20, "Space"),
    (0x0D, "Enter"),
    (VK_TAB, "Tab"),
    (0x2D, "Insert"),
    (VK_DELETE, "Delete"),
    (0x24, "Home"),
    (0x23, "End"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (VK_PAUSE, "Pause"),
    (VK_F1, "F1"),
    (0x71, "F2"),
    (0x72, "F3"),
    (VK_F4, "F4"),
    (0x74, "F5"),
    (0x75, "F6"),
    (0x76, "F7"),
    (0x77, "F8"),
    (0x78, "F9"),
    (0x79, "F10"),
    (0x7A, "F11"),
    (VK_F12, "F12"),
    (0x7C, "F13"),
    (0x7D, "F14"),
    (0x7E, "F15"),
    (0x7F, "F16"),
    (0x80, "F17"),
    (0x81, "F18"),
    (0x82, "F19"),
    (0x83, "F20"),
    (0x84, "F21"),
    (0x85, "F22"),
    (0x86, "F23"),
    (VK_F24, "F24"),
];

/// 読むときだけ受け付ける別名。
const ALIASES: &[(u8, &str)] = &[
    (0x0D, "Return"),
    (0x2D, "Ins"),
    (VK_DELETE, "Del"),
    (0x21, "PgUp"),
    (0x22, "PgDn"),
];

/// ショートカットキーでできること。それぞれに1つずつ、キーを決められる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeySlot {
    /// 範囲を選択する。
    Pick,
    /// 監視を開始 / 停止する。
    Toggle,
}

impl HotkeySlot {
    /// すべて。画面に並べる順。
    pub const ALL: [Self; 2] = [Self::Pick, Self::Toggle];
}

/// ショートカットキー1つ。使える組み合わせだけを持つ([`HotKey::new`] が確かめる)。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HotKey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// 仮想キーコード。英数字か、[`NAMED_KEYS`] にあるもの。
    vk: u8,
}

impl HotKey {
    /// 使える組み合わせなら作る。
    ///
    /// Ctrl か Alt のどちらかが要る(F1〜F24 だけは単独でもよい)。Shift だけの組み合わせは、
    /// 文字の入力を奪うので受け付けない。Win キーは OS のために空けておく。
    ///
    /// OS やほかのアプリが広く使う組み合わせも受け付けない(Alt+Tab、Ctrl+C など)。
    pub fn new(ctrl: bool, alt: bool, shift: bool, vk: u8) -> Option<Self> {
        let known = is_alphanumeric(vk) || NAMED_KEYS.iter().any(|(k, _)| *k == vk);
        let alone = (VK_F1..=VK_F24).contains(&vk) && !shift;
        (known && (ctrl || alt || alone) && !is_reserved(ctrl, alt, shift, vk)).then_some(Self {
            ctrl,
            alt,
            shift,
            vk,
        })
    }

    /// 仮想キーコード。
    pub fn vk(&self) -> u8 {
        self.vk
    }

    /// `Ctrl+Alt+R` の形を読む。空白、大文字と小文字の違い、修飾キーの順番は問わない。
    ///
    /// キーは最後に1つだけ書く。同じ修飾キーを2度書いたものや、使えないキーは `None`。
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('+').map(str::trim).rev();
        let vk = vk_from_name(parts.next()?)?;
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        for name in parts {
            let is = |s: &str| name.eq_ignore_ascii_case(s);
            let pressed = if is("Ctrl") || is("Control") {
                &mut ctrl
            } else if is("Alt") {
                &mut alt
            } else if is("Shift") {
                &mut shift
            } else {
                return None;
            };
            if std::mem::replace(pressed, true) {
                return None;
            }
        }
        Self::new(ctrl, alt, shift, vk)
    }
}

/// `Ctrl+Alt+R` の形(修飾キーは Ctrl、Alt、Shift の順)。
impl std::fmt::Display for HotKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (pressed, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if pressed {
                f.write_str(name)?;
            }
        }
        match NAMED_KEYS.iter().find(|(vk, _)| *vk == self.vk) {
            Some((_, name)) => f.write_str(name),
            // 英数字の仮想キーコードは ASCII コードと同じ。
            None => write!(f, "{}", char::from(self.vk)),
        }
    }
}

/// 英数字のキー。仮想キーコードは大文字の ASCII コードと同じ。
fn is_alphanumeric(vk: u8) -> bool {
    vk.is_ascii_uppercase() || vk.is_ascii_digit()
}

/// 名前(または別名)から仮想キーコードを引く。
fn vk_from_name(name: &str) -> Option<u8> {
    if let [c] = name.as_bytes() {
        let vk = c.to_ascii_uppercase();
        return is_alphanumeric(vk).then_some(vk);
    }
    NAMED_KEYS
        .iter()
        .chain(ALIASES)
        .find(|(_, n)| name.eq_ignore_ascii_case(n))
        .map(|(vk, _)| *vk)
}

/// 奪ってはいけない、または登録しても働かない組み合わせか。
///
/// - Ctrl+Alt+Delete: OS が握っていて届かない。
/// - Alt+Tab(Ctrl や Shift が付いたものも): ウィンドウの切り替え。
/// - Alt+F4: アプリを閉じる。
/// - 単独の F12: デバッガー用に OS が予約していて、登録できない。
/// - Ctrl+Pause: Ctrl を押すと別のキー(Break)として届くため、登録しても働かない。
/// - Ctrl+A、C、V、X、Z、S: どのアプリでも使う編集の操作。Alt か Shift を足せば使える。
fn is_reserved(ctrl: bool, alt: bool, shift: bool, vk: u8) -> bool {
    match vk {
        VK_DELETE => ctrl && alt,
        VK_TAB => alt,
        VK_F4 => alt && !ctrl,
        VK_F12 => !ctrl && !alt,
        VK_PAUSE => ctrl,
        b'A' | b'C' | b'V' | b'X' | b'Z' | b'S' => ctrl && !alt && !shift,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 修飾キーのすべての組み合わせ(Ctrl、Alt、Shift)。
    fn all_modifiers() -> impl Iterator<Item = (bool, bool, bool)> {
        (0..8u8).map(|m| (m & 1 != 0, m & 2 != 0, m & 4 != 0))
    }

    /// 作れる組み合わせのすべて。
    fn all_hotkeys() -> Vec<HotKey> {
        (0..=u8::MAX)
            .flat_map(|vk| all_modifiers().filter_map(move |(c, a, s)| HotKey::new(c, a, s, vk)))
            .collect()
    }

    /// 既定のショートカットキーを、設定ファイルの表記で読める。
    #[test]
    fn default_hotkeys() {
        let pick = HotKey::parse("Ctrl+Alt+R");
        assert_eq!(pick, HotKey::new(true, true, false, b'R'));
        assert_eq!(pick.map(|k| k.vk()), Some(0x52));
        let toggle = HotKey::parse("Ctrl+Alt+W").map(|k| k.to_string());
        assert_eq!(toggle.as_deref(), Some("Ctrl+Alt+W"));
    }

    /// 作れる組み合わせはすべて、表示した文字から元に戻せる。
    #[test]
    fn display_and_parse_round_trip() {
        let all = all_hotkeys();
        assert!(all.len() > 300, "{}", all.len());
        for k in all {
            let text = k.to_string();
            assert_eq!(HotKey::parse(&text), Some(k), "{text}");
            assert_eq!(HotKey::parse(&text.to_lowercase()), Some(k), "{text}");
        }
    }

    /// 表示では、修飾キーを Ctrl、Alt、Shift の順に並べる。
    #[test]
    fn display_orders_modifiers() {
        let show = |s: &str| HotKey::parse(s).map(|k| k.to_string());
        assert_eq!(
            show("shift+alt+ctrl+f5").as_deref(),
            Some("Ctrl+Alt+Shift+F5")
        );
        assert_eq!(show("F9").as_deref(), Some("F9"));
        assert_eq!(show("Alt+7").as_deref(), Some("Alt+7"));
        assert_eq!(show("ctrl+pageup").as_deref(), Some("Ctrl+PageUp"));
    }

    /// 空白、大文字と小文字の違い、修飾キーの順番は問わない。
    #[test]
    fn parse_is_lenient_about_spelling() {
        let expected = HotKey::new(true, true, false, b'R');
        for text in [
            "Ctrl + Alt + R",
            "  ctrl+ALT+r  ",
            "Alt+Ctrl+R",
            "Control+Alt+R",
            "\u{3000}Ctrl+Alt+R\t",
        ] {
            assert_eq!(HotKey::parse(text), expected, "{text}");
        }
    }

    /// 特殊キーは別名でも読める。
    #[test]
    fn aliases() {
        for (alias, name) in [
            ("Ctrl+Return", "Ctrl+Enter"),
            ("Ctrl+Ins", "Ctrl+Insert"),
            ("Alt+Del", "Alt+Delete"),
            ("Alt+PgUp", "Alt+PageUp"),
            ("Alt+pgdn", "Alt+PageDown"),
        ] {
            let k = HotKey::parse(alias);
            assert_eq!(k.map(|k| k.to_string()).as_deref(), Some(name), "{alias}");
        }
    }

    /// 壊れた文字列は読まない。
    #[test]
    fn parse_rejects_broken_text() {
        for text in [
            "",
            " ",
            "+",
            "++",
            "Ctrl",
            "Ctrl+",
            "+R",
            "Ctrl++R",
            "Ctrl+Alt",
            "Ctrl+Alt+",
            "Ctrl+Ctrl+R",
            "Ctrl+Control+R",
            "R+Ctrl",
            "Ctrl+A+R",
            "Ctrl+Alt+RR",
            "Win+R",
            "Ctrl+Win+R",
            "Ctrl-Alt-R",
            "Ctrl+Alt+Esc",
            "Ctrl+PrintScreen",
            "Ctrl+F0",
            "Ctrl+F01",
            "Ctrl+F25",
            "Ctrl+Alt+Ｒ",
            "Ctrl+Alt+あ",
            "Ctrl+Alt+;",
            "Ctrl+Alt+R\0",
        ] {
            assert_eq!(HotKey::parse(text), None, "{text:?}");
        }
        assert_eq!(HotKey::parse(&"Ctrl+".repeat(10_000)), None);
    }

    /// Ctrl か Alt がなければ、F1〜F24 の単独だけを受け付ける。
    #[test]
    fn modifier_is_required_except_function_keys() {
        for vk in 0..=u8::MAX {
            let is_function = (0x70..=0x87).contains(&vk);
            let alone = HotKey::new(false, false, false, vk).is_some();
            assert_eq!(alone, is_function && vk != 0x7B, "{vk:#x}");
            assert_eq!(HotKey::new(false, false, true, vk), None, "{vk:#x}");
        }
    }

    /// 名前のないキー(修飾キー、Esc、PrintScreen、Win、マウスのボタン、記号)は受け付けない。
    #[test]
    fn unknown_keys_are_rejected() {
        for vk in [
            0x00, 0x01, 0x10, 0x11, 0x12, 0x1B, 0x2C, 0x5B, 0x6F, 0x88, 0xBA, 0xFF,
        ] {
            assert_eq!(HotKey::new(true, true, false, vk), None, "{vk:#x}");
        }
    }

    /// OS が握る組み合わせと、どのアプリでも使う組み合わせは受け付けない。
    #[test]
    fn reserved_combinations_are_rejected() {
        for text in [
            "Ctrl+Alt+Delete",
            "Ctrl+Alt+Shift+Del",
            "Alt+Tab",
            "Alt+Shift+Tab",
            "Ctrl+Alt+Tab",
            "Alt+F4",
            "Alt+Shift+F4",
            "Ctrl+Esc",
            "Ctrl+Shift+Esc",
            "F12",
            "Ctrl+Pause",
            "Ctrl+Alt+Pause",
            "Ctrl+A",
            "Ctrl+C",
            "Ctrl+V",
            "Ctrl+X",
            "Ctrl+Z",
            "Ctrl+S",
        ] {
            assert_eq!(HotKey::parse(text), None, "{text}");
        }
    }

    /// 断る組み合わせに似ていても、ほかの用途と重ならないものは使える。
    #[test]
    fn neighbors_of_reserved_combinations_are_accepted() {
        for text in [
            "Ctrl+Alt+S",
            "Ctrl+Shift+C",
            "Alt+C",
            "Ctrl+B",
            "Ctrl+F12",
            "Alt+F12",
            "Ctrl+F4",
            "Ctrl+Alt+F4",
            "Alt+Pause",
            "Ctrl+Alt+Insert",
            "Ctrl+Tab",
            "Ctrl+Alt+Space",
            "F24",
        ] {
            let k = HotKey::parse(text);
            assert_eq!(k.map(|k| k.to_string()).as_deref(), Some(text));
        }
    }
}

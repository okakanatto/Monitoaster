//! 文言を、絵に入れる字に分ける。くす玉の垂れ幕(kusudama)と、トーストとスタンプ(lettering)が使う。

#![forbid(unsafe_code)]

/// 絵に入れる文字数の上限。これより長い文言は、終わりを「…」にする。
///
/// 設定のメッセージは40文字(config の `MAX_MESSAGE_CHARS`)までなので、ふだんは届かない。どんなに長い文言を
/// 渡されても、字が小さくなりすぎず、計算の量も増えないようにする備え。設定の上限より小さくしない。
pub(super) const MAX_PRINTED_CHARS: usize = 60;

/// 前後の文字をつないで1つの絵文字にする、見えない文字(ゼロ幅接合子)。
const JOINER: char = '\u{200D}';

/// 文言を、絵に入れる字の並びにする。続く空白と改行は1つの空白にまとめ、制御文字は除く。
///
/// 1つの字に見えるもの(濁点や字の形の指定が付いた文字、つながった絵文字)は、間で行が変わらないように、
/// まとめて1つの字とする。
pub(super) fn letters(message: &str) -> Vec<String> {
    let is_printed = |c: &char| c.is_whitespace() || !c.is_control();
    let printed: String = message.chars().filter(is_printed).collect();
    let words: Vec<&str> = printed.split_whitespace().collect();
    let mut chars: Vec<char> = words.join(" ").chars().collect();
    if chars.len() > MAX_PRINTED_CHARS {
        chars.truncate(MAX_PRINTED_CHARS - 1);
        chars.push('…');
    }
    let mut letters: Vec<String> = Vec::new();
    for c in chars {
        match letters.last_mut() {
            Some(letter) if is_attached(c) || letter.ends_with(JOINER) => letter.push(c),
            _ => letters.push(c.to_string()),
        }
    }
    letters
}

/// 前の文字に付いて、1つの字に見えるものか。
fn is_attached(c: char) -> bool {
    matches!(
        c,
        JOINER
            | '\u{0300}'..='\u{036F}' // アクセント記号
            | '\u{20D0}'..='\u{20FF}' // 囲みなどの記号
            | '\u{3099}'..='\u{309A}' // 濁点、半濁点
            | '\u{FF9E}'..='\u{FF9F}' // 半角の濁点、半濁点
            | '\u{FE00}'..='\u{FE0F}' // 絵文字で出すかなど、字の形の指定
            | '\u{1F3FB}'..='\u{1F3FF}' // 絵文字の肌の色
            | '\u{E0100}'..='\u{E01EF}' // 漢字の異体字の指定
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 空白をまとめ、制御文字を除く。制御文字だけの語があっても、端に空白は残らない。
    #[test]
    fn messages_are_tidied() {
        let tidied = |message| letters(message).concat();
        assert_eq!(tidied(" 集計\r\n\t 完了 \u{0}"), "集計 完了");
        assert_eq!(tidied("\u{7} 完\u{7}了"), "完了");
        assert_eq!(tidied("\u{7} \n"), "");
        let long = tidied(&"字".repeat(MAX_PRINTED_CHARS + 1));
        assert_eq!(long, "字".repeat(MAX_PRINTED_CHARS - 1) + "…");
    }

    /// 1つに見える字は、分けない。
    #[test]
    fn marks_stay_with_their_letter() {
        assert_eq!(letters("完了 OK"), ["完", "了", " ", "O", "K"]);
        assert_eq!(letters("か\u{3099}き"), ["か\u{3099}", "き"]);
        assert_eq!(letters("ｻｰﾊﾞｰ"), ["ｻ", "ｰ", "ﾊﾞ", "ｰ"]);
        assert_eq!(letters("👍🏽👩\u{200D}💻"), ["👍🏽", "👩\u{200D}💻"]);
        assert_eq!(letters("完了✔\u{FE0F}").len(), 3);
    }
}

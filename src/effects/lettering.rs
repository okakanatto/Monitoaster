//! 横書きの文言の並べ方。presets::party が、トーストの焼き印とスタンプの文字に使う。
//!
//! 行の分け方と文字の大きさを決める。文字の幅は、フォントを見ずに種類から見積もる。見積もりより広い
//! 文字は、描くときに欄に収まるまで縮む。

#![forbid(unsafe_code)]

use super::letters::letters;

/// 行の間隔(文字の大きさの何倍か)。
pub(super) const LINE_PITCH: f32 = 1.22;

/// 横書きの行と、文字の大きさ。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lettering {
    /// 上からの行。空にはならない。
    pub(super) lines: Vec<String>,
    /// 文字の大きさ。
    pub(super) size: f32,
    /// いちばん長い行の幅の見積もり。
    pub(super) width: f32,
}

impl Lettering {
    /// 幅と高さ `area` に、`limit` までの大きさで、最も大きく入る行の分け方を選ぶ。入れるものが
    /// なければ `None`。
    pub(super) fn new(
        message: &str,
        area: (f32, f32),
        limit: f32,
        max_lines: usize,
    ) -> Option<Self> {
        let letters = letters(message);
        if letters.is_empty() || area.0 <= 0.0 || area.1 <= 0.0 {
            return None;
        }
        let mut best: Option<Self> = None;
        for count in 1..=max_lines.max(1) {
            let lines = split(&letters, count);
            let em = lines.iter().map(|l| length(l)).fold(0.1, f32::max);
            let rows = 1.0 + (lines.len() as f32 - 1.0) * LINE_PITCH;
            let size = (area.0 / em).min(area.1 / rows).min(limit);
            // 行を増やすのは、はっきり大きくなるときだけ。
            if best.as_ref().is_none_or(|b| size > b.size * 1.12) {
                best = Some(Self {
                    lines: lines.iter().map(|l| l.concat()).collect(),
                    size,
                    width: em * size,
                });
            }
        }
        best
    }

    /// `i` 行目の中心の高さ(全体の中心を 0 とする)。
    pub(super) fn offset(&self, i: usize) -> f32 {
        (i as f32 - (self.lines.len() as f32 - 1.0) / 2.0) * self.size * LINE_PITCH
    }

    /// 1行目の上から最後の行の下まで。
    pub(super) fn height(&self) -> f32 {
        self.size * (1.0 + (self.lines.len() as f32 - 1.0) * LINE_PITCH)
    }
}

/// 字の、初めの文字。行を変えてよいかは、これで決まる。
fn head(letter: &str) -> char {
    letter.chars().next().unwrap_or_default()
}

/// 半角カタカナの幅(文字の大きさの何倍か)。
const HALF_KANA: f32 = 0.56;

/// 字の幅の見積もり(文字の大きさの何倍か)。太字のゴシックに合わせ、少し広めに見る。
fn advance(letter: &str) -> f32 {
    let first = match head(letter) {
        ' ' => 0.32,
        'i' | 'l' | 'j' | '!' | '.' | ',' | ':' | ';' | '|' | '\'' => 0.36,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.98,
        'A'..='Z' => 0.76,
        '\u{21}'..='\u{7e}' => 0.64,
        '\u{ff61}'..='\u{ff9f}' => HALF_KANA,
        _ => 1.0,
    };
    // 半角の濁点と半濁点は、前の文字に重ならず、自分の幅を取る。ほかの付く文字は、重なる。
    let is_wide_mark = |c: &char| matches!(c, '\u{ff9e}' | '\u{ff9f}');
    first + HALF_KANA * letter.chars().skip(1).filter(is_wide_mark).count() as f32
}

fn length(line: &[String]) -> f32 {
    line.iter().map(|letter| advance(letter)).sum()
}

/// 文字の種類。種類の変わり目は、言葉の切れ目であることが多い。
#[derive(PartialEq)]
enum CharKind {
    Latin,
    Hiragana,
    Katakana,
    Other,
}

fn char_kind(c: char) -> CharKind {
    match c {
        '\u{21}'..='\u{7e}' => CharKind::Latin,
        '\u{3041}'..='\u{309f}' => CharKind::Hiragana,
        '\u{30a0}'..='\u{30ff}' | '\u{ff61}'..='\u{ff9f}' => CharKind::Katakana,
        _ => CharKind::Other,
    }
}

/// `a` と `b` の間で行を変えるときの悪さ。大きいほど避け、負なら進んで切る(単位は文字の幅)。
fn badness(a: char, b: char) -> f32 {
    const NOT_FIRST: &str =
        "、。，．,.)」』】!?！？）ー々…ぁぃぅぇぉっゃゅょァィゥェォッャュョｰ｡､｣ｧｨｩｪｫｬｭｮｯ:;%";
    const NOT_LAST: &str = "(（「『【｢";
    if a == ' ' || b == ' ' {
        return -2.0;
    }
    if "、。！？".contains(a) && !NOT_FIRST.contains(b) {
        return -1.5;
    }
    if NOT_FIRST.contains(b) || NOT_LAST.contains(a) {
        return 4.0;
    }
    match (char_kind(a), char_kind(b)) {
        (CharKind::Latin, CharKind::Latin) => 5.0,
        // カタカナの続きは、たいてい1つの言葉。
        (CharKind::Katakana, CharKind::Katakana) => 3.0,
        // 「完了しました」の「完了」と「し」の間より、「が」と「完」の間で切る。
        (x, CharKind::Hiragana) if x != CharKind::Hiragana => 1.5,
        (x, y) if x != y => -1.0,
        _ => 0.5,
    }
}

/// だいたい同じ長さの `count` 行に分ける。短い文言では、行が少なくなることがある。
fn split(letters: &[String], count: usize) -> Vec<Vec<String>> {
    let mut lines: Vec<Vec<String>> = Vec::new();
    let mut rest = letters;
    for left in (2..=count).rev() {
        if rest.len() < 2 {
            break;
        }
        let goal = length(rest) / left as f32;
        let mut before = 0.0;
        let mut best = (f32::INFINITY, 1);
        for i in 1..rest.len() {
            before += advance(&rest[i - 1]);
            let cost = (before - goal).abs() + badness(head(&rest[i - 1]), head(&rest[i]));
            if cost < best.0 {
                best = (cost, i);
            }
        }
        let (line, next) = rest.split_at(best.1);
        lines.push(line.to_vec());
        rest = next;
    }
    lines.push(rest.to_vec());
    for line in &mut lines {
        while line.last().is_some_and(|last| last == " ") {
            line.pop();
        }
        if line.first().is_some_and(|first| first == " ") {
            line.remove(0);
        }
    }
    lines.retain(|l| !l.is_empty());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::letters::MAX_PRINTED_CHARS;

    fn lines(message: &str, area: (f32, f32)) -> Vec<String> {
        Lettering::new(message, area, 80.0, 3)
            .map(|l| l.lines)
            .unwrap_or_default()
    }

    /// 短い文言は1行。長くなると、言葉の切れ目で行を分ける。
    #[test]
    fn breaks_at_natural_places() {
        let area = (400.0, 300.0);
        assert_eq!(lines("ジョブ完了", area), ["ジョブ完了"]);
        assert_eq!(lines("バックアップ完了", area), ["バックアップ", "完了"]);
        assert_eq!(lines("Build finished", area), ["Build", "finished"]);
        for message in ["夜間の集計が終わりました", "レンダリングが終わりました！"]
        {
            for line in lines(message, area) {
                let first = line.chars().next().expect("空の行はない");
                assert!(!"ー、。！っゃゅょ".contains(first), "{message}: {line}");
            }
        }
    }

    /// 半角カタカナの濁点と長音は、行の初めに来ない。濁点の分も、幅に数える。
    #[test]
    fn half_width_kana_stay_together() {
        for message in ["ﾋﾞﾙﾄﾞｶﾞｵﾜﾘﾏｼﾀ", "ｻｰﾊﾞｰｶﾞﾃｲｼｼﾏｼﾀ"]
        {
            for width in [200.0, 300.0, 400.0] {
                for line in lines(message, (width, 300.0)) {
                    let first = line.chars().next().expect("空の行はない");
                    assert!(!"ﾞﾟｰ".contains(first), "{message}: {line}");
                }
            }
        }
        assert_eq!(advance("ﾊﾞ"), HALF_KANA * 2.0);
        assert_eq!(advance("か\u{3099}"), 1.0);
    }

    /// どんな長さでも、行の幅と高さは欄に収まり、文字は欠けない(上限まで)。
    #[test]
    fn any_length_fits_the_area() {
        for n in 1..120 {
            for (w, h) in [(400.0, 300.0), (30.0, 900.0), (2.0, 1.0)] {
                let l = Lettering::new(&"字".repeat(n), (w, h), 80.0, 4).expect("空ではない");
                assert!(l.size > 0.0 && l.size <= 80.0 && l.lines.len() <= 4);
                assert!(l.width <= w * 1.001 && l.height() <= h * 1.001, "{n} {l:?}");
                let total: usize = l.lines.iter().map(|l| l.chars().count()).sum();
                assert_eq!(total, n.min(MAX_PRINTED_CHARS));
            }
        }
    }

    /// 空、空白だけ、制御文字だけの文言と、広さのない欄では、何も出さない。
    #[test]
    fn nothing_to_show() {
        for message in ["", " \t\n", "\u{7}\u{1b}"] {
            assert!(lines(message, (400.0, 300.0)).is_empty(), "{message:?}");
        }
        assert!(lines("完了", (0.0, 300.0)).is_empty());
        assert!(lines("完了", (300.0, -1.0)).is_empty());
    }
}

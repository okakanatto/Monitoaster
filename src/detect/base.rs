//! 「画面が変化したとき」で比べる元の画像(基準)。判定器([`super::Detector`])が使う。
//!
//! 監視を始めて最初のコマを覚え、同じ基準で比べ続ける。ただし、画像の一部だけを、あとから覚えたり替えたりする。
//!
//! - ほかのウィンドウに隠れていた所は、初めて見えたときの画素を覚える。それまでは「知らない画素」として印を付ける。
//! - ウィンドウが前面かどうかで見た目が変わる所(タイトルバーなど)は、2つの見た目を別々に覚える。

#![forbid(unsafe_code)]

use super::pixels::{Shot, area, copy_into, rows, rows_mut};
use crate::types::Rect;

/// 画素の4バイト目に入れる印。覚えてある画素。まだ知らない画素が残っている間だけ意味を持つ。
const KNOWN: u8 = 0;

/// 画素の4バイト目に入れる印。隠れていたか、忘れたので、まだ知らない画素。
const UNKNOWN: u8 = 1;

/// 基準。
#[derive(Debug, Default)]
pub(super) struct Base {
    /// 画像(BGRX)。まだ覚えていなければ空。
    pub(super) image: Vec<u8>,
    /// 画像の幅と高さ。
    size: (usize, usize),
    /// まだ知らない画素の数。0 でなければ、`image` の4バイト目が [`KNOWN`] か [`UNKNOWN`]。
    pub(super) unknown: u64,
    /// 最後に覚えたときに見えていた部分。同じなら、覚え直すものはない。
    learned: Vec<Rect>,
    /// 前面かどうかで見た目が変わる所。重ならない。
    look_parts: Vec<Rect>,
    /// `image` が覚えているのは、前面のときの見た目か。
    is_front: bool,
    /// もう一方の見た目の、`look_parts` の画素(順に詰めたもの。4バイト目は `image` と同じ)。まだ見ていなければ `None`。
    other_look: Option<Vec<[u8; 4]>>,
}

impl Base {
    /// まだ覚えていないか。
    pub(super) fn is_empty(&self) -> bool {
        self.image.is_empty()
    }

    /// 画像を忘れる。領域は、次に使い回す。
    ///
    /// 今の見た目(`look_parts` と `is_front`)は忘れない。次のコマが、その見た目の基準になる。
    pub(super) fn clear(&mut self) {
        self.image.clear();
        self.unknown = 0;
        self.other_look = None;
    }

    /// 画像を忘れ、領域も手放す。
    pub(super) fn drop_image(&mut self) {
        self.clear();
        self.image = Vec::new();
    }

    /// 今のコマを基準にする。見えていない画素には、まだ知らない印を付ける。
    pub(super) fn take(&mut self, shot: &Shot) {
        copy_into(&mut self.image, shot.data);
        self.size = (shot.w, shot.h);
        self.learned.clone_from(&shot.visible);
        self.unknown = (shot.data.len() / 4) as u64 - area(&shot.visible);
        if self.unknown > 0 {
            for px in self.image.as_chunks_mut::<4>().0 {
                px[3] = UNKNOWN;
            }
            for part in &shot.visible {
                for px in rows_mut(&mut self.image, shot.w, part).flatten() {
                    px[3] = KNOWN;
                }
            }
        }
    }

    /// 基準とまったく同じ画像か。知らない画素が残っている間は、印があるので比べられず、偽になる。
    pub(super) fn is_same_as(&self, data: &[u8]) -> bool {
        self.unknown == 0 && self.image == data
    }

    /// まだ知らない画素が見えるようになっていたら、今の画素を覚える。
    ///
    /// 隠れていた所は、初めて見えたときが基準になる(変化とは数えない)。
    pub(super) fn learn(&mut self, shot: &Shot) {
        if self.unknown == 0 || self.learned == shot.visible {
            return;
        }
        self.learned.clone_from(&shot.visible);
        for part in &shot.visible {
            let seen = rows(shot.data, shot.w, part, 1);
            for (row, seen) in rows_mut(&mut self.image, shot.w, part).zip(seen) {
                for (px, now) in row.iter_mut().zip(seen) {
                    if px[3] == UNKNOWN {
                        *px = [now[0], now[1], now[2], KNOWN];
                        self.unknown -= 1;
                    }
                }
            }
        }
        if self.unknown == 0 {
            // 印はもう要らない。4バイト目を取り込んだ画像に合わせ、次からは完全に同じかどうかだけで済むようにする。
            let pairs = self.image.as_chunks_mut::<4>().0.iter_mut();
            for (px, now) in pairs.zip(shot.data.as_chunks::<4>().0) {
                px[3] = now[3];
            }
        }
    }

    /// `parts` だけを忘れる。次に見えたときの画素を、そこの新しい基準にする。
    pub(super) fn relearn(&mut self, parts: &[Rect]) {
        let parts = self.inside(parts);
        if self.is_empty() || parts.is_empty() {
            return;
        }
        self.mark_known();
        for part in &parts {
            for px in rows_mut(&mut self.image, self.size.0, part).flatten() {
                self.unknown += u64::from(px[3] == KNOWN);
                px[3] = UNKNOWN;
            }
        }
        self.learned.clear();
    }

    /// 前面かどうかで見た目が変わる所 `parts` を、今の見た目のものに替える。替えたら真を返す
    /// ([`super::Detector::match_look`])。
    pub(super) fn match_look(&mut self, parts: &[Rect], is_front: bool) -> bool {
        if self.is_empty() {
            // 次のコマが、今の見た目の基準になる。
            self.look_parts = parts.to_vec();
            self.is_front = is_front;
            return false;
        }
        if self.look_parts != parts {
            self.look_parts = parts.to_vec();
            self.other_look = None;
        }
        if self.is_front == is_front {
            return false;
        }
        self.is_front = is_front;
        self.swap_look();
        !self.look_parts.is_empty()
    }

    /// `look_parts` を、もう一方の見た目と入れ替える。まだ見ていなければ、知らない画素にする。
    fn swap_look(&mut self) {
        self.mark_known();
        let mut saved = Vec::new();
        let mut stored = self.other_look.take().into_iter().flatten();
        for part in self.inside(&self.look_parts) {
            for px in rows_mut(&mut self.image, self.size.0, &part).flatten() {
                saved.push(*px);
                let next = stored.next().unwrap_or([px[0], px[1], px[2], UNKNOWN]);
                self.unknown -= u64::from(px[3] == UNKNOWN);
                self.unknown += u64::from(next[3] == UNKNOWN);
                *px = next;
            }
        }
        self.other_look = Some(saved);
        self.learned.clear();
    }

    /// 4バイト目を、印として使えるようにする。
    fn mark_known(&mut self) {
        if self.unknown == 0 {
            for px in self.image.as_chunks_mut::<4>().0 {
                px[3] = KNOWN;
            }
        }
    }

    /// `parts` のうち、画像の中にある部分。
    fn inside(&self, parts: &[Rect]) -> Vec<Rect> {
        let (w, h) = self.size;
        let image = Rect::new(0, 0, w as i32, h as i32);
        parts.iter().filter_map(|r| r.intersect(&image)).collect()
    }
}

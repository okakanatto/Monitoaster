//! 「動きが止まったとき」で、ゆっくりした動きを積み重ねて見る。判定器([`super::Detector`])が使う。

#![forbid(unsafe_code)]

use super::pixels::{Shot, count_row, differs, rows, sampled};

/// Still で、変わった画素に付ける印。
///
/// 直前のコマとの差だけを見ると、ゆっくり伸びる進捗バーは動いて見えない。変わった画素の印をためると、遅い動きも
/// 積み重なって、しきい値に届く。点滅するカーソルのように同じ所が変わり続けるだけなら、印は増えない。
#[derive(Debug, Default)]
pub(super) struct Trail {
    /// 画素ごとの印(64画素ずつ)。
    marks: Vec<u64>,
    /// 印の数。
    pub(super) count: u64,
    /// 最後に「増えた」とみなしたときの、印の数。
    count_when_grown: u64,
    /// 最後に「増えた」とみなした時刻。
    grown_at: u64,
}

impl Trail {
    /// 印がこれだけ増えたら「増えた」とみなす(変化の量が 1.0 になる数に対する割合)。拡大率100%で3画素。高さが
    /// 3画素の細い進捗バーが、1列伸びた分にあたる。
    const GROWTH: f64 = 0.000_3;

    /// 印をすべて消す。
    pub(super) fn clear(&mut self) {
        self.marks.clear();
        self.count = 0;
        self.count_when_grown = 0;
    }

    /// 直前のコマ `before` と違う画素に、印を付ける。
    pub(super) fn add(&mut self, before: &[u8], shot: &Shot, tol: u8) {
        let Shot { data, w, step, .. } = *shot;
        self.marks.resize((data.len() / 4).div_ceil(64), 0);
        for part in &shot.counted {
            let (left, _) = sampled(part.x, part.right(), step);
            let (top, bottom) = sampled(part.y, part.bottom(), step);
            let pairs = rows(before, w, part, step).zip(rows(data, w, part, step));
            for (y, (a, b)) in (top..bottom).step_by(step).zip(pairs) {
                // たいていの行は変わらない。先にまとめて確かめるほうが速い。
                if count_row(a, b, step, tol) == 0 {
                    continue;
                }
                let start = y * w + left;
                for (i, (a, b)) in a.iter().zip(b).enumerate().step_by(step) {
                    let (mark, bit) = ((start + i) / 64, 1 << ((start + i) % 64));
                    if differs(*a, *b, tol) && self.marks[mark] & bit == 0 {
                        self.marks[mark] |= bit;
                        self.count += 1;
                    }
                }
            }
        }
    }

    /// 印が増えたかを答える。動きと言えるだけたまったら(`has_enough`)、次の動きのために消す。`full` は、変化の量が
    /// 1.0 になる標本の数。
    ///
    /// `expires_ms` は、まだ一度も動きを見ていないときの期限。その間増えなければ消して、ため直す(時計の数字など
    /// の小さな変化を、いつまでも積み重ねない)。動きを見たあとは `None` で、消さない。点滅するカーソルが残って
    /// いても、同じ所なら印は増えないので、止まったと分かる。
    pub(super) fn check_growth(
        &mut self,
        now: u64,
        has_enough: bool,
        full: f64,
        expires_ms: Option<u32>,
    ) -> bool {
        let least = (full * Self::GROWTH).round().max(1.0) as u64;
        let has_grown = has_enough || self.count >= self.count_when_grown + least;
        if has_grown {
            self.count_when_grown = self.count;
            self.grown_at = now;
        }
        // 時計が戻ったときは、どれだけたったか分からない。
        let age = now.checked_sub(self.grown_at);
        let has_expired =
            expires_ms.is_some_and(|limit| age.is_none_or(|age| age >= u64::from(limit)));
        if has_enough || has_expired {
            self.clear();
            self.grown_at = now;
        }
        has_grown
    }
}

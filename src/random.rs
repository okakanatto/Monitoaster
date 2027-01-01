//! 小さな乱数(splitmix64)。エフェクトのばらつきと抽選、効果音の雑音に使う。単体試験で、でたらめな入力を作るのにも使う。
//!
//! 依存するクレートを増やさないために自前で持つ。予測できるので、安全のための乱数には使わない。エフェクトの
//! あちこちから呼ぶので、展開して exe が大きくならないように `#[inline(never)]` を付けてある。

#![forbid(unsafe_code)]

/// 乱数。同じ種からは同じ並びが出る。
#[derive(Clone, Debug)]
pub(crate) struct Rng(u64);

impl Rng {
    /// 種から作る。0 や連番のような偏った種でもよい(出すたびに十分に混ざる)。
    pub(crate) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// 次の64ビット。
    #[inline(never)]
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = self.0;
        let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// 0以上1未満。
    #[inline(never)]
    pub(crate) fn unit(&mut self) -> f32 {
        // 上位24ビットは f32 で誤差なく表せる。
        (self.next() >> 40) as f32 / 16_777_216.0
    }

    /// -1以上1未満。
    pub(crate) fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }

    /// `range.0` 以上 `range.1` 未満。
    pub(crate) fn range(&mut self, range: (f32, f32)) -> f32 {
        range.0 + (range.1 - range.0) * self.unit()
    }

    /// 0以上 `n` 未満の整数。`n` が 0 なら 0。
    pub(crate) fn below(&mut self, n: usize) -> usize {
        // n は配列の長さなので、余りの偏りは無視できる。
        (self.next() % (n.max(1) as u64)) as usize
    }

    /// 1つ選ぶ。
    ///
    /// `items` は空にしない(呼ぶ側はどれも、中身の決まった配列を渡す)。
    pub(crate) fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// splitmix64 の既知の値(種 0)と同じ並びになる。
    #[test]
    fn matches_reference_sequence() {
        let mut r = Rng::new(0);
        assert_eq!(r.next(), 0xe220_a839_7b1d_cdaf);
        assert_eq!(r.next(), 0x6e78_9e6a_a1b9_65f4);
        assert_eq!(r.next(), 0x06c4_5d18_8009_454f);
    }

    /// どの種でも範囲を守る。
    #[test]
    fn stays_in_range() {
        for seed in [0, 1, u64::MAX] {
            let mut r = Rng::new(seed);
            for _ in 0..2000 {
                assert!((0.0..1.0).contains(&r.unit()));
                assert!((-1.0..1.0).contains(&r.signed()));
                assert!((3.0..5.0).contains(&r.range((3.0, 5.0))));
                assert!(r.below(7) < 7);
                assert_eq!(r.below(0), 0);
            }
        }
    }
}

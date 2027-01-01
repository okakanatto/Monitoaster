//! 確認1回分の結果。watch が作って event で送り、app を通って、メインウィンドウが映す。
//!
//! 監視ワーカーの外に画面の内容が出るのは、この型だけ。メモリの中だけで扱い、ファイルにもログにも出さない。
//! OS に依存しない。

#![forbid(unsafe_code)]

use std::fmt;

use crate::detect::Progress;
use crate::graph::Bar;
use crate::types::Rect;

/// 確認1回分の結果。
#[derive(Clone, PartialEq)]
pub struct Sample {
    /// 監視の番号。監視していないとき(絵だけ)は `None`。
    pub generation: Option<u64>,
    /// 変化の量(0.0〜1.0)。監視していないときは 0。判定しなかった回は、前の値。
    pub value: f64,
    /// 条件を満たした状態が続いた時間など。
    pub progress: Progress,
    /// 今のコマが条件を満たしているか。
    pub hit: bool,
    /// 範囲の絵(BGRX)。`None` なら前の絵のまま(取り込まなかったか、使えなかった回)。
    pub image: Option<Image>,
    /// 変化や色を数えた所を囲む矩形(絵の座標)。条件を満たしている間と、検知したコマだけ。
    pub marks: Vec<Rect>,
    /// 隠れている所(絵の座標)。
    pub hidden: Vec<Rect>,
    /// 直近1分のグラフの棒(古い順、最大 [`crate::graph::BARS`] 本)。監視していないときは空。
    pub graph: Vec<Bar>,
}

/// 取り込んだ絵。
#[derive(Clone, PartialEq)]
pub struct Image {
    /// 幅。大きな範囲では、間引いたあとの幅。
    pub width: i32,
    /// 高さ。大きな範囲では、間引いたあとの高さ。
    pub height: i32,
    /// 画素(BGRX、上から下)。
    pub pixels: Vec<u8>,
}

impl fmt::Debug for Sample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sample({:?}, {:.3})", self.generation, self.value)
    }
}

/// 画面の内容がログなどに漏れないよう、画素は文字にしない。
impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({}x{})", self.width, self.height)
    }
}

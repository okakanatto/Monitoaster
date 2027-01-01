//! 画面の部品の見た目。メインウィンドウとバナーが使う。
//!
//! 形は [`crate::draw`] で滑らかに塗り、文字は GDI で重ねる。部品の働き(押す、キーで選ぶ、
//! 読み上げる)は OS のコントロールのままで、ここは見た目だけを持つ。
//!
//! 幅、余白、濃さの数は、見た目で決めた。名前のない数は、その部品の中だけで使う。
//!
//! - [`theme`] 色、寸法、フォント
//! - [`glyph`] 小さな印の形
//! - [`controls`] ボタン、設定の行、スライダーなど、操作する部品
//! - [`tiles`] 条件とエフェクトの札
//! - [`panels`] 見出し、文、履歴など、読むだけの部品

#![forbid(unsafe_code)]

pub mod controls;
pub mod glyph;
pub mod panels;
pub mod theme;
pub mod tiles;

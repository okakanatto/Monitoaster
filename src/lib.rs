//! Monitoaster - 画面の範囲を監視し、変化などの条件を満たしたらエフェクト・音・バナーで通知する。
//!
//! # 流れ
//!
//! ```text
//! watch(別のスレッド)  範囲を取り込み、judge で監視を続けられるか、detect で条件を満たしたかを見る
//!   │  起きたこと(judge::Report)と、画面に映す絵(sample)
//!   ▼
//! event → hub          画面の操作や OS からの通知も、同じ列に並べて、1つずつ渡す
//!   │
//!   ▼
//! app                  session(状態機械)に渡し、返ってきた指示を、下のそれぞれに伝える
//!   ├─ ui              メインウィンドウ、範囲の選択、範囲の枠、バナー、タスクバーの右端のアイコン
//!   ├─ render          エフェクト(何をどう動かすかは effects)
//!   ├─ audio           音(合成は synth、利用者の WAV ファイルの検査は wavfile)
//!   └─ watch           監視の始まりと終わり、休みと続き
//! ```
//!
//! # どこから読むか
//!
//! | 知りたいこと | モジュール |
//! |---|---|
//! | 出来事ごとに、だれに何を伝えるか | app |
//! | 監視中、一時停止、通知したあと、の移り変わり | session |
//! | 条件を満たしたかの判定 | detect(画像)、health(監視先のウィンドウ)、2つをまとめる judge |
//! | 状態ごとの見出し、色、ボタン | face。文言はすべて text |
//! | 設定の項目、保存、壊れたファイルの扱い | config |
//! | Win32 の呼び出し | platform |
//!
//! `#[cfg(windows)]` のないモジュールは OS に依存せず、Linux 上でも単体テストできる。判断はなるべくここに置く。
//!
//! unsafe を書けるのは platform(Win32 と COM の安全なラッパー)だけ。クレート全体は Cargo.toml の
//! lints(`unsafe_code = "deny"`)で禁止し、platform 以外は各ファイルの先頭でも `forbid` する。ここ
//! (クレートの根)には `forbid` を置かない。置くと platform で許可できなくなるため。使わない決まりの API は
//! clippy.toml に並べてある。

#![cfg_attr(test, allow(clippy::disallowed_methods))] // 試験は、一時フォルダーにファイルを作る

/// 製品の版(Cargo.toml)。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod config;
pub mod detect;
pub mod draw;
pub mod effects;
pub mod face;
pub mod graph;
pub mod health;
pub mod history;
pub mod hotkey;
pub mod icon;
pub mod judge;
pub mod marks;
pub mod occlusion;
pub mod pick;
pub mod place;
mod random;
pub mod sample;
pub mod session;
pub mod synth;
pub mod text;
pub mod types;
pub mod wavfile;

#[cfg(windows)]
pub mod app;
#[cfg(windows)]
pub mod audio;
#[cfg(windows)]
pub mod event;
#[cfg(windows)]
pub mod hub;
#[cfg(windows)]
pub mod platform;
#[cfg(windows)]
pub mod render;
#[cfg(windows)]
pub mod ui;
#[cfg(windows)]
pub mod watch;

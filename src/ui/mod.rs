//! 画面: メインウィンドウ、範囲の選択、範囲の枠、バナー、タスクバーの右端のアイコン。
//!
//! どれも app が作り、見せるものを渡す。操作は [`crate::event::Event`] として app に送り、ここでは
//! 監視の状態を変えない。Win32 の呼び出しは platform を通す。
//! ボタンなどの働きは OS のコントロールに任せ、見た目だけを parts が描く。
//! 作業を止めないよう、モーダルダイアログは出さない。エラーは、メインウィンドウの見出しの下に
//! 2行までで伝える。

#![forbid(unsafe_code)]

mod banner;
mod frame;
mod main_window;
mod parts;
mod picker;
mod tray;

pub use banner::{Banner, BannerContent, Stay};
pub use frame::{FrameTone, RegionFrame};
pub use main_window::{MainWindow, Remarks, View};
pub use picker::RegionPicker;
pub use tray::{Tray, TrayView};

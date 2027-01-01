//! リンカー設定。依存を増やさないため、マニフェスト・アイコン・バージョン情報はクレートを使わず、リンカー引数で
//! 埋め込む。
//!
//! - asInvoker / uiAccess=false のマニフェストを埋め込む。
//! - /DEPENDENTLOADFLAG:0x800 で、静的インポートしたDLLの検索先を System32 に限定する。
//!   起動後に呼ぶ SetDefaultDllDirectories は、起動前に読み込まれるDLLには効かないため。
//! - assets/Monitoaster.res: アイコンとバージョン情報。tools/resgen で作る。
//!
//! MSVC のリンカー専用。Linux で Wine の試験用に作るとき(windows-gnu)は、tools/wine/build.sh が埋め込む。

#![allow(clippy::disallowed_macros)] // cargo への指示は、標準出力に書く決まり

use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/Monitoaster.exe.manifest");
    println!("cargo:rerun-if-changed=assets/Monitoaster.res");

    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let abi = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os != "windows" || abi != "msvc" {
        return;
    }
    let dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    for arg in [
        "/MANIFEST:EMBED".to_string(),
        format!("/MANIFESTINPUT:{dir}\\assets\\Monitoaster.exe.manifest"),
        "/MANIFESTUAC:NO".to_string(), // UAC の指定は自前のマニフェストに書く
        "/DEPENDENTLOADFLAG:0x800".to_string(), // LOAD_LIBRARY_SEARCH_SYSTEM32
        format!("{dir}\\assets\\Monitoaster.res"),
    ] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}

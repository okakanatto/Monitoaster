//! 通し試験の台本。製品の exe を起動して操作し、結果を確かめる。
//!
//!   e2e <Monitoaster.exe> <結果を置くフォルダー> [--no-composition] [台本の名前...]
//!
//! - 監視先の代わりのウィンドウを出し、設定ファイルを用意して、ショートカットキーとマウスで操作する。
//! - 結果は、メインウィンドウの文字、ウィンドウの一覧、画面の写しで確かめる。写しは BMP で残す。
//! - `--no-composition` は、エフェクトを出せない環境(Wine)用。エフェクトの表示に頼る確認を省く。
//! - 1つでも失敗したら終了コード 1。

// 台本が途中で落ちても残りを続けられるように、panic を受け止める。製品と同じ release のプロファイルでは、
// panic するとその場で終わってしまう。
#[cfg(panic = "abort")]
compile_error!("e2e は --release を付けずにビルドする");

mod app;
mod job;
mod scripts;
mod win;

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use app::Runner;
use scripts::SCRIPTS;

fn main() {
    win::init();
    let mut args = std::env::args().skip(1);
    let exe = PathBuf::from(args.next().expect("Monitoaster.exe の場所"));
    let out = PathBuf::from(args.next().expect("結果を置くフォルダー"));
    let rest: Vec<String> = args.collect();
    let composition = !rest.iter().any(|a| a == "--no-composition");
    let filters: Vec<&String> = rest.iter().filter(|a| !a.starts_with("--")).collect();
    fs::create_dir_all(&out).unwrap();
    let mut runner = Runner {
        exe,
        out,
        composition,
        checks: 0,
        failures: 0,
    };
    win::clear_desktop();
    for (name, script) in SCRIPTS {
        if !filters.is_empty() && !filters.iter().any(|f| f == name) {
            continue;
        }
        println!("== {name}");
        let start = Instant::now();
        // 1つの台本が途中で落ちても、残りは続ける。
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| script(&mut runner)));
        if let Err(panic) = run {
            let why = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("理由が分からない");
            runner.check(&format!("台本 {name} が最後まで進む"), false, why);
        }
        println!("   ({:.1} 秒)", start.elapsed().as_secs_f64());
    }
    let Runner {
        checks, failures, ..
    } = runner;
    println!(
        "まとめ: {checks} 件中 OK {} 件、NG {failures} 件",
        checks - failures
    );
    std::process::exit(i32::from(failures > 0));
}

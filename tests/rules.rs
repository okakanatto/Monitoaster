//! 安全のための決まり(SECURITY.md)のうち、コンパイラの lint(Cargo.toml、各ファイルの `forbid(unsafe_code)`)と
//! clippy の設定(clippy.toml)では見つけられないものを調べる。

#![forbid(unsafe_code)]
// cargo から、依存の一覧を聞く。
#![allow(clippy::disallowed_types)]

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// 直接の依存。増えるほど、脆弱性に備える手間と、信用しなければならない相手が増える。
const DEPENDENCIES: [&str; 3] = ["serde", "serde_json", "windows"];

/// lint を外してよいファイルと、そこに書いてよい行。ほかは、どの lint も外せない。`clippy::all` や `warnings` の
/// ように、まとめて外す名前もあるため。
const EXCEPTIONS: [(&str, &str); 5] = [
    // Windows の機能を呼ぶ
    ("src/platform/mod.rs", "#![allow(unsafe_code)]"),
    // 設定を保存する
    (
        "src/config/store/mod.rs",
        "#![allow(clippy::disallowed_methods)]",
    ),
    // 試験は、一時フォルダーにファイルを作る
    (
        "src/lib.rs",
        "#![cfg_attr(test, allow(clippy::disallowed_methods))]",
    ),
    // exe の名前を大文字で始める
    ("src/main.rs", "#![allow(non_snake_case)]"),
    // cargo への指示は、標準出力に書く決まり
    ("build.rs", "#![allow(clippy::disallowed_macros)]"),
];

/// windows クレートの、ファイルを扱う API のうち、使ってよいもの。書く API はいくつもあり、clippy.toml に並べ切れない。
const FILE_API: &str = "use windows::Win32::Storage::FileSystem::GetDriveTypeW;";

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).expect("読める")
}

/// `dir` 以下のファイルの、ルートからのパス(区切りは `/`)。
fn files_in(dir: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root().join(dir)).expect("フォルダーがある") {
        let entry = entry.expect("読める");
        let path = format!("{dir}/{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type().expect("種類が分かる");
        assert!(!kind.is_symlink(), "{path}: リンクの先は検査されない");
        if kind.is_dir() {
            found.extend(files_in(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// `text` の中の語 `word` の、前と後ろ。長い名前の一部は除く。
fn around<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let goes_on = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word)
        .map(|(at, _)| (&text[..at], &text[at + word.len()..]))
        .filter(move |(before, after)| !before.ends_with(goes_on) && !after.starts_with(goes_on))
}

/// lint を外すか弱める属性の語があるか。`.expect(…)` は除く。
///
/// 属性の形かどうかは見ない。何行にも分けて書いたり、マクロに渡して作ったりできるため。
fn silences(text: &str) -> bool {
    let levels = ["allow", "expect", "warn"];
    let mut found = levels.iter().flat_map(|level| around(text, level));
    found.any(|(before, _)| !before.ends_with('.'))
}

/// 属性 `#[path = …]` の中身があるか。変数やフィールドの `path` は除く。
fn points_to_a_file(text: &str) -> bool {
    around(text, "path").any(|(before, after)| {
        let is_variable = ["let ", "mut ", "."]
            .iter()
            .any(|word| before.ends_with(word));
        let value = after.trim_start().strip_prefix('=');
        // `path == …` と `path => …` は、値を入れていない。
        value.is_some_and(|value| !value.starts_with(['=', '>'])) && !is_variable
    })
}

/// DLL の関数を宣言するブロック(`extern "C" {` など)を始める行か。
fn declares_dll(text: &str) -> bool {
    text.split("extern ").skip(1).any(|rest| {
        let abi = rest.strip_prefix('"').and_then(|abi| abi.split_once('"'));
        let after = abi.map_or(rest, |(_, after)| after);
        after.trim_start().starts_with('{')
    })
}

/// ソースのファイル `path` の中身 `source` で、守られていない決まり。
fn broken_rules(path: &str, source: &str) -> Vec<String> {
    let in_platform = path.starts_with("src/platform/");
    let mut broken = Vec::new();
    // build.rs には、Cargo.toml の lint が効く。lib.rs に置くと、platform で許せなくなる。
    let needs_forbid = !in_platform && path != "src/lib.rs" && path != "build.rs";
    if needs_forbid && !source.lines().any(|line| line == "#![forbid(unsafe_code)]") {
        broken.push("#![forbid(unsafe_code)] がない".to_owned());
    }
    let code = source
        .lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with("//"));
    for (line, text) in code.enumerate() {
        let mut ng = |why: &str| broken.push(format!("{why}: {line}: {text}"));
        let attribute = text.split("//").next().unwrap_or_default().trim_end();
        if silences(text) && !EXCEPTIONS.contains(&(path, attribute)) {
            ng("lint を外している");
        }
        // 呼ぶ API は、clippy が見られる windows クレートのものだけにする。
        if text.contains("link!") || text.contains("#[link") || declares_dll(text) {
            ng("DLL の関数を自分で宣言している");
        }
        if text.contains("FileSystem") && text != FILE_API {
            ng("ファイルを扱う API を使っている");
        }
        if around(text, "include").next().is_some() || points_to_a_file(text) {
            ng("src/ の外のファイルを取り込んでいる");
        }
    }
    broken
}

#[test]
fn sources_follow_the_rules() {
    let mut files = files_in("src");
    files.push("build.rs".to_owned());
    assert!(files.len() > 50);
    for path in files {
        assert!(path.ends_with(".rs"), "{path}: src/ に置くのは .rs だけ");
        let broken = broken_rules(&path, &read(&path));
        assert!(broken.is_empty(), "{path}: {broken:#?}");
    }
}

/// 決まりを破ったソースを、見つけられる。
#[test]
fn violations_are_found() {
    let forbid = "#![forbid(unsafe_code)]\n";
    let finds = |path: &str, line: &str| !broken_rules(path, &format!("{forbid}{line}")).is_empty();
    assert_eq!(
        broken_rules("src/app.rs", ""),
        ["#![forbid(unsafe_code)] がない"]
    );
    for line in [
        "#![allow(unsafe_code)]",
        "    #[expect(clippy::disallowed_methods)]",
        "#[allow(clippy::all)]",
        "#![cfg_attr(test, allow(warnings))]",
        "#[allow(",
        // 何行にも分けた形の、途中の行。
        "    allow(",
        "    expect(clippy::disallowed_methods, reason = \"\"),",
        "silence!(allow(clippy::all));",
        "windows_link::link!(\"user32.dll\" \"system\" fn SendInput());",
        "#[path = \"../x.rs\"]",
        "#[cfg_attr(all(), path = \"../x.rs\")]",
        "    path = \"../x.rs\"",
        "#[path=$file]",
        "include!(\"../x.rs\");",
        "call!(include, \"../x.rs\");",
        "unsafe extern \"system\" {",
        "unsafe extern \"fastcall\" { fn DeleteFileW(); }",
        "unsafe extern {",
        "use windows::Win32::Storage::FileSystem::CreateFile2;",
        "use windows::Win32::Storage::FileSystem;",
    ] {
        assert!(finds("src/app.rs", line), "{line}");
    }
    assert!(finds(
        "src/config/store/mod.rs",
        "#![allow(clippy::disallowed_types)]"
    ));
    assert!(!finds(
        "src/config/store/mod.rs",
        "#![allow(clippy::disallowed_methods)]"
    ));
    assert!(finds(
        "src/lib.rs",
        "#![allow(clippy::disallowed_methods)] // 試験のときだけではない"
    ));
    assert!(!finds("src/platform/mod.rs", "#![allow(unsafe_code)]"));
    assert!(!finds("src/platform/system.rs", FILE_API));
    assert!(!finds(
        "src/platform/window/mod.rs",
        "unsafe extern \"system\" fn window_proc() {"
    ));
    for line in [
        "    // include!(\"../x.rs\") は使わない",
        "let text = include_str!(\"x.txt\").lines().next().expect(\"ある\");",
        "let mut path = allowed.expect_path(warnings);",
        "self.path = other;",
        "if path == other {",
        "path => load(path),",
    ] {
        assert!(!finds("src/app.rs", line), "{line}");
    }
}

/// cargo を動かした答え。
fn cargo(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO"))
        .args(args)
        .arg("--locked")
        .current_dir(root())
        .output()
        .expect("cargo を動かせる");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).expect("UTF-8")
}

#[test]
fn dependencies_are_the_three() {
    let answer = cargo(&["metadata", "--no-deps", "--format-version", "1"]);
    let metadata: Value = serde_json::from_str(&answer).expect("JSON が返る");
    let package = metadata["packages"]
        .as_array()
        .and_then(|packages| packages.iter().find(|p| p["name"] == "monitoaster"))
        .expect("製品のパッケージがある");
    let mut names = Vec::new();
    for dependency in package["dependencies"].as_array().expect("一覧がある") {
        assert!(
            dependency["kind"].is_null(),
            "build や dev の依存は足さない: {dependency}"
        );
        assert!(
            dependency["rename"].is_null(),
            "別の名前で取り込まない: {dependency}"
        );
        names.push(dependency["name"].as_str().expect("名前がある"));
    }
    names.sort_unstable();
    assert_eq!(names, DEPENDENCIES);

    // 差し替えた依存や git の依存には、crates.io の印が付かない。
    let lock = read("Cargo.lock");
    let count = |text: &str| lock.lines().filter(|line| *line == text).count();
    let from_crates_io = "source = \"registry+https://github.com/rust-lang/crates.io-index\"";
    let own = 3; // 製品、e2e、resgen
    assert_eq!(count("[[package]]"), count(from_crates_io) + own);
}

/// exe に入るクレートは、どれも「ライセンス」の画面(assets/licenses.txt)に載せる。
#[test]
fn licenses_cover_the_dependencies() {
    let licenses = read("assets/licenses.txt");
    let listed: Vec<&str> = licenses.split(['、', '\n']).map(str::trim).collect();
    let target = "x86_64-pc-windows-msvc";
    let tree = cargo(&[
        "tree",
        "--target",
        target,
        "-e",
        "normal,no-proc-macro",
        "--prefix",
        "none",
    ]);
    for name in tree.lines().filter_map(|line| line.split(' ').next()) {
        assert!(
            name == "monitoaster" || listed.contains(&name),
            "{name} がない"
        );
    }
}

/// 通信の feature を有効にしない。計算があふれたら、続けずに終わる。異常のときは、すべてのスレッドが終わる。
#[test]
fn manifest_keeps_the_defenses() {
    let manifest = read("Cargo.toml");
    for network in [
        "Networking",
        "NetworkManagement",
        "Win32_Web",
        "Urlmon",
        "WinHttp",
        "WinInet",
    ] {
        assert!(!manifest.contains(network), "{network}");
    }
    let (_, release) = manifest
        .split_once("[profile.release]")
        .expect("リリースの設定がある");
    for setting in ["overflow-checks = true", "panic = \"abort\""] {
        assert!(release.lines().any(|line| line == setting), "{setting}");
    }
    let (_, lints) = manifest.split_once("[lints").expect("lint の設定がある");
    assert!(lints.starts_with(".rust]\nunsafe_code = \"deny\"\n\n"));
    assert!(!lints.contains("[lints"), "ほかの lint の強さを変えない");
}

//! config/store の単体試験。一時フォルダーの中で、実際に読み書きする。

#![forbid(unsafe_code)]

use super::*;
use crate::config::tests::{EXAMPLE, all_changed, example};

/// テスト用のフォルダー。テストが失敗しても消す。
struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let id = std::process::id();
        let dir = std::env::temp_dir().join(format!("monitoaster-config-{id}-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// 設定ファイルが `text` のフォルダー。
    fn with_file(name: &str, text: &str) -> Self {
        let dir = Self::new(name);
        fs::write(dir.file(), text).unwrap();
        dir
    }

    fn file(&self) -> PathBuf {
        self.0.join("monitoaster.json")
    }

    fn read(&self) -> String {
        fs::read_to_string(self.file()).unwrap()
    }

    /// フォルダーの中のファイル名(名前順)。
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// ファイルがなければ既定値で始まり、問題とはみなさない。保存すると、設定ファイルだけができる。
#[test]
fn missing_file_is_not_a_problem() {
    let dir = TestDir::new("missing");
    let (mut store, settings, problem) = Store::open(&dir.0);
    assert_eq!((&settings, problem), (&Settings::default(), None));
    assert_eq!(store.path(), dir.file());
    assert!(dir.names().is_empty());

    assert_eq!(store.save(&settings), Ok(()));
    assert_eq!(dir.names(), ["monitoaster.json"]);
    assert_eq!(dir.read(), serialize(&settings));
}

/// 保存した設定は、次の起動で読める。一時ファイルは残らない。
#[test]
fn saved_settings_are_loaded_next_time() {
    let dir = TestDir::with_file("reload", EXAMPLE);
    let (mut store, settings, problem) = Store::open(&dir.0);
    assert_eq!((settings, problem), (example(), None));
    assert_eq!(store.save(&all_changed()), Ok(()));
    assert_eq!(dir.names(), ["monitoaster.json"]);

    let (_, settings, problem) = Store::open(&dir.0);
    assert_eq!((settings, problem), (all_changed(), None));
}

/// 中身が変わっていなければ書かない。手で整えたファイルも書き直さない。
#[test]
fn unchanged_settings_are_not_written() {
    let dir = TestDir::with_file("unchanged", EXAMPLE);
    let (mut store, settings, _) = Store::open(&dir.0);
    assert_eq!(store.save(&settings), Ok(()));
    assert_eq!(dir.read(), EXAMPLE);

    // 一度書いたあとは、書いた中身と比べる。
    assert_eq!(store.save(&all_changed()), Ok(()));
    fs::write(dir.file(), "目印").unwrap();
    assert_eq!(store.save(&all_changed()), Ok(()));
    assert_eq!(dir.read(), "目印");
    assert_eq!(store.save(&settings), Ok(()));
    assert_eq!(dir.read(), serialize(&settings));
}

/// 壊れたファイルは、利用者が設定を変えるまで消さない。
#[test]
fn broken_file_survives_until_a_change() {
    let dir = TestDir::with_file("broken", "{ 書きかけ");
    let (mut store, mut settings, problem) = Store::open(&dir.0);
    assert_eq!(settings, Settings::default());
    assert_eq!(problem, Some(LoadProblem::Broken));

    assert_eq!(store.save(&settings), Ok(()));
    assert_eq!(dir.read(), "{ 書きかけ");

    settings.effects.reduce_flash = true;
    assert_eq!(store.save(&settings), Ok(()));
    assert_eq!(dir.read(), serialize(&settings));
    // 書いたあとなら、既定値に戻す変更も書く。
    assert_eq!(store.save(&Settings::default()), Ok(()));
    assert_eq!(dir.read(), serialize(&Settings::default()));
}

/// 64KB を超えるファイルは、正しい JSON でも使わない。
#[test]
fn oversized_file_is_broken() {
    let text = format!("{EXAMPLE}{}", " ".repeat(200_000));
    let dir = TestDir::with_file("oversized", &text);
    let (_, settings, problem) = Store::open(&dir.0);
    assert_eq!(settings, Settings::default());
    assert_eq!(problem, Some(LoadProblem::Broken));
}

/// 知らない `version` のファイルは、設定を変えても上書きしない。
#[test]
fn unknown_version_is_never_overwritten() {
    let text = r#"{"version": 2, "future": true}"#;
    let dir = TestDir::with_file("version", text);
    let (mut store, settings, problem) = Store::open(&dir.0);
    assert_eq!(settings, Settings::default());
    assert_eq!(problem, Some(LoadProblem::UnknownVersion));
    assert_eq!(store.save(&settings), Err(SaveError::UnknownVersion));
    assert_eq!(store.save(&all_changed()), Err(SaveError::UnknownVersion));
    assert_eq!(dir.read(), text);
    assert_eq!(dir.names(), ["monitoaster.json"]);
}

/// 開けないだけのファイル(ほかのプログラムが使っているなど)は、中身が無事かもしれないので、
/// あとで開けるようになっても上書きしない。
#[test]
fn unreadable_file_is_never_overwritten() {
    let dir = TestDir::new("unreadable");
    // 開けない代わりに、同じ名前のフォルダーを置く。
    fs::create_dir(dir.file()).unwrap();
    let (mut store, settings, problem) = Store::open(&dir.0);
    assert_eq!(settings, Settings::default());
    assert_eq!(problem, Some(LoadProblem::Unreadable));
    fs::remove_dir(dir.file()).unwrap();
    fs::write(dir.file(), EXAMPLE).unwrap();
    assert_eq!(store.check_writable(), Err(SaveError::Unreadable));
    assert_eq!(store.save(&all_changed()), Err(SaveError::Unreadable));
    assert_eq!(dir.read(), EXAMPLE);
}

/// 書いている途中で失敗しても、一時ファイルを残さない。
#[test]
fn failed_save_leaves_no_temporary_file() {
    let dir = TestDir::new("directory");
    let (mut store, _, problem) = Store::open(&dir.0);
    assert_eq!(problem, None);
    // 置き換える先を、中身のあるフォルダーにして失敗させる。
    fs::create_dir(dir.file()).unwrap();
    fs::write(dir.file().join("inside"), "").unwrap();
    assert_eq!(store.save(&all_changed()), Err(SaveError::NotWritable));
    assert_eq!(dir.names(), ["monitoaster.json"]);
}

/// 置き換えを一瞬だけ邪魔されても、保存できる。
#[test]
fn replacing_survives_a_short_obstruction() {
    let dir = TestDir::new("obstructed");
    let temp = dir.0.join(TEMP_FILE_NAME);
    fs::write(&temp, "new").unwrap();
    // 中身のあるフォルダーは、ファイルで置き換えられない。3回目に待つ間に片付ける。
    fs::create_dir(dir.file()).unwrap();
    fs::write(dir.file().join("inside"), "").unwrap();
    let mut waits = 0;
    let result = rename_patiently(&temp, &dir.file(), || {
        waits += 1;
        if waits == 3 {
            fs::remove_dir_all(dir.file()).unwrap();
        }
    });
    assert!(result.is_ok());
    assert_eq!(waits, 3);
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), "new");
    assert_eq!(dir.names(), ["monitoaster.json"]);
}

/// 保存できるかを確かめても、何も残さず、何も変えない。
#[test]
fn writability_is_checked_without_leaving_anything() {
    let dir = TestDir::new("writable");
    let inner = dir.0.join("inner");
    let (store, ..) = Store::open(&inner);
    assert_eq!(store.check_writable(), Err(SaveError::NotWritable));
    fs::create_dir(&inner).unwrap();
    assert_eq!(store.check_writable(), Ok(()));
    assert_eq!(fs::read_dir(&inner).unwrap().count(), 0);

    // 知らない version のファイルは、書けても書かない。
    let file = inner.join(FILE_NAME);
    fs::write(&file, r#"{"version": 99}"#).unwrap();
    let (store, ..) = Store::open(&inner);
    assert_eq!(store.check_writable(), Err(SaveError::UnknownVersion));
    assert_eq!(fs::read_to_string(&file).unwrap(), r#"{"version": 99}"#);
    assert_eq!(
        Store::nowhere().check_writable(),
        Err(SaveError::NotWritable)
    );
}

/// 書けなくても動作は続けられ、書けるようになれば同じ中身でも書く。
#[test]
fn save_can_be_retried_after_a_failure() {
    let dir = TestDir::new("retry");
    let inner = dir.0.join("inner");
    let (mut store, settings, problem) = Store::open(&inner);
    assert_eq!(problem, None);
    assert_eq!(store.save(&settings), Err(SaveError::NotWritable));
    fs::create_dir(&inner).unwrap();
    assert_eq!(store.save(&settings), Ok(()));
    assert!(inner.join(FILE_NAME).is_file());
}

/// 前回の一時ファイルが残っていても保存でき、残骸は消える。
#[test]
fn stale_temporary_file_is_replaced() {
    let dir = TestDir::with_file("stale", EXAMPLE);
    let stale = "x".repeat(100_000);
    fs::write(dir.0.join(TEMP_FILE_NAME), stale).unwrap();
    let (mut store, _, _) = Store::open(&dir.0);
    assert_eq!(store.save(&all_changed()), Ok(()));
    assert_eq!(dir.names(), ["monitoaster.json"]);
    assert_eq!(dir.read(), serialize(&all_changed()));
}

/// 一時ファイルの名前のリンクが置かれていても、リンクの先には書かない。
#[cfg(unix)]
#[test]
fn planted_link_is_not_followed() {
    let dir = TestDir::new("link");
    let victim = dir.0.join("victim");
    fs::write(&victim, "元のまま").unwrap();
    std::os::unix::fs::symlink(&victim, dir.0.join(TEMP_FILE_NAME)).unwrap();
    let (mut store, _, _) = Store::open(&dir.0);
    assert_eq!(store.save(&all_changed()), Ok(()));
    assert_eq!(fs::read_to_string(&victim).unwrap(), "元のまま");
    assert!(dir.file().symlink_metadata().unwrap().is_file());
    assert_eq!(dir.names(), ["monitoaster.json", "victim"]);
}

/// 場所が分からないときは、カレントフォルダーなどに書かずに失敗する。
#[test]
fn store_without_a_place_never_writes() {
    let mut store = Store::nowhere();
    assert_eq!(store.save(&all_changed()), Err(SaveError::NotWritable));
    assert!(!Path::new(TEMP_FILE_NAME).exists());
    assert!(!Path::new(FILE_NAME).exists());
}

/// exe と同じフォルダーの設定ファイルを使う。
#[test]
fn beside_exe_uses_the_folder_of_the_exe() {
    let (store, _, _) = Store::open_beside_exe();
    let exe = std::env::current_exe().unwrap();
    assert_eq!(store.path(), exe.with_file_name("monitoaster.json"));
}

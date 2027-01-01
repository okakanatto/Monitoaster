//! 設定ファイルの読み込みと保存([`Store`])。
//!
//! ファイルに書くのは、アプリ全体でこのファイルだけ。書き込み先は、exe と同じフォルダーの設定ファイル1つと、
//! 一時ファイル1つだけで、画面の内容に由来するデータは書かない。一時ファイルは、保存の途中と、保存できるかを
//! 確かめる間だけ作る。

#![forbid(unsafe_code)]
#![allow(clippy::disallowed_methods)] // ここだけは、ファイルに書く

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::Settings;
use super::format::{LoadProblem, MAX_FILE_BYTES, parse, serialize};

/// 設定ファイルの名前。exe と同じフォルダーに置く。
const FILE_NAME: &str = "monitoaster.json";

/// 一時ファイルの名前。同じフォルダーに作る。
const TEMP_FILE_NAME: &str = "monitoaster.json.tmp";

/// 設定ファイルを開けないときに、読み直す回数と間隔。バックアップなどが一瞬だけ使っていることがある。
const OPEN_RETRIES: u32 = 4;
const OPEN_RETRY_INTERVAL: Duration = Duration::from_millis(50);

/// 設定ファイルを置き換えられないときに、やり直す回数と間隔。画面が止まって見えない長さに収める。
const REPLACE_RETRIES: u32 = 5;
const REPLACE_RETRY_INTERVAL: Duration = Duration::from_millis(20);

/// 設定ファイル。場所と、最後に読み書きした中身を覚えておく。
#[derive(Debug)]
pub struct Store {
    /// 空なら、場所が分からない(保存できない)。
    path: PathBuf,
    /// 最後に読んだか書いた中身([`serialize`] の形)。同じなら書かない。ファイルがなければ `None`。
    ///
    /// ファイルの文字列そのものではなく、読んだ結果を書き直した形で持つ。手で整えたファイルや、
    /// 一部が壊れたファイルを、設定を変えていないのに書き直さないため。
    saved: Option<String>,
    /// 上書きしてはいけないときの、その理由(知らない version のファイル、開けなかったファイル)。
    refusal: Option<SaveError>,
}

impl Store {
    /// `dir` の設定ファイルを読む。ファイルがなければ既定値(問題なし)。
    ///
    /// 読み込みは [`MAX_FILE_BYTES`]+1 バイトで打ち切る。
    pub fn open(dir: &Path) -> (Self, Settings, Option<LoadProblem>) {
        let path = dir.join(FILE_NAME);
        let (loaded, missing) = match read_patiently(&path) {
            Ok(text) => (parse(&text), false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (Ok(Settings::default()), true),
            Err(_) => (Err(LoadProblem::Unreadable), false),
        };
        let problem = loaded.as_ref().err().copied();
        let settings = loaded.unwrap_or_default();
        let store = Self {
            path,
            // 読めなかったファイルも、既定値を読んだものとして扱う。利用者が何も変えずに終了した
            // とき、直せるかもしれないファイルを既定値で上書きしないため。
            saved: (!missing).then(|| serialize(&settings)),
            refusal: match problem {
                Some(LoadProblem::UnknownVersion) => Some(SaveError::UnknownVersion),
                Some(LoadProblem::Unreadable) => Some(SaveError::Unreadable),
                Some(LoadProblem::Broken) | None => None,
            },
        };
        (store, settings, problem)
    }

    /// exe のあるフォルダーの設定ファイルを読む。場所が分からなければ、保存しない Store になる。
    pub fn open_beside_exe() -> (Self, Settings, Option<LoadProblem>) {
        let exe = std::env::current_exe().ok();
        match exe.as_deref().and_then(Path::parent) {
            Some(dir) => Self::open(dir),
            None => (Self::nowhere(), Settings::default(), None),
        }
    }

    /// 場所の分からない Store。保存は必ず失敗する。
    fn nowhere() -> Self {
        Self {
            path: PathBuf::new(),
            saved: None,
            refusal: None,
        }
    }

    /// 設定ファイルの場所。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 保存できるかを、設定ファイルを変えずに確かめる。一時ファイルを作って、すぐ消す。
    ///
    /// 起動したときに呼ぶ。設定を変えるまで分からないと、保存できないまま使い始めてしまう。
    pub fn check_writable(&self) -> Result<(), SaveError> {
        if let Some(refusal) = self.refusal {
            return Err(refusal);
        }
        if self.path.as_os_str().is_empty() {
            return Err(SaveError::NotWritable);
        }
        if self.is_locked() {
            return Err(SaveError::ReadOnly);
        }
        let temp = self.path.with_file_name(TEMP_FILE_NAME);
        create_temp(&temp, b"")
            .and_then(|()| fs::remove_file(&temp))
            .map_err(|_| SaveError::NotWritable)
    }

    /// 保存する。中身が前と同じなら何もしない。一時ファイルに書いてから置き換える。
    ///
    /// 上書きしてはいけないファイルがあるときは、書かずに `Err` を返す。失敗しても、アプリは動き続ける。
    pub fn save(&mut self, settings: &Settings) -> Result<(), SaveError> {
        if let Some(refusal) = self.refusal {
            return Err(refusal);
        }
        // 空のまま進むと、カレントフォルダーに書いてしまう。
        if self.path.as_os_str().is_empty() {
            return Err(SaveError::NotWritable);
        }
        let text = serialize(settings);
        if self.saved.as_ref() == Some(&text) {
            return Ok(());
        }
        let temp = self.path.with_file_name(TEMP_FILE_NAME);
        if replace_file(&self.path, &temp, text.as_bytes()).is_err() {
            // 残骸を残さない。消せなくても、次の保存で消してから作り直す。
            let _ = fs::remove_file(&temp);
            return Err(if self.is_locked() {
                SaveError::ReadOnly
            } else {
                SaveError::NotWritable
            });
        }
        self.saved = Some(text);
        Ok(())
    }

    /// 設定ファイルが読み取り専用で、置き換えられないか。Windows のほかでは、読み取り専用でも置き換えられる。
    fn is_locked(&self) -> bool {
        let file = fs::metadata(&self.path);
        cfg!(windows) && file.is_ok_and(|file| file.permissions().readonly())
    }
}

/// 設定ファイルを読む。開けなければ、少し待って読み直す。
fn read_patiently(path: &Path) -> io::Result<Vec<u8>> {
    let mut result = read_limited(path);
    for _ in 0..OPEN_RETRIES {
        if !matches!(&result, Err(e) if e.kind() != io::ErrorKind::NotFound) {
            break;
        }
        std::thread::sleep(OPEN_RETRY_INTERVAL);
        result = read_limited(path);
    }
    result
}

/// ファイルを読む。[`MAX_FILE_BYTES`]+1 バイトで打ち切る(超えたかどうかは [`parse`] が見る)。
fn read_limited(path: &Path) -> io::Result<Vec<u8>> {
    let mut text = Vec::new();
    File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut text)?;
    Ok(text)
}

/// `temp` に書き終えてから `path` と置き換える。途中で落ちても、`path` は前の中身のまま残る。
fn replace_file(path: &Path, temp: &Path, text: &[u8]) -> io::Result<()> {
    create_temp(temp, text)?;
    rename_patiently(temp, path, || std::thread::sleep(REPLACE_RETRY_INTERVAL))
}

/// 名前を変えて置き換える。ウイルス対策ソフトや同期ソフトが一瞬だけ開いていると失敗するので、`wait` で
/// 少し待ってやり直す。
fn rename_patiently(from: &Path, to: &Path, mut wait: impl FnMut()) -> io::Result<()> {
    for _ in 0..REPLACE_RETRIES {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        wait();
    }
    fs::rename(from, to)
}

/// 一時ファイルを作り、書き終えて閉じる。
fn create_temp(temp: &Path, text: &[u8]) -> io::Result<()> {
    // 前回の残骸があれば消し、必ず新しく作る。同じ名前のリンクが置かれていても、その先には書かない。
    match fs::remove_file(temp) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = File::create_new(temp)?;
    file.write_all(text)?;
    file.flush()?;
    // Windows では、開いたままのファイルの名前を変えられないことがある。戻るときに閉じる。
    file.sync_all()
}

/// 保存できなかった理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// フォルダーに書き込めない。
    NotWritable,
    /// 設定ファイルが読み取り専用。
    ReadOnly,
    /// 起動したときに開けなかったファイルを守るため、書かない。
    Unreadable,
    /// 知らない version のファイルを守るため、書かない。
    UnknownVersion,
}

#[cfg(test)]
mod tests;

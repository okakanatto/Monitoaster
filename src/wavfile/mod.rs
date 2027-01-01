//! 利用者が選んだ WAV ファイルの検査と読み込み。audio が鳴らす前に使う。
//!
//! 設定ファイルは改ざんされうるので、パスを信頼しない。UNC パスを開くとファイルサーバーへ接続し、
//! 認証情報を送ってしまうため、開く前にパスの形を確かめる。中身は、OS に渡しても範囲の外を読まれない
//! 形か([`is_playable`])だけを確かめ、音としては解析しない。
//!
//! パスの形は Windows の規則で、文字列として調べる。`std::path` は動かしている OS の規則で区切るので、
//! 使うと Linux 上の単体テストが実機と違うものを確かめることになる。ドライブの種類は呼び出し側に聞く。

#![forbid(unsafe_code)]

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::config::MAX_PATH_CHARS;

/// WAV ファイルの大きさの上限(バイト)。
pub const MAX_WAV_BYTES: u64 = 5 * 1024 * 1024;

/// WAV ファイルを使えない理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavError {
    /// 空欄。
    Empty,
    /// ドライブ文字で始まる絶対パスでない。
    NotLocalPath,
    /// ネットワーク上の場所(UNC パス、ネットワークドライブ)。
    Network,
    /// 途中にリンクがある。
    Link,
    /// 拡張子が wav でない。または WAV 形式でない。
    NotWav,
    /// 見つからない、読めない。
    NotFound,
    /// 5MB を超えている。
    TooLarge,
    /// WAV の形はしているが、Windows が再生できない。
    Unplayable,
}

/// 入力されたパスの前後の空白と引用符を取り除く(エクスプローラーの「パスのコピー」向け)。
pub fn clean_input(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '"')
}

/// パスの形だけを確かめる。ファイルには触れない。
///
/// `is_remote_drive` はドライブ文字(大文字の英字)がネットワークドライブかを答える。
///
/// 返すパスは [`clean_input`] の結果そのままで、区切り文字などは直さない。長すぎるパスは
/// [`WavError::NotFound`]、ドライブ文字で始まっても使えない形(`..`、末尾が空白かピリオドの段、
/// 代替データストリーム、デバイス名、制御文字)は [`WavError::NotLocalPath`] にする。
pub fn check_path(text: &str, is_remote_drive: impl Fn(char) -> bool) -> Result<PathBuf, WavError> {
    let text = clean_input(text);
    if text.is_empty() {
        return Err(WavError::Empty);
    }

    // 区切り2つで始まるのは UNC パス(\\server\share)か、デバイスパス(\\?\ と \\.\)。
    // Windows は / も区切りとして扱うので、混ざった形(\/server)も同じ。
    if let Some(rest) = strip_separator(text).and_then(strip_separator) {
        return Err(match rest.split(is_separator).next() {
            Some("?" | ".") => WavError::NotLocalPath,
            _ => WavError::Network,
        });
    }

    let mut chars = text.chars();
    let drive = chars.next().filter(char::is_ascii_alphabetic);
    let (Some(drive), Some(':')) = (drive, chars.next()) else {
        return Err(WavError::NotLocalPath);
    };
    // 区切りのない C:foo は、そのドライブの作業フォルダーからの相対パスになる。
    let Some(rest) = strip_separator(chars.as_str()) else {
        return Err(WavError::NotLocalPath);
    };
    if is_remote_drive(drive.to_ascii_uppercase()) {
        return Err(WavError::Network);
    }
    if text.chars().count() > MAX_PATH_CHARS {
        return Err(WavError::NotFound);
    }

    // ドライブ文字のほかのコロンは、代替データストリーム(a.txt:b.wav)を指す。
    if rest.contains(|c: char| c == ':' || c.is_control())
        || rest.split(is_separator).any(is_unsafe_element)
    {
        return Err(WavError::NotLocalPath);
    }

    let name = rest.rsplit(is_separator).next().unwrap_or_default();
    match name.rsplit_once('.') {
        Some((_, ext)) if ext.eq_ignore_ascii_case("wav") => Ok(PathBuf::from(text)),
        _ => Err(WavError::NotWav),
    }
}

/// [`check_path`] を通ったファイルを読む。[`MAX_WAV_BYTES`]+1 バイトで打ち切る。
///
/// 途中のリンクは、パスの形では分からない行き先(ファイルサーバーなど)に通じうるので、開く前に
/// 上の段から順に調べる。確かめられない段があれば、開かずに [`WavError::NotFound`] にする。
pub fn load(path: &Path) -> Result<Vec<u8>, WavError> {
    let mut steps: Vec<&Path> = path.ancestors().collect();
    steps.reverse();
    let mut is_file = false;
    // 相対パスでは最上段が空になる。
    for step in steps.into_iter().filter(|s| !s.as_os_str().is_empty()) {
        // symlink_metadata はリンクをたどらない。Windows では is_symlink がジャンクションにも真になる。
        let kind = fs::symlink_metadata(step)
            .map_err(|_| WavError::NotFound)?
            .file_type();
        if kind.is_symlink() {
            return Err(WavError::Link);
        }
        is_file = kind.is_file();
    }
    // フォルダーやデバイスは開かない。
    if !is_file {
        return Err(WavError::NotFound);
    }
    read_wav(File::open(path).map_err(|_| WavError::NotFound)?)
}

/// 読み手から上限付きで読み、WAV として再生 API に渡せるかを確かめる。
///
/// 大きさを調べてから読む方式にはしない。調べたあとに増えることがあるため。
fn read_wav(reader: impl Read) -> Result<Vec<u8>, WavError> {
    let mut data = Vec::new();
    reader
        .take(MAX_WAV_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|_| WavError::NotFound)?;
    if data.len() as u64 > MAX_WAV_BYTES {
        return Err(WavError::TooLarge);
    }
    if is_playable(&data) {
        Ok(data)
    } else {
        Err(WavError::NotWav)
    }
}

/// 再生の API(PlaySound)に渡してよい形か。
///
/// メモリの中の音を再生するとき、PlaySound はデータの長さを受け取らず、中に書いてある大きさを頼りに読む。途中で
/// 切れたファイルや細工されたファイルを渡すと、範囲の外を読んで、アプリごと落ちる。そこで、全体(RIFF)とその中の
/// チャンクがどれも実際の長さに収まっていて、音の形式(`fmt `)の後に波形(`data`)があることを確かめる。波形より
/// 後ろは読まれないので、見ない。
pub fn is_playable(data: &[u8]) -> bool {
    let Some((b"RIFF", body, _)) = split_chunk(data) else {
        return false;
    };
    let Some(mut rest) = body.strip_prefix(b"WAVE") else {
        return false;
    };
    let mut has_format = false;
    while let Some((id, body, after)) = split_chunk(rest) {
        match id {
            b"fmt " if is_whole_format(body) => has_format = true,
            b"fmt " => return false,
            b"data" => return has_format,
            _ => {}
        }
        rest = after;
    }
    false
}

/// 先頭のチャンクを、名前、中身、その後ろに分ける。書いてある大きさが `data` に収まらなければ `None`。
fn split_chunk(data: &[u8]) -> Option<(&[u8; 4], &[u8], &[u8])> {
    let (id, rest) = data.split_first_chunk()?;
    let (size, rest) = rest.split_first_chunk()?;
    let size = usize::try_from(u32::from_le_bytes(*size)).ok()?;
    let (body, after) = rest.split_at_checked(size)?;
    // 大きさが奇数なら、次のチャンクとの間に、詰め物が1バイトある。
    let after = after.get(size % 2..).unwrap_or_default();
    Some((id, body, after))
}

/// `fmt ` チャンクの中身がそろっているか。
fn is_whole_format(body: &[u8]) -> bool {
    /// 圧縮していない音(PCM)を表す番号。
    const PCM: [u8; 2] = [1, 0];
    /// どの形式にもある部分の長さ。
    const COMMON: usize = 16;
    match body.split_at_checked(COMMON) {
        // PCM のほかは、続きの長さ(2バイト)と、その長さの続きがある。
        Some((_, [low, high, more @ ..])) => {
            more.len() >= usize::from(u16::from_le_bytes([*low, *high]))
        }
        Some((common, _)) => common.starts_with(&PCM),
        None => false,
    }
}

/// Windows がパスの区切りとして扱う文字か。
fn is_separator(c: char) -> bool {
    c == '\\' || c == '/'
}

/// 先頭の区切り1文字を除く。区切りで始まらなければ `None`。
fn strip_separator(text: &str) -> Option<&str> {
    text.strip_prefix(is_separator)
}

/// パスの1つの段が、上のフォルダーやデバイスなど、見た目と違う場所を指しうるか。
fn is_unsafe_element(element: &str) -> bool {
    // 「..」「.」と、それを空白やピリオドで崩した形。Windows は段の末尾の空白とピリオドを、段の位置に
    // よって落としたり残したりするので、残すと「リンクかを調べた場所」と「開く場所」が食い違いうる。
    // エクスプローラーでは末尾がこうなる名前を作れないため、まとめて断っても困らない。
    if element.ends_with([' ', '.']) {
        return true;
    }
    // デバイス名は拡張子を付けても効く(NUL.wav)。
    let base = element.split('.').next().unwrap_or_default().trim();
    is_device_name(base)
}

/// Windows の予約デバイス名か(大文字小文字を問わない)。
fn is_device_name(name: &str) -> bool {
    const FIXED: [&str; 7] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$"];
    if FIXED.iter().any(|d| name.eq_ignore_ascii_case(d)) {
        return true;
    }
    // COM1 や LPT1 の番号は、上付き数字でも通じる。
    let mut chars = name.chars();
    let Some(number) = chars.next_back() else {
        return false;
    };
    let port = chars.as_str();
    (port.eq_ignore_ascii_case("COM") || port.eq_ignore_ascii_case("LPT"))
        && matches!(number, '0'..='9' | '¹' | '²' | '³')
}

#[cfg(test)]
mod tests;

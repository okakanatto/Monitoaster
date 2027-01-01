//! wavfile の単体試験。

#![forbid(unsafe_code)]

use super::*;
use std::io;

/// ネットワークドライブのない PC で調べる。
fn check(text: &str) -> Result<PathBuf, WavError> {
    check_path(text, |_| false)
}

/// 使えない理由。使えるなら失敗させる。
fn reason(text: &str) -> WavError {
    check(text).expect_err(text)
}

/// 波形のない WAV の大きさ。RIFF の見出し 12、fmt チャンク 24、data チャンクの見出し 8 の合計。
const EMPTY_WAV_BYTES: usize = 44;

/// PCM の fmt チャンクの中身。
const PCM: [u8; 16] = [1, 0, 1, 0, 0x80, 0x3e, 0, 0, 0, 0x7d, 0, 0, 2, 0, 16, 0];

/// チャンク1つ。大きさが奇数なら、詰め物を足す。
fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(body.len()).expect("テストの大きさ");
    let pad = &[0][..body.len() % 2];
    [id, &size.to_le_bytes()[..], body, pad].concat()
}

/// `chunks` を並べた WAV。
fn wav_of(chunks: &[Vec<u8>]) -> Vec<u8> {
    chunk(b"RIFF", &[&b"WAVE"[..], &chunks.concat()].concat())
}

/// 無音の、`len` バイトの WAV。大きさの欄は実際に合わせる。
fn wav(len: usize) -> Vec<u8> {
    let silence = vec![0; len - EMPTY_WAV_BYTES];
    wav_of(&[chunk(b"fmt ", &PCM), chunk(b"data", &silence)])
}

/// `at` から始まる大きさの欄を書き換える。
fn declare(data: &mut [u8], at: usize, size: u32) {
    data[at..at + 4].copy_from_slice(&size.to_le_bytes());
}

/// 前後の空白と引用符を取り除く。間の空白と、名前に使える ' は残す。
#[test]
fn clean_input_strips_quotes_and_spaces() {
    for (input, expected) in [
        (r#""C:\My Sounds\a.wav""#, r"C:\My Sounds\a.wav"),
        ("  C:\\a.wav\r\n", r"C:\a.wav"),
        (" \" C:\\a.wav \" ", r"C:\a.wav"),
        ("\u{3000}C:\\音 楽\\a.wav\u{3000}", "C:\\音 楽\\a.wav"),
        (r"'C:\a.wav'", r"'C:\a.wav'"),
        ("", ""),
        ("\"", ""),
        (" \"\" ", ""),
    ] {
        assert_eq!(clean_input(input), expected, "{input:?}");
    }
}

/// 空欄は、ほかの間違いと区別する(まだ入力していないだけなので)。
#[test]
fn blank_input_is_empty() {
    for text in ["", "   ", "\"\"", "\t\r\n"] {
        assert_eq!(reason(text), WavError::Empty, "{text:?}");
    }
}

/// ドライブ文字で始まるローカルの絶対パスを受け付け、入力した形のまま返す。
#[test]
fn accepts_absolute_drive_paths() {
    for text in [
        r"C:\a.wav",
        "C:/Users/me/a.wav",
        r"d:\Mixed/Slash\A.WAV",
        r"Z:\音 楽\完了 (1).Wav",
        r"C:\a.b\c.mp3.wav",
        r"C:\\double\\a.wav",
        r"C:\.hidden\a.wav",
        r"C:\a..b\c.wav",
    ] {
        assert_eq!(check(text), Ok(PathBuf::from(text)), "{text}");
    }
    assert_eq!(
        check("\"C:\\My Sounds\\a.wav\"\r\n"),
        Ok(PathBuf::from(r"C:\My Sounds\a.wav"))
    );
}

/// 相対パス、ドライブ相対、ルート相対、URL は受け付けない。
#[test]
fn rejects_paths_without_drive_root() {
    for text in [
        "a.wav",
        r"sounds\a.wav",
        r".\a.wav",
        r"..\a.wav",
        r"\a.wav",
        "/usr/share/a.wav",
        "C:a.wav",
        r"C:sounds\a.wav",
        "C:",
        "C",
        ":",
        r":\a.wav",
        r"1:\a.wav",
        r"CC:\a.wav",
        r"Ａ:\a.wav",
        r"é:\a.wav",
        "file:///C:/a.wav",
        "https://example.com/a.wav",
    ] {
        assert_eq!(reason(text), WavError::NotLocalPath, "{text}");
    }
}

/// UNC パスは、区切りの書き方によらずネットワーク上の場所として断る。
#[test]
fn rejects_unc_paths() {
    for text in [
        r"\\server\share\a.wav",
        "//server/share/a.wav",
        r"\/server\share\a.wav",
        r"/\server\share\a.wav",
        r"\\server@SSL\DavWWWRoot\a.wav",
        r"\\192.0.2.1\c$\a.wav",
        r"\\localhost\c$\a.wav",
        r#""\\server\share\a.wav""#,
        r"\\\server\share\a.wav",
        r"\\",
    ] {
        assert_eq!(reason(text), WavError::Network, "{text}");
    }
}

/// デバイスパスは、ローカルのファイルを指していても断る(この先の検査を素通りするため)。
#[test]
fn rejects_device_paths() {
    for text in [
        r"\\?\C:\a.wav",
        r"\\.\C:\a.wav",
        "//?/C:/a.wav",
        r"\\?\UNC\server\share\a.wav",
        r"\\.\pipe\a.wav",
        r"\\?\GLOBALROOT\Device\Mup\server\share\a.wav",
        r"\??\C:\a.wav",
        r"\??\UNC\server\share\a.wav",
        r"\\?",
        r"\\.",
    ] {
        assert_eq!(reason(text), WavError::NotLocalPath, "{text}");
    }
}

/// ネットワークドライブを断る。ドライブ文字は大文字で問い合わせる。
#[test]
fn rejects_remote_drives() {
    let remote = |d: char| d == 'Z';
    for text in [r"Z:\a.wav", r"z:\a.wav", "z:/dir/a.wav"] {
        assert_eq!(check_path(text, remote), Err(WavError::Network), "{text}");
    }
    assert!(check_path(r"c:\a.wav", remote).is_ok());
}

/// ドライブの種類は、ドライブ文字で始まるパスのときだけ問い合わせる。
#[test]
fn asks_drive_kind_only_for_drive_paths() {
    for text in ["", r"\\server\a.wav", r"\\?\C:\a.wav", "a.wav", "C:a.wav"] {
        let asked = check_path(text, |d| panic!("{text} で {d} を問い合わせた"));
        assert!(asked.is_err());
    }
}

/// 上のフォルダーに戻る段を断る。空白やピリオドで崩した形と、末尾がそうなっている段も同じ。
#[test]
fn rejects_parent_and_trailing_dot_elements() {
    for text in [
        r"C:\..\a.wav",
        r"C:\sounds\..\a.wav",
        "C:/sounds/../a.wav",
        r"C:\sounds\.. \a.wav",
        r"C:\sounds\...\a.wav",
        r"C:\sounds\. .\a.wav",
        r"C:\sounds\ \a.wav",
        r"C:\.\a.wav",
        r"C:\link \a.wav",
        r"C:\link.\a.wav",
        r"C:\a.wav.",
        r"C:\a.wav .",
    ] {
        assert_eq!(reason(text), WavError::NotLocalPath, "{text}");
    }
}

/// 代替データストリームを断る。
#[test]
fn rejects_alternate_data_streams() {
    for text in [
        r"C:\a.txt:b.wav",
        r"C:\a.wav:$DATA",
        r"C:\a.wav::$DATA",
        r"C:\dir:x\a.wav",
        r"C:\C:\a.wav",
    ] {
        assert_eq!(reason(text), WavError::NotLocalPath, "{text}");
    }
}

/// 途中の制御文字を断る(NUL から後ろは OS に届かず、確かめた形と違うパスが開かれうる)。
#[test]
fn rejects_control_characters() {
    for c in ['\0', '\t', '\n', '\r', '\u{1b}', '\u{7f}', '\u{85}'] {
        let text = format!("C:\\a{c}b.wav");
        assert_eq!(reason(&text), WavError::NotLocalPath, "{text:?}");
    }
}

/// 予約デバイス名を断る。途中の段、拡張子付き、末尾を崩した形も同じ。
#[test]
fn rejects_reserved_device_names() {
    for text in [
        r"C:\CON.wav",
        r"C:\con.wav",
        r"C:\Nul.wav",
        r"C:\PRN.wav",
        r"C:\AUX\a.wav",
        r"C:\nul\a.wav",
        r"C:\COM0.wav",
        r"C:\COM1.wav",
        r"C:\com9.wav",
        r"C:\LPT1.wav",
        r"C:\COM¹.wav",
        r"C:\lpt³.wav",
        r"C:\CONIN$.wav",
        r"C:\conout$.wav",
        r"C:\CLOCK$.wav",
        r"C:\NUL .wav",
        r"C:\NUL . .wav",
        r"C:\NUL.tar.wav",
        r"C:\COM1..wav",
        r"C:\NUL.\a.wav",
        r"C:\NUL \a.wav",
    ] {
        assert_eq!(reason(text), WavError::NotLocalPath, "{text}");
    }
}

/// 予約デバイス名を含むだけの、ふつうの名前は断らない。
#[test]
fn accepts_names_resembling_devices() {
    for text in [
        r"C:\CONSOLE.wav",
        r"C:\null.wav",
        r"C:\my nul.wav",
        r"C:\COM.wav",
        r"C:\COM10.wav",
        r"C:\COMA.wav",
        r"C:\LPT.wav",
        r"C:\a.nul.wav",
        r"C:\音.wav",
    ] {
        assert!(check(text).is_ok(), "{text}");
    }
}

/// 拡張子が wav でなければ断る。
#[test]
fn rejects_other_extensions() {
    for text in [
        r"C:\",
        r"C:\a",
        r"C:\a.mp3",
        r"C:\a.wave",
        r"C:\a.wav.exe",
        r"C:\wav",
        r"C:\a.wav\",
        r"C:\dir.wav\a",
        r"C:\a.ｗａｖ",
    ] {
        assert_eq!(reason(text), WavError::NotWav, "{text}");
    }
}

/// パスの長さは config の上限まで。バイトではなく文字で数える。
#[test]
fn limits_path_length() {
    let path = |chars: usize| format!("C:\\{}.wav", "あ".repeat(chars - 7));
    assert!(check(&path(MAX_PATH_CHARS)).is_ok());
    assert_eq!(reason(&path(MAX_PATH_CHARS + 1)), WavError::NotFound);
    // 長くても、ネットワーク上の場所はそう伝える。
    let unc = format!(r"\\server\{}.wav", "a".repeat(MAX_PATH_CHARS));
    assert_eq!(reason(&unc), WavError::Network);
}

/// 中身を変えずに返す。大きさの欄より後ろに余りがあってもよい。
#[test]
fn reads_wav_unchanged() {
    for len in [EMPTY_WAV_BYTES, 45, 1000] {
        let data = wav(len);
        assert_eq!(read_wav(data.as_slice()), Ok(data));
    }
    let padded = [wav(100), vec![0xff; 30]].concat();
    assert_eq!(read_wav(padded.as_slice()), Ok(padded));
}

/// 音の形式と波形のほかに、曲名などのチャンクがあってもよい。波形より後ろは見ない。
#[test]
fn other_chunks_are_skipped() {
    let (format, sound) = (chunk(b"fmt ", &PCM), chunk(b"data", &[0; 8]));
    let (odd, broken) = (chunk(b"LIST", b"title"), b"LIST\xff\xff\xff\xff".to_vec());
    for chunks in [
        vec![odd.clone(), format.clone(), sound.clone()],
        vec![format.clone(), odd, sound.clone()],
        vec![format, sound, broken],
    ] {
        assert!(is_playable(&wav_of(&chunks)), "{chunks:?}");
    }
}

/// 中のチャンクの大きさが実際より大きいか、必要なものがそろっていなければ断る。OS は、この大きさを信じて読む。
#[test]
fn rejects_broken_chunks() {
    let (format_size, data_size) = (16, 40);
    for (at, size) in [
        (format_size, 0),
        (format_size, 15),
        (format_size, 1 << 20),
        (format_size, 0xffff_fff0),
        (data_size, 57),
        (data_size, 0x7fff_fff0),
        (data_size, u32::MAX),
    ] {
        let mut data = wav(100);
        declare(&mut data, at, size);
        assert!(!is_playable(&data), "{at} バイト目を {size} にした");
    }
    let (format, sound) = (chunk(b"fmt ", &PCM), chunk(b"data", &[0; 8]));
    for chunks in [
        vec![],
        vec![format.clone()],
        vec![sound.clone()],
        vec![sound, format],
    ] {
        assert!(!is_playable(&wav_of(&chunks)), "{chunks:?}");
    }
}

/// PCM のほかの形式は、続きの長さも確かめる。
#[test]
fn rejects_formats_cut_in_the_middle() {
    let playable = |tag: u8, rest: &[u8]| {
        let mut format = PCM.to_vec();
        format[0] = tag;
        format.extend(rest);
        is_playable(&wav_of(&[chunk(b"fmt ", &format), chunk(b"data", &[0; 8])]))
    };
    assert!(playable(1, &[]) && playable(1, &[0, 0]));
    assert!(playable(3, &[0, 0]) && playable(2, &[3, 0, 7, 7, 7]));
    assert!(!playable(3, &[]));
    assert!(!playable(2, &[4, 0, 7, 7, 7]) && !playable(1, &[0xff, 0xff]));
}

/// 合成した効果音の WAV も同じ検査を通る(再生の経路が同じなので)。
#[test]
fn accepts_synthesized_sound() {
    use crate::synth;
    use crate::types::SoundKind;
    let data = synth::render(SoundKind::Beep, 60, 1);
    assert_eq!(read_wav(data.as_slice()), Ok(data));
}

/// ヘッダーが WAV でなければ断る。
#[test]
fn rejects_other_formats() {
    let broken = |at: usize, bytes: &[u8]| {
        let mut data = wav(100);
        data[at..at + bytes.len()].copy_from_slice(bytes);
        data
    };
    for data in [
        Vec::new(),
        vec![0; 100],
        b"ID3".repeat(50),
        broken(0, b"RIFX"),
        broken(0, b"riff"),
        broken(8, b"AVI "),
        broken(8, b"wave"),
    ] {
        assert_eq!(read_wav(data.as_slice()), Err(WavError::NotWav));
    }
}

/// 途中で切れたファイルを断る(OS の再生がバッファの外を読むのを防ぐ)。
#[test]
fn rejects_truncated_files() {
    let full = wav(200);
    for len in [0, 1, 4, 8, 11, 12, 43, 44, 199] {
        let cut = &full[..len];
        assert_eq!(read_wav(cut), Err(WavError::NotWav), "{len} バイト");
    }
    assert!(read_wav(full.as_slice()).is_ok());
}

/// 大きさの欄の端の値。録音しながら書いたファイルの 0 と 0xFFFFFFFF も断る。
#[test]
fn rejects_wrong_declared_size() {
    for size in [0, 4, 35, 93, 1 << 31, u32::MAX] {
        let mut data = wav(100);
        declare(&mut data, 4, size);
        assert_eq!(
            read_wav(data.as_slice()),
            Err(WavError::NotWav),
            "大きさの欄 {size}"
        );
    }
}

/// 上限ちょうどは読め、1バイトでも超えたら断る。
#[test]
fn limits_file_size() {
    let max = MAX_WAV_BYTES as usize;
    // 断るときの文に書いてある大きさと同じ。
    let shown = format!("{}MB", max / (1024 * 1024));
    assert!(crate::text::wav_error(WavError::TooLarge).contains(&shown));
    assert!(read_wav(wav(max).as_slice()).is_ok());
    assert_eq!(
        read_wav(wav(max + 1).as_slice()),
        Err(WavError::TooLarge),
        "形が正しくても断る"
    );
}

/// 読まれたバイト数を数える、終わらない読み手。
struct Endless(u64);

impl Read for Endless {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0 += buf.len() as u64;
        buf.fill(0);
        Ok(buf.len())
    }
}

/// 上限+1バイトで読むのをやめる。
#[test]
fn stops_reading_past_the_limit() {
    let mut reader = Endless(0);
    assert_eq!(read_wav(&mut reader), Err(WavError::TooLarge));
    assert_eq!(reader.0, MAX_WAV_BYTES + 1);
}

/// 途中で読めなくなる読み手。
struct Failing;

impl Read for Failing {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("読めない"))
    }
}

/// 読み込みの失敗は「読めない」として返す。
#[test]
fn read_failure_is_not_found() {
    assert_eq!(read_wav(Failing), Err(WavError::NotFound));
    assert_eq!(
        read_wav(wav(100)[..50].chain(Failing)),
        Err(WavError::NotFound)
    );
}

/// ファイルを開くところまで通し、失敗の種類を確かめる(リポジトリにあるものを使う)。
#[test]
fn load_reports_why_it_failed() {
    for (path, expected) in [
        ("", WavError::NotFound),
        ("no-such-file.wav", WavError::NotFound),
        ("no-such-dir/a.wav", WavError::NotFound),
        ("Cargo.toml/a.wav", WavError::NotFound),
        ("src", WavError::NotFound),
        ("Cargo.toml", WavError::NotWav),
        ("src/lib.rs", WavError::NotWav),
    ] {
        assert_eq!(load(Path::new(path)), Err(expected), "{path}");
    }
}

/// 途中の段がリンクなら、行き先にファイルがあってもなくても開かない。
#[cfg(target_os = "linux")]
#[test]
fn load_rejects_links_on_the_way() {
    for path in ["/proc/self/status", "/proc/self/no-such-file", "/proc/self"] {
        assert_eq!(load(Path::new(path)), Err(WavError::Link), "{path}");
    }
}

/// デバイスは開かない(読み終わらないことがあるため)。
#[cfg(target_os = "linux")]
#[test]
fn load_rejects_devices() {
    assert_eq!(load(Path::new("/dev/zero")), Err(WavError::NotFound));
}

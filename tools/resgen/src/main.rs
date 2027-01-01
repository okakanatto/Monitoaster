//! exe に埋め込むリソース(アイコンとバージョン情報)の .res を作る道具。製品の exe には入らない。
//!
//!   cargo run -p resgen              assets/Monitoaster.res を作り直す
//!   cargo run -p resgen -- --check   今の絵と版に合っているかだけを調べる
//!
//! - アイコン: 番号1のグループ。エクスプローラーとタスクバーに出る。絵は、トレイとウィンドウに使うものと
//!   同じ `monitoaster::icon` が描く。
//! - バージョン情報: FileDescription は、Windows の通知に出るアプリの名前にもなる。
//!
//! 絵か版を変えたら作り直す(tools/check_all.sh が `--check` で確かめる)。リソースを埋め込むクレートは、依存を
//! 増やさないために使わない。

mod png;

use std::path::Path;
use std::process::ExitCode;
use std::{env, fs};

use monitoaster::icon::{self, IconKind};

fn main() -> ExitCode {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/Monitoaster.res");
    let data = resource_file();
    if env::args().any(|arg| arg == "--check") {
        if fs::read(&path).is_ok_and(|current| current == data) {
            println!("OK  assets/Monitoaster.res は、今の絵と版に合っている");
            return ExitCode::SUCCESS;
        }
        println!("NG  assets/Monitoaster.res が古い。cargo run -p resgen で作り直す");
        return ExitCode::FAILURE;
    }
    fs::write(&path, data).expect("assets/Monitoaster.res に書けません");
    ExitCode::SUCCESS
}

// ---- .res ------------------------------------------------------------------------------

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;

const NEUTRAL: u16 = 0;
const JAPANESE: u16 = 0x0411;
/// バージョン情報の文字コード(UTF-16)。
const UTF16: u16 = 1200;

/// アイコンの大きさ(画素)。拡大率 100〜200% の小さいアイコンと、エクスプローラーの大きな表示の分。
const ICON_SIZES: [u32; 6] = [16, 20, 24, 32, 48, 256];

/// .res ファイルの中身。リソースを並べただけの形で、リンカーが exe の .rsrc に組み替える。
fn resource_file() -> Vec<u8> {
    // 先頭には、16ビット時代の形式と区別するための、空のリソースを置く決まり。
    let mut out = Vec::new();
    push_resource(&mut out, 0, 0, NEUTRAL, &[]);

    // グループは「どの大きさの絵が何番にあるか」の表。絵そのものは RT_ICON として別に置く。
    let mut group = Vec::new();
    put16(&mut group, &[0, 1, ICON_SIZES.len() as u16]); // 予約、種類(1 = アイコン)、個数
    for (id, size) in (1u16..).zip(ICON_SIZES) {
        let bgra = icon::render(IconKind::App, size);
        // 大きな絵だけ PNG にする。無圧縮の BMP では 256px の1枚で約 270KB になり、exe の大きさの
        // 目標(3MiB 以下)に響く。小さな絵は、PNG のアイコンを読めない場面に備えて BMP のまま。
        let image = if size >= 256 {
            png::encode(&bgra, size)
        } else {
            bmp(&bgra, size)
        };
        push_resource(&mut out, RT_ICON, id, NEUTRAL, &image);

        let side = size as u8; // 256 は 0 と書く決まりで、下位8ビットを取るとちょうどそうなる
        group.extend([side, side, 0, 0]); // 幅、高さ、色数(32ビットの絵では 0)、予約
        put16(&mut group, &[1, 32]); // 面の数、1画素のビット数
        put32(&mut group, &[image.len() as u32]);
        put16(&mut group, &[id]);
    }
    push_resource(&mut out, RT_GROUP_ICON, 1, NEUTRAL, &group);
    push_resource(&mut out, RT_VERSION, 1, JAPANESE, &version_info());
    out
}

/// リソースを1つ足す。種類と番号は、どちらも数で指定する形(0xFFFF に続けて数)で書く。
fn push_resource(out: &mut Vec<u8>, kind: u16, id: u16, language: u16, data: &[u8]) {
    const HEADER_SIZE: u32 = 32;
    put32(out, &[data.len() as u32, HEADER_SIZE]);
    put16(out, &[0xffff, kind, 0xffff, id]);
    put32(out, &[0]); // データの版
    put16(out, &[0, language]); // メモリの属性(今の Windows は見ない)、言語
    put32(out, &[0, 0]); // 版、特性
    out.extend(data);
    align4(out);
}

fn put16(out: &mut Vec<u8>, values: &[u16]) {
    out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}

fn put32(out: &mut Vec<u8>, values: &[u32]) {
    out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}

/// 4バイトの境目まで 0 で埋める。
fn align4(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

// ---- バージョン情報 ---------------------------------------------------------------------

/// VS_VERSIONINFO。配布する exe に個人の情報を残さないよう、人の名前とパスは入れない。
fn version_info() -> Vec<u8> {
    let version = monitoaster::VERSION;
    let mut parts = version.split('.').map(|part| {
        u32::from(
            part.parse::<u16>()
                .expect("版は 0〜65535 の数を . で3つ並べる"),
        )
    });
    let mut next = || parts.next().expect("版の数は3つ");
    let high = next() << 16 | next();
    let low = next() << 16;

    let mut fixed = Vec::new();
    put32(&mut fixed, &[0xfeef_04bd, 0x0001_0000]); // 目印、この構造体の版
    put32(&mut fixed, &[high, low, high, low]); // ファイルの版、製品の版
    put32(&mut fixed, &[0x3f, 0]); // 有効なフラグ、フラグ
    put32(&mut fixed, &[0x0004_0004, 1, 0]); // VOS_NT_WINDOWS32、VFT_APP、細かい種類
    put32(&mut fixed, &[0, 0]); // 日付(書かないのが普通)

    let strings = [
        ("FileDescription", "Monitoaster"),
        ("FileVersion", version),
        ("LegalCopyright", "MIT License"),
        ("OriginalFilename", "Monitoaster.exe"),
        ("ProductName", "Monitoaster"),
        ("ProductVersion", version),
    ]
    .map(|(name, value)| {
        let value = utf16z(value);
        version_block(name, 1, value.len() / 2, &value, &[])
    });
    let table_name = format!("{JAPANESE:04X}{UTF16:04X}");
    let table = version_block(&table_name, 1, 0, &[], &strings);

    let mut translation = Vec::new();
    put16(&mut translation, &[JAPANESE, UTF16]);
    let var = version_block("Translation", 0, translation.len(), &translation, &[]);

    let children = [
        version_block("StringFileInfo", 1, 0, &[], &[table]),
        version_block("VarFileInfo", 1, 0, &[], &[var]),
    ];
    version_block("VS_VERSION_INFO", 0, fixed.len(), &fixed, &children)
}

/// バージョン情報の入れ子の1段。`kind` は値の種類(0 = バイト列、1 = 文字列)、`value_len` は
/// 値の長さで、文字列では終わりの 0 を含む文字数、バイト列ではバイト数を書く決まり。
fn version_block(
    key: &str,
    kind: u16,
    value_len: usize,
    value: &[u8],
    children: &[Vec<u8>],
) -> Vec<u8> {
    let mut out = Vec::new();
    put16(&mut out, &[0, value_len as u16, kind]); // 先頭の全体の長さは、最後に埋める
    out.extend(utf16z(key));
    for part in std::iter::once(value).chain(children.iter().map(Vec::as_slice)) {
        if !part.is_empty() {
            align4(&mut out);
            out.extend(part);
        }
    }
    let len = u16::try_from(out.len()).expect("バージョン情報が長すぎます");
    out[..2].copy_from_slice(&len.to_le_bytes());
    out
}

/// 0 で終わる UTF-16 の文字列。
fn utf16z(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

// ---- アイコンの絵の形式 -------------------------------------------------------------------

/// アイコン用の BMP(ファイルヘッダーなし)。下の行から並べ、後ろに透明な所を示す白黒の絵を付ける。
fn bmp(bgra: &[u8], size: u32) -> Vec<u8> {
    let mut out = Vec::new();
    put32(&mut out, &[40, size, size * 2]); // ヘッダーの長さ、幅、高さ(白黒の絵と合わせて2倍)
    put16(&mut out, &[1, 32]); // 面の数、1画素のビット数
    put32(&mut out, &[0; 6]); // 無圧縮。残りは省いてよい
    let stride = size as usize * 4;
    for row in bgra.chunks_exact(stride).rev() {
        out.extend(row);
    }
    for row in bgra.chunks_exact(stride).rev() {
        for eight in row.chunks(32) {
            let bit = |(i, p): (usize, &[u8; 4])| u8::from(p[3] < 128) << (7 - i);
            out.push(eight.as_chunks::<4>().0.iter().enumerate().map(bit).sum());
        }
        align4(&mut out);
    }
    out
}

//! アイコンの大きな絵を入れるための、小さな PNG の書き出し。
//!
//! 外部のクレートを増やさないために自前で持つ。圧縮は、平らな色の図形に効く分だけで済ませている。

/// 正方形の絵(BGRA、上の行から)を PNG にする。色は RGBA の8ビットずつ。
pub fn encode(bgra: &[u8], size: u32) -> Vec<u8> {
    let stride = size as usize * 4;
    let mut raw = Vec::new();
    for row in bgra.chunks_exact(stride) {
        raw.push(0); // 行の下ごしらえ(フィルター)なし
        raw.extend(
            row.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[2], p[1], p[0], p[3]]),
        );
    }

    let mut header = Vec::new();
    header.extend(size.to_be_bytes());
    header.extend(size.to_be_bytes());
    header.extend([8, 6, 0, 0, 0]); // 8ビット、RGBA、圧縮と下ごしらえは標準、飛び越しなし

    let mut data = vec![0x78, 0x01]; // zlib のヘッダー
    data.extend(deflate(&raw, stride + 1));
    data.extend(adler32(&raw).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, body) in [
        (b"IHDR", header.as_slice()),
        (b"IDAT", &data),
        (b"IEND", &[]),
    ] {
        out.extend((body.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(name);
        out.extend(body);
        let crc = crc32(&out[start..]);
        out.extend(crc.to_be_bytes());
    }
    out
}

/// deflate 圧縮。符号は固定の表を使い、一致は「左の画素」と「上の行の同じ所の前後」だけを探す。
///
/// 平らな色の図形なので、これだけで数十分の1になる。汎用の圧縮(一致の総当たり、表の最適化)は、
/// 1枚の絵のためには要らない。
fn deflate(data: &[u8], stride: usize) -> Vec<u8> {
    // 同じ長さなら後ろのものを選ぶ。近いほど短く書けるので、近いものを後ろに置く。
    let distances = [stride + 4, stride, stride - 4, 4];
    let mut bits = BitWriter::default();
    bits.put(0b011, 3); // 最後のブロック、固定の表
    let mut at = 0;
    while at < data.len() {
        let same = |distance: usize| -> usize {
            let Some(from) = at.checked_sub(distance) else {
                return 0;
            };
            let pairs = data[at..].iter().zip(&data[from..]);
            pairs.take(258).take_while(|(a, b)| a == b).count()
        };
        let best = distances
            .map(|d| (same(d), d))
            .into_iter()
            .max_by_key(|m| m.0);
        match best {
            Some((length, distance)) if length >= 3 => {
                bits.put_match(length as u32, distance as u32);
                at += length;
            }
            _ => {
                bits.put_symbol(u32::from(data[at]));
                at += 1;
            }
        }
    }
    bits.put_symbol(256); // 終わりの印
    bits.finish()
}

/// deflate のビット列。下の桁から詰める。
#[derive(Default)]
struct BitWriter {
    out: Vec<u8>,
    pending: u32,
    count: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, width: u32) {
        self.pending |= value << self.count;
        self.count += width;
        while self.count >= 8 {
            self.out.push(self.pending as u8);
            self.pending >>= 8;
            self.count -= 8;
        }
    }

    /// 符号は上の桁から詰める決まりなので、桁を逆にして渡す。
    fn put_code(&mut self, code: u32, width: u32) {
        self.put(code.reverse_bits() >> (32 - width), width);
    }

    /// 固定の表(RFC 1951 3.2.6)の、文字と長さの記号。
    fn put_symbol(&mut self, symbol: u32) {
        match symbol {
            0..=143 => self.put_code(0x30 + symbol, 8),
            144..=255 => self.put_code(0x190 + symbol - 144, 9),
            256..=279 => self.put_code(symbol - 256, 7),
            _ => self.put_code(0xc0 + symbol - 280, 8),
        }
    }

    /// 「`distance` バイト前から `length` バイトを写す」。長さは 3〜258、距離は 1〜32768。
    fn put_match(&mut self, length: u32, distance: u32) {
        // RFC 1951 3.2.5 の表は、値の桁数と先頭の数ビットで記号が決まり、残りをそのまま書く形。
        let rest = |value: u32, extra: u32| value & ((1 << extra) - 1);
        match length - 3 {
            255 => self.put_symbol(285),
            v @ 0..=7 => self.put_symbol(257 + v),
            v => {
                let extra = v.ilog2() - 2;
                self.put_symbol(261 + 4 * extra + ((v >> extra) & 3));
                self.put(rest(v, extra), extra);
            }
        }
        match distance - 1 {
            v @ 0..=3 => self.put_code(v, 5),
            v => {
                let extra = v.ilog2() - 1;
                self.put_code(2 + 2 * extra + ((v >> extra) & 1), 5);
                self.put(rest(v, extra), extra);
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        self.put(0, 7); // 半端なビットを押し出す
        self.out
    }
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| {
            (c >> 1) ^ if c & 1 == 1 { 0xedb8_8320 } else { 0 }
        })
    })
}

fn adler32(data: &[u8]) -> u32 {
    let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65_521;
        (a, (b + a) % 65_521)
    });
    b << 16 | a
}

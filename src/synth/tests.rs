//! synth の単体試験。

#![forbid(unsafe_code)]

use super::*;
use crate::types::Choice;
use std::sync::LazyLock;

/// 合成する種類(利用者のファイル以外)。
fn kinds() -> impl Iterator<Item = SoundKind> {
    let all = SoundKind::ALL.iter().copied();
    all.filter(|k| *k != SoundKind::Wav)
}

/// 音量100%の波形。どのテストも同じものを使うので、1度だけ作る。
static LOUD: LazyLock<Vec<(SoundKind, Vec<f32>)>> =
    LazyLock::new(|| kinds().map(|k| (k, wave(&render(k, 100, 1)))).collect());

/// [`LOUD`] の中の1つ。
fn loud(kind: SoundKind) -> &'static [f32] {
    let found = LOUD.iter().find(|(k, _)| *k == kind);
    &found.expect("合成する種類").1
}

/// WAV の標本を -1〜1 で取り出す。
fn wave(wav: &[u8]) -> Vec<f32> {
    wav[HEADER_BYTES..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0)
        .collect()
}

fn max_abs(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |max: f32, v| max.max(v.abs()))
}

/// 平均の大きさ(二乗平均の平方根)。
fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// `from` 秒から `to` 秒まで。
fn span(x: &[f32], from: f32, to: f32) -> &[f32] {
    &x[samples(from)..samples(to)]
}

fn db(ratio: f32) -> f32 {
    20.0 * ratio.log10()
}

/// 0 を下から上へ横切る回数から求めた、おおよその音程(Hz)。
fn pitch(x: &[f32]) -> f32 {
    let crossings = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    crossings as f32 / seconds(x.len())
}

fn u16_at(wav: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([wav[at], wav[at + 1]])
}

fn u32_at(wav: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([wav[at], wav[at + 1], wav[at + 2], wav[at + 3]])
}

/// 44バイトのヘッダーの各欄が、44.1kHz・16ビット・モノラルの PCM と実際の大きさを示す。
#[test]
fn header_describes_the_data() {
    for kind in kinds() {
        let wav = render(kind, 20, 7);
        let data_bytes = wav.len() - 44;
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(u32_at(&wav, 4) as usize, wav.len() - 8, "RIFF の大きさ");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u32_at(&wav, 16), 16, "fmt チャンクの大きさ");
        assert_eq!(u16_at(&wav, 20), 1, "PCM");
        assert_eq!(u16_at(&wav, 22), 1, "モノラル");
        assert_eq!(u32_at(&wav, 24), 44_100, "標本化周波数");
        assert_eq!(u32_at(&wav, 28), 88_200, "1秒のバイト数");
        assert_eq!(u16_at(&wav, 32), 2, "1標本のバイト数");
        assert_eq!(u16_at(&wav, 34), 16, "ビット数");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32_at(&wav, 40) as usize, data_bytes, "data の大きさ");
        assert_eq!(data_bytes % 2, 0);
    }
}

/// 利用者の WAV ファイルのときは、合成しない。
#[test]
fn wav_kind_is_empty() {
    assert!(render(SoundKind::Wav, 100, 1).is_empty());
}

/// 長くても4秒で鳴り終わる。短すぎて聞き逃すこともない。
#[test]
fn length_is_within_limit() {
    for kind in kinds() {
        let ms = loud(kind).len() as u64 * 1_000 / u64::from(SAMPLE_RATE);
        assert!(ms <= 4_000, "{kind:?} {ms}ms");
        assert!(ms >= 500, "{kind:?} {ms}ms");
    }
}

/// 音の頭に無音を作らない。あると、その分だけ通知が遅れる。
#[test]
fn starts_without_delay() {
    for kind in kinds() {
        let head = max_abs(span(loud(kind), 0.0, 0.05));
        assert!(head > 0.01, "{kind:?} {head}");
    }
}

/// 種によらず、最大値は音量100%の目安(-3dBFS)を超えず、割れない。
#[test]
fn never_clips() {
    for kind in kinds() {
        for seed in [0, 2, u64::MAX] {
            let max = max_abs(&wave(&render(kind, 100, seed)));
            assert!((-7.0..=-2.9).contains(&db(max)), "{kind:?} {seed} {max}");
        }
    }
}

/// 鳴り始めと終わりにクリック音が出ない。端は 0 で、終わりは静かに消える。
#[test]
fn edges_are_silent() {
    for kind in kinds() {
        let x = loud(kind);
        assert_eq!(x.first(), Some(&0.0), "{kind:?}");
        assert_eq!(x.last(), Some(&0.0), "{kind:?}");
        let end = max_abs(&x[x.len() - samples(0.01)..]);
        assert!(end < 0.001, "{kind:?} {end}");
    }
}

/// 直流成分がほとんどない(あると、鳴り始めと終わりに雑音が出て、音量も無駄になる)。
#[test]
fn has_no_dc_offset() {
    for kind in kinds() {
        let x = loud(kind);
        let mean = x.iter().sum::<f32>() / x.len() as f32;
        assert!(mean.abs() < 0.001, "{kind:?} {mean}");
    }
}

/// 音量を上げるほど大きくなり、20%ごとに聞き分けられるだけ違う。0%では音が出ない。
#[test]
fn volume_scales_the_sound() {
    for kind in kinds() {
        let levels = [20, 40, 60, 80, 100].map(|v| db(rms(&wave(&render(kind, v, 1)))));
        for pair in levels.windows(2) {
            assert!(
                (2.0..11.0).contains(&(pair[1] - pair[0])),
                "{kind:?} {levels:?}"
            );
        }
        assert_eq!(max_abs(&wave(&render(kind, 0, 1))), 0.0, "{kind:?}");
    }
}

/// 種類を選び直しても音量の感じが大きく変わらない。いちばん大きく聞こえる 0.4 秒を比べる。
#[test]
fn kinds_have_similar_loudness() {
    let loudest = |kind| {
        let blocks = loud(kind).chunks(samples(0.1)).collect::<Vec<_>>();
        let powers = blocks.windows(4).map(|w| rms(&w.concat()));
        db(powers.fold(0.0, f32::max))
    };
    let levels: Vec<f32> = kinds().map(loudest).collect();
    let max = levels.iter().copied().fold(f32::MIN, f32::max);
    let min = levels.iter().copied().fold(f32::MAX, f32::min);
    assert!(max - min < 8.0, "{levels:?}");
}

/// 耳に刺さる高い成分に偏らない。8kHz より上は、全体の 1 割未満。
#[test]
fn is_not_shrill() {
    for kind in kinds() {
        let x = loud(kind);
        let mut filter = Filter::new(8_000.0, 0.7);
        let high: Vec<f32> = x
            .iter()
            .map(|v| {
                let parts = filter.step(*v);
                v - parts.low - parts.band
            })
            .collect();
        let share = (rms(&high) / rms(x)).powi(2);
        assert!(share < 0.1, "{kind:?} {share}");
    }
}

/// 種類ごとに違う音になる。
#[test]
fn kinds_sound_different() {
    for a in kinds() {
        for b in kinds().filter(|b| *b != a) {
            let (x, y) = (loud(a), loud(b));
            let n = x.len().min(y.len());
            let dot: f32 = x.iter().zip(y).map(|(p, q)| p * q).sum();
            let likeness = dot.abs() / (rms(&x[..n]) * rms(&y[..n]) * n as f32);
            assert!(likeness < 0.2, "{a:?} {b:?} {likeness}");
        }
    }
}

/// 同じ引数からは同じ波形ができる。雑音を使う音は、種を変えると変わる。
#[test]
fn seed_decides_the_noise() {
    for kind in kinds() {
        assert_eq!(render(kind, 60, 5), render(kind, 60, 5), "{kind:?}");
    }
    for kind in [SoundKind::Pop, SoundKind::DrumRoll] {
        assert_ne!(render(kind, 60, 5), render(kind, 60, 6), "{kind:?}");
    }
}

/// 破裂音: 鳴った瞬間がいちばん大きく、余韻が小さく残る。
#[test]
fn pop_bursts_then_rustles() {
    let x = loud(SoundKind::Pop);
    assert_eq!(max_abs(span(x, 0.0, 0.015)), max_abs(x));
    let rustle = max_abs(span(x, 0.3, 0.8));
    assert!(rustle > 0.005 && rustle < 0.1 * max_abs(x), "{rustle}");
}

/// ファンファーレ: 2〜3 秒。駆け上がりより、最後に伸ばす和音のほうが大きい。
#[test]
fn fanfare_ends_with_a_held_chord() {
    let x = loud(SoundKind::Fanfare);
    let length = seconds(x.len());
    assert!((2.0..=3.0).contains(&length), "{length}");
    assert!(rms(span(x, 1.4, 2.2)) > 1.2 * rms(span(x, 0.0, 0.4)));
}

/// チャイム: 最後の一音のあとは、鳴らし直しや濁りがなく、なめらかに消えていく。
#[test]
fn chime_rings_down() {
    let x = loud(SoundKind::Chime);
    let levels: Vec<f32> = (0..5)
        .map(|i| 0.5 + 0.5 * i as f32)
        .map(|at| rms(span(x, at, at + 0.5)))
        .collect();
    assert!(levels.windows(2).all(|w| w[1] < 0.75 * w[0]), "{levels:?}");
}

/// ドラムロール: だんだん大きくなり、締めの一打がいちばん大きい。
#[test]
fn drum_roll_builds_up_to_the_crash() {
    let x = loud(SoundKind::DrumRoll);
    let levels =
        [(0.0, 0.5), (0.5, 1.0), (1.0, 1.7), (1.75, 1.9)].map(|(from, to)| rms(span(x, from, to)));
    assert!(levels.windows(2).all(|w| w[1] > 1.2 * w[0]), "{levels:?}");
}

/// 電子音: 低い音から高い音へ上がる。
#[test]
fn beep_rises() {
    let x = loud(SoundKind::Beep);
    let (first, last) = (pitch(span(x, 0.01, 0.06)), pitch(span(x, 0.52, 0.62)));
    assert!((first - hz(67)).abs() < 25.0, "{first}");
    assert!((last - hz(84)).abs() < 25.0, "{last}");
}

/// 雑音は 0 以上 1 未満で、偏らない。
#[test]
fn noise_is_uniform() {
    let mut noise = Rng::new(u64::MAX);
    let values: Vec<f32> = (0..20_000).map(|_| noise.unit()).collect();
    assert!(values.iter().all(|v| (0.0..1.0).contains(v)));
    let mean = values.iter().sum::<f32>() / values.len() as f32;
    assert!((mean - 0.5).abs() < 0.01, "{mean}");
}

/// 漸化式で作る減衰音の、音程と減衰が指定どおりになる。
#[test]
fn ring_matches_pitch_and_fade() {
    for (hz, fade) in [(62.0, 0.5), (1_000.0, 0.2), (7_000.0, 0.1)] {
        let mut out = silence(fade * 3.0);
        ring(&mut out, hz, 1.0, fade);
        let measured = pitch(&out[..samples(fade)]);
        assert!((measured - hz).abs() < 1.5 / fade, "{hz} {measured}");
        let fell = rms(span(&out, fade, 2.0 * fade)) / rms(span(&out, 0.0, fade));
        assert!((fell - (-1.0_f32).exp()).abs() < 0.02, "{hz} {fell}");
    }
}

/// 仕上げは、空、無音、両端の処理より短い音でも panic せず、NaN を出さない。
#[test]
fn finish_handles_degenerate_buffers() {
    for mut buffer in [vec![], vec![0.0], vec![0.0; 100], vec![1.0], vec![1.0; 3]] {
        let len = buffer.len();
        finish(&mut buffer, 0.7);
        assert_eq!(buffer.len(), len);
        assert!(buffer.iter().all(|x| x.abs() <= 0.7), "{buffer:?}");
    }
}

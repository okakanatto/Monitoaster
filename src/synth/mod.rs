//! 効果音の波形合成。exe を小さく保つため、音声の素材ファイルを持たず、波形を計算で作る。
//!
//! 作った波形は WAV 形式(PCM 16ビット、モノラル)のバイト列で返し、audio がメモリから鳴らす。
//! 職場で鳴っても耳障りにならないよう、高い成分を抑え、立ち上がりと減衰を自然にする。
//!
//! 種類ごとの関数が、雑音(`hiss`)、減衰する正弦波(`ring`)、倍音を重ねた波形(`Wave`)の3つの部品を
//! 重ね、最後に両端と音量をそろえる。途中の計算は 1.0 を目安にした浮動小数で行い、最後に最大値で割るので、
//! 重ねすぎても音は割れない。OS に依存しない。
//!
//! 種類ごとの大きさ、減衰の秒数、フィルターの周波数は、それらしい音になるように合わせた値で、計算の根拠はない。
//! 理由のある値には、その場に理由を書く。

#![forbid(unsafe_code)]

use std::f32::consts::TAU;

use crate::random::Rng;
use crate::types::SoundKind;

/// 標本化周波数(Hz)。
pub const SAMPLE_RATE: u32 = 44_100;

/// [`SAMPLE_RATE`] の計算用。
const RATE: f32 = SAMPLE_RATE as f32;

/// WAV ヘッダーの大きさ(バイト)。
const HEADER_BYTES: usize = 44;

/// 1標本のバイト数(16ビット、モノラル)。
const SAMPLE_BYTES: u16 = 2;

/// 効果音を WAV 形式で作る。[`SoundKind::Wav`] (利用者のファイル)のときは空を返す。
///
/// `volume` は 0〜100(%)。同じ引数からは同じ波形ができる(`seed` は雑音の種)。
pub fn render(kind: SoundKind, volume: u8, seed: u64) -> Vec<u8> {
    let mut noise = Rng::new(seed);
    let mut mix = match kind {
        SoundKind::Pop => pop(&mut noise),
        SoundKind::Fanfare => fanfare(),
        SoundKind::Chime => chime(&mut noise),
        SoundKind::DrumRoll => drum_roll(&mut noise),
        SoundKind::Beep => beep(),
        SoundKind::Wav => return Vec::new(),
    };
    // 電子音は休みなく鳴り続けるので、最大値が同じだとほかの音よりうるさく聞こえる。
    let balance = if kind == SoundKind::Beep { 0.65 } else { 1.0 };
    finish(&mut mix, peak(volume) * balance);
    to_wav(&mix)
}

/// 音量(%)ごとの最大値。100 で -3 dBFS、60 でおよそ -10 dBFS、0 で無音。
///
/// 耳の感じ方に合わせて、小さい側をなだらかにする。スライダーを動かした分だけ変わって聞こえるように。
fn peak(volume: u8) -> f32 {
    0.708 * (f32::from(volume.min(100)) / 100.0).powf(1.6)
}

// ---- 種類ごとの音 ----

/// 破裂音。鋭い立ち上がりの雑音、低い胴鳴り、紙がぱらつく余韻の3つを重ねる。
fn pop(noise: &mut Rng) -> Vec<f32> {
    let mut out = silence(1.3);

    // 「パン」。速い減衰と遅い減衰を重ね、火薬の一瞬の強さと、部屋に広がる音の両方を出す。
    // 5kHz より上は削る。残すと、紙の筒の音ではなく「シャッ」という金属的な音になる。
    // 1kHz あたりを足すのは、小さなスピーカーでも破裂の太さが伝わるようにするため。
    let mut soften = Filter::new(5_000.0, 0.6);
    let mut body = Filter::new(1_000.0, 0.7);
    for (i, x) in part(&mut out, 0.0, 0.3).iter_mut().enumerate() {
        let t = seconds(i);
        let white = noise.signed();
        let crack = soften.step(white).low * (1.2 * decay(t, 0.005) + 0.5 * decay(t, 0.026));
        let thick = body.step(white).band * (2.4 * decay(t, 0.012) + decay(t, 0.04));
        *x = attack(t, 0.0002) * (crack + thick);
    }

    // 胴鳴り。音程を下げながら減衰させると、筒が鳴る「ポン」になる。
    let mut phase = 0.0;
    for (i, x) in part(&mut out, 0.0, 0.3).iter_mut().enumerate() {
        let t = seconds(i);
        phase += (150.0 + 210.0 * decay(t, 0.014)) / RATE;
        *x += 0.55 * (TAU * phase).sin() * decay(t, 0.026);
    }
    saturate(&mut out, 2.0);

    // 紙テープと紙吹雪。短い擦れ音を、だんだんまばらに散らす。
    let mut at = 0.06;
    while at < 1.0 {
        let gain = 0.5 * decay(at, 0.36) * (0.25 + 0.75 * noise.unit());
        let center = 1_400.0 + 2_400.0 * noise.unit();
        let fade = 0.003 + 0.008 * noise.unit();
        let rustle = part(&mut out, at, 0.05);
        hiss(rustle, Filter::new(center, 1.2), noise, |t| {
            gain * (attack(t, 0.0008) * decay(t, fade))
        });
        at += 0.006 + 0.05 * at * (0.4 + 1.2 * noise.unit());
    }

    reverb(&mut out, 0.12, 0.66);
    out
}

/// ファンファーレ。金管風に駆け上がり、和音を4つ続けて終わる。
///
/// ヘ長調の I、IV、V、I。いちばん高い音を 700Hz ほどに抑え、トランペットよりホルンに近い
/// 柔らかさにする。
fn fanfare() -> Vec<f32> {
    /// (始まり、長さ、鳴らす音)。時間は秒、音は MIDI の番号で、先頭が旋律。
    const SCORE: [(f32, f32, &[u8]); 7] = [
        (0.00, 0.11, &[60]),
        (0.14, 0.11, &[65, 60]),
        (0.28, 0.11, &[69, 65]),
        (0.42, 0.33, &[72, 69, 65, 53]),
        (0.84, 0.15, &[74, 70, 65, 58]),
        (1.05, 0.15, &[76, 72, 67, 60]),
        (1.26, 0.95, &[77, 72, 69, 65, 53]),
    ];
    let horn = Horn::new();
    let mut out = silence(2.9);
    for (at, length, notes) in SCORE {
        for (i, &note) in notes.iter().enumerate() {
            // 和音は、旋律を邪魔しない大きさにする。
            let gain = if i == 0 { 1.0 } else { 0.5 };
            // 波の山が一斉に重ならないよう、始まりの位置をずらす。乱数にはしない。鳴らすたびに
            // 旋律の大きさが変わってしまうため。
            let phase = (0.29 * i as f32).fract();
            horn.play(tail(&mut out, at), length, hz(note), gain, phase);
        }
    }
    reverb(&mut out, 0.2, 0.78);
    out
}

/// チャイム。澄んだベルを、下から3音(ソ、ド、ミ)。
fn chime(noise: &mut Rng) -> Vec<f32> {
    /// 部分音の(音程の倍率、大きさ、減衰の秒数)。
    ///
    /// 金属の棒の振動は整数倍にならない(2.76 倍、5.40 倍)。高いほど早く消えるのも本物に合わせる。
    /// ごく近い2つ(1 と 1.0025)のうなりで、響きがゆっくり揺れる。
    const PARTIALS: [(f32, f32, f32); 7] = [
        (0.5, 0.10, 0.70),
        (1.0, 1.00, 0.62),
        (1.0025, 0.30, 0.70),
        (2.0, 0.16, 0.36),
        (2.756, 0.24, 0.20),
        (5.404, 0.09, 0.07),
        (8.933, 0.03, 0.03),
    ];
    let mut out = silence(3.0);
    for (at, note, gain) in [(0.0, 79, 0.85), (0.2, 84, 0.9), (0.4, 88, 1.0)] {
        for (ratio, level, fade) in PARTIALS {
            ring(tail(&mut out, at), hz(note) * ratio, gain * level, fade);
        }
        // 木のばちが当たる「コッ」。これがないと電子音に聞こえる。
        let mallet = part(&mut out, at, 0.03);
        hiss(mallet, Filter::new(1_800.0, 1.0), noise, |t| {
            0.35 * gain * (attack(t, 0.0006) * decay(t, 0.004))
        });
    }
    reverb(&mut out, 0.14, 0.8);
    out
}

/// ドラムロール。小太鼓の細かい打音がだんだん大きくなり、最後に大太鼓とシンバルで締める。
fn drum_roll(noise: &mut Rng) -> Vec<f32> {
    /// 締めの一打の時刻(秒)。
    const END: f32 = 1.75;
    let mut out = silence(3.6);

    let mut at = 0.01;
    let mut left = false;
    while at < END - 0.05 {
        let progress = at / END;
        let accent = if left { 0.85 } else { 1.0 };
        let gain = (0.16 + 0.74 * progress * progress) * accent * (0.9 + 0.2 * noise.unit());
        snare(tail(&mut out, at), gain, noise);
        left = !left;
        // 1秒に18打から26打へ。わずかなむらを入れ、機械的に聞こえないようにする。
        at += (0.94 + 0.12 * noise.unit()) / (18.0 + 8.0 * progress);
    }

    let end = tail(&mut out, END);
    snare(end, 1.1, noise);
    ring(end, 72.0, 0.45, 0.13);
    ring(end, 118.0, 0.3, 0.08);
    cymbal(end, noise);
    reverb(&mut out, 0.14, 0.76);
    // 締めの一打だけが飛び抜けると、最大値をそろえたときにロールが聞こえなくなる。
    saturate(&mut out, 1.4);
    out
}

/// 電子音。柔らかい矩形波の、短い上昇フレーズ。
fn beep() -> Vec<f32> {
    /// 1音の間隔(秒)。
    const STEP: f32 = 0.085;
    let wave = Wave::square();
    let mut out = silence(1.3);
    let notes = [67, 72, 76, 72, 76, 79, 84];
    for (i, &note) in notes.iter().enumerate() {
        let at = STEP * i as f32;
        let last = i + 1 == notes.len();
        let (length, fade) = if last {
            (0.36, 0.13)
        } else {
            (STEP * 0.8, 0.05)
        };
        // 本体と、後ろで小さく返るこだま2つ。
        for (delay, gain) in [(0.0, 1.0), (0.17, 0.22), (0.34, 0.07)] {
            let out = tail(&mut out, at + delay);
            wave.play(out, length, hz(note), gain, fade);
        }
    }
    out
}

// ---- 楽器 ----

/// 金管風の音色。大きく吹くほど高い倍音が増える性質を、暗い波形と明るい波形を混ぜて作る。
struct Horn {
    dark: Wave,
    bright: Wave,
}

impl Horn {
    fn new() -> Self {
        Self {
            dark: Wave::new(&[1.0, 0.45, 0.2, 0.08, 0.03]),
            bright: Wave::new(&[
                0.8, 0.9, 0.75, 0.55, 0.42, 0.28, 0.18, 0.12, 0.07, 0.04, 0.02,
            ]),
        }
    }

    /// 1音を足す。`length` は息を止めるまでの秒数で、余韻は含まない。`phase` は波形の始まりの位置。
    fn play(&self, out: &mut [f32], length: f32, pitch: f32, gain: f32, mut phase: f32) {
        /// 音程と息の強さを更新する間隔(標本)。
        const BLOCK: usize = 32;
        let mut breath = 0.0;
        for (block, chunk) in out.chunks_mut(BLOCK).enumerate() {
            let t = seconds(block * BLOCK);
            // 吹き始めを強く、いったん引いてから、ゆっくりふくらませる。離したら素早く消す。
            let (target, speed) = if t < 0.05 {
                (1.1, 0.018)
            } else if t < length {
                (0.72 + 0.28 * (t - 0.05), 0.07)
            } else {
                (0.0, 0.045)
            };
            if t > length && breath < 1e-3 {
                break;
            }
            // 吹き始めは音程が少し低い。長い音だけ、遅れてわずかに揺らす(ビブラート)。
            let scoop = 1.0 - 0.012 * decay(t, 0.025);
            let sway = 0.0045 * ((t - 0.25) / 0.4).clamp(0.0, 1.0) * (TAU * 5.2 * t).sin();
            let step = pitch * (scoop + sway) / RATE;
            let follow = 1.0 / (speed * RATE);
            for x in chunk {
                breath += (target - breath) * follow;
                let bright = breath * breath * 0.8;
                let tone = self.dark.at(phase) * (1.0 - bright) + self.bright.at(phase) * bright;
                *x += gain * breath * tone;
                phase = (phase + step).fract();
            }
        }
    }
}

/// 小太鼓の1打。胴の音に、裏に張った響き線の「ザッ」を重ねる。
fn snare(out: &mut [f32], gain: f32, noise: &mut Rng) {
    ring(out, 186.0, 0.45 * gain, 0.028);
    ring(out, 331.0, 0.25 * gain, 0.018);
    let wires = part(out, 0.0, 0.16);
    hiss(wires, Filter::new(2_600.0, 0.7), noise, |t| {
        gain * (attack(t, 0.0007) * (0.9 * decay(t, 0.012) + 0.5 * decay(t, 0.032)))
    });
}

/// シンバルの1打。ばらばらな音程の金属音を多数重ね、雑音のしぶきを添える。
fn cymbal(out: &mut [f32], noise: &mut Rng) {
    const MODES: usize = 44;
    for i in 0..MODES {
        // 500Hz から 7kHz までに散らす。低いものを大きくすると銅鑼に、高いものを長く残すと耳に
        // 刺さる音になるので、まん中を大きく、高いほど早く消す。
        let place = (i as f32 + noise.unit()) / MODES as f32;
        let pitch = 500.0 * (place * 2.64).exp();
        let gain = 0.02 + 0.2 * place * (1.0 - place);
        ring(out, pitch, gain, 0.55 - 0.33 * place);
    }
    hiss(out, Filter::new(4_200.0, 0.6), noise, |t| {
        attack(t, 0.002) * (0.5 * decay(t, 0.05) + 0.22 * decay(t, 0.34))
    });
}

// ---- 部品 ----

/// 雑音を、フィルターを通して足す。`level` は、始まりからの秒数での大きさ。
fn hiss(out: &mut [f32], mut filter: Filter, noise: &mut Rng, level: impl Fn(f32) -> f32) {
    for (i, x) in out.iter_mut().enumerate() {
        *x += level(seconds(i)) * filter.step(noise.signed()).band;
    }
}

/// 1周期ぶんの波形の表。標本ごとに倍音を足し合わせると遅いので、先に作っておく。
struct Wave([f32; Wave::SIZE + 1]);

impl Wave {
    const SIZE: usize = 1024;

    /// 倍音の大きさ(先頭が基音)から作る。最大値は 1 にそろえる。
    fn new(harmonics: &[f32]) -> Self {
        // 末尾に先頭と同じ値を置き、補間で折り返しを考えずに済ませる。
        let mut table = [0.0; Self::SIZE + 1];
        for (i, x) in table.iter_mut().enumerate() {
            let angle = TAU * i as f32 / Self::SIZE as f32;
            *x = (1u16..)
                .zip(harmonics)
                .map(|(n, level)| level * (angle * f32::from(n)).sin())
                .sum();
        }
        normalize(&mut table, 1.0);
        Self(table)
    }

    /// 角を丸めた矩形波。奇数の倍音を、本来(1/n)より急に小さくする。
    fn square() -> Self {
        Self::new(&[1.0, 0.0, 0.24, 0.0, 0.09, 0.0, 0.04, 0.0, 0.018])
    }

    /// 位相(0 以上 1 未満)の値。
    fn at(&self, phase: f32) -> f32 {
        let place = phase * Self::SIZE as f32;
        let i = (place as usize).min(Self::SIZE - 1);
        let (a, b) = (self.0[i], self.0[i + 1]);
        a + (b - a) * (place - i as f32)
    }

    /// 1音を足す。`length` は止めるまでの秒数、`fade` は大きさが 1/e になるまでの秒数。
    fn play(&self, out: &mut [f32], length: f32, pitch: f32, gain: f32, fade: f32) {
        /// 大きさが目標に近づく速さ(1標本あたりの割合)。約3ミリ秒かけて追わせる。始めと終わりで急に
        /// 変えると、「プツッ」と鳴る。
        const FOLLOW: f32 = 0.008;
        let step = pitch / RATE;
        let end = samples(length);
        let (mut phase, mut level) = (0.0, 0.0);
        for (i, x) in out.iter_mut().enumerate() {
            let target = if i < end {
                decay(seconds(i), fade)
            } else {
                0.0
            };
            level += (target - level) * FOLLOW;
            if i > end && level < 1e-4 {
                break;
            }
            *x += gain * level * self.at(phase);
            phase = (phase + step).fract();
        }
    }
}

/// 2次のフィルター。低い成分と、`cutoff`(Hz)のまわりの成分を取り出す。`q` は山の鋭さ。
///
/// 積分器を2つつなぐ方式(状態変数型)を、台形積分で計算する。`cutoff` が高くても、狙った周波数からずれず、
/// 発散もしない。
struct Filter {
    /// 積分1回で足す割合。`cutoff` から決まる。
    gain: f32,
    /// 山を抑える強さ(1/`q`)。
    damping: f32,
    /// 次の値を、1つの割り算で解くための係数。
    solve: f32,
    /// 2つの積分器にたまっている値。
    low: f32,
    band: f32,
}

/// [`Filter`] の出力。
struct Filtered {
    /// 低い成分。
    low: f32,
    /// `cutoff` のまわりの成分。`cutoff` ちょうどの音が、そのままの大きさで残る。
    band: f32,
}

impl Filter {
    fn new(cutoff: f32, q: f32) -> Self {
        let gain = (TAU / 2.0 * cutoff / RATE).tan();
        let damping = 1.0 / q;
        Self {
            gain,
            damping,
            solve: 1.0 / (1.0 + gain * (gain + damping)),
            low: 0.0,
            band: 0.0,
        }
    }

    fn step(&mut self, x: f32) -> Filtered {
        let band = self.solve * (self.band + self.gain * (x - self.low));
        let low = self.low + self.gain * band;
        self.band = 2.0 * band - self.band;
        self.low = 2.0 * low - self.low;
        Filtered {
            low,
            band: self.damping * band,
        }
    }
}

/// 減衰する正弦波を足す。`fade` は大きさが 1/e になるまでの秒数。
///
/// 三角関数を標本ごとに呼ばず、直前の2標本から次を求める。シンバルのように何十本も重ねるため。
fn ring(out: &mut [f32], pitch: f32, gain: f32, fade: f32) {
    // 低い音では係数が 2 に近く、f32 だと桁落ちで音程がずれる。
    let angle = f64::from(TAU * pitch / RATE);
    let shrink = (-1.0 / f64::from(fade * RATE)).exp();
    let (a, b) = (2.0 * shrink * angle.cos(), shrink * shrink);
    let (mut previous, mut current) = (0.0, f64::from(gain) * shrink * angle.sin());
    // 1/1000(-60dB)より小さくなったら打ち切る。
    for x in out.iter_mut().take(samples(fade * 7.0)) {
        *x += previous as f32;
        (previous, current) = (current, a * current - b * previous);
    }
}

/// 部屋の響きを足す。`wet` は響きの大きさ、`feedback` は長さ(1 に近いほど長い)。
///
/// 長さの違うこだま4つを並べ、向きを散らす段を2つ通す(Schroeder の方式)。
fn reverb(out: &mut [f32], wet: f32, feedback: f32) {
    /// こだまと、向きを散らす段の間隔(標本)。互いに素な長さにして、響きに音程が付くのを避ける。
    const ECHOES: [usize; 4] = [1_117, 1_277, 1_423, 1_559];
    const DIFFUSERS: [usize; 2] = [557, 223];
    /// 壁に当たるたびに、高い成分が失われる。1 なら失われない。
    const BRIGHTNESS: f32 = 0.6;
    /// 散らす強さ。
    const DIFFUSION: f32 = 0.5;
    let mut echoes = ECHOES.map(|n| (vec![0.0; n], 0, 0.0));
    let mut diffusers = DIFFUSERS.map(|n| (vec![0.0; n], 0));
    for x in out {
        let mut sum = 0.0;
        for (line, i, damped) in &mut echoes {
            let echo = line[*i];
            *damped += (echo - *damped) * BRIGHTNESS;
            line[*i] = *x + *damped * feedback;
            *i = (*i + 1) % line.len();
            sum += echo;
        }
        for (line, i) in &mut diffusers {
            let held = line[*i];
            let stored = sum + held * DIFFUSION;
            line[*i] = stored;
            *i = (*i + 1) % line.len();
            sum = held - stored * DIFFUSION;
        }
        *x += sum * wet;
    }
}

/// 大きい部分を丸めて抑える。瞬間の鋭さより、音の太さを前に出す。`drive` が大きいほど強く抑える。
fn saturate(out: &mut [f32], drive: f32) {
    for x in out {
        *x = (*x * drive).tanh();
    }
}

/// 仕上げ。直流成分を除き、両端をなめらかに 0 にして、最大値を `peak` にそろえる。
fn finish(out: &mut [f32], peak: f32) {
    // 25Hz より下は聞こえず、スピーカーに負担をかけるだけなので除く。
    let keep = 1.0 - TAU * 25.0 / RATE;
    let (mut before, mut level) = (0.0, 0.0);
    for x in out.iter_mut() {
        level = keep * (level + *x - before);
        before = *x;
        *x = level;
    }
    // 端が 0 でないと、鳴り始めと終わりに「プツッ」と鳴る。頭は鋭さを損なわない短さにする。
    let (head, foot) = (samples(0.0004), samples(0.12));
    for (i, x) in out.iter_mut().take(head).enumerate() {
        *x *= i as f32 / head as f32;
    }
    for (i, x) in out.iter_mut().rev().take(foot).enumerate() {
        let ratio = i as f32 / foot as f32;
        *x *= ratio * ratio * (3.0 - 2.0 * ratio);
    }
    normalize(out, peak);
}

/// 絶対値の最大を `peak` にそろえる。
fn normalize(out: &mut [f32], peak: f32) {
    let max = out.iter().fold(0.0, |max: f32, x| max.max(x.abs()));
    if max > 0.0 {
        let gain = peak / max;
        out.iter_mut().for_each(|x| *x *= gain);
    }
}

/// 16ビットの標本にして、WAV のヘッダーを付ける。
fn to_wav(mix: &[f32]) -> Vec<u8> {
    // 長さは4秒までなので、大きさは u32 に収まる。
    let data_bytes = mix.len() as u32 * u32::from(SAMPLE_BYTES);
    let mut wav = Vec::with_capacity(HEADER_BYTES + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(HEADER_BYTES as u32 - 8 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // fmt チャンクの大きさ
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // モノラル
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * u32::from(SAMPLE_BYTES)).to_le_bytes());
    wav.extend_from_slice(&SAMPLE_BYTES.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_BYTES * 8).to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for x in mix {
        let sample = (x * f32::from(i16::MAX)).round() as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

/// 秒を標本数にする。
fn samples(seconds: f32) -> usize {
    (seconds * RATE) as usize
}

/// 標本の位置を秒にする。
fn seconds(index: usize) -> f32 {
    index as f32 / RATE
}

/// 無音のバッファ。
fn silence(seconds: f32) -> Vec<f32> {
    vec![0.0; samples(seconds)]
}

/// `at` 秒から後ろ。長さを超える時刻なら空。
fn tail(out: &mut [f32], at: f32) -> &mut [f32] {
    let start = samples(at).min(out.len());
    &mut out[start..]
}

/// `at` 秒から、長くて `length` 秒分。
fn part(out: &mut [f32], at: f32, length: f32) -> &mut [f32] {
    let out = tail(out, at);
    let end = samples(length).min(out.len());
    &mut out[..end]
}

/// 指数で減る大きさ。`t` が 0 で 1、`fade` で 1/e になる。
fn decay(t: f32, fade: f32) -> f32 {
    (-t / fade).exp()
}

/// 立ち上がる大きさ。`t` が 0 で 0、`rise` を過ぎるころに 1 に近づく。
fn attack(t: f32, rise: f32) -> f32 {
    1.0 - decay(t, rise)
}

/// MIDI の音の番号(69 が 440Hz)を周波数にする。
fn hz(note: u8) -> f32 {
    440.0 * ((f32::from(note) - 69.0) / 12.0).exp2()
}

#[cfg(test)]
mod tests;

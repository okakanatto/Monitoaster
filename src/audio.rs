//! 効果音の再生。app が通知や「再生」のときに使う。波形は synth が合成し、利用者の WAV は wavfile が検査する。
//!
//! 波形はファイルに書かず、メモリに置いたまま PlaySound で鳴らす(Win32 の呼び出しは platform を通す)。
//! 利用者が選んだ WAV は信頼せず、wavfile の検査を通ったものだけを渡す。

#![forbid(unsafe_code)]

use crate::config::Sound;
use crate::platform::{MemorySound, is_remote_drive};
use crate::synth;
use crate::types::SoundKind;
use crate::wavfile::{self, WavError};

/// WAV ファイルを使えないときに、代わりに鳴らす音。
const SPARE: SoundKind = SoundKind::Fanfare;

/// 効果音を1つずつ鳴らす。この値を捨てると、音も止まる。
#[derive(Debug, Default)]
pub struct Player {
    playing: Option<MemorySound>,
}

impl Player {
    pub fn new() -> Self {
        Self::default()
    }

    /// 設定の音を鳴らす。前の音は止める。`enabled` は見ない(呼ぶ側が判断する)。音量は合成した音にだけ
    /// 効く(WAV ファイルはそのまま鳴らす)。`seed` は雑音の種。
    ///
    /// WAV ファイルを使えないときは、代わりの音(`SPARE`)を鳴らして理由を返す。通知に気付けないより、
    /// 違う音が鳴る方がよい。音の出る装置がないときは、何も起きない。
    pub fn play(&mut self, sound: &Sound, seed: u64) -> Result<(), WavError> {
        self.stop();
        let synthesize = |kind| MemorySound::play(synth::render(kind, sound.volume, seed));
        if sound.kind != SoundKind::Wav {
            self.playing = synthesize(sound.kind);
            return Ok(());
        }
        let loaded = load_wav(&sound.wav_path);
        let usable = loaded.as_ref().map(|_| ()).map_err(|error| *error);
        self.playing = loaded.ok().and_then(MemorySound::play);
        if self.playing.is_some() {
            return Ok(());
        }
        self.playing = synthesize(SPARE);
        // 検査を通っても、形式によっては Windows が再生できない。代わりの音も鳴らないなら、装置がないだけ。
        usable.and(match self.playing {
            Some(_) => Err(WavError::Unplayable),
            None => Ok(()),
        })
    }

    pub fn stop(&mut self) {
        self.playing = None;
    }
}

/// WAV ファイルのパスが使えるかを、中身を読んで確かめる(入力欄の下に理由を出すため)。
pub fn check_wav(path: &str) -> Result<(), WavError> {
    load_wav(path).map(drop)
}

/// パスの形を確かめてから読む。ネットワーク上のパスは、開くだけで接続してしまうため。
fn load_wav(path: &str) -> Result<Vec<u8>, WavError> {
    let path = wavfile::check_path(path, is_remote_drive)?;
    wavfile::load(&path)
}

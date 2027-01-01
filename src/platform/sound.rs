//! メモリに置いた WAV の再生(PlaySound)。
//!
//! audio が、合成した効果音と、利用者が選んだ WAV ファイルを鳴らすのに使う。

use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::core::PCWSTR;

use crate::wavfile;

/// 鳴っている(か、鳴り終わった)音。捨てると止める。
///
/// PlaySound は同時に1つしか鳴らせないので、これも同時に1つだけ持つこと。
#[derive(Debug)]
pub struct MemorySound {
    /// 鳴り終わるまで OS が読むので、止めるまで変えない。
    data: Vec<u8>,
}

impl MemorySound {
    /// WAV 形式のバイト列を鳴らし始める。待たずに戻る。
    ///
    /// 鳴らせなければ(音の出る装置がない、WAV 形式でないなど)`None`。
    pub fn play(data: Vec<u8>) -> Option<Self> {
        if !wavfile::is_playable(&data) {
            return None;
        }
        // 作ってから鳴らす。鳴らせなかったときも、Drop で止めてから領域を手放す。
        let sound = Self { data };
        let name = PCWSTR(sound.data.as_ptr().cast());
        let flags = SND_MEMORY | SND_ASYNC | SND_NODEFAULT;
        // SAFETY: SND_MEMORY のとき、name は文字列ではなくメモリ上の WAV を指す。data は sound が
        // 持っていて、止める(Drop)まで動かず、変わらない(Vec の中身は、sound を移しても動かない)。
        // OS は中に書いてある大きさを頼りに読むが、どれも実際の長さに収まることは、is_playable で確かめてある。
        let playing = unsafe { PlaySoundW(name, None, flags) }.as_bool();
        playing.then_some(sound)
    }
}

impl Drop for MemorySound {
    fn drop(&mut self) {
        // SAFETY: 名前に NULL を渡すと、鳴っている音を止め、止まってから戻る。
        let _ = unsafe { PlaySoundW(PCWSTR::null(), None, Default::default()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth;
    use crate::types::SoundKind;

    /// OS が範囲の外を読まないよう、形の合わないデータは渡さない。
    #[test]
    fn malformed_data_is_not_played() {
        let mut cut = synth::render(SoundKind::Beep, 20, 1);
        cut.pop();
        assert!(MemorySound::play(cut).is_none());
        assert!(MemorySound::play(Vec::new()).is_none());
    }
}

//! 画面の取り込み。監視ワーカー(watch)が、範囲の画素を GDI の BitBlt で読むのに使う。
//!
//! 毎回作り直さずに済むよう、取り込み先の画像([`DibSurface`])を1枚持ち、使い回す。画素の並びは detect の
//! `Frame` にそのまま渡せる。
//!
//! 画面の内容を残さないよう、画素はメモリ上だけに置く。[`ScreenCapture`] を捨てると消える。

use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};
use windows::core::{Error, Result};

use super::gdi::DibSurface;

/// 画面の矩形を BGRA で取り込む道具。
pub struct ScreenCapture {
    surface: DibSurface,
}

impl ScreenCapture {
    /// 幅 `width`、高さ `height`(物理ピクセル)の取り込み先を用意する。
    pub fn new(width: i32, height: i32) -> Result<Self> {
        let surface = DibSurface::new(None, width, height)?;
        Ok(Self { surface })
    }

    /// 幅(物理ピクセル)。
    pub fn width(&self) -> i32 {
        self.surface.width()
    }

    /// 高さ(物理ピクセル)。
    pub fn height(&self) -> i32 {
        self.surface.height()
    }

    /// 画面座標 (`left`, `top`) から幅×高さを取り込み、画素を返す。
    ///
    /// CAPTUREBLT は付けない(DWM の下では、付けなくてもレイヤードウィンドウが写る)。
    /// 画面の外の部分は不定。
    pub fn capture(&mut self, left: i32, top: i32) -> Result<&[u8]> {
        // SAFETY: None を渡すと画面全体の DC を返す。下で ReleaseDC する。
        let screen = unsafe { GetDC(None) };
        if screen.is_invalid() {
            return Err(Error::from_thread());
        }
        // SAFETY: 転送先は取り込み先の画像のメモリ DC、転送元は画面の DC。大きさは画像と同じ。
        let copied = unsafe {
            BitBlt(
                self.surface.dc(),
                0,
                0,
                self.width(),
                self.height(),
                Some(screen),
                left,
                top,
                SRCCOPY,
            )
        };
        // SAFETY: 上で GetDC(None) した DC を返す。
        unsafe { ReleaseDC(None, screen) };
        copied?;
        Ok(self.surface.pixels())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 取り込み先を作り、画面から取り込める(画面がない環境では BitBlt の失敗も許す)。
    #[test]
    fn captures_into_buffer_of_expected_size() {
        let mut capture = ScreenCapture::new(16, 8).expect("取り込み先");
        assert_eq!((capture.width(), capture.height()), (16, 8));
        if let Ok(pixels) = capture.capture(0, 0) {
            assert_eq!(pixels.len(), 16 * 8 * 4);
        }
        assert!(ScreenCapture::new(0, 8).is_err());
    }
}

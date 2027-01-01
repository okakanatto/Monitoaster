//! 単体試験だけで使う道具。platform と、それを使うモジュールの試験が使う。

use std::ptr::without_provenance_mut;

use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
    DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, FW_NORMAL, FillRect,
    OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
};
use windows::Win32::UI::WindowsAndMessaging::{GetPropW, SendMessageW, SetPropW};
use windows::core::{HSTRING, Interface, PCWSTR, Result, w};

use super::Window;
use super::canvas::{Canvas, Tools};
use super::gdi::DibSurface;
use super::graphics::{
    create_d2d_context, create_d2d_device, create_d2d_factory, create_d3d_device,
    create_target_bitmap, dxgi_device,
};

/// 自分のウィンドウに、OS と同じように「送る」(その場で処理され、戻るまで待つ)。
pub(crate) fn send_for_test(window: Window, message: u32, wparam: usize) {
    // SAFETY: 自分のウィンドウに値を渡すだけ。lparam は 0 で、ポインターを含まない。
    unsafe { SendMessageW(window.hwnd(), message, Some(WPARAM(wparam)), None) };
}

/// 自分のウィンドウの印。付けると、ほかのアプリのものとして扱う。
const OTHER_APP: PCWSTR = w!("Monitoaster.Test.OtherApp");

/// `window` を、ほかのアプリのウィンドウの代わりに使う。自分のウィンドウは監視先に選ばれないため。
pub(crate) fn play_other_app(window: Window) {
    // SAFETY: 名前は NUL 終端の定数。値は印になるだけで、ハンドルやポインターとしては使われない。
    unsafe {
        SetPropW(
            window.hwnd(),
            OTHER_APP,
            Some(HANDLE(without_provenance_mut(1))),
        )
    }
    .expect("印");
}

/// [`play_other_app`] を呼んだウィンドウか。
pub(super) fn plays_other_app(hwnd: HWND) -> bool {
    // SAFETY: 名前は NUL 終端の定数。もうないウィンドウなら空が返る。
    !unsafe { GetPropW(hwnd, OTHER_APP) }.is_invalid()
}

/// Windows が ClearType で1行の文字を描いた絵。幅、高さ、画素(B, G, R, X)を返す。`face` は、書体の名前と文字の高さ。
pub(crate) fn text_picture(
    text: &str,
    (face, height): (&str, i32),
    back: [u8; 3],
    fore: [u8; 3],
) -> (u32, u32, Vec<u8>) {
    let color = |[r, g, b]: [u8; 3]| COLORREF(u32::from_le_bytes([r, g, b, 0]));
    let mut text: Vec<u16> = text.encode_utf16().collect();
    let (w, h) = (
        height * i32::try_from(text.len()).expect("長さ"),
        height * 2,
    );
    let mut surface = DibSurface::new(None, w, h).expect("画像");
    let mut area = RECT {
        left: 4,
        top: 0,
        right: w,
        bottom: h,
    };
    // SAFETY: 描く先は上で作った画像のメモリ DC。フォントは選択を戻してから、ブラシは塗ってから消す。文字と矩形は呼び出しの
    // 間生きている。
    unsafe {
        let brush = CreateSolidBrush(color(back));
        let whole = RECT { left: 0, ..area };
        FillRect(surface.dc(), &whole, brush);
        let _ = DeleteObject(brush.into());
        let font = CreateFontW(
            -height,
            0,
            0,
            0,
            FW_NORMAL.0.cast_signed(),
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            &HSTRING::from(face),
        );
        let previous = SelectObject(surface.dc(), font.into());
        SetBkMode(surface.dc(), TRANSPARENT);
        SetTextColor(surface.dc(), color(fore));
        let format = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        DrawTextW(surface.dc(), &mut text, &mut area, format);
        SelectObject(surface.dc(), previous);
        let _ = DeleteObject(font.into());
    }
    let size = |value: i32| u32::try_from(value).expect("大きさ");
    (size(w), size(h), surface.pixels().to_vec())
}

/// `step` を繰り返しても、プロセスの GDI オブジェクトとウィンドウが増えないことを確かめる。
///
/// 数はプロセス全体のもので、OS が裏で作るものも入る。少しの増減は見逃し、1回に1つずつ漏れたときに気付けるように
/// する。
pub(crate) fn assert_no_leak(mut step: impl FnMut()) {
    let count = || {
        [GR_GDIOBJECTS, GR_USEROBJECTS].map(|kind| {
            // SAFETY: 自分のプロセスの擬似ハンドルと、定数を渡すだけ。
            unsafe { GetGuiResources(GetCurrentProcess(), kind) }
        })
    };
    // 最初の1回は、クラスの登録やフォントの読み込みで増える。
    step();
    let before = count();
    for _ in 0..100 {
        step();
    }
    let after = count();
    for (before, after) in before.iter().zip(after) {
        assert!(after < before + 50, "{before} から {after} に増えた");
    }
}

/// 画面に出さずに描き、画素(B, G, R, A。プリマルチプライドα、上から下)を返す。
pub(crate) fn draw_offscreen(
    width: u32,
    height: u32,
    paint: impl FnOnce(&Canvas<'_>),
) -> Result<Vec<[u8; 4]>> {
    let device = create_d3d_device()?;
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        ..Default::default()
    };
    let staging = D3D11_TEXTURE2D_DESC {
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..desc
    };
    let texture = |desc: &D3D11_TEXTURE2D_DESC| -> Result<ID3D11Texture2D> {
        let mut texture = None;
        // SAFETY: desc と出力先は呼び出しの間生きている。最初の中身は渡さない。
        unsafe { device.CreateTexture2D(desc, None, Some(&mut texture)) }?;
        Ok(texture.expect("成功したら必ず入る"))
    };
    let target = texture(&desc)?;
    let copy = texture(&staging)?;

    let factory = create_d2d_factory()?;
    let d2d = create_d2d_device(&factory, &dxgi_device(&device)?)?;
    let context = create_d2d_context(&d2d)?;
    let bitmap = create_target_bitmap(&context, &target.cast::<IDXGISurface>()?)?;
    // SAFETY: どちらも有効な COM のインターフェース。
    unsafe { context.SetTarget(&bitmap) };
    let tools = Tools::new(&context)?;
    // SAFETY: 描画先は設定してある。EndDraw と対にする。
    unsafe { context.BeginDraw() };
    paint(&Canvas::new(&context, &tools));
    // SAFETY: 上の BeginDraw と対になる。
    unsafe { context.EndDraw(None, None) }?;

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    let mut pixels = Vec::new();
    // SAFETY: 2つのテクスチャーは同じ大きさと形式。Map が成功したら、pData から RowPitch バイトごとに
    // 1行ずつ、Unmap まで読める。
    unsafe {
        let immediate = device.GetImmediateContext()?;
        immediate.CopyResource(&copy, &target);
        immediate.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        for y in 0..height as usize {
            let row = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
            pixels.extend_from_slice(std::slice::from_raw_parts(row.cast(), width as usize));
        }
        immediate.Unmap(&copy, 0);
    }
    Ok(pixels)
}

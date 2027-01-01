//! エフェクトの描画デバイスと、ウィンドウに重ねる描画面。render が使う。
//!
//! DirectComposition のスワップチェーンに、Direct2D で描く。
//!
//! - [`GraphicsDevice`]: D3D11 デバイス(D3D_DRIVER_TYPE_HARDWARE、だめなら WARP)、DXGI
//!   ファクトリー、DirectComposition デバイス、Direct2D デバイス。監視しているだけの間は GPU と
//!   メモリを使わないよう、エフェクトの開始時に作り、終了時に捨てる。
//! - [`CompositionSurface`]: ウィンドウ1つ分の描画面。composition 用のスワップチェーン
//!   (B8G8R8A8、プリマルチプライドα、FLIP_SEQUENTIAL、2枚)、DirectComposition のターゲット
//!   (最前面)とビジュアル、Direct2D のデバイスコンテキストと描画の道具。図形ごとの描き方は
//!   [`Canvas`] にある。
//!
//! # 寿命と解放の順序
//!
//! - COM の参照で数えるので、どの順に捨てても解放済みのものに触れることはない。描画面は、
//!   デバイスのうち自分が使う部分の参照を自分でも持つ。
//! - 推奨の順序: 描画を止める → ウィンドウを破棄する → 描画面を捨てる → デバイスを捨てる。
//! - 描画面を捨てるときは、デバイスコンテキストの描画先を外してから、バックバッファの参照を手放す。
//! - 描画([`CompositionSurface::draw`])や表示([`CompositionSurface::present`])が失敗したら
//!   (デバイスの消失など)、その描画面とデバイスを捨てる。作り直すか、エフェクトを諦めるかは、
//!   呼び出し側が決める。
//!
//! # スレッド
//!
//! Direct2D のファクトリーは SINGLE_THREADED。作ったスレッドだけで使う。windows クレートは
//! Direct2D と DXGI のインターフェースを Send + Sync にしているので、ここの型には
//! [`SingleThread`] を持たせて、Send でも Sync でもなくする(ほかのスレッドから同時に描けないように)。

use std::marker::PhantomData;

use windows::Win32::Foundation::{DXGI_STATUS_OCCLUDED, E_POINTER, HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEBUG_LEVEL_NONE, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device,
    ID2D1DeviceContext, ID2D1Factory1, ID2D1Image,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::core::{Error, Interface, Result};

use super::Window;
use super::canvas::{Canvas, Tools};

/// Send でも Sync でもなくするための印(Direct2D の SINGLE_THREADED を守る)。
pub(super) type SingleThread = PhantomData<*const ()>;

/// D3D11 デバイスを作る。GPU を使えなければ、WARP(CPU で描くソフトウェアのドライバー)にする。
/// Direct2D 用に BGRA を有効にする。
pub(super) fn create_d3d_device() -> Result<ID3D11Device> {
    create_d3d_device_with(D3D_DRIVER_TYPE_HARDWARE)
        .or_else(|_| create_d3d_device_with(D3D_DRIVER_TYPE_WARP))
}

fn create_d3d_device_with(driver: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: 出力先は書き込めるローカル変数で、呼び出しの間生きている。アダプターは既定(None)、
    // ソフトウェアのモジュールは使わない(HMODULE は NULL)。機能レベルは既定の並び(None)。
    unsafe {
        D3D11CreateDevice(
            None::<&IDXGIAdapter>,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            None,
        )
    }?;
    device.ok_or_else(|| Error::from_hresult(E_POINTER))
}

pub(super) fn dxgi_device(device: &ID3D11Device) -> Result<IDXGIDevice> {
    device.cast()
}

fn create_dxgi_factory() -> Result<IDXGIFactory2> {
    // SAFETY: フラグを渡すだけ(デバッグ層は使わない)。
    unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }
}

/// composition 用のスワップチェーン。B8G8R8A8、プリマルチプライドα、FLIP_SEQUENTIAL、バッファ2枚。
fn create_swap_chain(
    factory: &IDXGIFactory2,
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<IDXGISwapChain1> {
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        Flags: 0,
    };
    // SAFETY: desc は呼び出しの間生きている。device は有効な D3D11 デバイス。出力の制限はなし。
    unsafe { factory.CreateSwapChainForComposition(device, &desc, None) }
}

fn create_composition_device(dxgi: &IDXGIDevice) -> Result<IDCompositionDevice> {
    // SAFETY: dxgi は有効な IDXGIDevice。
    unsafe { DCompositionCreateDevice(dxgi) }
}

/// ウィンドウに重ねる DirectComposition のターゲット。ウィンドウの子より手前(topmost)に置く。
fn create_composition_target(
    composition: &IDCompositionDevice,
    hwnd: HWND,
) -> Result<IDCompositionTarget> {
    // SAFETY: composition は有効な COM のインターフェース。hwnd は値として渡すだけで、ポインター
    // としては読まれない。ウィンドウはトップレベルでも子でもよい。呼び出したプロセスのウィンドウで
    // ないとき(DCOMPOSITION_ERROR_ACCESS_DENIED)、無効なハンドルのとき、topmost のターゲットが
    // すでにあるときは、失敗を返すだけ。
    unsafe { composition.CreateTargetForHwnd(hwnd, true) }
}

/// ビジュアルを作り、`swap_chain` を中身にして、`target` の根に置く。
fn attach_visual(
    composition: &IDCompositionDevice,
    target: &IDCompositionTarget,
    swap_chain: &IDXGISwapChain1,
) -> Result<IDCompositionVisual> {
    // SAFETY: どれも有効な COM のインターフェース。ビジュアルとターゲットは中身の参照を持つ。
    unsafe {
        let visual = composition.CreateVisual()?;
        visual.SetContent(swap_chain)?;
        target.SetRoot(&visual)?;
        Ok(visual)
    }
}

/// Direct2D のファクトリー(SINGLE_THREADED、デバッグ層なし)。
pub(super) fn create_d2d_factory() -> Result<ID2D1Factory1> {
    let options = D2D1_FACTORY_OPTIONS {
        debugLevel: D2D1_DEBUG_LEVEL_NONE,
    };
    // SAFETY: options は呼び出しの間生きている。
    unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&options)) }
}

/// Direct2D のデバイス(DXGI デバイスの上に作る)。
pub(super) fn create_d2d_device(
    factory: &ID2D1Factory1,
    dxgi: &IDXGIDevice,
) -> Result<ID2D1Device> {
    // SAFETY: どちらも有効な COM のインターフェース。
    unsafe { factory.CreateDevice(dxgi) }
}

/// Direct2D のデバイスコンテキスト。
pub(super) fn create_d2d_context(device: &ID2D1Device) -> Result<ID2D1DeviceContext> {
    // SAFETY: 値を渡すだけ。
    unsafe { device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE) }
}

/// スワップチェーンのバックバッファ(0番)。
///
/// FLIP 系のスワップチェーンでは、0番は常にその時点のバックバッファを指すので、取り直さずに使い続けられる。
fn back_buffer(swap_chain: &IDXGISwapChain1) -> Result<IDXGISurface> {
    // SAFETY: swap_chain は有効な COM のインターフェース。
    unsafe { swap_chain.GetBuffer(0) }
}

/// `surface` を、Direct2D の描画先にするビットマップ。
pub(super) fn create_target_bitmap(
    context: &ID2D1DeviceContext,
    surface: &IDXGISurface,
) -> Result<ID2D1Bitmap1> {
    let properties = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        // 96 DPI にして、Direct2D の座標(DIP)を物理ピクセルと同じにする。
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        ..Default::default()
    };
    // SAFETY: どちらも有効な COM のインターフェース。properties は呼び出しの間生きていて、
    // colorContext は None(参照を持たない)。
    unsafe { context.CreateBitmapFromDxgiSurface(surface, Some(&properties)) }
}

/// 描画デバイス。エフェクトの開始時に作り、終了時に捨てる。
///
/// フィールドは、参照する側から順に並べている(捨てる順になる)。
pub struct GraphicsDevice {
    d2d: ID2D1Device,
    composition: IDCompositionDevice,
    factory: IDXGIFactory2,
    d3d: ID3D11Device,
    _single_thread: SingleThread,
}

impl GraphicsDevice {
    /// 描画デバイスを作る。作れない環境では、呼び出し側はエフェクトを出さず、バナーと音だけで通知する。
    pub fn create() -> Result<Self> {
        let d3d = create_d3d_device()?;
        let dxgi = dxgi_device(&d3d)?;
        let factory = create_dxgi_factory()?;
        let composition = create_composition_device(&dxgi)?;
        // Direct2D のデバイスがファクトリーの参照を持つので、ファクトリーはここで手放してよい。
        let d2d = create_d2d_device(&create_d2d_factory()?, &dxgi)?;
        Ok(Self {
            d2d,
            composition,
            factory,
            d3d,
            _single_thread: PhantomData,
        })
    }

    /// DirectComposition の変更(ビジュアルの付け替えなど)を画面に反映する。
    fn commit(&self) -> Result<()> {
        // SAFETY: 引数なし。
        unsafe { self.composition.Commit() }
    }
}

/// 描いたコマを画面に出すときに、画面の書き換えを待つか。
///
/// 何枚もの描画面を1つのスレッドで描くときは、待つのを1枚だけにする。どれも待つと、待ち時間が枚数分だけ
/// 積み重なる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pacing {
    /// 前のコマが出るまで(垂直同期まで)待つことがある。
    WaitForScreen,
    NoWait,
}

/// ウィンドウ1つ分の描画面。ウィンドウ全体を覆う DirectComposition のビジュアルに、
/// スワップチェーンを置く。
///
/// フィールドは、参照する側から順に並べている(捨てる順になる)。
pub struct CompositionSurface {
    tools: Tools,
    context: ID2D1DeviceContext,
    // 下の3つは使わないが、描画面を捨てるまで生かしておくために持つ。
    _target_bitmap: ID2D1Bitmap1,
    _visual: IDCompositionVisual,
    _target: IDCompositionTarget,
    swap_chain: IDXGISwapChain1,
    _single_thread: SingleThread,
}

impl CompositionSurface {
    /// `window` に重ねる、幅 `width`、高さ `height`(物理ピクセル)の描画面を作る。
    ///
    /// 作った時点では中身は透明(まだ1度も Present していない)。1つのウィンドウに作れる描画面は1つ。
    pub fn create(
        device: &GraphicsDevice,
        window: Window,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let swap_chain = create_swap_chain(&device.factory, &device.d3d, width, height)?;
        let target = create_composition_target(&device.composition, window.hwnd())?;
        let visual = attach_visual(&device.composition, &target, &swap_chain)?;
        let context = create_d2d_context(&device.d2d)?;
        let target_bitmap = back_buffer(&swap_chain)
            .and_then(|surface| create_target_bitmap(&context, &surface))?;
        // SAFETY: context と target_bitmap は有効な COM のインターフェース。
        unsafe { context.SetTarget(&target_bitmap) };
        let tools = Tools::new(&context)?;
        device.commit()?;
        Ok(Self {
            tools,
            context,
            _target_bitmap: target_bitmap,
            _visual: visual,
            _target: target,
            swap_chain,
            _single_thread: PhantomData,
        })
    }

    /// バックバッファに描く(BeginDraw → `paint` → EndDraw)。画面に出すには [`Self::present`] を呼ぶ。
    ///
    /// EndDraw の失敗(D2DERR_RECREATE_TARGET など)を返す。失敗したら、この描画面は捨てること。
    pub fn draw(&mut self, paint: impl FnOnce(&Canvas<'_>)) -> Result<()> {
        // SAFETY: 描画先はこの描画面のバックバッファ。BeginDraw と EndDraw はここで対にする。
        unsafe { self.context.BeginDraw() };
        paint(&Canvas::new(&self.context, &self.tools));
        // SAFETY: 上の BeginDraw と対になる。タグは要らない(None)。
        unsafe { self.context.EndDraw(None, None) }
    }

    /// 描いた内容を画面に出す。
    ///
    /// 画面に出ない(表示が切れているなど。DXGI_STATUS_OCCLUDED)なら偽。このときは、どちらの `pacing` でも
    /// 待たない。
    pub fn present(&self, pacing: Pacing) -> Result<bool> {
        let sync_interval = match pacing {
            Pacing::WaitForScreen => 1,
            Pacing::NoWait => 0,
        };
        // SAFETY: 値を渡すだけ。
        let status = unsafe { self.swap_chain.Present(sync_interval, DXGI_PRESENT(0)) };
        status.ok()?;
        Ok(status != DXGI_STATUS_OCCLUDED)
    }
}

impl Drop for CompositionSurface {
    fn drop(&mut self) {
        // バックバッファの参照を、スワップチェーンより先に手放す。
        // SAFETY: 描画中ではない(draw の外。&mut self を取れている)。None で描画先を外す。
        unsafe { self.context.SetTarget(None::<&ID2D1Image>) };
    }
}

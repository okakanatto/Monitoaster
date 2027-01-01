//! エフェクトの図形を Direct2D で、文字を DirectWrite で描く。render が使う。
//!
//! - [`Canvas`] は、描画([`super::CompositionSurface::draw`])の間だけ使える。座標は物理ピクセル、
//!   色はストレートα(Direct2D がプリマルチプライドにする)。
//! - 数百個を毎コマ描くので、ブラシ、半円の形、組んだ文字、光とぼかしの絵は描画面ごとに1組
//!   ([`Tools`])持ち、変形と不透明度を変えて使い回す。
//! - 変形は、変えた関数が元に戻す。次の図形に残さないため。
//! - 値は確かめない。NaN や、桁外れに大きい値を渡すと、描画全体が失敗することがある
//!   (呼び出し側が除く)。

use std::cell::RefCell;
use std::collections::BTreeMap;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_PROPERTIES1,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_ROUNDED_RECT, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory, ID2D1PathGeometry, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_VERTICAL_WRITING,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{Result, w};

use super::graphics::SingleThread;

/// 光とぼかしの絵の一辺(画素)。なだらかな絵なので、大きく引き伸ばしても粗く見えない。
const BLUR_SIZE: u32 = 64;

/// 持っておく光とぼかしの絵の数。色の数だけ増えるので、超えたら捨てて作り直す。1枚16KBなので、
/// 合わせて4MBまでで済む。
const MAX_BLURS: usize = 256;

/// 光とぼかしの絵を作る色の、赤・緑・青それぞれの段の数(0 を除く)。1段の差(255 のうちの約8)は、
/// ぼけた絵では見分けられない。
const BLUR_COLOR_STEPS: f32 = 31.0;

/// 文字を組むときの大きさ。描くときに拡大縮小するので、大きさが変わっても組み直さずに済む。
const EM: f32 = 100.0;

/// 組んだ文字を覚えておく数。長い文だと、くす玉の垂れ幕は3列、トーストの焼き印は4行、スタンプは2行になり、
/// 強さ「強」では2種が重なる。足りないと、毎コマ全部を組み直すことになる。
const TYPESET_LIMIT: usize = 12;

/// 1行の上端からベースラインまで(字の高さとの比)。日本語フォントの字の枠が、ちょうど1行に収まる。
const BASELINE: f32 = 0.88;

/// 描画の道具。描画面ごとに1組。
pub(super) struct Tools {
    brush: ID2D1SolidColorBrush,
    /// 半径1の円の左半分。
    half_disc: ID2D1PathGeometry,
    /// 光とぼかしの絵。初めての色のときに作る。
    blurs: RefCell<BTreeMap<(Blur, [u8; 3]), ID2D1Bitmap1>>,
    /// 最近描いた文字。文字を描かないエフェクトが多いので、使うときに作る。
    text: RefCell<Vec<Typeset>>,
}

impl Tools {
    /// `context` で使う道具を作り、文字のアンチエイリアスを、透明な面に描ける方式にする。
    pub(super) fn new(context: &ID2D1DeviceContext) -> Result<Self> {
        // SAFETY: context は有効な COM のインターフェース。色は呼び出しの間生きている。
        let (brush, factory) = unsafe {
            // ClearType は背景が不透明でないと正しく描けない。
            context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = context.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            (brush, context.GetFactory()?)
        };
        Ok(Self {
            brush,
            half_disc: create_half_disc(&factory)?,
            blurs: RefCell::default(),
            text: RefCell::default(),
        })
    }
}

/// 光とぼかしの絵の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Blur {
    /// 中心が不透明で、縁に向かって透明になる円。
    Glow,
    /// その逆。中心が透明で、縁と外側が不透明。
    Vignette,
}

impl Blur {
    /// 中心からの距離(半径を1とする)での不透明度。どちらの端でもなだらかにつながる。
    fn opacity(self, distance: f32) -> f32 {
        let rest = (1.0 - distance * distance).max(0.0);
        match self {
            Self::Glow => rest * rest,
            Self::Vignette => 1.0 - rest * rest,
        }
    }

    /// `color` で塗った [`BLUR_SIZE`] 四方の絵(B, G, R, A。プリマルチプライドα)。
    fn pixels(self, [r, g, b]: [u8; 3]) -> Vec<[u8; 4]> {
        let radius = BLUR_SIZE as f32 / 2.0;
        let offset = |i: u32| (i as f32 + 0.5 - radius) / radius;
        (0..BLUR_SIZE)
            .flat_map(|y| (0..BLUR_SIZE).map(move |x| offset(x).hypot(offset(y))))
            .map(|distance| {
                let opacity = self.opacity(distance);
                [b, g, r, 255].map(|v| (f32::from(v) * opacity).round() as u8)
            })
            .collect()
    }
}

/// 光とぼかしの絵を作る色。少しずつ変わる色のたびに作り直さないよう、見分けられない差はまとめる。
fn blur_color(color: D2D1_COLOR_F) -> [u8; 3] {
    let step = |v: f32| (v * BLUR_COLOR_STEPS).round() / BLUR_COLOR_STEPS;
    [color.r, color.g, color.b].map(|v| (step(v) * 255.0).round() as u8)
}

fn create_blur(context: &ID2D1DeviceContext, blur: Blur, color: [u8; 3]) -> Result<ID2D1Bitmap1> {
    let pixels = blur.pixels(color);
    let size = D2D_SIZE_U {
        width: BLUR_SIZE,
        height: BLUR_SIZE,
    };
    let properties = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    // SAFETY: pixels は1画素4バイトで BLUR_SIZE 四方あり、1行は BLUR_SIZE * 4 バイト。中身は
    // 呼び出しの間に写される。properties の colorContext は None。
    unsafe {
        context.CreateBitmap(
            size,
            Some(pixels.as_ptr().cast()),
            BLUR_SIZE * 4,
            &raw const properties,
        )
    }
}

fn create_half_disc(factory: &ID2D1Factory) -> Result<ID2D1PathGeometry> {
    let arc = D2D1_ARC_SEGMENT {
        point: ellipse(0.0, 1.0, 0.0, 0.0).point,
        size: D2D_SIZE_F {
            width: 1.0,
            height: 1.0,
        },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
        arcSize: D2D1_ARC_SIZE_SMALL,
    };
    // SAFETY: factory は有効な COM のインターフェース。BeginFigure と EndFigure は対にし、Close で
    // 形を確定する。arc は呼び出しの間生きている。
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(ellipse(0.0, -1.0, 0.0, 0.0).point, D2D1_FIGURE_BEGIN_FILLED);
        sink.AddArc(&arc);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geometry)
    }
}

/// 中心 (`x`, `y`) の楕円。点の型は windows クレートの外にあって名前で呼べないので、点が要るときも、これの
/// `point` を使う。
fn ellipse(x: f32, y: f32, radius_x: f32, radius_y: f32) -> D2D1_ELLIPSE {
    let mut ellipse = D2D1_ELLIPSE {
        radiusX: radius_x,
        radiusY: radius_y,
        ..Default::default()
    };
    ellipse.point.x = x;
    ellipse.point.y = y;
    ellipse
}

fn rect_f(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

/// 原点を中心とする、幅 `w`、高さ `h` の矩形。
fn centered(w: f32, h: f32) -> D2D_RECT_F {
    rect_f(-w / 2.0, -h / 2.0, w / 2.0, h / 2.0)
}

/// [`super::CompositionSurface::draw`] が渡す描き先。図形や文字を1つずつ重ねて描く。
pub struct Canvas<'a> {
    context: &'a ID2D1DeviceContext,
    tools: &'a Tools,
    _single_thread: SingleThread,
}

impl<'a> Canvas<'a> {
    /// `context` は BeginDraw の後で、`tools` は同じ `context` で作ったもの。
    pub(super) fn new(context: &'a ID2D1DeviceContext, tools: &'a Tools) -> Self {
        Self {
            context,
            tools,
            _single_thread: SingleThread::default(),
        }
    }

    /// 全体を `color` にする(下にあるものを消す。透明にするなら a = 0)。
    pub fn clear(&self, color: D2D1_COLOR_F) {
        // SAFETY: 描画中(BeginDraw の後)。color は呼び出しの間生きている。
        unsafe { self.context.Clear(Some(&color)) };
    }

    /// 全体に `color` を重ねる。
    pub fn fill(&self, color: D2D1_COLOR_F) {
        self.fill_rect(self.bounds(), color);
    }

    fn fill_rect(&self, rect: D2D_RECT_F, color: D2D1_COLOR_F) {
        // SAFETY: 描画中。rect は呼び出しの間生きている。
        unsafe { self.context.FillRectangle(&rect, self.brush(color)) };
    }

    /// 中心 (`x`, `y`)、幅 `w`、高さ `h` の長方形を、時計回りに `angle` ラジアン回して塗る。
    pub fn fill_rotated_rect(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        angle: f32,
        color: D2D1_COLOR_F,
    ) {
        self.placed(x, y, 1.0, angle, || self.fill_rect(centered(w, h), color));
    }

    /// 楕円を塗る。中心 (`x`, `y`)、半径 `radius_x`、`radius_y`。
    pub fn fill_ellipse(&self, x: f32, y: f32, radius_x: f32, radius_y: f32, color: D2D1_COLOR_F) {
        let ellipse = ellipse(x, y, radius_x, radius_y);
        // SAFETY: 描画中。ellipse は呼び出しの間生きている。
        unsafe { self.context.FillEllipse(&ellipse, self.brush(color)) };
    }

    /// 楕円を、中心のまわりに時計回りに `angle` ラジアン回して塗る。
    pub fn fill_rotated_ellipse(
        &self,
        x: f32,
        y: f32,
        radius_x: f32,
        radius_y: f32,
        angle: f32,
        color: D2D1_COLOR_F,
    ) {
        self.placed(x, y, 1.0, angle, || {
            self.fill_ellipse(0.0, 0.0, radius_x, radius_y, color);
        });
    }

    /// 光を描く。中心 (`x`, `y`) が `color` で、半径 `r` に向かって透明になる。
    pub fn fill_glow(&self, x: f32, y: f32, r: f32, color: D2D1_COLOR_F) {
        let dest = rect_f(x - r, y - r, x + r, y + r);
        self.draw_blur(Blur::Glow, dest, None, color);
    }

    /// 端の丸い線を引く。長さが 0 なら点(円)になる。
    ///
    /// 角の丸い長方形を回して描く。DrawLine で端を丸くすると、毎回輪郭から作るので遅い。
    pub fn draw_line(&self, from: (f32, f32), to: (f32, f32), width: f32, color: D2D1_COLOR_F) {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let capsule = D2D1_ROUNDED_RECT {
            rect: centered(dx.hypot(dy) + width, width),
            radiusX: width / 2.0,
            radiusY: width / 2.0,
        };
        let middle = (from.0 + dx / 2.0, from.1 + dy / 2.0);
        self.placed(middle.0, middle.1, 1.0, dy.atan2(dx), || {
            // SAFETY: 描画中。capsule は呼び出しの間生きている。
            unsafe {
                self.context
                    .FillRoundedRectangle(&capsule, self.brush(color));
            }
        });
    }

    /// 半円を塗る。中心 (`x`, `y`)、半径 `r`。`angle`(ラジアン)が 0 のとき左半分で、時計回りに回る。
    pub fn fill_half_disc(&self, x: f32, y: f32, r: f32, angle: f32, color: D2D1_COLOR_F) {
        self.placed(x, y, r, angle, || {
            // SAFETY: 描画中。形は tools が持っている。
            unsafe {
                self.context
                    .FillGeometry(&self.tools.half_disc, self.brush(color), None);
            }
        });
    }

    /// `hole` を除いた全体を塗る。`hole` の縁から外へ `feather` ピクセルかけて、だんだん濃くなる。
    pub fn fill_except(&self, hole: D2D_RECT_F, feather: f32, color: D2D1_COLOR_F) {
        for piece in surround(self.bounds(), hole, feather) {
            match piece.source {
                None => self.fill_rect(piece.dest, color),
                source => self.draw_blur(Blur::Vignette, piece.dest, source, color),
            }
        }
    }

    /// `rect` の中央に、文字を大きさ `size` で書く。入りきらなければ、入るまで小さくする。中心の
    /// まわりに、時計回りに `angle` ラジアン回す。
    ///
    /// `vertical` なら、フォントにあれば縦書きの字の形にする(縦に並べるには、1字ごとに改行した `text` を渡す)。
    /// 文字を組めない環境では何も描かない。
    pub fn draw_text(
        &self,
        text: &str,
        vertical: bool,
        rect: D2D_RECT_F,
        size: f32,
        angle: f32,
        color: D2D1_COLOR_F,
    ) {
        let mut known = self.tools.text.borrow_mut();
        let Some(typeset) = typeset(&mut known, text, vertical) else {
            return;
        };
        let metrics = &typeset.metrics;
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let scale = fit(size / EM, (metrics.width, metrics.height), (width, height));
        if scale <= 0.0 {
            return;
        }
        // 組んだ文字の中心を原点に置いてから、矩形の中心に移す。
        let origin = ellipse(
            -(metrics.left + metrics.width / 2.0),
            -(metrics.top + metrics.height / 2.0),
            0.0,
            0.0,
        )
        .point;
        let center = (rect.left + width / 2.0, rect.top + height / 2.0);
        self.placed(center.0, center.1, scale, angle, || {
            // SAFETY: 描画中。組んだ文字は known が持っている。
            unsafe {
                self.context.DrawTextLayout(
                    origin,
                    &typeset.layout,
                    self.brush(color),
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
            }
        });
    }

    /// 描画先の全体。
    fn bounds(&self) -> D2D_RECT_F {
        // SAFETY: context は有効な COM のインターフェース。大きさは値として受け取る。
        let size = unsafe { self.context.GetSize() };
        rect_f(0.0, 0.0, size.width, size.height)
    }

    /// 色を変えたブラシ。1つを使い回す。
    fn brush(&self, color: D2D1_COLOR_F) -> &ID2D1SolidColorBrush {
        // SAFETY: brush は有効な COM のインターフェース。color は呼び出しの間生きている。
        unsafe { self.tools.brush.SetColor(&color) };
        &self.tools.brush
    }

    /// 原点を (`x`, `y`) に移し、`scale` 倍して、時計回りに `angle` ラジアン回した座標で `draw` を呼ぶ。
    fn placed(&self, x: f32, y: f32, scale: f32, angle: f32, draw: impl FnOnce()) {
        let (sin, cos) = angle.sin_cos();
        let mut previous = Default::default();
        // SAFETY: 描画中。previous は書き込める行列で、呼び出しの間生きている。
        unsafe { self.context.GetTransform(&mut previous) };
        let mut transform = previous;
        (transform.m11, transform.m12) = (cos * scale, sin * scale);
        (transform.m21, transform.m22) = (-sin * scale, cos * scale);
        (transform.m31, transform.m32) = (x, y);
        // SAFETY: 描画中。行列は呼び出しの間生きている(中身は写される)。
        unsafe { self.context.SetTransform(&transform) };
        draw();
        // SAFETY: 上と同じ。
        unsafe { self.context.SetTransform(&previous) };
    }

    /// 光とぼかしの絵の `source`(`None` なら全体)を、`dest` に引き伸ばして描く。
    fn draw_blur(
        &self,
        blur: Blur,
        dest: D2D_RECT_F,
        source: Option<D2D_RECT_F>,
        color: D2D1_COLOR_F,
    ) {
        // 作れないのは、描画先が失われたときなど。EndDraw が失敗を返すので、ここでは描かないだけ。
        let Ok(bitmap) = self.blur_bitmap(blur, blur_color(color)) else {
            return;
        };
        // SAFETY: 描画中。絵は同じ context で作ったもの。矩形は呼び出しの間生きている。
        unsafe {
            self.context.DrawBitmap(
                &bitmap,
                Some(&dest),
                color.a,
                D2D1_INTERPOLATION_MODE_LINEAR,
                source.as_ref().map(std::ptr::from_ref),
                None,
            );
        }
    }

    fn blur_bitmap(&self, blur: Blur, color: [u8; 3]) -> Result<ID2D1Bitmap1> {
        let mut blurs = self.tools.blurs.borrow_mut();
        if let Some(bitmap) = blurs.get(&(blur, color)) {
            return Ok(bitmap.clone());
        }
        let bitmap = create_blur(self.context, blur, color)?;
        if blurs.len() >= MAX_BLURS {
            blurs.clear();
        }
        blurs.insert((blur, color), bitmap.clone());
        Ok(bitmap)
    }
}

/// [`surround`] の1枚。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    /// 塗る場所。
    dest: D2D_RECT_F,
    /// ぼかしの絵([`Blur::Vignette`])のどこを使うか。`None` なら一様に塗る。
    source: Option<D2D_RECT_F>,
}

/// `hole` を除いた `bounds` を、一様に塗る4枚と、縁のぼかしの8枚(4辺と4隅)に分ける。
///
/// つなぎ目に隙間や重なりが出ないよう、`hole` と `feather` は画素の境目に丸める。大きさのないものは
/// 返さない。
fn surround(bounds: D2D_RECT_F, hole: D2D_RECT_F, feather: f32) -> impl Iterator<Item = Piece> {
    let (left, top) = (hole.left.round(), hole.top.round());
    let right = hole.right.round().max(left);
    let bottom = hole.bottom.round().max(top);
    let feather = feather.round().max(0.0);
    let [west, inner_x, east] = bands(left, right, feather);
    let [north, inner_y, south] = bands(top, bottom, feather);
    let (outer_left, outer_right) = (west.dest.0, east.dest.1);
    let (outer_top, outer_bottom) = (north.dest.0, south.dest.1);
    let solid = |left, top, right, bottom| Piece {
        dest: rect_f(left, top, right, bottom),
        source: None,
    };
    let soft = |x: Band, y: Band| Piece {
        dest: rect_f(x.dest.0, y.dest.0, x.dest.1, y.dest.1),
        source: Some(rect_f(x.source.0, y.source.0, x.source.1, y.source.1)),
    };
    [
        // ぼかしの外。上、下、左、右。
        solid(bounds.left, bounds.top, bounds.right, outer_top),
        solid(bounds.left, outer_bottom, bounds.right, bounds.bottom),
        solid(bounds.left, outer_top, outer_left, outer_bottom),
        solid(outer_right, outer_top, bounds.right, outer_bottom),
        // 4辺。
        soft(inner_x, north),
        soft(inner_x, south),
        soft(west, inner_y),
        soft(east, inner_y),
        // 4隅。
        soft(west, north),
        soft(east, north),
        soft(west, south),
        soft(east, south),
    ]
    .into_iter()
    .filter(|piece| piece.dest.right > piece.dest.left && piece.dest.bottom > piece.dest.top)
}

/// 縁のぼかしの、横か縦の区切り1つ。
#[derive(Clone, Copy)]
struct Band {
    /// 塗る所の、始まりと終わり。
    dest: (f32, f32),
    /// ぼかしの絵で使う所の、始まりと終わり。
    source: (f32, f32),
}

/// `hole` の横か縦の範囲 `start`〜`end` を、手前の縁、中、向こうの縁に分ける。
fn bands(start: f32, end: f32, feather: f32) -> [Band; 3] {
    let middle = BLUR_SIZE as f32 / 2.0;
    [
        Band {
            dest: (start - feather, start),
            source: (0.0, middle),
        },
        // 辺は、絵の中央の2画素の帯を引き伸ばす。
        Band {
            dest: (start, end),
            source: (middle - 1.0, middle + 1.0),
        },
        Band {
            dest: (end, end + feather),
            source: (middle, BLUR_SIZE as f32),
        },
    ]
}

/// 組んだ文字を `known` から探す。なければ組んで加える。組めなければ `None`。
fn typeset<'a>(known: &'a mut Vec<Typeset>, text: &str, vertical: bool) -> Option<&'a Typeset> {
    let index = known.iter().position(|t| t.is_for(text, vertical));
    if let Some(index) = index {
        return known.get(index);
    }
    // 古いものから捨てる。
    if known.len() >= TYPESET_LIMIT {
        known.remove(0);
    }
    known.push(Typeset::new(text, vertical).ok()?);
    known.last()
}

/// 大きさ [`EM`] で組んだ(字の形と位置を決めた)文字。毎コマ組み直さないよう、覚えておく。
struct Typeset {
    text: String,
    vertical: bool,
    layout: IDWriteTextLayout,
    metrics: DWRITE_TEXT_METRICS,
}

impl Typeset {
    fn is_for(&self, text: &str, vertical: bool) -> bool {
        self.text == text && self.vertical == vertical
    }

    fn new(text: &str, vertical: bool) -> Result<Self> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let everything = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: u32::try_from(wide.len()).unwrap_or(u32::MAX),
        };
        // 中央に寄せるための幅。どの文字も、大きさの2倍より広くはならない。
        let width = EM * 2.0 * (wide.len() as f32 + 1.0);
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: 文字列は呼び出しの間生きている(中身は写される)。得た COM のインターフェースは
        // 有効で、参照を持つ。metrics は書き込める構造体。
        let layout = unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            // どの言語の Windows にも入っている日本語フォント。なければ OS が代わりを選ぶ。
            let format = factory.CreateTextFormat(
                w!("Yu Gothic"),
                None,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                EM,
                w!("ja-JP"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, EM, EM * BASELINE)?;
            let layout = factory.CreateTextLayout(&wide, &format, width, EM)?;
            if vertical {
                let typography = factory.CreateTypography()?;
                typography.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_VERTICAL_WRITING,
                    parameter: 1,
                })?;
                layout.SetTypography(&typography, everything)?;
            }
            layout.GetMetrics(&mut metrics)?;
            layout
        };
        Ok(Self {
            text: text.to_owned(),
            vertical,
            layout,
            metrics,
        })
    }
}

/// 大きさ `content` を `scale` 倍して `area` に収める倍率。はみ出すなら、収まるまで下げる。
fn fit(scale: f32, content: (f32, f32), area: (f32, f32)) -> f32 {
    let limit = |content: f32, area: f32| {
        if content > 0.0 {
            area / content
        } else {
            f32::INFINITY
        }
    };
    scale
        .min(limit(content.0, area.0))
        .min(limit(content.1, area.1))
}

#[cfg(test)]
mod tests;

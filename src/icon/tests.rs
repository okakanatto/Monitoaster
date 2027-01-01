//! icon の単体試験。

#![forbid(unsafe_code)]

use super::*;

const STATES: [IconKind; 4] = [
    IconKind::Idle,
    IconKind::Watching,
    IconKind::Notified,
    IconKind::Paused,
];
const ALL: [IconKind; 5] = [
    IconKind::Idle,
    IconKind::Watching,
    IconKind::Notified,
    IconKind::Paused,
    IconKind::App,
];
/// タスクバーやウィンドウで使う大きさ(表示の拡大率 100〜400%)。
const SIZES: [u32; 9] = [16, 20, 24, 28, 32, 40, 48, 64, 128];
/// Windows 11 のタスクバーの色(明るいテーマ、暗いテーマ)。
const TASKBARS: [Rgb; 2] = [Rgb::new(0xf3, 0xf3, 0xf3), Rgb::new(0x20, 0x20, 0x20)];

/// 画素を (R, G, B, A) で読める絵。
struct Image {
    size: u32,
    bgra: Vec<u8>,
}

impl Image {
    fn new(kind: IconKind, size: u32) -> Self {
        let bgra = render(kind, size);
        Self { size, bgra }
    }

    fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.size + x) * 4) as usize;
        [
            self.bgra[i + 2],
            self.bgra[i + 1],
            self.bgra[i],
            self.bgra[i + 3],
        ]
    }

    fn pixels(&self) -> impl Iterator<Item = [u8; 4]> {
        self.bgra
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[2], p[1], p[0], p[3]])
    }

    /// 絵の幅に対する割合(0.0〜1.0)の位置の画素。
    fn at(&self, x: f32, y: f32) -> [u8; 4] {
        let index = |v: f32| ((v * self.size as f32) as u32).min(self.size - 1);
        self.get(index(x), index(y))
    }
}

fn opaque(c: Rgb) -> [u8; 4] {
    [c.r, c.g, c.b, 255]
}

/// 背景に重ねたときの相対輝度(WCAG 2 の定義)。
fn luminance([r, g, b, a]: [u8; 4], back: Rgb) -> f64 {
    let alpha = f64::from(a) / 255.0;
    let linear = |fore: u8, back: u8| {
        let v = (f64::from(fore) * alpha + f64::from(back) * (1.0 - alpha)) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r, back.r) + 0.7152 * linear(g, back.g) + 0.0722 * linear(b, back.b)
}

/// 背景に対して 3:1 以上のコントラスト(WCAG 2 の、図形の下限)がある画素の割合。
fn visible_ratio(image: &Image, back: Rgb) -> f64 {
    let ground = luminance([0; 4], back) + 0.05;
    let seen = image
        .pixels()
        .filter(|&p| {
            let l = luminance(p, back) + 0.05;
            (l / ground).max(ground / l) >= 3.0
        })
        .count();
    seen as f64 / f64::from(image.size * image.size)
}

/// 2つの状態のすべての組み合わせ(6通り)について、絵を渡して確かめる。
fn for_each_pair(size: u32, check: impl Fn(&str, &Image, &Image)) {
    let images = STATES.map(|kind| (kind, Image::new(kind, size)));
    for (i, (a, a_image)) in images.iter().enumerate() {
        for (b, b_image) in &images[i + 1..] {
            check(&format!("{a:?} と {b:?} {size}"), a_image, b_image);
        }
    }
}

/// 2つの絵の、画素ごとの値の差の平均(0.0〜1.0)。
fn difference(a: &Image, b: &Image, value: impl Fn([u8; 4]) -> f64) -> f64 {
    let sum: f64 = a
        .pixels()
        .zip(b.pixels())
        .map(|(p, q)| (value(p) - value(q)).abs())
        .sum();
    sum / f64::from(a.size * a.size)
}

/// 1画素4バイトで、頼んだ大きさちょうどの長さになる。よく使う大きさでなくても描ける。
#[test]
fn length_matches_the_requested_size() {
    for kind in ALL {
        for size in (1..=17).chain([31, 33, 64, 65, 128]) {
            let len = render(kind, size).len();
            assert_eq!(len, (size * size * 4) as usize, "{kind:?} {size}");
        }
    }
}

/// タスクバーの絵は、左上にアプリの絵、右下に状態の印が見える。印の形は、単独の絵と同じ。
#[test]
fn badged_icon_shows_both_pictures() {
    for size in [24, 32, 40, 48, 64, 128] {
        for badge in [IconKind::Watching, IconKind::Paused, IconKind::Notified] {
            let bgra = render_badged(badge, size);
            let image = Image { size, bgra };
            let plain = Image::new(IconKind::App, size);
            assert_eq!(image.at(0.2, 0.5), plain.at(0.2, 0.5), "{badge:?} {size}");
            let changed = image.pixels().zip(plain.pixels()).filter(|(a, b)| a != b);
            let share = changed.count() as f32 / (size * size) as f32;
            assert!((0.15..0.4).contains(&share), "{badge:?} {size} {share}");
        }
    }
}

/// 大きさ 0 と上限を超える大きさは空を返す。巨大なメモリの確保や、あふれによる異常終了をしない。
#[test]
fn zero_and_oversized_requests_return_nothing() {
    for kind in ALL {
        for size in [0, MAX_SIZE + 1, 65_536, u32::MAX] {
            assert!(render(kind, size).is_empty(), "{kind:?} {size}");
        }
    }
    let largest = render(IconKind::Idle, MAX_SIZE);
    assert_eq!(largest.len(), (MAX_SIZE * MAX_SIZE * 4) as usize);
}

/// 円の絵は上下左右に、一時停止も上下左右に、星は左右に、1画素の狂いもなく対称。
#[test]
fn symmetric_shapes_are_exactly_symmetric() {
    for size in SIZES.into_iter().chain([17, 25, 33]) {
        let last = size - 1;
        for kind in STATES {
            let image = Image::new(kind, size);
            for y in 0..size {
                for x in 0..size {
                    let p = image.get(x, y);
                    assert_eq!(p, image.get(last - x, y), "左右 {kind:?} {size} ({x},{y})");
                    if kind != IconKind::Notified {
                        assert_eq!(p, image.get(x, last - y), "上下 {kind:?} {size} ({x},{y})");
                    }
                    if matches!(kind, IconKind::Idle | IconKind::Watching) {
                        assert_eq!(p, image.get(y, x), "斜め {kind:?} {size} ({x},{y})");
                    }
                }
            }
        }
    }
}

/// 四隅は透明。アプリの絵も、地の角が丸く、四角い板に見えない。
#[test]
fn corners_are_transparent() {
    for size in SIZES {
        let last = size - 1;
        for kind in ALL {
            let image = Image::new(kind, size);
            for (x, y) in [(0, 0), (last, 0), (0, last), (last, last)] {
                let alpha = image.get(x, y)[3];
                let limit = if kind == IconKind::App { 64 } else { 0 };
                assert!(alpha <= limit, "{kind:?} {size} ({x},{y}) α={alpha}");
            }
        }
    }
}

/// 停止中は、灰色の輪郭だけ。中は透けていて、まわりの線は途切れない。
#[test]
fn idle_is_a_gray_outline_with_a_clear_inside() {
    for size in SIZES {
        let image = Image::new(IconKind::Idle, size);
        assert_eq!(image.at(0.5, 0.5), [0; 4], "{size}");
        assert_eq!(image.at(0.35, 0.35), [0; 4], "{size}");
        for step in 0..64 {
            let angle = step as f32 * std::f32::consts::TAU / 64.0;
            let strongest = (0..=size)
                .map(|i| i as f32 / size as f32 * 0.5)
                .map(|r| image.at(0.5 + r * angle.cos(), 0.5 + r * angle.sin())[3])
                .max();
            assert!(strongest >= Some(200), "{size} {step}: {strongest:?}");
        }
        for [r, g, b, a] in image.pixels().filter(|p| p[3] > 0) {
            // 縁の半透明の画素も同じ色(ストレートα)。αを掛けた色だと、縁が黒ずむ。
            assert_eq!(Rgb::new(r, g, b), GRAY, "{size} α={a}");
        }
    }
}

/// 監視中は、緑で塗りつぶした円と、中央の白い点。
#[test]
fn watching_is_a_filled_green_disc_with_a_white_dot() {
    for size in SIZES {
        let image = Image::new(IconKind::Watching, size);
        assert_eq!(image.at(0.5, 0.5), opaque(WHITE), "{size}");
        for (x, y) in [(0.25, 0.5), (0.74, 0.5), (0.5, 0.25), (0.5, 0.74)] {
            assert_eq!(image.at(x, y), opaque(GREEN), "{size} ({x},{y})");
        }
    }
}

/// 通知したあとは、金色の星。上に先端が1つ、下は2本の足の間が切れ込んでいる。
#[test]
fn notified_is_a_golden_star() {
    for size in SIZES {
        let image = Image::new(IconKind::Notified, size);
        assert_eq!(image.at(0.5, 0.5), opaque(GOLD), "{size}");
        assert!(image.at(0.5, 0.12)[3] > 200, "{size}: 上の先端");
        for x in [0.2, 0.8] {
            assert_eq!(image.at(x, 0.12), [0; 4], "{size}: 先端の横 {x}");
        }
        let bottom = |x: f32| image.at(x, 0.88)[3];
        assert_eq!(bottom(0.5), 0, "{size}: 足の間");
        assert!((20..30).any(|i| bottom(i as f32 / 100.0) > 128), "{size}");
    }
}

/// 一時停止中は、橙色の円に縦2本線。横に1行たどると、橙・白・橙・白・橙の順に並ぶ。
/// 線は画素の境目に合い、16px でもにじまない。
#[test]
fn paused_is_an_orange_disc_with_two_sharp_vertical_bars() {
    for size in SIZES {
        let image = Image::new(IconKind::Paused, size);
        let middle = size / 2;
        let mut colors: Vec<[u8; 4]> = (size / 8..size - size / 8)
            .map(|x| image.get(x, middle))
            .collect();
        colors.dedup();
        let (white, orange) = (opaque(WHITE), opaque(ORANGE));
        assert_eq!(colors, [orange, white, orange, white, orange], "{size}");

        let count = |hit: &dyn Fn(u32) -> bool| (0..size).filter(|&i| hit(i)).count();
        let bar = (0..size).find(|&x| image.get(x, middle) == white).unwrap();
        let tall = count(&|y| image.get(bar, y) == white);
        let wide = count(&|x| image.get(x, middle) == white) / 2;
        assert!(tall >= wide * 2, "{size}: {wide}x{tall}");
    }
}

/// 色だけでなく形でも区別できる。塗る所と塗らない所の分布(α)だけを見ても、
/// どの2つの状態も、絵の面積の1割以上が食い違う。
#[test]
fn states_differ_in_shape_alone() {
    for size in SIZES {
        for_each_pair(size, |pair, a, b| {
            let alpha = difference(a, b, |p| f64::from(p[3]) / 255.0);
            assert!(alpha >= 0.1, "{pair}: {alpha:.3}");
        });
    }
}

/// 色の見分けにくい人にも区別できるよう、背景に重ねて明るさだけにしても違いが残る。
#[test]
fn states_differ_without_color_on_both_taskbars() {
    for size in SIZES {
        for_each_pair(size, |pair, a, b| {
            for back in TASKBARS {
                let gray = difference(a, b, |p| luminance(p, back).sqrt());
                assert!(gray >= 0.05, "{pair} {back:?}: {gray:.3}");
            }
        });
    }
}

/// 明るいタスクバーでも暗いタスクバーでも、絵の面積の1割以上が 3:1 以上のコントラストで見える。
///
/// 金と橙は明るいので、明るいタスクバーでは濃い縁取りだけが数に入る。1割は、16px の円の縁を
/// 1画素の幅で半周する広さにあたる。
#[test]
fn every_icon_stands_out_on_light_and_dark_taskbars() {
    for kind in ALL {
        for size in SIZES {
            let image = Image::new(kind, size);
            for back in TASKBARS {
                let ratio = visible_ratio(&image, back);
                assert!(ratio >= 0.1, "{kind:?} {size} {back:?}: {ratio:.3}");
            }
        }
    }
}

/// アプリの絵には、監視する範囲を表す角の枠が3つあり、右上は星が飛び出す。
#[test]
fn app_icon_has_three_frame_corners_and_a_star() {
    for size in SIZES {
        let image = Image::new(IconKind::App, size);
        let whites_in = |left: bool, top: bool| {
            (0..size * size)
                .map(|i| (i % size, i / size))
                .filter(|&(x, y)| (x < size / 2) == left && (y < size / 2) == top)
                .filter(|&(x, y)| image.get(x, y) == opaque(WHITE))
                .count()
        };
        assert!(whites_in(true, true) > 0, "{size}: 左上");
        assert!(whites_in(true, false) > 0, "{size}: 左下");
        assert!(whites_in(false, false) > 0, "{size}: 右下");
        assert_eq!(whites_in(false, true), 0, "{size}: 右上");
        assert_eq!(image.at(0.6, 0.4), opaque(GOLD), "{size}: 星");
    }
}

/// 紙吹雪は、つぶれて汚れに見えない大きさ(40px 以上)でだけ描く。
#[test]
fn confetti_appears_only_where_it_is_legible() {
    for size in SIZES {
        let image = Image::new(IconKind::App, size);
        for color in [CORAL, MINT, SKY] {
            let drawn = image.pixels().any(|p| p == opaque(color));
            assert_eq!(drawn, size >= 40, "{size} {color:?}");
        }
    }
}

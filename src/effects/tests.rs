//! effects の単体試験。

#![forbid(unsafe_code)]

use super::*;

const FULL_HD: (f32, f32) = (1920.0, 1080.0);
const SCREENS: [(f32, f32); 5] = [
    FULL_HD,
    (3840.0, 2160.0),
    (1080.0, 1920.0),
    (800.0, 600.0),
    (200.0, 100.0),
];
const LEVELS: [Level; 3] = [Level::Low, Level::Normal, Level::High];

fn order(kinds: &[EffectKind], intensity: Level, rare: bool) -> Order {
    Order {
        design: Design {
            kinds: kinds.to_vec(),
            intensity,
            rare,
            reduce_flash: false,
            accent: Rgb::new(0x22, 0x88, 0xff),
            message: "ジョブ完了".to_string(),
        },
        width: FULL_HD.0,
        height: FULL_HD.1,
        region: Some(RectF {
            x: 1200.0,
            y: 340.0,
            w: 220.0,
            h: 48.0,
        }),
        seed: 1,
    }
}

/// 画面の大きさと種を変えた注文。範囲は画面の中の、だいたい同じ場所に置く。
fn sized(base: &Order, (width, height): (f32, f32), seed: u64) -> Order {
    Order {
        width,
        height,
        region: Some(RectF {
            x: width * 0.6,
            y: height * 0.3,
            w: width * 0.1,
            h: height * 0.05,
        }),
        seed,
        ..base.clone()
    }
}

/// すべての種類を1つずつと、全部同時。
fn kind_sets() -> Vec<Vec<EffectKind>> {
    let mut all: Vec<Vec<EffectKind>> = EffectKind::ALL.iter().map(|k| vec![*k]).collect();
    all.push(EffectKind::ALL.to_vec());
    all
}

fn color(shape: &Shape) -> Color {
    match shape {
        Shape::Quad { color, .. }
        | Shape::Circle { color, .. }
        | Shape::Ellipse { color, .. }
        | Shape::Glow { color, .. }
        | Shape::Line { color, .. }
        | Shape::HalfDisc { color, .. }
        | Shape::Fill { color }
        | Shape::FillExcept { color, .. }
        | Shape::Text { color, .. } => *color,
    }
}

/// 図形の位置や角度(1つ目)と、負になってはいけない大きさ(2つ目)。
fn numbers(shape: &Shape) -> ([f32; 5], [f32; 2]) {
    match shape {
        Shape::Quad {
            x, y, w, h, angle, ..
        } => ([*x, *y, *angle, 0.0, 0.0], [*w, *h]),
        Shape::Ellipse {
            x,
            y,
            rx,
            ry,
            angle,
            ..
        } => ([*x, *y, *angle, 0.0, 0.0], [*rx, *ry]),
        Shape::Circle { x, y, r, .. } | Shape::Glow { x, y, r, .. } => {
            ([*x, *y, 0.0, 0.0, 0.0], [*r, 0.0])
        }
        Shape::Line {
            x1,
            y1,
            x2,
            y2,
            width,
            ..
        } => ([*x1, *y1, *x2, *y2, 0.0], [*width, 0.0]),
        Shape::HalfDisc { x, y, r, angle, .. } => ([*x, *y, *angle, 0.0, 0.0], [*r, 0.0]),
        Shape::Fill { .. } => ([0.0; 5], [0.0; 2]),
        Shape::FillExcept { hole, feather, .. } => {
            ([hole.x, hole.y, *feather, 0.0, 0.0], [hole.w, hole.h])
        }
        Shape::Text {
            rect, size, angle, ..
        } => ([rect.x, rect.y, *size, *angle, 0.0], [rect.w, rect.h]),
    }
}

/// どの図形も描ける値か。色は 0〜1、座標は有限、大きさは 0 以上。
fn assert_drawable(shapes: &[Shape], what: &str) {
    for s in shapes {
        let c = color(s);
        assert!(
            [c.r, c.g, c.b, c.a].iter().all(|v| (0.0..=1.0).contains(v)),
            "{what}: {s:?}"
        );
        let (position, size) = numbers(s);
        assert!(
            position.iter().all(|v| v.is_finite() && v.abs() < 1e6)
                && size.iter().all(|v| v.is_finite() && *v >= 0.0),
            "{what}: {s:?}"
        );
    }
}

fn max_alpha(shapes: &[Shape]) -> f32 {
    shapes.iter().map(|s| color(s).a).fold(0.0, f32::max)
}

/// `step` ミリ秒ずつ進めながら、毎コマ `look` に渡す。返すのは、かかった時間(ミリ秒)。
fn play(order: &Order, step: u32, mut look: impl FnMut(u32, &Animation, &[Shape])) -> u32 {
    let mut animation = Animation::new(order);
    let mut shapes = Vec::new();
    let mut now = 0;
    while !animation.is_finished() {
        animation.draw(&mut shapes);
        look(now, &animation, &shapes);
        animation.advance(step);
        now += step;
        assert!(now <= MAX_DURATION_MS + step, "終わらない: {order:?}");
    }
    now
}

/// 図形の数の上限。いちばん多いのは、「強」で花火とシャボン玉を同時に出したときの、約4,600個。
const MAX_SHAPES: usize = 5_000;

/// 始まりから終わりまで、長さ、粒子、図形の数の上限を守る。
fn check_limits(order: &Order) {
    let what = &format!("{order:?}");
    let mut animation = Animation::new(order);
    let mut shapes = Vec::new();
    let end = animation.end;
    assert!(end > 0 && end <= MAX_DURATION_MS, "{what}: {end}");
    // 始まりの瞬間と、消える直前は、ほとんど見えない(急に現れたり消えたりしない)。
    animation.draw(&mut shapes);
    assert!(max_alpha(&shapes) < 0.05, "{what}: 始まり");
    while animation.now < end - 4 {
        animation.advance(120.min(end - 4 - animation.now));
        animation.draw(&mut shapes);
        assert!(animation.particle_count() <= MAX_PARTICLES, "{what}");
        assert!(shapes.len() < MAX_SHAPES, "{what}: {}", shapes.len());
        assert_drawable(&shapes, what);
    }
    assert!(!animation.is_finished());
    assert!(max_alpha(&shapes) < 0.05, "{what}: 終わり");
    animation.advance(4);
    assert!(animation.is_finished());
}

/// どの強さ、画面、種でも、上限を守る。
fn check_everywhere(kinds: &[EffectKind]) {
    for level in LEVELS {
        for rare in [false, true] {
            let base = order(kinds, level, rare);
            for (i, screen) in (0..).zip(SCREENS) {
                for seed in [i, 0x1234_5678_9abc_def0 + i] {
                    check_limits(&sized(&base, screen, seed));
                }
            }
        }
    }
}

#[test]
fn every_kind_keeps_limits() {
    for kind in EffectKind::ALL {
        check_everywhere(&[*kind]);
    }
}

/// 強さが「強」のときは、違う種類を2つ同時に出す。どの2つでも、上限を守る。
#[test]
fn every_pair_keeps_limits() {
    for (i, first) in EffectKind::ALL.iter().enumerate() {
        for second in &EffectKind::ALL[i + 1..] {
            check_limits(&order(&[*first, *second], Level::High, false));
        }
    }
}

/// 見た目の明るさ(画面の平均。0〜1)を、`background` の明るさの上に重ねて見積もる。
///
/// 全画面を覆う図形と、画面の広い範囲に届く光だけを数える。
fn brightness(shapes: &[Shape], background: f32, (w, h): (f32, f32)) -> f32 {
    let mut level = background;
    for s in shapes {
        let c = color(s);
        let light = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        let cover = match s {
            Shape::Fill { .. } => 1.0,
            Shape::FillExcept { hole, .. } => {
                let inside = |from: f32, len: f32, limit: f32| {
                    ((from + len).min(limit) - from.max(0.0)).max(0.0)
                };
                1.0 - inside(hole.x, hole.w, w) * inside(hole.y, hole.h, h) / (w * h)
            }
            // 中心から縁へ薄くなる円の平均は、中心の濃さの3分の1。
            Shape::Glow { r, .. } if *r > w.min(h) * 0.15 => {
                (std::f32::consts::PI * r * r / 3.0 / (w * h)).min(1.0)
            }
            _ => 0.0,
        };
        level += (light - level) * c.a * cover;
    }
    level
}

/// 明るさの山の時刻。`depth` より浅い上下は、山として数えない。
fn peaks(series: &[(u32, f32)], depth: f32) -> Vec<u32> {
    let mut found = Vec::new();
    let (mut low, mut high) = (f32::INFINITY, (0, f32::NEG_INFINITY));
    for &(t, v) in series {
        if v > high.1 {
            high = (t, v);
        }
        // 山から十分に下がったら、その山を数えて、次の谷を探す。
        if high.1 - low >= depth && high.1 - v >= depth {
            found.push(high.0);
            low = v;
            high = (t, v);
        }
        if v < low {
            low = v;
            high = (t, v);
        }
    }
    found
}

/// 光過敏の人のための決まり: 全画面の明滅は、どの種類でも、全部同時でも、1秒に3回以下。
/// 暗い画面と白い画面の両方で確かめる。
#[test]
fn full_screen_flicker_stays_slow() {
    for kinds in kind_sets() {
        // 重なり方が種で変わるのは、同時に出すとき。
        let seeds = if kinds.len() > 1 { 3 } else { 1 };
        for level in LEVELS {
            for rare in [false, true] {
                for seed in 0..seeds {
                    let o = sized(&order(&kinds, level, rare), FULL_HD, seed);
                    let mut series: [Vec<(u32, f32)>; 2] = Default::default();
                    play(&o, 40, |now, _, shapes| {
                        for (s, background) in series.iter_mut().zip([0.05, 0.95]) {
                            s.push((now, brightness(shapes, background, FULL_HD)));
                        }
                    });
                    for s in &series {
                        // 明るい山と、暗い谷(暗幕で沈むところ)の両方を数える。
                        let dips: Vec<(u32, f32)> = s.iter().map(|(t, v)| (*t, -v)).collect();
                        for found in [peaks(s, 0.02), peaks(&dips, 0.02)] {
                            for (i, t) in found.iter().enumerate() {
                                let near = found[i..].iter().take_while(|u| *u - t < 1000);
                                assert!(
                                    near.count() <= 3,
                                    "{kinds:?} {level:?} {rare} {seed}: {found:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

/// 上の数え方そのものが、速い明滅を見つけられる。
#[test]
fn flicker_counter_finds_fast_blinking() {
    let wave = |hz: f32| -> Vec<(u32, f32)> {
        (0..125)
            .map(|i| {
                let t = i * 16;
                let turn = t as f32 / 1000.0 * hz * std::f32::consts::TAU;
                (t, 0.5 - 0.1 * turn.cos())
            })
            .collect()
    };
    assert_eq!(peaks(&wave(1.0), 0.02).len(), 2);
    assert_eq!(peaks(&wave(5.0), 0.02).len(), 10);
    assert!(peaks(&wave(5.0), 0.3).is_empty());
}

/// フラッシュは1秒に1回より遅く、不透明度は控えめ。強いほど何度も明滅する。
#[test]
fn flash_is_slow_and_gentle() {
    for (level, beats) in LEVELS.into_iter().zip([2, 3, 5]) {
        let mut series = Vec::new();
        play(
            &order(&[EffectKind::Flash], level, false),
            16,
            |now, _, shapes| {
                let alpha = shapes
                    .iter()
                    .filter(|s| matches!(s, Shape::Fill { .. }))
                    .map(|s| color(s).a)
                    .sum::<f32>();
                assert!(alpha <= 0.35, "{alpha}");
                series.push((now, alpha));
            },
        );
        let found = peaks(&series, 0.02);
        assert_eq!(found.len(), beats, "{found:?}");
        assert!(found.windows(2).all(|p| p[1] - p[0] >= 1000), "{found:?}");
    }
}

/// 強くするほど、粒子も図形も多く、長くなる。
#[test]
fn stronger_means_more_and_longer() {
    for kind in EffectKind::ALL {
        for rare in [false, true] {
            for seed in 0..3 {
                let measure = |level| {
                    let o = sized(&order(&[*kind], level, rare), FULL_HD, seed);
                    let (mut particles, mut shapes) = (0, 0);
                    let end = play(&o, 100, |_, animation, s| {
                        particles = particles.max(animation.particle_count());
                        shapes += s.len();
                    });
                    (particles, shapes, end)
                };
                let [low, normal, high] = LEVELS.map(measure);
                for (a, b) in [(low, normal), (normal, high)] {
                    assert!(
                        a.0 < b.0 && a.1 < b.1 && a.2 < b.2,
                        "{kind:?} {rare} {seed}: {low:?} {normal:?} {high:?}"
                    );
                }
            }
        }
    }
}

/// 同じ注文からは同じ絵が出る。種を変えれば変わる。
#[test]
fn same_seed_same_picture() {
    let picture = |seed| {
        let mut animation = Animation::new(&sized(
            &order(EffectKind::ALL, Level::Normal, false),
            FULL_HD,
            seed,
        ));
        let mut shapes = Vec::new();
        animation.advance(1500);
        animation.draw(&mut shapes);
        shapes
    };
    assert_eq!(picture(7), picture(7));
    assert_ne!(picture(7), picture(8));
}

/// コマの間隔が変わっても、同じ時刻には同じ絵になり、同じ時刻に終わる。
#[test]
fn picture_does_not_depend_on_frame_interval() {
    let o = order(EffectKind::ALL, Level::Normal, true);
    let at = |steps: &[u32], until: u32| {
        let mut animation = Animation::new(&o);
        let mut now = 0;
        for dt in steps.iter().cycle() {
            if now >= until {
                break;
            }
            let dt = (*dt).min(until - now);
            animation.advance(dt);
            now += dt;
        }
        let mut shapes = Vec::new();
        animation.draw(&mut shapes);
        shapes
    };
    for until in [333, 1500, 4001] {
        let once = at(&[until], until);
        assert!(!once.is_empty());
        assert_eq!(once, at(&[1], until));
        assert_eq!(once, at(&[16, 17], until));
        assert_eq!(once, at(&[7, 0, 250, 33], until));
    }
    // 終わるのは、刻みによらず、エフェクトの長さを過ぎた最初のコマ。
    for dt in [16, 33, 100] {
        let mut animation = Animation::new(&o);
        let mut now = 0;
        while !animation.is_finished() {
            animation.advance(dt);
            now += dt;
        }
        assert!(
            (animation.end..animation.end + dt).contains(&now),
            "{dt}: {now}"
        );
    }
}

/// 描画が長く止まっても固まらない。時間は進み、終わったあとは何も描かない。
#[test]
fn huge_interval_finishes_at_once() {
    for dt in [MAX_DURATION_MS, u32::MAX] {
        let mut animation = Animation::new(&order(EffectKind::ALL, Level::High, true));
        animation.advance(dt);
        animation.advance(dt);
        assert!(animation.is_finished());
        let mut shapes = vec![Shape::Fill {
            color: Color::default(),
        }];
        animation.draw(&mut shapes);
        assert!(shapes.is_empty());
    }
}

/// 出す種類がなければ、すぐに終わる。
#[test]
fn no_kinds_finishes_immediately() {
    let animation = Animation::new(&order(&[], Level::High, true));
    let mut shapes = Vec::new();
    animation.draw(&mut shapes);
    assert!(animation.is_finished() && shapes.is_empty());
    assert_eq!(animation.particle_count(), 0);
}

/// 同じ種類を並べても、1つ分しか出さない。
#[test]
fn repeated_kinds_count_once() {
    let count = |kinds: &[EffectKind]| {
        let mut animation = Animation::new(&order(kinds, Level::Normal, false));
        animation.advance(1000);
        animation.particle_count()
    };
    let kind = EffectKind::Confetti;
    assert_eq!(count(&[kind]), count(&[kind, kind, kind]));
}

/// 描けない大きさや範囲、制御文字だらけの文言でも、落ちずに描ける値だけを返す。
#[test]
fn broken_orders_stay_drawable() {
    let bad = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -5.0,
        0.0,
        1.0,
        1e30,
    ];
    let messages = [
        String::new(),
        " \n\t\u{0} ".to_string(),
        "あ\nい\r\nう".to_string(),
        "長".repeat(5000),
    ];
    for (i, v) in bad.into_iter().enumerate() {
        let other = bad[(i + 3) % bad.len()];
        for (width, height) in [(v, other), (v, FULL_HD.1), (FULL_HD.0, v)] {
            let mut o = Order {
                width,
                height,
                region: Some(RectF {
                    x: other,
                    y: v,
                    w: v,
                    h: other,
                }),
                seed: u64::MAX,
                ..order(EffectKind::ALL, Level::High, i % 2 == 0)
            };
            o.design.message = messages[i % messages.len()].clone();
            o.design.accent = Rgb::new(0, 0, 0);
            play(&o, 400, |now, _, shapes| {
                assert_drawable(shapes, &format!("{width} {height} {now}"));
            });
        }
    }
    // 大きさはふつうで、範囲だけが壊れている場合。
    for v in bad {
        let o = Order {
            region: Some(RectF {
                x: v,
                y: 10.0,
                w: 1e30,
                h: v,
            }),
            ..order(&[EffectKind::Spotlight], Level::Normal, false)
        };
        play(&o, 200, |_, _, shapes| assert_drawable(shapes, "region"));
    }
}

/// 粒子を半分にすると、今ある数も、以後に出る数も半分くらいになり、絵は残る。
#[test]
fn halving_thins_out_present_and_future() {
    for kind in [
        EffectKind::Confetti,
        EffectKind::Cracker,
        EffectKind::Fireworks,
    ] {
        let o = order(&[kind], Level::High, false);
        let (mut full, mut half) = (Animation::new(&o), Animation::new(&o));
        full.advance(1200);
        half.advance(1200);
        let before = half.particle_count();
        half.halve_particles();
        assert!(half.particle_count() <= before / 2 + 2, "{kind:?}");
        assert!(half.particle_count() + 2 >= before / 2, "{kind:?}");
        let (mut sum, mut thinned) = (0, 0);
        for _ in 0..40 {
            full.advance(50);
            half.advance(50);
            sum += full.particle_count();
            thinned += half.particle_count();
        }
        let ratio = thinned as f32 / sum as f32;
        assert!((0.4..0.6).contains(&ratio), "{kind:?}: {ratio}");
        // 何度呼んでも壊れず、終わりまで進む。
        for _ in 0..70 {
            half.halve_particles();
            half.advance(100);
        }
        assert!(half.is_finished());
    }
}

/// 主役の色は、どの種類でも、レアでも、どこかに使われる。
#[test]
fn accent_color_shows_in_every_effect() {
    for kind in EffectKind::ALL {
        for rare in [false, true] {
            let colors = |accent| {
                let mut o = order(&[*kind], Level::Normal, rare);
                o.design.accent = accent;
                let mut all = Vec::new();
                play(&o, 100, |_, _, shapes| all.extend(shapes.iter().map(color)));
                all
            };
            let (red, blue) = (
                colors(Rgb::new(0xff, 0x20, 0x20)),
                colors(Rgb::new(0x20, 0x40, 0xff)),
            );
            assert_eq!(red.len(), blue.len());
            let changed = red.iter().zip(&blue).filter(|(a, b)| a != b).count();
            // 1つ2つの飾りではなく、目に入るくらいの数が変わる。
            assert!(
                changed * 40 > red.len(),
                "{kind:?} {rare}: {changed}/{}",
                red.len()
            );
        }
    }
}

/// レアは金色中心で、ふつうのエフェクトとは一目で違う。
#[test]
fn rare_effects_are_mostly_gold() {
    let gold = |c: Color| c.r > 0.55 && c.r > c.g && c.g > c.b + 0.15;
    for kind in EffectKind::ALL {
        let share = |rare| {
            // 煙や暗幕のような脇役を除き、色のはっきりした図形の中の割合を見る。
            let (mut golden, mut vivid) = (0, 0);
            play(
                &order(&[*kind], Level::Normal, rare),
                100,
                |_, _, shapes| {
                    for c in shapes.iter().map(color).filter(|c| c.a > 0.3) {
                        let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
                        if max - min > 0.25 {
                            vivid += 1;
                            golden += usize::from(gold(c));
                        }
                    }
                },
            );
            golden as f32 / vivid.max(1) as f32
        };
        let (normal, rare) = (share(false), share(true));
        // コインは、ふつうでも金色。レアでは小判になり、画面のあちこちで金の星がきらめく。
        let apart = *kind == EffectKind::Coins || rare > normal + 0.2;
        assert!(rare > 0.6 && apart, "{kind:?}: {normal} {rare}");
    }
}

/// 垂れ幕の文字。コマごとの(時刻, 右から左へ読んだ文言, 行ごとの矩形, 不透明度)。
fn banner(o: &Order) -> Vec<(u32, String, Vec<RectF>, f32)> {
    let mut frames = Vec::new();
    play(o, 20, |now, _, shapes| {
        let (mut text, mut rects, mut alpha) = (String::new(), Vec::new(), 0.0);
        for s in shapes {
            if let Shape::Text {
                rect,
                size,
                text: part,
                vertical,
                color,
                ..
            } = s
            {
                assert!(*vertical);
                // 行の高さの合計が矩形と同じなので、伸びる途中でも文字の位置が動かない。
                let rows = part.lines().count() as f32;
                assert!((rect.h - size * rows).abs() < 0.01);
                text.push_str(&part.replace('\n', ""));
                rects.push(*rect);
                alpha = color.a;
            }
        }
        frames.push((now, text, rects, alpha));
    });
    frames
}

/// くす玉: 垂れ幕に文言の全部が出て、画面に収まり、読める時間だけはっきり見えている。
#[test]
fn kusudama_banner_is_readable() {
    for message in [
        "完",
        "ジョブ完了",
        "夜間の集計が終わりました。結果のファイルを確認してください(第三工程)",
    ] {
        for level in LEVELS {
            for (w, h) in [FULL_HD, (1080.0, 1920.0), (800.0, 600.0)] {
                let mut o = order(&[EffectKind::Kusudama], level, false);
                o.design.message = message.to_string();
                (o.width, o.height) = (w, h);
                let frames = banner(&o);
                let length = message.chars().count();
                let readable = frames
                    .iter()
                    .filter(|(_, text, _, a)| text.chars().count() == length && *a > 0.95)
                    .count();
                assert!(readable * 20 >= 2500, "{message} {level:?}: {readable}");
                for (_, _, rects, _) in &frames {
                    for r in rects {
                        assert!(r.x >= 0.0 && r.x + r.w <= w && r.y >= 0.0 && r.y + r.h <= h);
                    }
                }
            }
        }
    }
}

/// くす玉: 垂れ幕は上から1文字ずつ伸び、行は右から左へ並ぶ。文言が空なら、垂れ幕を出さない。
#[test]
fn kusudama_banner_unrolls_in_reading_order() {
    let mut o = order(&[EffectKind::Kusudama], Level::Normal, false);
    let frames = banner(&o);
    let mut shown = 0;
    for (_, text, _, _) in &frames {
        assert!("ジョブ完了".starts_with(text.as_str()), "{text}");
        let n = text.chars().count();
        assert!(n >= shown || n == 0);
        shown = n;
    }
    o.design.message = "あ".repeat(40);
    let widest = banner(&o).into_iter().map(|f| f.2).max_by_key(Vec::len);
    let rects = widest.unwrap_or_default();
    assert!(rects.len() > 1);
    assert!(rects.windows(2).all(|r| r[0].x > r[1].x));
    o.design.message = " \n".to_string();
    assert!(banner(&o).iter().all(|f| f.2.is_empty()));
}

/// 横書きの文言。コマごとの、はっきり見えている行とその矩形。
fn printed(o: &Order) -> Vec<Vec<(String, RectF)>> {
    let mut frames = Vec::new();
    play(o, 20, |_, _, shapes| {
        let mut lines: Vec<(String, RectF)> = Vec::new();
        for s in shapes {
            if let Shape::Text {
                rect,
                text,
                vertical: false,
                color,
                ..
            } = s
                && color.a > 0.95
            {
                lines.push((text.clone(), *rect));
            }
        }
        frames.push(lines);
    });
    frames
}

/// 設定で入れられる長さのメッセージは、どの並べ方でも切られない。
#[test]
fn longest_setting_message_is_not_cut() {
    let message = "字".repeat(crate::config::MAX_MESSAGE_CHARS);
    let cloth = kusudama::Layout::new(&message, 700.0, (42.0, 80.0));
    assert_eq!(
        cloth.expect("空ではない").columns.concat().concat(),
        message
    );
    let print = lettering::Lettering::new(&message, (400.0, 300.0), 80.0, 4);
    assert_eq!(print.expect("空ではない").lines.concat(), message);
}

/// トースターとスタンプ: 文言の全部が、画面の中に、読める時間だけはっきり見えている。
#[test]
fn printed_message_is_readable() {
    let messages = [
        "完",
        "ジョブ完了",
        "Build finished",
        "夜間の集計が終わりました。結果のファイルを確認してください(第三工程)",
    ];
    for kind in [EffectKind::Toaster, EffectKind::Stamp] {
        for message in messages {
            for level in LEVELS {
                for (w, h) in [FULL_HD, (1080.0, 1920.0), (800.0, 600.0)] {
                    let mut o = order(&[kind], level, false);
                    o.design.message = message.to_string();
                    (o.width, o.height) = (w, h);
                    let whole = message.replace(' ', "");
                    let frames = printed(&o);
                    let readable = frames
                        .iter()
                        .filter(|lines| {
                            let text: String = lines.iter().map(|l| l.0.as_str()).collect();
                            text.replace(' ', "") == whole
                        })
                        .count();
                    assert!(
                        readable * 20 >= 2000,
                        "{kind:?} {message} {level:?}: {readable}"
                    );
                    for (_, r) in frames.iter().flatten() {
                        assert!(r.x >= 0.0 && r.x + r.w <= w && r.y >= 0.0);
                    }
                }
            }
        }
    }
}

/// 文言が空でも、トースターとスタンプは出る。文字は描かない。
#[test]
fn printed_effects_work_without_message() {
    for kind in [EffectKind::Toaster, EffectKind::Stamp] {
        let mut o = order(&[kind], Level::Normal, false);
        o.design.message = " \n".to_string();
        assert!(printed(&o).iter().all(Vec::is_empty));
        let mut most = 0;
        play(&o, 100, |_, _, shapes| most = most.max(shapes.len()));
        assert!(most > 100, "{kind:?}");
    }
}

/// 文言を見せるものを同時に出しても、文言どうしは重ならない。
#[test]
fn messages_stand_side_by_side() {
    for (w, h) in [FULL_HD, (3840.0, 2160.0), (1080.0, 1920.0)] {
        for level in LEVELS {
            let o = sized(&order(&presets::SPEAKERS, level, false), (w, h), 1);
            let mut together = 0;
            play(&o, 50, |_, _, shapes| {
                let mut spans: Vec<(f32, f32)> = Vec::new();
                for s in shapes {
                    if let Shape::Text { rect, .. } = s {
                        spans.push((rect.x, rect.x + rect.w));
                    }
                }
                spans.sort_by(|a, b| a.0.total_cmp(&b.0));
                // 同じトーストの上の行どうしは、ほぼ同じ位置にあるので、1つと数える。
                spans.dedup_by(|a, b| (a.0 - b.0).abs() < w * 0.02);
                assert!(spans.windows(2).all(|s| s[0].1 <= s[1].0), "{spans:?}");
                together = together.max(spans.len());
            });
            assert_eq!(together, presets::SPEAKERS.len(), "{level:?}");
        }
    }
}

/// 1種だけなら、図形の数は3,000個まで。いちばん重い花火がこのくらいになる。
#[test]
fn single_effects_stay_light() {
    for kind in EffectKind::ALL {
        for rare in [false, true] {
            for seed in 0..3 {
                let o = sized(&order(&[*kind], Level::High, rare), (3840.0, 2160.0), seed);
                play(&o, 50, |now, _, shapes| {
                    assert!(shapes.len() < 3_000, "{kind:?} {now}: {}", shapes.len());
                });
            }
        }
    }
}

/// スポットライトが照らしている矩形を、始まりと終わりの動きを除いて集める。
fn holes(o: &Order) -> Vec<Option<RectF>> {
    let mut found = Vec::new();
    play(o, 50, |now, _, shapes| {
        if (1000..2500).contains(&now) {
            found.push(shapes.iter().find_map(|s| match s {
                Shape::FillExcept { hole, .. } => Some(*hole),
                _ => None,
            }));
        }
    });
    found
}

/// スポットライト: 範囲が端にあっても、極端に小さくても、余白を付けて照らし、枠は画面に収まる。
#[test]
fn spotlight_lights_the_region() {
    let regions = [
        (1200.0, 340.0, 220.0, 48.0),
        (0.0, 0.0, 1.0, 1.0),
        (1915.0, 1075.0, 5.0, 5.0),
        (0.0, 0.0, 1920.0, 1080.0),
        (-100.0, 500.0, 200.0, 30.0),
    ];
    for (x, y, w, h) in regions {
        let o = Order {
            region: Some(RectF { x, y, w, h }),
            ..order(&[EffectKind::Spotlight], Level::Normal, false)
        };
        for hole in holes(&o) {
            let hole = hole.expect("範囲があるのに照らしていない");
            assert!(hole.x > 0.0 && hole.x + hole.w < 1920.0);
            assert!(hole.y > 0.0 && hole.y + hole.h < 1080.0);
            assert!(hole.w >= 60.0 && hole.h >= 40.0, "{hole:?}");
            // 枠を画面の中に収めるために譲る分(8px)を除いて、範囲を覆う。
            assert!(hole.x <= x.max(8.0) && hole.x + hole.w >= (x + w).min(1912.0));
            assert!(hole.y <= y.max(8.0) && hole.y + hole.h >= (y + h).min(1072.0));
        }
    }
}

/// スポットライト: 範囲のないモニター(範囲が画面の外のときも同じ)は、少し暗くするだけ。
#[test]
fn spotlight_without_region_only_dims() {
    let off_screen = RectF {
        x: 5000.0,
        y: 0.0,
        w: 100.0,
        h: 100.0,
    };
    for region in [None, Some(off_screen), Some(RectF::default())] {
        let o = Order {
            region,
            ..order(&[EffectKind::Spotlight], Level::High, false)
        };
        let mut darkest = 0.0_f32;
        play(&o, 50, |_, _, shapes| {
            assert!(shapes.iter().all(|s| matches!(s, Shape::Fill { .. })));
            assert!(shapes.len() <= 1);
            darkest = darkest.max(max_alpha(shapes));
        });
        assert!((0.1..0.5).contains(&darkest), "{darkest}");
    }
}

/// 花火と同時に出しても、スポットライトの範囲は暗くしない(暗幕は1枚にまとめる)。
#[test]
fn veils_do_not_stack_over_the_region() {
    let o = order(
        &[EffectKind::Fireworks, EffectKind::Spotlight],
        Level::High,
        false,
    );
    play(&o, 100, |_, _, shapes| {
        let veils = shapes
            .iter()
            .filter(|s| matches!(s, Shape::Fill { .. } | Shape::FillExcept { .. }));
        assert!(veils.count() <= 1);
        assert!(!shapes.iter().any(|s| matches!(s, Shape::Fill { .. })));
    });
}

const KINDS: [EffectKind; 3] = [EffectKind::Cracker, EffectKind::Flash, EffectKind::Kusudama];

/// ふだんは1つだけ選ぶ。前回と違うものを選び、残りの候補はどれも出る。
#[test]
fn random_pick_avoids_previous() {
    for previous in KINDS {
        let mut seen = Vec::new();
        for seed in 0..200 {
            let picked = choose(&KINDS, Level::Normal, false, Some(previous), seed);
            assert_eq!(picked.len(), 1);
            assert_ne!(picked[0], previous);
            if !seen.contains(&picked[0]) {
                seen.push(picked[0]);
            }
        }
        assert_eq!(seen.len(), 2);
    }
}

/// 選んであるのが2種だけなら、「強」では、前回と同じでも、いつも両方を出す。
#[test]
fn high_intensity_keeps_both_of_two() {
    let two = [EffectKind::Confetti, EffectKind::Fireworks];
    for seed in 0..20 {
        for previous in [None, Some(two[0]), Some(two[1])] {
            assert_eq!(choose(&two, Level::High, false, previous, seed).len(), 2);
        }
    }
}

/// 前回がなければ、どの候補も同じくらい出る。
#[test]
fn random_pick_is_even() {
    let mut counts = [0_u32; 3];
    for seed in 0..9000 {
        let picked = choose(&KINDS, Level::Normal, false, None, seed);
        let i = KINDS.iter().position(|k| *k == picked[0]);
        counts[i.expect("候補にない種類")] += 1;
    }
    assert!(
        counts.iter().all(|c| (2700..3300).contains(c)),
        "{counts:?}"
    );
}

/// 候補が1つなら、前回と同じでも出す。重複は1つと数える。
#[test]
fn single_candidate_repeats() {
    let one = EffectKind::Neon;
    for selected in [&[one][..], &[one, one, one][..]] {
        assert_eq!(
            choose(selected, Level::Normal, false, Some(one), 5),
            vec![one]
        );
    }
    // 点滅を減らして1つになった場合も同じ。
    assert_eq!(
        choose(&[EffectKind::Flash, one], Level::Normal, true, Some(one), 5),
        vec![one]
    );
}

/// 点滅を減らすときは、フラッシュを出さない。
#[test]
fn reduce_flash_drops_flash() {
    for seed in 0..100 {
        let picked = choose(&KINDS, Level::Normal, true, None, seed);
        assert_ne!(picked, vec![EffectKind::Flash]);
    }
    for level in Level::ALL {
        assert!(choose(&[EffectKind::Flash], *level, true, None, 0).is_empty());
    }
}

/// 強さが「強」なら、違う種類を2つ出す。前回の1つ目は、ほかに候補があれば選ばない。
#[test]
fn high_intensity_picks_two_kinds() {
    let mut pairs = Vec::new();
    for seed in 0..200 {
        let picked = choose(&EffectKind::ALL[..4], Level::High, false, None, seed);
        assert_eq!(picked.len(), 2);
        assert_ne!(picked[0], picked[1]);
        if !pairs.contains(&picked) {
            pairs.push(picked);
        }
        let previous = Some(KINDS[0]);
        let rest = choose(&KINDS, Level::High, false, previous, seed);
        assert!(rest.len() == 2 && !rest.contains(&KINDS[0]));
    }
    // 4種から順番つきで2つ選ぶ、12通りのすべて。
    assert_eq!(pairs.len(), 12);
    // 1つしか選んでいなければ、1つ。
    let one = [EffectKind::Neon];
    assert_eq!(choose(&one, Level::High, false, Some(one[0]), 3), one);
    assert!(choose(&[], Level::High, false, None, 3).is_empty());
}

/// レアは長い目で見て3%。連番や時刻のような偏った種でも変わらない。
#[test]
fn rare_is_three_percent() {
    for (start, step) in [(0, 1), (1_798_675_200_000, 1000), (u64::MAX / 3, 1 << 40)] {
        let hits = (0..100_000_u64)
            .filter(|i| is_rare(i.wrapping_mul(step).wrapping_add(start)))
            .count();
        assert!((2750..3250).contains(&hits), "{start} {step}: {hits}");
    }
}

/// 同じ種から決めても、レアの当たりと種類は連動しない。
#[test]
fn rare_does_not_favor_a_kind() {
    let mut counts = [0_u32; 3];
    for seed in (0..100_000).filter(|s| is_rare(*s)) {
        let picked = choose(&KINDS, Level::Normal, false, None, seed);
        let i = KINDS.iter().position(|k| *k == picked[0]);
        counts[i.expect("候補にない種類")] += 1;
    }
    assert!(counts.iter().all(|c| (850..1150).contains(c)), "{counts:?}");
}

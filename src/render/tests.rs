//! render の単体試験。

#![forbid(unsafe_code)]

use super::*;
use crate::event::{EventReceiver, event_channel};
use crate::types::{EffectKind, Level, Rgb};

const WHITE: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

fn monitor(rect: Rect, primary: bool) -> MonitorInfo {
    MonitorInfo {
        rect,
        work: rect,
        primary,
        dpi: 96,
    }
}

fn show(monitors: Vec<MonitorInfo>) -> Show {
    Show {
        id: 7,
        design: Design {
            kinds: vec![EffectKind::Flash],
            intensity: Level::Low,
            rare: false,
            reduce_flash: false,
            accent: Rgb::new(255, 212, 0),
            message: "ジョブ完了".into(),
        },
        region: Some(Rect::new(1900, 300, 200, 50)),
        monitors,
        behind: None,
        hide_from_capture: true,
        seed: 42,
    }
}

/// エフェクトを始めて、出来事を受け取る口を返す。
fn start(show: Show) -> (Playing, EventReceiver) {
    static CLASS: OnceLock<WindowClass> = OnceLock::new();
    let class =
        CLASS.get_or_init(|| WindowClass::register("Monitoaster.Test.Render").expect("登録"));
    let spec = WindowSpec::default();
    let hub = platform::create_window(*class, &spec, |_, _| None).expect("宛先");
    let (events, receiver) = event_channel(hub.into());
    (play(show, events).expect("スレッド"), receiver)
}

/// `Finished` が届くまで待ち、届いた出来事を順に返す。
fn wait(receiver: &EventReceiver) -> Vec<EffectsEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        while let Some(event) = receiver.next() {
            let Event::Effects(event) = event else {
                panic!("エフェクトの出来事だけが届く: {event:?}");
            };
            seen.push(event);
        }
        if matches!(seen.last(), Some(EffectsEvent::Finished { .. })) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    seen
}

const FINISHED: EffectsEvent = EffectsEvent::Finished { id: 7 };

/// 1枚も出せなければ、`Unavailable` のあとに `Finished` が1回ずつ届く。
#[test]
fn unavailable_then_finished_when_nothing_can_be_shown() {
    for monitors in [vec![], vec![monitor(Rect::new(0, 0, 0, 1080), true)]] {
        let (playing, receiver) = start(show(monitors));
        assert_eq!(
            wait(&receiver),
            [EffectsEvent::Unavailable { id: 7 }, FINISHED]
        );
        drop(playing);
        assert!(receiver.next().is_none());
    }
}

/// 止めれば、描ける環境でも描けない環境でも、すぐに `Finished` が1回だけ届く。捨てても固まらない。
#[test]
fn stopping_finishes_soon_and_once() {
    let monitors = platform::monitors();
    let (playing, receiver) = start(show(monitors));
    thread::sleep(Duration::from_millis(300));
    let stopped = Instant::now();
    playing.stop();
    let seen = wait(&receiver);
    // 止めなければ、8秒かかる。
    assert!(stopped.elapsed() < Duration::from_secs(3));
    drop(playing);
    assert!(receiver.next().is_none());
    assert_eq!(seen.last(), Some(&FINISHED));
    assert_eq!(seen.iter().filter(|e| **e == FINISHED).count(), 1);
    assert!(seen.len() <= 2);
}

/// 始めてすぐ捨てても、スレッドは終わりまで進み、`Finished` を残す。
#[test]
fn dropping_right_away_waits_for_thread() {
    let (playing, receiver) = start(show(platform::monitors()));
    drop(playing);
    assert_eq!(wait(&receiver).last(), Some(&FINISHED));
}

/// 主モニターから作る。番号(乱数の種に使う)は元の並びのまま。
#[test]
fn primary_monitor_opens_first() {
    let monitors = [
        monitor(Rect::new(-1920, 0, 1920, 1080), false),
        monitor(Rect::new(0, 0, 1920, 1080), true),
        monitor(Rect::new(1920, 0, 1280, 720), false),
    ];
    let order: Vec<usize> = opening_order(&monitors).iter().map(|(i, _)| *i).collect();
    assert_eq!(order, [1, 0, 2]);
}

/// 範囲は、モニターの左上を原点とする座標に直す。重なっていないモニターには渡さない。
#[test]
fn order_uses_monitor_coordinates() {
    let left = monitor(Rect::new(0, 0, 1920, 1080), true);
    let right = monitor(Rect::new(1920, 200, 1280, 720), false);
    let below = monitor(Rect::new(0, 1080, 1920, 1080), false);
    let show = show(vec![left, right, below]);
    let orders: Vec<Order> = show
        .monitors
        .iter()
        .enumerate()
        .map(|(i, m)| order_for(&show, i, m))
        .collect();
    let region = |x, y| RectF {
        x,
        y,
        w: 200.0,
        h: 50.0,
    };
    assert_eq!(orders[0].region, Some(region(1900.0, 300.0)));
    assert_eq!(orders[1].region, Some(region(-20.0, 100.0)));
    assert_eq!(orders[2].region, None);
    assert_eq!((orders[1].width, orders[1].height), (1280.0, 720.0));
    assert!(orders[0].seed != orders[1].seed && orders[1].seed != orders[2].seed);
}

/// `n` コマ続けて同じ間隔だったとき、半分にするのは何回か。
fn halvings(load: &mut Load, n: u32, ms: u64) -> usize {
    (0..n)
        .filter(|_| load.is_heavy(Duration::from_millis(ms)))
        .count()
}

/// 60fps と、20ms ごとに書き換わる画面では減らさない。遅い状態が続いたら減らす。
#[test]
fn slow_frames_halve_particles() {
    assert_eq!(halvings(&mut Load::default(), 500, 17), 0);
    assert_eq!(halvings(&mut Load::default(), 500, 20), 0);
    assert_eq!(halvings(&mut Load::default(), 23, 40), 0);
    assert_eq!(halvings(&mut Load::default(), 24, 40), 1);
}

/// 1コマだけの引っかかりや、始まりの数コマの遅れでは減らさない。
#[test]
fn hiccups_do_not_halve_particles() {
    let mut load = Load::default();
    assert_eq!(halvings(&mut load, 8, 200), 0);
    for _ in 0..50 {
        assert_eq!(halvings(&mut load, 1, 300), 0);
        assert_eq!(halvings(&mut load, 9, 16), 0);
    }
}

/// 半分にして速くなったなら、もう1回だけ減らせる。速くならなければ、それ以上は減らさない。
#[test]
fn halving_stops_when_it_does_not_help() {
    let mut load = Load::default();
    assert_eq!(halvings(&mut load, 24, 80), 1);
    assert_eq!(halvings(&mut load, 24, 50), 1);
    assert_eq!(halvings(&mut load, 500, 30), 0);

    let mut slow_screen = Load::default();
    assert_eq!(halvings(&mut slow_screen, 500, 33), 1);
}

/// 値のおかしい図形、大きさのない図形、見えない図形は描かない。色は範囲に収める。
#[test]
fn unusable_shapes_are_dropped() {
    assert!(ink(WHITE, &[10.0, -10.0], &[1.0]).is_some());
    assert!(ink(WHITE, &[], &[]).is_some());
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30] {
        assert!(ink(WHITE, &[bad], &[1.0]).is_none());
        assert!(ink(WHITE, &[0.0], &[bad]).is_none());
    }
    assert!(ink(WHITE, &[0.0], &[0.0]).is_none());
    assert!(ink(WHITE, &[0.0], &[-1.0]).is_none());
    assert!(ink(WHITE.with_alpha(0.0), &[], &[]).is_none());
    assert!(ink(WHITE.with_alpha(f32::NAN), &[], &[]).is_none());
    let color = |r| Color { r, ..WHITE };
    assert!(ink(color(f32::NAN), &[], &[]).is_none());
    assert_eq!(ink(color(7.0), &[], &[]).map(|c| c.r), Some(1.0));
    assert_eq!(ink(color(-7.0), &[], &[]).map(|c| c.r), Some(0.0));
}

fn every_shape(v: f32) -> Vec<Shape> {
    let rect = RectF {
        x: v,
        y: v,
        w: v,
        h: v,
    };
    let color = WHITE;
    vec![
        Shape::Quad {
            x: v,
            y: v,
            w: v,
            h: v,
            angle: v,
            color,
        },
        Shape::Circle {
            x: v,
            y: v,
            r: v,
            color,
        },
        Shape::Ellipse {
            x: v,
            y: v,
            rx: v,
            ry: v,
            angle: v,
            color,
        },
        Shape::Glow {
            x: v,
            y: v,
            r: v,
            color,
        },
        Shape::Line {
            x1: v,
            y1: v,
            x2: v,
            y2: v,
            width: v,
            color,
        },
        Shape::HalfDisc {
            x: v,
            y: v,
            r: v,
            angle: v,
            color,
        },
        Shape::Text {
            rect,
            size: v,
            text: "あ".into(),
            vertical: true,
            angle: v,
            color,
        },
        Shape::FillExcept {
            hole: rect,
            feather: v,
            color: color.with_alpha(0.0),
        },
    ]
}

/// おかしな値の図形が混ざっても描画は失敗せず、ほかの図形は描かれる。図形のないところは透明。
#[test]
fn odd_values_do_not_break_the_frame() {
    let mut shapes = Vec::new();
    for v in [
        f32::NAN,
        f32::INFINITY,
        -1e38,
        1e38,
        0.0,
        -5.0,
        f32::MIN_POSITIVE,
    ] {
        shapes.extend(every_shape(v));
    }
    // 描ける範囲で最も極端な値。画面のほとんどが、どれかの図形の外にある。
    shapes.extend(every_shape(-MAX_COORDINATE));
    shapes.push(Shape::Circle {
        x: MAX_COORDINATE,
        y: 50.0,
        r: 1000.0,
        color: WHITE,
    });
    shapes.push(Shape::Quad {
        x: 50.0,
        y: 50.0,
        w: 20.0,
        h: 20.0,
        angle: 0.0,
        color: WHITE,
    });
    let pixels = platform::draw_offscreen(100, 100, |c| paint(c, &shapes)).expect("描画");
    assert_eq!(pixels[50 * 100 + 50], [255; 4]);
    assert_eq!(pixels[10 * 100 + 80], [0; 4]);
}

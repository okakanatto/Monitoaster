//! 範囲の選択の操作。マウスとキーボードの入力から、選択中の矩形を決める([`Picker`])。
//!
//! 画面には触れない。ui の選択画面が入力を渡し、返ってきた結果を描く。OS に依存しない。

#![forbid(unsafe_code)]

use crate::types::{MIN_REGION_SIZE, Point, Rect};

/// 矢印キー1回で動く量(画素)。
const STEP: i32 = 1;

/// Shift を押しながらの矢印キー1回で動く量(画素)。
const FAST_STEP: i32 = 10;

/// クリックで選べるウィンドウ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowChoice {
    /// 見えている範囲。ここをクリックすると選べる。
    pub visible: Rect,
    /// 選んだときの範囲。`visible` からタイトルバーを除いたもの。帯の色は、前面かどうかで変わってしまうため。
    pub body: Rect,
}

/// 選択画面で受けた入力。座標は画面座標。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickInput {
    Move(Point),
    Down(Point),
    /// 選択を開いた直後に、左ボタンを押した。開くボタンをダブルクリックした2回目かもしれない。
    SecondDown(Point),
    Up(Point),
    /// 右クリック。取り消す。
    RightClick,
    /// 矢印キー。`dx`、`dy` は -1、0、1。
    Arrow {
        dx: i32,
        dy: i32,
        /// Shift を押しているか。真なら速く動かす。
        fast: bool,
    },
    Space,
    Enter,
    Escape,
    /// マウスの捕捉を失った(ほかのウィンドウが前に出たなど)。
    CaptureLost,
}

/// 入力の結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickResult {
    /// まだ決まらない。描き直して、選択を続ける。
    Continue,
    /// 決まった。
    Picked {
        region: Rect,
        /// ウィンドウを選んだのなら、[`Picker::set_windows`] に渡した並びの番号。
        window: Option<usize>,
    },
    /// 取り消した。
    Cancelled,
}

/// 選択の始点。
#[derive(Clone, Copy, Debug)]
enum Anchor {
    /// 決まっていない。
    None,
    /// マウスで押した点。離したら決まる。
    Mouse {
        from: Point,
        /// ダブルクリックの2回目かもしれない。
        second: bool,
    },
    /// Space で決めた点。Enter で決まる。
    Keyboard(Point),
}

/// 範囲の選択の進行。
///
/// マウスとキーボードは同じ「今の位置」を動かす。混ざったときは次のように扱う。
///
/// - 左ボタンを押したら、いつでもマウスの操作に切り替える。キーボードで決めた始点は捨てる。
/// - ドラッグ中は、矢印・Space・Enter を無視する(取り消しの Esc は効く)。
/// - キーボードで始点を決めたあとにマウスを動かすと、選択はマウスの位置まで広がる。確定は Enter。
/// - ドラッグせずにクリックしたら、カーソルの下のウィンドウに決める。始点を決めずに Enter を押したときも同じ。
///   タイトルバーは、クリックはできるが、範囲には入れない([`WindowChoice`])。
/// - 選択を開いたダブルクリックの2回目([`PickInput::SecondDown`])は、ドラッグしなければ何も決めない。
/// - マウスの位置が前と同じ [`PickInput::Move`] は無視する。Windows はウィンドウが変わっただけでも送って
///   くるので、従うとキーボードで動かした位置が戻ってしまう。
#[derive(Clone, Debug)]
pub struct Picker {
    /// モニターの範囲。
    screens: Vec<Rect>,
    /// すべてのモニターを囲む矩形。
    bounds: Rect,
    /// クリックで選べるウィンドウ。手前から順に。
    windows: Vec<WindowChoice>,
    /// 今の位置。いつも `bounds` の中。
    cursor: Point,
    /// 最後に知ったマウスの位置(丸める前)。
    mouse: Point,
    anchor: Anchor,
}

impl Picker {
    /// `screens` はモニターの範囲、`cursor` は今のカーソル。
    pub fn new(screens: Vec<Rect>, cursor: Point) -> Self {
        let union = |all: Rect, screen: &Rect| all.union(screen);
        let bounds = screens.iter().fold(Rect::default(), union);
        Self {
            screens,
            bounds,
            windows: Vec::new(),
            cursor: clamp(cursor, &bounds),
            mouse: cursor,
            anchor: Anchor::None,
        }
    }

    /// クリックで選べるウィンドウを渡す。手前から順に。
    pub fn set_windows(&mut self, windows: Vec<WindowChoice>) {
        self.windows = windows;
    }

    /// 入力を1つ処理し、選択が決まったかを返す。
    pub fn input(&mut self, input: PickInput) -> PickResult {
        let dragging = matches!(self.anchor, Anchor::Mouse { .. });
        match input {
            PickInput::Move(p) => self.move_mouse(p),
            PickInput::Down(p) | PickInput::SecondDown(p) => {
                self.mouse = p;
                self.cursor = clamp(p, &self.bounds);
                self.anchor = Anchor::Mouse {
                    from: self.cursor,
                    second: matches!(input, PickInput::SecondDown(_)),
                };
            }
            PickInput::Up(p) => {
                self.move_mouse(p);
                if dragging {
                    let second = matches!(self.anchor, Anchor::Mouse { second: true, .. });
                    let picked = self.pick(!second);
                    self.anchor = Anchor::None;
                    if let Some(picked) = picked {
                        return picked;
                    }
                }
            }
            PickInput::RightClick | PickInput::Escape => return PickResult::Cancelled,
            PickInput::CaptureLost => {
                if dragging {
                    self.anchor = Anchor::None;
                }
            }
            PickInput::Arrow { .. } | PickInput::Space | PickInput::Enter if dragging => {}
            PickInput::Arrow { dx, dy, fast } => {
                let step = if fast { FAST_STEP } else { STEP };
                let moved = Point {
                    x: self.cursor.x.saturating_add(dx.saturating_mul(step)),
                    y: self.cursor.y.saturating_add(dy.saturating_mul(step)),
                };
                self.cursor = self.nearest_on_screen(moved);
            }
            PickInput::Space => self.anchor = Anchor::Keyboard(self.cursor),
            PickInput::Enter => {
                // 小さすぎるときは、そのまま矢印キーで広げられるように、始点を残す。
                if let Some(picked) = self.pick(matches!(self.anchor, Anchor::None)) {
                    self.anchor = Anchor::None;
                    return picked;
                }
            }
        }
        PickResult::Continue
    }

    /// 今の位置で決める。ドラッグした矩形か、`or_window` なら、カーソルの下のウィンドウ。
    fn pick(&self, or_window: bool) -> Option<PickResult> {
        let dragged = self.large_enough().map(|region| (region, None));
        let picked = dragged.or_else(|| {
            let (index, region) = self.window().filter(|_| or_window)?;
            Some((region, Some(index)))
        });
        picked.map(|(region, window)| PickResult::Picked { region, window })
    }

    /// 今決めたら選ばれる矩形。ドラッグした矩形か、カーソルの下のウィンドウ。どちらもなければ `None`。
    pub fn selection(&self) -> Option<Rect> {
        let window = || self.window().map(|(_, region)| region);
        match self.anchor {
            Anchor::None => window(),
            // 押しただけでは、まだウィンドウを選ぶつもりかもしれない。
            Anchor::Mouse { .. } => self.large_enough().or_else(window),
            Anchor::Keyboard(a) => Some(Rect::from_corners(a, self.cursor)),
        }
    }

    /// 今の位置にあるいちばん手前のウィンドウの番号と、選んだときの範囲(監視できる部分)。
    fn window(&self) -> Option<(usize, Rect)> {
        let mut windows = self.windows.iter().enumerate();
        let (index, choice) = windows.find(|(_, c)| c.visible.contains(self.cursor))?;
        // 先に画面の外の分を切り取る。2画面にまたがっていて、残りがすべて見えていれば、両方の分を選べる。
        let region = |rect: Rect| {
            rect.intersect(&self.bounds)
                .and_then(|inside| inside.fit_on_screen(&self.screens))
        };
        // タイトルバーのほかにほとんど何も見えていなければ、帯も含める。
        let region = region(choice.body).or_else(|| region(choice.visible))?;
        Some((index, region))
    }

    /// `at` にいちばん近い、画面の中の点。高さのそろわないモニターでは、囲む矩形の中にも、画面のない所がある。
    fn nearest_on_screen(&self, at: Point) -> Point {
        let distance = |p: &Point| {
            let (dx, dy) = (
                i64::from(p.x) - i64::from(at.x),
                i64::from(p.y) - i64::from(at.y),
            );
            dx.abs() + dy.abs()
        };
        let places = self.screens.iter().map(|screen| clamp(at, screen));
        places.min_by_key(distance).unwrap_or(self.cursor)
    }

    /// 始点から今の位置までの矩形。
    fn dragged(&self) -> Option<Rect> {
        match self.anchor {
            Anchor::None => None,
            Anchor::Mouse { from, .. } | Anchor::Keyboard(from) => {
                Some(Rect::from_corners(from, self.cursor))
            }
        }
    }

    /// 今の位置(キーボードで動かしたときは、その位置)。
    pub fn cursor(&self) -> Point {
        self.cursor
    }

    /// マウスが動いた。前と同じ場所なら何もしない。
    fn move_mouse(&mut self, p: Point) {
        if p != self.mouse {
            self.mouse = p;
            self.cursor = clamp(p, &self.bounds);
        }
    }

    /// 範囲にできる大きさまで選んでいれば、その矩形。
    fn large_enough(&self) -> Option<Rect> {
        self.dragged()
            .filter(|r| r.w >= MIN_REGION_SIZE && r.h >= MIN_REGION_SIZE)
    }
}

/// 点を矩形の中に丸める。空の矩形なら左上。
fn clamp(p: Point, r: &Rect) -> Point {
    // 右端と下端は含まないので、1つ手前まで。
    let last = |start: i32, end: i32| end.saturating_sub(1).max(start);
    Point {
        x: p.x.clamp(r.x, last(r.x, r.right())),
        y: p.y.clamp(r.y, last(r.y, r.bottom())),
    }
}

/// カーソルの近くに出す、大きさの表示の位置を決める。ふつうは右下。モニターからはみ出すなら反対側に回す。
///
/// 横と縦は別々に決める。反対側にも入らなければモニターの中に寄せ、表示の方が大きければ左上をそろえる
/// (数字の頭が読めるように)。
pub fn label_position(cursor: Point, label_w: i32, label_h: i32, gap: i32, monitor: Rect) -> Point {
    let place = |at: i32, size: i32, start: i32, end: i32| {
        let size = size.max(0);
        let last = end.saturating_sub(size);
        let after = at.saturating_add(gap);
        let before = at.saturating_sub(gap).saturating_sub(size);
        let p = if after <= last { after } else { before };
        p.min(last).max(start)
    };
    Point {
        x: place(cursor.x, label_w, monitor.x, monitor.right()),
        y: place(cursor.y, label_h, monitor.y, monitor.bottom()),
    }
}

#[cfg(test)]
mod tests;

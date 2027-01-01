//! 監視先のウィンドウの動きを追い、監視を続けられるかを判断する。judge と watch が使う。
//!
//! 監視ワーカーが確認のたびに調べた、ウィンドウの様子([`Snapshot`])と、範囲を隠しているウィンドウの矩形を
//! 受け取る。位置・大きさ・状態だけを見て、タイトルや中身は見ない。OS に依存しない。

#![forbid(unsafe_code)]

use crate::types::{MIN_REGION_SIZE, Rect};

/// 動いたウィンドウが止まったとみなすまでの時間(ミリ秒)。
const SETTLE_MS: u64 = 1_000;

/// 問題が解消してから、または隠していたものがなくなってから、判定に使うまでの待ち(ミリ秒)。ウィンドウの
/// 消える動きや描き直しを、画面の変化と取り違えるのを防ぐ。
const CLEAR_MS: u64 = 500;

/// 拡大率が変わったときに、範囲の辺を、計算した位置より外へ広げる幅(画素)。タイトルバーなどは拡大率どおりの
/// 大きさにならず、中身が数画素ずれるため。
const ZOOM_SLACK: i32 = 2;

/// 中身の拡大が 1.0 とこれより近ければ、拡大していないとみなす。拡大は掛け合わせて求めるので、元の拡大率に戻っても、
/// 1.0 ちょうどにならないことがある。
const ZOOM_ERROR: f64 = 0.001;

/// アプリが自分で描くタイトルバーの、高さの目安(拡大率100%のとき)。ブラウザーなどのタブの列まで含む。
pub const OWN_TITLE: i32 = 48;

/// 監視先のウィンドウの様子。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// ウィンドウがまだあるか。
    pub exists: bool,
    /// 前面にあって、操作を受けているか。
    pub front: bool,
    /// 前面にあるのが、このウィンドウの出した小窓(吹き出しやダイアログ)か。その間、タイトルバーを前面の色のままに
    /// するアプリと、しないアプリがある。
    pub popup: bool,
    /// 最小化されているか。非表示になった場合も真。
    pub minimized: bool,
    /// 別の仮想デスクトップにあるか(DWM のクローク)。
    pub cloaked: bool,
    /// ウィンドウの矩形(画面座標)。
    pub rect: Rect,
    /// 見えている範囲(画面座標)。`rect` から、見えないサイズ変更の枠を除いたもの。
    pub visible: Rect,
    /// 見えている範囲の上端から、前面かどうかで見た目が変わる所(タイトルバー)の高さ。なければ 0。
    pub title: i32,
    /// ウィンドウの DPI。拡大率に対応していないアプリでは、どのモニターにあっても変わらない。
    pub dpi: u32,
    /// ウィンドウのあるモニターの DPI。
    pub monitor_dpi: u32,
}

impl Snapshot {
    /// ウィンドウがあり、今のデスクトップに出ているか。ほかのウィンドウに隠れているかは見ない。
    pub fn is_shown(&self) -> bool {
        self.exists && !self.minimized && !self.cloaked
    }
}

/// 監視を続けられない理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// ほかのウィンドウに隠れている。続けてよい隠れ方かは judge が判断する。
    Covered,
    /// 最小化された。
    Minimized,
    /// 別の仮想デスクトップにある。
    OtherDesktop,
    /// 動いている。
    Moved,
    /// 大きさか拡大率が変わっている。
    Resized,
    /// ウィンドウが小さくなり、範囲がその中にほとんど残っていない。judge が判断する。
    OutOfWindow,
    /// 範囲が画面の外に出た。judge が判断する。
    OffScreen,
    /// 画面を取り込めない。judge が判断する。
    Unreadable,
}

/// 確認1回分の結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    /// 問題なし。判定してよい。
    Fine,
    /// 問題がある。判定を休む。
    Trouble(Trouble),
    /// 閉じられた。待っても戻らない。
    Closed,
    /// 動くか大きさが変わって、止まった。範囲を [`Tracker::region`] に置き直す。1回だけ返し、以後は新しい位置と
    /// 大きさを基準にする。
    Settled {
        /// 大きさか拡大率も変わったか。
        resized: bool,
    },
}

/// 監視先のウィンドウと、その中での範囲の位置を追う。
#[derive(Clone, Copy, Debug)]
pub struct Tracker {
    /// 基準にしている様子。使うのは、位置と大きさと DPI。
    anchor: Snapshot,
    /// 監視を始めたときに選んであった範囲の、ウィンドウの中での横の位置。
    across: Span,
    /// 同じく、縦の位置。
    down: Span,
    /// 監視を始めたときから、中身が何倍に拡大されたか。
    zoom: f64,
    /// 直前に返した結果。問題が解消したことを確かめている間は、これを返し続ける。
    last: Health,
    wait: Wait,
}

/// 判断する前に、時間がたつのを待っていること。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    /// 待っていない。
    Nothing,
    /// 動いたあと、この位置と大きさに止まるのを待っている。
    Settling {
        rect: Rect,
        dpi: u32,
        /// この位置と大きさになった時刻。
        since: u64,
    },
    /// 問題が解消したままかを確かめている。
    Clearing {
        /// 解消した時刻。
        since: u64,
    },
}

impl Tracker {
    /// `anchor` は監視を始めたときの様子、`region` は選んである範囲。
    pub fn new(anchor: &Snapshot, region: Rect) -> Self {
        let window = anchor.visible;
        Self {
            anchor: *anchor,
            across: Span::new(Edges::across(&region), Edges::across(&window)),
            down: Span::new(Edges::down(&region), Edges::down(&window)),
            zoom: 1.0,
            last: Health::Fine,
            wait: Wait::Nothing,
        }
    }

    /// 基準の位置と大きさでの範囲。
    ///
    /// 小さくなったウィンドウの外に出た分は切り取る。覚えている位置は変えないので、大きさが戻れば範囲も戻る。
    /// ウィンドウの中に十分残っていなければ([`Self::is_region_inside`])、切り取らずに返す。
    pub fn region(&self) -> Rect {
        let window = &self.anchor.visible;
        let x = self.across.place_in(Edges::across(window), self.zoom);
        let y = self.down.place_in(Edges::down(window), self.zoom);
        Rect::new(x.near, y.near, x.length(), y.length())
    }

    /// [`Self::region`] が、ウィンドウの中に十分残っているか。
    pub fn is_region_inside(&self) -> bool {
        let window = &self.anchor.visible;
        let (x, y) = (Edges::across(window), Edges::down(window));
        self.across.fit_in(x, self.zoom).is_some() && self.down.fit_in(y, self.zoom).is_some()
    }

    /// 基準にしている様子。
    pub fn anchor(&self) -> &Snapshot {
        &self.anchor
    }

    /// 監視していない間に動いたり大きさが変わったりしていても、今の様子を基準にする。最小化されていれば、
    /// 戻るまで前の基準のままにする。
    pub fn catch_up(&mut self, current: &Snapshot) {
        if !current.minimized {
            self.settle(current);
        }
    }

    /// 今の様子から、監視を続けられるかを判断する。`now` は経過ミリ秒。
    pub fn observe(&mut self, now: u64, current: &Snapshot) -> Health {
        let health = match self.assess(current) {
            Health::Fine => self.wait_to_clear(now),
            Health::Trouble(trouble @ (Trouble::Moved | Trouble::Resized)) => {
                self.wait_to_settle(now, current, trouble)
            }
            problem => {
                self.wait = Wait::Nothing;
                problem
            }
        };
        self.last = health;
        health
    }

    /// 早めに見直したいか(動いている途中など)。真なら、judge が確認の間隔を縮める。
    ///
    /// 時間がたつのを待っている間だけ真。最小化されたままのように長く続く状態では偽にして、CPU を余計に
    /// 使わない。
    pub fn is_unsettled(&self) -> bool {
        self.wait != Wait::Nothing
    }

    /// 時間を考えずに、今の様子だけを見る。複数の問題があれば、利用者が先に直すべきものを選ぶ。
    fn assess(&self, current: &Snapshot) -> Health {
        // 拡大率が変わると、ウィンドウの大きさが同じでも、中身の大きさが変わる。
        let size = |w: &Snapshot| (w.rect.w, w.rect.h, w.dpi, w.monitor_dpi);
        let place = |w: &Snapshot| (w.rect.x, w.rect.y);
        if !current.exists {
            Health::Closed
        } else if current.minimized {
            Health::Trouble(Trouble::Minimized)
        } else if current.cloaked {
            Health::Trouble(Trouble::OtherDesktop)
        } else if size(current) != size(&self.anchor) {
            Health::Trouble(Trouble::Resized)
        } else if place(current) != place(&self.anchor) {
            Health::Trouble(Trouble::Moved)
        } else {
            Health::Fine
        }
    }

    /// 問題がないと分かったとき。直前まで問題があったなら、[`CLEAR_MS`] 続くまで直前の結果を返す。
    ///
    /// 範囲をずらした直後は、止まるのをもう待ったので、重ねて待たない。
    fn wait_to_clear(&mut self, now: u64) -> Health {
        if matches!(self.last, Health::Fine | Health::Settled { .. }) {
            self.wait = Wait::Nothing;
            return Health::Fine;
        }
        let since = match self.wait {
            // 時刻が戻ったら、そこから数え直す。
            Wait::Clearing { since } if since <= now => since,
            _ => now,
        };
        if now - since >= CLEAR_MS {
            self.wait = Wait::Nothing;
            Health::Fine
        } else {
            self.wait = Wait::Clearing { since };
            self.last
        }
    }

    /// 動いたか、大きさが変わったとき。同じ所に [`SETTLE_MS`] とどまったら、そこを新しい基準にする。
    fn wait_to_settle(&mut self, now: u64, current: &Snapshot, trouble: Trouble) -> Health {
        let here = (current.rect, current.dpi);
        let since = match self.wait {
            Wait::Settling { rect, dpi, since } if (rect, dpi) == here && since <= now => since,
            _ => now,
        };
        let (rect, dpi) = here;
        if now - since < SETTLE_MS {
            self.wait = Wait::Settling { rect, dpi, since };
            return Health::Trouble(trouble);
        }
        self.settle(current);
        self.wait = Wait::Nothing;
        Health::Settled {
            resized: trouble == Trouble::Resized,
        }
    }

    /// 今の位置と大きさを、新しい基準にする。
    fn settle(&mut self, current: &Snapshot) {
        self.zoom *= zoom_ratio(&self.anchor, current);
        self.anchor = *current;
    }
}

/// ウィンドウが `old` から `new` になったとき、中身が何倍に拡大されたか。
///
/// 拡大率に対応していないアプリは、ウィンドウの DPI が変わらないまま、Windows がモニターの拡大率に合わせて全体を
/// 引き伸ばす。
fn zoom_ratio(old: &Snapshot, new: &Snapshot) -> f64 {
    let ratio = |new: u32, old: u32| match (new, old) {
        (0, _) | (_, 0) => 1.0,
        (new, old) => f64::from(new) / f64::from(old),
    };
    if new.dpi == old.dpi {
        ratio(new.monitor_dpi, old.monitor_dpi)
    } else {
        ratio(new.dpi, old.dpi)
    }
}

/// 矩形の、手前の端(左か上)と奥の端(右か下)。
#[derive(Clone, Copy, Debug)]
struct Edges {
    near: i32,
    far: i32,
}

impl Edges {
    /// 横の端。
    fn across(rect: &Rect) -> Self {
        Self {
            near: rect.x,
            far: rect.right(),
        }
    }

    /// 縦の端。
    fn down(rect: &Rect) -> Self {
        Self {
            near: rect.y,
            far: rect.bottom(),
        }
    }

    fn length(&self) -> i32 {
        self.far.saturating_sub(self.near)
    }

    /// 両方に含まれる所の長さ。重ならなければ 0 以下。
    fn overlap(&self, other: &Self) -> i32 {
        let common = Self {
            near: self.near.max(other.near),
            far: self.far.min(other.far),
        };
        common.length()
    }
}

/// ウィンドウのどちらの端から測るか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// 手前(左か上)。
    Near,
    /// 奥(右か下)。
    Far,
}

/// 範囲の辺の、ウィンドウの中での位置。
#[derive(Clone, Copy, Debug)]
struct Offset {
    /// どちらの端から測ったか。
    from: End,
    /// 監視を始めたときの、端からの画素数。端より手前なら負。
    length: i32,
}

impl Offset {
    fn new(edge: i32, window: Edges, from: End) -> Self {
        let length = match from {
            End::Near => edge.saturating_sub(window.near),
            End::Far => edge.saturating_sub(window.far),
        };
        Self { from, length }
    }

    /// ウィンドウの端が `window`、中身の拡大が `zoom` 倍のときの位置。
    fn place_in(&self, window: Edges, zoom: f64) -> i32 {
        let length = (f64::from(self.length) * zoom).round() as i32;
        match self.from {
            End::Near => window.near.saturating_add(length),
            End::Far => window.far.saturating_add(length),
        }
    }
}

/// 範囲の、ウィンドウの中での位置(横か縦)。ウィンドウの大きさが変わったときの、範囲の動き方を決める。
///
/// - ふつうは、2辺とも手前の端(左か上)から測る。
/// - 奥の端(右か下)まで選んであり、ウィンドウの半分以上なら(ウィンドウ全体など)、奥の辺だけを奥の端から
///   測る。大きさと一緒に伸び縮みする。
/// - 奥の端まで選んであり、半分より狭ければ(下端の状態の行など)、2辺とも奥の端から測る。太さは変わらない。
#[derive(Clone, Copy, Debug)]
struct Span {
    /// 手前の辺。
    near: Offset,
    /// 奥の辺。
    far: Offset,
    /// 監視を続けるのに、ウィンドウの中に残っていてほしい長さ(画素)。1以上。
    least: i32,
}

impl Span {
    /// 範囲とウィンドウの端から作る。
    fn new(region: Edges, window: Edges) -> Self {
        let inside = region.overlap(&window);
        let is_wide = inside.saturating_mul(2) >= window.length();
        let (near, far) = match (region.far >= window.far, is_wide) {
            (false, _) => (End::Near, End::Near),
            (true, true) => (End::Near, End::Far),
            (true, false) => (End::Far, End::Far),
        };
        Self {
            near: Offset::new(region.near, window, near),
            far: Offset::new(region.far, window, far),
            least: inside.clamp(1, MIN_REGION_SIZE),
        }
    }

    /// ウィンドウの端が `window`、中身の拡大が `zoom` 倍のときの、範囲の端。中に十分残っていなければ、切り取らずに
    /// 返す。奥の端は、必ず手前の端より奥にある。
    fn place_in(&self, window: Edges, zoom: f64) -> Edges {
        self.fit_in(window, zoom).unwrap_or_else(|| {
            let Edges { near, far } = self.uncut(window, zoom);
            Edges {
                near,
                far: far.max(near.saturating_add(self.least)),
            }
        })
    }

    /// 範囲の端を、ウィンドウからはみ出した分を切り取って求める。中に十分残っていなければ `None`。
    ///
    /// 拡大したときは、中身が計算した位置からずれるので、辺を少し外へ広げる。縮んで細くなりすぎた分も広げる。
    fn fit_in(&self, window: Edges, zoom: f64) -> Option<Edges> {
        let uncut = self.uncut(window, zoom);
        let is_zoomed = (zoom - 1.0).abs() >= ZOOM_ERROR;
        let edges = if is_zoomed {
            let cut = self.cut(uncut, window, ZOOM_SLACK);
            self.lengthen(cut, window)
        } else {
            self.cut(uncut, window, 0)
        };
        (edges.overlap(&window) >= self.least).then_some(edges)
    }

    /// 覚えている位置をそのまま当てはめた、範囲の端。
    fn uncut(&self, window: Edges, zoom: f64) -> Edges {
        Edges {
            near: self.near.place_in(window, zoom),
            far: self.far.place_in(window, zoom),
        }
    }

    /// ウィンドウの中にある辺は、`slack` だけ外へ広げる。外へ出た辺は、ウィンドウの端で切り取る。ただし、初めから外へ
    /// はみ出して選んであった辺(自分の側の端から測ったもの)は、切り取らない。
    fn cut(&self, edges: Edges, window: Edges, slack: i32) -> Edges {
        let near = if edges.near > window.near {
            edges.near.saturating_sub(slack).max(window.near)
        } else if self.near.from == End::Near {
            edges.near
        } else {
            window.near
        };
        let far = if edges.far < window.far {
            edges.far.saturating_add(slack).min(window.far)
        } else if self.far.from == End::Far {
            edges.far
        } else {
            window.far
        };
        Edges { near, far }
    }

    /// [`Self::least`] より短ければ、ウィンドウの中に余りがある分だけ、奥、手前の順に伸ばす。
    fn lengthen(&self, edges: Edges, window: Edges) -> Edges {
        let Edges { mut near, mut far } = edges;
        let short = self.least.saturating_sub(edges.length());
        if short > 0 {
            far = far.saturating_add(short).min(window.far.max(far));
            let short = self.least.saturating_sub(far.saturating_sub(near));
            near = near.saturating_sub(short.max(0)).max(window.near.min(near));
        }
        Edges { near, far }
    }
}

/// 判定で数えない矩形の集まり。なくなっても、少しの間([`CLEAR_MS`])は残す。
///
/// 範囲を隠しているウィンドウや、見た目が変わっている途中の所に使う。ウィンドウが閉じたり動いたりした直後は、
/// 消えていく途中の姿が写る。すぐに数えると、画面の変化と取り違えるか、消えかけの姿を基準の画像として覚えてしまう。
#[derive(Clone, Debug, Default)]
pub struct Lingering {
    /// 矩形と、それを最後に見た時刻。矩形の原点は、使う側で決める。
    seen: Vec<(Rect, u64)>,
    /// 直近に見たときの時刻。
    now: u64,
}

impl Lingering {
    /// 今ある矩形を伝える。
    pub fn observe(&mut self, now: u64, current: &[Rect]) {
        self.now = now;
        // 時刻が戻ったものは、残し続けないように捨てる。
        self.seen
            .retain(|(rect, at)| *at <= now && now - *at < CLEAR_MS && !current.contains(rect));
        self.seen.extend(current.iter().map(|rect| (*rect, now)));
    }

    /// 数えない矩形。今あるものと、なくなったばかりのもの。
    pub fn rects(&self) -> impl Iterator<Item = Rect> + '_ {
        self.seen.iter().map(|(rect, _)| *rect)
    }

    /// 数えない矩形がないか。
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    /// もうなくなったものを、まだ残しているか。
    pub fn is_clearing(&self) -> bool {
        self.seen.iter().any(|(_, at)| *at != self.now)
    }

    /// すべて忘れる。範囲が動いて、前に見たものが関係なくなったときに呼ぶ。
    pub fn clear(&mut self) {
        self.seen.clear();
    }
}

#[cfg(test)]
mod tests;

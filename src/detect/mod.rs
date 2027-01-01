//! 画像の判定。範囲の画像を1コマ(取り込み1回分)ずつ受け取り、通知する条件を満たしたかを答える。
//!
//! 入口は [`Detector::feed`]。[`crate::judge`] が、ウィンドウの様子に問題がないときだけ画像を渡す。
//! 変わった画素や指定した色の画素を数え、条件を満たした状態が決めた時間だけ続いたら、検知したと答える。
//! 「基準」は、「画面が変化したとき」で比べる元の画像のこと。監視を始めて最初のコマを使う。
//! OS に依存しないので、Linux でも単体テストできる。
//!
//! このファイルが判定器。画素を数えるのは pixels、基準は base、「動きが止まったとき」のゆっくりした動きは trail、
//! 指定色とみなす画素の見分け方は color にある。

#![forbid(unsafe_code)]

mod base;
mod color;
mod pixels;
mod trail;

use crate::marks::Marker;
use crate::types::{Rect, Trigger};
use base::Base;
use color::Likeness;
use pixels::{Shot, copy_into, cut_all, full_scale, sample_step, share};
use trail::Trail;

pub use pixels::{area, visible_parts};

/// コマとコマの間がこれ(ミリ秒)を超えたら、その間に何があったか分からないので、続いた時間を数え直す。
pub const MAX_GAP_MS: u64 = 5_000;

/// 同じ所で変わり続けるもの(回る印、秒の数字、件数)は、1コマの変化がしきい値の4分の1あれば、動きとみなす。1コマでは、
/// 形の一部しか変わらないため。
const REPEATED_MOTION_GAIN: u64 = 4;

/// 判定の設定。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    /// 通知する条件。
    pub trigger: Trigger,
    /// 色成分ごとの許容差。差がこの値と等しい場合は「同じ」とみなす。
    pub tolerance: u8,
    /// 変化の量のしきい値(0.0〜1.0)。1.0 は、範囲全体か [`Self::full_pixels`] の少ない方が変わった量。
    pub area_ratio: f64,
    /// この数の画素が変われば、変化の量は最大とみなす。
    ///
    /// 範囲全体に対する割合だけで見ると、大きな範囲では、文字が1行変わっても1%に届かない。画素の数がこれより
    /// 少ない範囲では、範囲全体に対する割合になる。
    pub full_pixels: u32,
    /// 条件を満たした状態がこの時間続いたら検知する(ミリ秒)。0 なら、満たした最初のコマで検知する。
    pub hold_ms: u32,
    /// 色の条件(ColorIn と ColorOut)の指定色(R, G, B の順)。
    pub color: [u8; 3],
    /// 色の条件で、色合いで見分けるときの幅。`None` なら、成分ごとの差([`Self::tolerance`])で見分ける。
    pub tint: Option<Tint>,
}

/// 色合いで見分けるときの幅。同じ「緑」で濃さの違うものや、縁のにじんだ小さな文字も見つけるため。別の名前で
/// 呼ばれる色(赤に対するオレンジなど)には、幅が届いても広げない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tint {
    /// 色合いの差。赤、黄、緑、水色、青、赤紫の隣どうしの差が 100。
    pub spread: u8,
    /// 鮮やかさが、指定した色の何%あればよいか。
    pub depth: u8,
}

impl Params {
    /// 画素の見分け方を決める設定(指定色と許容差)が同じか。
    fn counts_pixels_like(&self, other: &Self) -> bool {
        (self.color, self.tolerance, self.tint) == (other.color, other.tolerance, other.tint)
    }
}

/// 1コマ(取り込み1回分)の画像。
///
/// 上から下へ並び、1画素4バイト(B, G, R, X)、1行は `width * 4` バイト(詰め物なし)。
/// 4バイト目(X)は判定に使わない。
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    /// 幅(画素)。
    pub width: u32,
    /// 高さ(画素)。
    pub height: u32,
    /// 画素データ。長さは `width * height * 4` でなければならない。
    pub bgra: &'a [u8],
}

/// 1コマを判定した結果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// 変化の量(0.0〜1.0)。
    pub value: f64,
    /// このコマが条件を満たしているか。
    pub hit: bool,
    /// 条件を満たした状態が続いて、検知したか。続く限り true のままになる(止めるのは呼び出し側)。
    pub fired: bool,
}

/// 検知までの進み具合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    /// 条件を満たし続けている時間(ミリ秒)。`hold_ms` で頭打ち。
    pub held_ms: u32,
    /// 検知に要る時間(ミリ秒)。
    pub hold_ms: u32,
    /// 条件の前提をまだ見ていない。Still ではまだ動いていない。ColorOut ではまだ指定色が現れていない。
    /// ColorIn では、出たままの指定色がいったん消えるのを待っている。
    pub waiting: bool,
}

/// 続いた時間を考えずに、1コマだけを見た結果。
struct Finding {
    /// 変化の量(0.0〜1.0)。
    value: f64,
    /// 条件を満たしているか。
    hit: bool,
}

impl Finding {
    /// 比べるものがまだないコマ。
    const FIRST: Self = Self {
        value: 0.0,
        hit: false,
    };
}

/// 色の条件で、画像が前と同じなら数え直さずに済ませるための記録。
#[derive(Debug, Clone)]
struct ColorCache {
    params: Params,
    /// 数えた部分。
    parts: Vec<Rect>,
    count: u64,
}

/// ウィンドウの大きさが変わったときなどに、Still で「動きを見たか」を引き継ぐか([`Detector::begin_new_scene`])。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionSeen {
    /// 同じものを監視し続けているので、引き継ぐ。忘れると、止まるのを待っている間に大きさを変えただけで、通知でき
    /// なくなる。
    Keep,
    /// 別のものが写るかもしれないので、引き継がない。
    Forget,
}

/// 判定器。コマを [`Detector::feed`] に順に渡して使う。
///
/// 覚えておく画像の領域は内部に持ち、コマごとに使い回す。
///
/// 監視の途中で何かが起きたら、覚えていることの一部を忘れる。どの関数が何を残すかは、次のとおり。
///
/// | 関数 | 基準 | 直前のコマと続いた時間 | 動きを見たこと | 指定色を見たこと | 色が消えるのを待っていること |
/// |---|---|---|---|---|---|
/// | [`relearn`](Self::relearn) | 渡した所だけ忘れる | 残す | 残す | 残す | 残す |
/// | [`forget_color`](Self::forget_color) | 残す | 残す | 残す | 忘れる | 待ち始める |
/// | [`forget_last_frame`](Self::forget_last_frame) | 残す | 忘れる | 残す | 残す | 残す |
/// | [`drop_images`](Self::drop_images) | 忘れる | 忘れる | 残す | 残す | 残す |
/// | [`begin_new_scene`](Self::begin_new_scene) | 忘れる | 忘れる | 引数で決める | 忘れる | 残す |
/// | [`await_next_event`](Self::await_next_event) | 忘れる | 忘れる | 忘れる | 忘れる | 待ち始める |
/// | [`reset`](Self::reset) | 忘れる | 忘れる | 忘れる | 忘れる | 忘れる |
///
/// 「動きを見たこと」は Still、「指定色を見たこと」は ColorOut で、検知の前提になる。「色が消えるのを待っていること」は
/// ColorIn で、出たままの色をもう一度検知しないためのもの。
#[derive(Debug)]
pub struct Detector {
    // ---- どの条件でも使うもの ----
    /// 直前に受け取ったコマの大きさ。
    size: Option<(u32, u32)>,
    /// 直前に使った設定。
    params: Option<Params>,
    /// 条件を満たし始めた時刻。
    met_since: Option<u64>,
    /// 直前に受け取ったコマの時刻。
    last_at: Option<u64>,
    /// 見えていても数えない部分([`Detector::ignore`])。
    ignored: Vec<Rect>,
    /// 画像が前と完全に同じなら、数えずに済ませるか。済ませない場合とテストで比べるためだけに切り替える。
    skip_identical: bool,
    /// 直前のコマ(Still と色の条件で使う)。なければ空。
    prev: Vec<u8>,

    // ---- 「画面が変化したとき」(Change) ----
    base: Base,

    // ---- 「動きが止まったとき」(Still) ----
    /// 1つ前の変化の前のコマ。まだ変化を見ていなければ空。
    before_change: Vec<u8>,
    /// 変わった画素の印。
    trail: Trail,
    /// 範囲の大きさが変わる前に見た、いちばん大きな動きの量。
    moved_before: f64,

    // ---- 「動きが止まったとき」と「指定色が消えたとき」(ColorOut) ----
    /// これまでに数えた最大の標本数。しきい値に届いていれば、一度「動いた」「現れた」とみなす。
    ///
    /// 真偽値ではなく数で持つのは、監視中にしきい値が変わっても、新しいしきい値で判断し直せるように。
    peak: u64,

    // ---- 「指定色が現れたとき」(ColorIn) ----
    /// 出たままの指定色がいったん消えるのを待っている([`Detector::await_next_event`])。
    awaiting_absence: bool,
    /// 指定色がしきい値に届いていた最後のコマで、数えた部分。ここがまた見えていて、色がなければ、隠れたのではなく
    /// 消えたと分かる。
    color_seen: Vec<Rect>,

    // ---- 色の条件 ----
    /// 直前に数えた結果。
    color_cache: Option<ColorCache>,
}

impl Default for Detector {
    fn default() -> Self {
        Self::new()
    }
}

impl Detector {
    /// 空の判定器を作る。
    pub fn new() -> Self {
        Self {
            size: None,
            params: None,
            met_since: None,
            last_at: None,
            ignored: Vec::new(),
            skip_identical: true,
            prev: Vec::new(),
            base: Base::default(),
            before_change: Vec::new(),
            trail: Trail::default(),
            moved_before: 0.0,
            peak: 0,
            awaiting_absence: false,
            color_seen: Vec::new(),
            color_cache: None,
        }
    }

    /// 見えていても数えない部分を決める(画像の座標)。次のコマから効く。
    ///
    /// 隠れている所と違い、基準には含める。そこも含めて前と同じ画像なら、数えずに済ませるため。
    pub fn ignore(&mut self, parts: &[Rect]) {
        if self.ignored != parts {
            self.ignored = parts.to_vec();
        }
    }

    /// Change の基準のうち、ウィンドウが前面かどうかで見た目が変わる所 `parts`(タイトルバーなど。重ならない矩形)を、
    /// 今の見た目のものに替える。替えたら真を返す。見た目の変わる動きが終わるまで、少しの間はそこを数えない方がよい。
    ///
    /// 前に見たことのある見た目なら、そのときの基準に戻す。切り替えの間に起きた変化も、これで分かる。初めての見た目
    /// なら、次に見えたときの画素を覚える。そこですでに変化が起きていると見逃すが、元の見た目に戻ったときに、元の
    /// 基準と比べて気付く。
    pub fn match_look(&mut self, parts: &[Rect], is_front: bool) -> bool {
        self.base.match_look(parts, is_front)
    }

    /// `parts` の見た目が、出来事ではない理由で変わった。Change の基準のうち、そこだけを覚え直す。
    ///
    /// 次に見えたときの画素を、新しい基準にする。ほかの所は、同じ基準で比べ続ける。
    pub fn relearn(&mut self, parts: &[Rect]) {
        self.base.relearn(parts);
    }

    /// 指定色が、出来事ではない理由で現れたか消えたかもしれない。次のコマの様子を出発点にして、色の変化を見直す。
    ///
    /// もう条件を満たして時間を数えているなら、何も忘れずに続ける。
    pub fn forget_color(&mut self) {
        if self.is_counting() {
            return;
        }
        match self.params.map(|p| p.trigger) {
            Some(Trigger::ColorIn) => {
                self.awaiting_absence = true;
                self.color_seen.clear();
            }
            Some(Trigger::ColorOut) => self.peak = 0,
            Some(Trigger::Change | Trigger::Still) | None => {}
        }
    }

    /// 判定を休んだあと、同じ基準で続ける。
    ///
    /// 休む前後のコマを比べると、休んでいた間の違いを動きと取り違える。続いた時間は、途切れずに満たした時間なので、
    /// 休みをまたいで数えない。
    pub fn forget_last_frame(&mut self) {
        self.prev.clear();
        self.before_change.clear();
        self.trail.clear();
        self.met_since = None;
        self.last_at = None;
        self.color_cache = None;
    }

    /// 画面のロックやスリープなどの間、画面の画像を持たないようにする。画像の領域も手放す。
    ///
    /// 続けるときは、次のコマが新しい基準になる。
    pub fn drop_images(&mut self) {
        self.forget_last_frame();
        self.base.drop_image();
        self.before_change = Vec::new();
        self.prev = Vec::new();
    }

    /// 見た目が別のものになった(ウィンドウの大きさが変わったなど)。次のコマを新しい基準にする。
    ///
    /// 出たままの指定色が消えるのを待っていることは、忘れない。忘れると、同じ出来事をもう一度検知する。
    pub fn begin_new_scene(&mut self, motion: MotionSeen) {
        let trigger = self.params.map(|p| p.trigger);
        let moved_before = match (motion, trigger) {
            (MotionSeen::Keep, Some(Trigger::Still)) => self.peak_share().max(self.moved_before),
            // 前に引き継いでから、まだコマを渡していない。そのまま引き継ぐ。
            (MotionSeen::Keep, None) => self.moved_before,
            _ => 0.0,
        };
        let awaiting_absence = self.awaiting_absence;
        self.reset();
        self.awaiting_absence = awaiting_absence;
        self.moved_before = moved_before;
    }

    /// 検知のあと、「監視を続ける」の設定で監視に戻る。次の出来事を初めから見る。
    ///
    /// ColorIn では、いま出ている指定色がいったん消えるまで検知しない。この条件には取り直す基準がないので、色が
    /// 出たままだと同じ出来事を何度も検知してしまう。
    pub fn await_next_event(&mut self) {
        let color_seen = std::mem::take(&mut self.color_seen);
        *self = Self::new();
        self.color_seen = color_seen;
        self.awaiting_absence = true;
    }

    /// すべて忘れる。次のコマは、最初のコマとして扱う。画像の領域は、次に使い回す。
    pub fn reset(&mut self) {
        self.forget_last_frame();
        self.base.clear();
        self.size = None;
        self.params = None;
        self.peak = 0;
        self.moved_before = 0.0;
        self.awaiting_absence = false;
        self.color_seen.clear();
    }

    /// 直前のコマが条件を満たし、続いた時間を数えているか。
    pub fn is_counting(&self) -> bool {
        self.met_since.is_some()
    }

    /// 時刻 `now` のコマも条件を満たしていれば、`hold_ms` だけ続いたことになるか。
    pub fn is_due(&self, now: u64, hold_ms: u32) -> bool {
        self.met_since
            .is_some_and(|since| now.saturating_sub(since) >= u64::from(hold_ms))
    }

    /// 検知までの進み具合。直前に渡したコマまでの結果を、設定 `p` に当てはめて答える。
    ///
    /// 条件を変えた直後で、まだコマを渡していないときは、何も見ていない扱いにする。
    pub fn progress(&self, p: &Params) -> Progress {
        let same_trigger = self.params.is_some_and(|old| old.trigger == p.trigger);
        let waiting = match p.trigger {
            Trigger::Change => false,
            Trigger::ColorIn => self.awaiting_absence,
            Trigger::Still | Trigger::ColorOut => !(same_trigger && self.is_primed(p)),
        };
        let held = match (self.met_since, self.last_at) {
            (Some(since), Some(last)) if same_trigger => last.saturating_sub(since),
            _ => 0,
        };
        Progress {
            held_ms: u32::try_from(held).unwrap_or(u32::MAX).min(p.hold_ms),
            hold_ms: p.hold_ms,
            waiting,
        }
    }

    /// Still / ColorOut で、`p` のしきい値で見て、一度「動いた」「現れた」か。
    fn is_primed(&self, p: &Params) -> bool {
        let had_moved = self.moved_before > 0.0 && self.moved_before >= p.area_ratio;
        if had_moved && p.trigger == Trigger::Still {
            return true;
        }
        let measured_alike = self.params.is_some_and(|old| old.counts_pixels_like(p));
        measured_alike && self.size.is_some() && self.peak_share() >= p.area_ratio
    }

    /// これまでに見た最大の数を、直前のコマの大きさと設定で、変化の量にする。
    fn peak_share(&self) -> f64 {
        let (Some((w, h)), Some(p)) = (self.size, self.params) else {
            return 0.0;
        };
        let (w, h) = (w as usize, h as usize);
        let full = full_scale(w, h, sample_step(w, h), p.full_pixels);
        share(self.peak, full)
    }

    /// 前のコマの続きとして判定できるか。範囲の大きさか条件が変わっていたら続けられない。
    fn continues(&self, frame: &Frame, p: &Params) -> bool {
        self.size == Some((frame.width, frame.height))
            && self.params.is_some_and(|old| old.trigger == p.trigger)
    }

    /// 前のコマの続きでなければ、初めから見られるようにする。
    fn start_or_continue(&mut self, frame: &Frame, p: &Params) {
        if self.continues(frame, p) {
            self.forget_outdated_counts(p);
            return;
        }
        // 初めてのコマなら、前の検知や、大きさの変わる前から引き継いだものを残す。
        if self.params.is_some() {
            self.reset();
        }
        // 覚えておく画像は、条件によって違う。使わなくなった方の領域は手放す。
        if p.trigger != Trigger::Change {
            self.base.drop_image();
        }
        if p.trigger != Trigger::Still {
            self.before_change = Vec::new();
        }
    }

    /// 判定の途中で設定が変わったら、古い設定で数えたものを捨てる。基準は保つ。
    ///
    /// - 続いた時間: 新しい設定で満たしていた時間とは限らない。`hold_ms` だけの違いなら保つ。
    /// - 見た最大の数: 許容差か指定色が変われば、比べられない数になる。そのままだと「止まった」
    ///   「消えた」と取り違える。
    fn forget_outdated_counts(&mut self, p: &Params) {
        let Some(old) = self.params else {
            return;
        };
        if !old.counts_pixels_like(p) {
            self.peak = 0;
            self.moved_before = 0.0;
        }
        let hold_ms = p.hold_ms;
        if (Params { hold_ms, ..old }) != *p {
            self.met_since = None;
        }
    }

    /// 1コマ渡して判定する。`now` は経過ミリ秒、`hidden` はほかのウィンドウなどに隠れている所(画像の座標)。
    ///
    /// 隠れている所は数えない。Change の基準のうち、隠れていて知らない所は、初めて見えたときの画素を覚える。
    /// `marker` を渡すと、条件を満たしたコマで、数えた画素の場所を集める。満たさなければ触れない。
    ///
    /// コマが不正(幅か高さが0、またはデータの長さが `width * height * 4` でない)なら `None` を返し、
    /// 内部状態は変えない。
    ///
    /// 範囲の大きさか条件が前のコマと変わったら、自動で [`Detector::reset`] して最初のコマとして扱う。
    pub fn feed(
        &mut self,
        now: u64,
        frame: &Frame,
        hidden: &[Rect],
        p: &Params,
        marker: Option<&mut Marker>,
    ) -> Option<Reading> {
        let shot = Shot::new(frame, hidden, &self.ignored, p.full_pixels)?;
        self.start_or_continue(frame, p);
        self.size = Some((frame.width, frame.height));
        self.params = Some(*p);
        let Finding { value, hit } = match p.trigger {
            Trigger::Change => self.judge_change(&shot, p, marker),
            Trigger::Still => self.judge_still(now, &shot, p, marker),
            Trigger::ColorIn => self.judge_color_in(&shot, p, marker),
            Trigger::ColorOut => self.judge_color_out(&shot, p, marker),
        };
        Some(Reading {
            value,
            hit,
            fired: self.keep_time(now, hit, p.hold_ms),
        })
    }

    /// 「画面が変化したとき」。基準と違う画素が、しきい値まであるか。最初のコマは基準になる。
    fn judge_change(&mut self, shot: &Shot, p: &Params, marker: Option<&mut Marker>) -> Finding {
        if self.base.is_empty() {
            self.base.take(shot);
            return Finding::FIRST;
        }
        // 基準と完全に同じなら、数えるまでもない。
        let count = if self.skip_identical && self.base.is_same_as(shot.data) {
            0
        } else {
            self.base.learn(shot);
            shot.count_changed(&self.base.image, p.tolerance)
        };
        let value = shot.share(count);
        let hit = value >= p.area_ratio;
        if hit && let Some(marker) = marker {
            shot.mark_changed(&self.base.image, p.tolerance, marker);
        }
        Finding { value, hit }
    }

    /// 「動きが止まったとき」。一度は動いて、今は動いていないか。最初のコマは、次のコマと比べるために覚えるだけ。
    fn judge_still(
        &mut self,
        now: u64,
        shot: &Shot,
        p: &Params,
        marker: Option<&mut Marker>,
    ) -> Finding {
        if self.prev.is_empty() {
            copy_into(&mut self.prev, shot.data);
            return Finding::FIRST;
        }
        // 直前のコマと完全に同じなら、数えるまでもない。
        let is_same = self.skip_identical && self.prev == shot.data;
        let count = if is_same {
            0
        } else {
            shot.count_changed(&self.prev, p.tolerance)
        };
        if count > 0 {
            self.trail.add(&self.prev, shot, p.tolerance);
        }
        self.peak = self.peak.max(count).max(self.trail.count);
        let has_moved = self.is_primed(p);
        let is_moving = self.check_motion(now, shot, count, has_moved, p);
        let hit = has_moved && !is_moving;
        if hit && let Some(marker) = marker {
            shot.mark_changed(&self.prev, p.tolerance, marker);
        }
        // 変化していれば、その前のコマを残す。領域は、2枚の間で使い回す。
        if count > 0 {
            std::mem::swap(&mut self.before_change, &mut self.prev);
        }
        if !is_same {
            copy_into(&mut self.prev, shot.data);
        }
        let value = shot.share(count);
        // ゆっくりでも動いている間は、画面のグラフの棒が、しきい値の点線を下回らないようにする。
        let value = if is_moving {
            value.max(p.area_ratio)
        } else {
            value
        };
        Finding { value, hit }
    }

    /// まだ動いているか。`count` は、直前のコマと違う標本の数。印の記録も進めるので、1コマに1回だけ呼ぶ。
    fn check_motion(
        &mut self,
        now: u64,
        shot: &Shot,
        count: u64,
        has_moved: bool,
        p: &Params,
    ) -> bool {
        let is_over = |count| shot.share(count) >= p.area_ratio;
        let has_enough = is_over(count) || is_over(self.trail.count);
        let expires_ms = (!has_moved).then_some(p.hold_ms);
        if (self.trail).check_growth(now, has_enough, shot.full, expires_ms) {
            return true;
        }
        // 同じ所で変わり続けるもの(回る印、秒の数字、件数)は、印が増えなくても動きとみなす。ただし、1つ前の
        // 変化の前の絵に戻っただけなら、点滅(カーソル)なので、動きとみなさない。
        is_over(count * REPEATED_MOTION_GAIN) && !self.has_returned(shot, p.tolerance)
    }

    /// 1つ前の変化の前の絵に戻ったか。
    fn has_returned(&self, shot: &Shot, tol: u8) -> bool {
        !self.before_change.is_empty() && shot.count_changed(&self.before_change, tol) == 0
    }

    /// 「指定色が現れたとき」。指定色が、しきい値まであるか。監視を始めたときにもう出ていれば、最初のコマで満たす。
    /// 前の検知のときから出たままの色などで、消えるのを待っている間([`Self::awaiting_absence`])は満たさない。
    fn judge_color_in(&mut self, shot: &Shot, p: &Params, marker: Option<&mut Marker>) -> Finding {
        let likeness = Likeness::new(p);
        let value = shot.share(self.count_color(shot, p, &likeness));
        let is_shown = value >= p.area_ratio;
        if is_shown {
            self.color_seen.clone_from(&shot.counted);
        } else if self.awaiting_absence {
            // 隠れただけの色を、消えたとみなさない。色を最後に見た所がすべて見えていて、そこに色がないときに、
            // 消えたとみなす。
            let out_of_sight = cut_all(self.color_seen.clone(), &shot.counted);
            self.awaiting_absence = !out_of_sight.is_empty();
        }
        let hit = is_shown && !self.awaiting_absence;
        if hit && let Some(marker) = marker {
            likeness.mark(shot, marker);
        }
        Finding { value, hit }
    }

    /// 「指定色が消えたとき」。一度はしきい値まであった指定色が、今はないか。
    fn judge_color_out(&mut self, shot: &Shot, p: &Params, marker: Option<&mut Marker>) -> Finding {
        let likeness = Likeness::new(p);
        let count = self.count_color(shot, p, &likeness);
        self.peak = self.peak.max(count);
        let value = shot.share(count);
        let is_shown = value >= p.area_ratio;
        let hit = self.is_primed(p) && !is_shown;
        if hit && let Some(marker) = marker {
            likeness.mark(shot, marker);
        }
        Finding { value, hit }
    }

    /// 指定色とみなす標本の数。前と同じ画像なら、前の数を使い回す。
    fn count_color(&mut self, shot: &Shot, p: &Params, likeness: &Likeness) -> u64 {
        let is_usable = |c: &&ColorCache| c.params.counts_pixels_like(p) && c.parts == shot.counted;
        if self.skip_identical
            && let Some(cache) = self.color_cache.as_ref().filter(is_usable)
            && self.prev == shot.data
        {
            return cache.count;
        }
        let count = likeness.count(shot);
        if self.skip_identical {
            copy_into(&mut self.prev, shot.data);
            self.color_cache = Some(ColorCache {
                params: *p,
                parts: shot.counted.clone(),
                count,
            });
        }
        count
    }

    /// 条件を満たし始めた時刻を覚え、`hold_ms` だけ続いたかを答える。
    fn keep_time(&mut self, now: u64, hit: bool, hold_ms: u32) -> bool {
        // 時計が戻ったときも、続いていたかは分からない。
        let connected = self
            .last_at
            .is_some_and(|last| last <= now && now - last <= MAX_GAP_MS);
        self.last_at = Some(now);
        if !hit {
            self.met_since = None;
            return false;
        }
        let since = self.met_since.filter(|_| connected).unwrap_or(now);
        self.met_since = Some(since);
        now - since >= u64::from(hold_ms)
    }
}

#[cfg(test)]
mod tests;

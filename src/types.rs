//! いくつものモジュールが同じ意味で使う、小さな型(座標、色、時刻、選択肢)。
//!
//! アプリ全体で、座標は物理ピクセルの画面座標、時間はミリ秒の整数で持つ。選択肢の型は、設定ファイルに
//! 書く名前([`Choice::key`])を持つ。画面に出す名前は text が持つ。OS に依存しない。

#![forbid(unsafe_code)]

/// 監視できる範囲の、幅と高さの下限(画素)。範囲を選ぶときは、これより小さいドラッグをクリックとみなす。
pub const MIN_REGION_SIZE: i32 = 8;

/// 画面座標の点(物理ピクセル)。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    /// 横。右が正。
    pub x: i32,
    /// 縦。下が正。
    pub y: i32,
}

/// 画面座標の矩形(物理ピクセル)。右端と下端は含まない。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    /// 左端。
    pub x: i32,
    /// 上端。
    pub y: i32,
    /// 幅。0 以下なら空。
    pub w: i32,
    /// 高さ。0 以下なら空。
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    /// 2点を対角とする矩形(どちらの点も含む)。点の順番は問わない。
    pub fn from_corners(a: Point, b: Point) -> Self {
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
        Self {
            x: x0,
            y: y0,
            w: x1.saturating_sub(x0).saturating_add(1),
            h: y1.saturating_sub(y0).saturating_add(1),
        }
    }

    /// 右端(含まない)。
    pub fn right(&self) -> i32 {
        self.x.saturating_add(self.w)
    }

    /// 下端(含まない)。
    pub fn bottom(&self) -> i32 {
        self.y.saturating_add(self.h)
    }

    /// 幅か高さが 0 以下か。
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn center(&self) -> Point {
        Point {
            x: self.x.saturating_add(self.w / 2),
            y: self.y.saturating_add(self.h / 2),
        }
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }

    /// 重なる部分。重ならなければ `None`。
    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let r = Self {
            x,
            y,
            w: self.right().min(other.right()).saturating_sub(x),
            h: self.bottom().min(other.bottom()).saturating_sub(y),
        };
        (!r.is_empty()).then_some(r)
    }

    /// 両方を囲む最小の矩形。空の矩形は無視する。
    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            w: self.right().max(other.right()).saturating_sub(x),
            h: self.bottom().max(other.bottom()).saturating_sub(y),
        }
    }

    /// 平行移動する。
    pub fn offset(&self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x.saturating_add(dx),
            y: self.y.saturating_add(dy),
            ..*self
        }
    }

    /// 四方へ `n` ずつ広げる(負なら狭める)。
    pub fn inflate(&self, n: i32) -> Self {
        Self {
            x: self.x.saturating_sub(n),
            y: self.y.saturating_sub(n),
            w: self.w.saturating_add(n.saturating_mul(2)),
            h: self.h.saturating_add(n.saturating_mul(2)),
        }
    }

    /// すべての画素が、いずれかのモニターの中にあるか。はみ出した範囲は監視できない。
    ///
    /// モニターどうしは重ならないので、重なる部分の面積の合計が自分の面積と同じかを見る。
    pub fn is_on_screen(&self, monitors: &[Self]) -> bool {
        if self.is_empty() {
            return false;
        }
        let area = |r: &Self| i64::from(r.w) * i64::from(r.h);
        let covered: i64 = monitors
            .iter()
            .filter_map(|m| self.intersect(m))
            .map(|r| area(&r))
            .sum();
        covered >= area(self)
    }

    /// 監視できる範囲に直す。すべて画面の中なら、そのまま返す。大きさや位置のそろわないモニターにまたがって、
    /// 画面のない所を含むなら、いちばん広く重なるモニターの部分だけを返す。幅か高さが [`MIN_REGION_SIZE`] に
    /// 満たなければ `None`。
    pub fn fit_on_screen(&self, monitors: &[Self]) -> Option<Self> {
        let whole = self.is_on_screen(monitors).then_some(*self);
        let largest_part = || {
            let parts = monitors.iter().filter_map(|m| self.intersect(m));
            parts.max_by_key(|r| i64::from(r.w) * i64::from(r.h))
        };
        whole
            .or_else(largest_part)
            .filter(|r| r.w >= MIN_REGION_SIZE && r.h >= MIN_REGION_SIZE)
    }
}

/// 色。R, G, B の順。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// `#rrggbb`(設定ファイルの書き方)。
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// `#rrggbb` を読む。大文字も受け付ける。形が違えば `None`。
    pub fn from_hex(s: &str) -> Option<Self> {
        let digits = s.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(digits, 16).ok()?;
        let [_, r, g, b] = v.to_be_bytes();
        Some(Self { r, g, b })
    }
}

/// モニター1台。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorInfo {
    /// モニター全体の矩形。
    pub rect: Rect,
    /// タスクバーなどを除いた作業領域。
    pub work: Rect,
    /// 主モニターか。
    pub primary: bool,
    /// DPI(拡大率100%なら 96)。
    pub dpi: u32,
}

impl MonitorInfo {
    /// `point` のあるモニター。どれにもなければ(モニターの間のすき間など)、主モニター。
    pub fn at(monitors: &[Self], point: Point) -> Option<&Self> {
        let at_point = monitors.iter().find(|m| m.rect.contains(point));
        at_point
            .or_else(|| monitors.iter().find(|m| m.primary))
            .or_else(|| monitors.first())
    }
}

/// 現地時刻。バナー、メインウィンドウの説明、履歴に出す。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockTime {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// 設定ファイルに名前で書く選択肢。
pub trait Choice: Copy + PartialEq + Sized + 'static {
    /// 選択肢のすべて。画面に並べる順。
    const ALL: &'static [Self];

    /// 設定ファイルに書く名前。
    fn key(self) -> &'static str;

    /// 名前から選ぶ。知らない名前なら `None`。
    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.key() == key)
    }

    /// [`Self::ALL`] の中の位置。選択肢ごとの値を並べた表を引くのに使う。
    fn index(self) -> usize {
        Self::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }
}

/// 選択肢の型を、設定ファイルに書く名前とともに定義する。
macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $key:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($(#[$vmeta])* $variant,)+ }

        impl Choice for $name {
            const ALL: &'static [Self] = &[$(Self::$variant,)+];
            fn key(self) -> &'static str {
                match self { $(Self::$variant => $key,)+ }
            }
        }
    };
}

choice! {
    /// 通知する条件。
    Trigger {
        /// 「画面が変化したとき」。最初のコマ(基準)と違う。
        Change = "change",
        /// 「動きが止まったとき」。一度動いたあと、静止した。
        Still = "still",
        /// 「指定した色が表示されたとき」。
        ColorIn = "color_in",
        /// 「指定した色が消えたとき」。一度現れた指定の色が消えた。
        ColorOut = "color_out",
    }
}

choice! {
    /// エフェクトの強さ。
    Level {
        Low = "low",
        Normal = "normal",
        High = "high",
    }
}

choice! {
    /// エフェクトの種類。設定の画面に並べる順。日本語の名前は [`crate::text::effect_name`] にある。
    EffectKind {
        Toaster = "toaster",
        Cracker = "cracker",
        Confetti = "confetti",
        Fireworks = "fireworks",
        Kusudama = "kusudama",
        Sakura = "sakura",
        Balloons = "balloons",
        Bubbles = "bubbles",
        Coins = "coins",
        Hearts = "hearts",
        Stamp = "stamp",
        Meteor = "meteor",
        Snow = "snow",
        Spotlight = "spotlight",
        Flash = "flash",
        Neon = "neon",
    }
}

choice! {
    /// 音の種類。
    SoundKind {
        /// クラッカーの破裂音。
        Pop = "pop",
        Fanfare = "fanfare",
        Chime = "chime",
        DrumRoll = "drumroll",
        Beep = "beep",
        /// 利用者が選んだ WAV ファイル。
        Wav = "wav",
    }
}

choice! {
    /// 通知したあとの動き。
    AfterDetect {
        /// 監視を停止する。
        Stop = "stop",
        /// 監視を続ける。エフェクトが終わってから、比べる基準の画像を取り直す。
        Continue = "continue",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Rect = Rect::new(0, 0, 100, 50);

    /// 対角の2点は、どちらの順でも、両方の点を含む矩形になる。
    #[test]
    fn from_corners_includes_both_points() {
        let (a, b) = (Point { x: 10, y: 20 }, Point { x: 4, y: 25 });
        let r = Rect::from_corners(a, b);
        assert_eq!(r, Rect::new(4, 20, 7, 6));
        assert_eq!(r, Rect::from_corners(b, a));
        assert!(r.contains(a) && r.contains(b));
    }

    /// 右端と下端は含まない。
    #[test]
    fn edges_are_exclusive() {
        assert!(A.contains(Point { x: 99, y: 49 }));
        assert!(!A.contains(Point { x: 100, y: 0 }));
        assert!(!A.contains(Point { x: 0, y: 50 }));
    }

    /// 重なりは共通部分。接しているだけなら重ならない。
    #[test]
    fn intersect_and_union() {
        let b = Rect::new(90, 40, 100, 100);
        assert_eq!(A.intersect(&b), Some(Rect::new(90, 40, 10, 10)));
        assert_eq!(A.intersect(&Rect::new(100, 0, 10, 10)), None);
        assert_eq!(A.union(&b), Rect::new(0, 0, 190, 140));
        assert_eq!(Rect::default().union(&A), A);
    }

    /// 範囲は、複数のモニターにまたがってもよいが、どこかがモニターの外なら監視できない。
    #[test]
    fn on_screen_needs_every_pixel_in_some_monitor() {
        let monitors = [
            Rect::new(0, 0, 1920, 1080),
            Rect::new(1920, 200, 1280, 1024),
        ];
        assert!(Rect::new(1900, 300, 40, 40).is_on_screen(&monitors));
        assert!(!Rect::new(1900, 100, 40, 40).is_on_screen(&monitors));
        assert!(!Rect::new(-1, 0, 10, 10).is_on_screen(&monitors));
        assert!(!Rect::new(0, 0, 0, 10).is_on_screen(&monitors));
        assert!(!A.is_on_screen(&[]));
    }

    /// 高さのそろわない2画面にまたがる範囲は、広い方の画面の部分だけにする。
    #[test]
    fn region_is_cut_to_the_screen() {
        let monitors = [Rect::new(0, 0, 1920, 1080), Rect::new(1920, 0, 1280, 1024)];
        let inside = Rect::new(1800, 900, 200, 61);
        assert_eq!(inside.fit_on_screen(&monitors), Some(inside));
        let below = Rect::new(1800, 1000, 201, 61);
        let cut = below.fit_on_screen(&monitors);
        assert_eq!(cut, Some(Rect::new(1800, 1000, 120, 61)));
        assert_eq!(Rect::new(2000, 1030, 50, 40).fit_on_screen(&monitors), None);
        // 細すぎる範囲は、監視できない。
        let sliver = |h| Rect::new(2000, 1024 - h, 100, 50).fit_on_screen(&monitors);
        assert_eq!(sliver(8), Some(Rect::new(2000, 1016, 100, 8)));
        assert_eq!(sliver(7), None);
        assert_eq!(Rect::new(10, 10, 100, 7).fit_on_screen(&monitors), None);
    }

    /// 設定ファイルに極端な値が書いてあっても、あふれずに計算する。
    #[test]
    fn extreme_values_do_not_overflow() {
        let r = Rect::new(i32::MAX, i32::MIN, i32::MAX, i32::MAX);
        assert_eq!(r.right(), i32::MAX);
        let _ = (
            r.center(),
            r.inflate(i32::MAX),
            r.offset(i32::MIN, i32::MAX),
        );
        assert!(!r.is_on_screen(&[A]));
        let _ = Rect::from_corners(
            Point {
                x: i32::MIN,
                y: i32::MIN,
            },
            Point {
                x: i32::MAX,
                y: i32::MAX,
            },
        );
    }

    /// 色は `#rrggbb` と往復できる。形の違うものは読まない。
    #[test]
    fn rgb_hex_round_trip() {
        let c = Rgb::new(0x22, 0xaa, 0x44);
        assert_eq!(c.to_hex(), "#22aa44");
        assert_eq!(Rgb::from_hex("#22AA44"), Some(c));
        for bad in [
            "22aa44", "#22aa4", "#22aa444", "#+2aa44", "#22aa4g", "", "#あい",
        ] {
            assert_eq!(Rgb::from_hex(bad), None, "{bad}");
        }
    }

    /// どのモニターにもない点では、主モニターを使う。
    #[test]
    fn monitor_falls_back_to_the_primary_one() {
        let monitor = |x, primary| {
            let rect = Rect::new(x, 0, 1_280, 720);
            MonitorInfo {
                rect,
                work: rect,
                primary,
                dpi: 96,
            }
        };
        let (other, primary) = (monitor(1_280, false), monitor(0, true));
        let monitors = [other, primary];
        let at = |x, y| MonitorInfo::at(&monitors, Point { x, y }).copied();
        assert_eq!(at(1_300, 100), Some(other));
        assert_eq!(at(100, 100), Some(primary));
        assert_eq!(at(1_300, 900), Some(primary));
        assert_eq!(MonitorInfo::at(&[], Point::default()), None);
    }

    /// 設定ファイルに書く名前は、選択肢ごとに違い、元の選択肢に戻せる。
    #[test]
    fn choice_keys_round_trip() {
        fn check<C: Choice + std::fmt::Debug>() {
            for (i, c) in C::ALL.iter().enumerate() {
                assert_eq!(C::from_key(c.key()), Some(*c));
                assert_eq!(c.index(), i);
            }
            assert_eq!(C::from_key("unknown"), None);
        }
        check::<Level>();
        check::<EffectKind>();
        check::<SoundKind>();
        check::<AfterDetect>();
        check::<Trigger>();
    }
}

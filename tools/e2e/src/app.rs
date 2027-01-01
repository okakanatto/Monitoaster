//! 台本が使う、起動した製品(`App`)、その設定(`Config`)、確かめた結果の記録(`Runner`)。

use std::fmt::Display;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::HWND;

use crate::job::Job;
use crate::win::{self, ctrl_alt, wait_until};

pub const SECOND: Duration = Duration::from_secs(1);

pub fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// 画面全体の写しを残す。
fn save_screen(out: &Path, name: &str) {
    let (w, h) = win::screen_size();
    win::capture(0, 0, w, h).save(&out.join(format!("{name}.bmp")));
}

/// 台本を流すのに使うものと、確かめた結果。
pub struct Runner {
    /// 試す exe。
    pub exe: PathBuf,
    /// 結果と画面の写しを置くフォルダー。
    pub out: PathBuf,
    /// エフェクトを描ける環境か。Wine では描けない。
    pub composition: bool,
    pub checks: usize,
    pub failures: usize,
}

impl Runner {
    /// 確かめた結果を1行で書く。`detail` は、合わなかったときに調べる手がかり。
    pub fn check(&mut self, name: &str, ok: bool, detail: impl Display) {
        println!("{} {name}: {detail}", if ok { "OK" } else { "NG" });
        self.checks += 1;
        if !ok {
            self.failures += 1;
            println!("   前面: {}", win::describe(win::foreground()));
            for other in win::others() {
                println!("   画面にある: {}", win::describe(other));
            }
            self.shot(&format!("ng-{:02}", self.checks));
        }
    }

    /// 画面全体の写しを、`name` という名前で残す。
    pub fn shot(&self, name: &str) {
        save_screen(&self.out, name);
    }

    /// 設定を書いて、製品の exe を新しいフォルダーから起動する。
    pub fn start(&self, name: &str, config: &Config) -> App {
        self.start_prepared(name, config, |_| {})
    }

    /// [`Self::start`] と同じ。起動の直前に、フォルダーへ手を加える。
    pub fn start_prepared(&self, name: &str, config: &Config, prepare: impl FnOnce(&Path)) -> App {
        let dir = self.out.join("app").join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Monitoaster.exe");
        fs::copy(&self.exe, &exe).unwrap();
        fs::write(dir.join("monitoaster.json"), config.to_json()).unwrap();
        prepare(&dir);
        let child = Command::new(&exe).spawn().unwrap();
        let mut app = App {
            child,
            dir,
            exe,
            out: self.out.clone(),
        };
        // メインウィンドウは、ショートカットキーなどの用意がすべて済んでから出る。
        let ready = app.wait_open(Kind::Main, 20 * SECOND);
        assert!(ready.is_some(), "起動しない");
        sleep(ms(600));
        let ended = app.child.try_wait().unwrap();
        assert!(ended.is_none(), "起動した直後に終わった: {ended:?}");
        // 小さい画面でも、左下の監視先に重ならないようにする。
        app.park_main_window(0);
        app
    }
}

/// 製品が出すウィンドウの種類。
#[derive(Clone, Copy)]
pub enum Kind {
    Main,
    Banner,
    /// 範囲の選択。
    Picker,
    /// エフェクト。
    Overlay,
    /// メインウィンドウとエフェクトのほかのすべて。バナー、範囲の選択、範囲の枠。
    Popup,
}

/// 起動した製品。捨てると止める。
pub struct App {
    pub child: Child,
    /// exe と設定ファイルのあるフォルダー。
    pub dir: PathBuf,
    pub exe: PathBuf,
    /// 画面の写しを置くフォルダー。
    out: PathBuf,
}

impl App {
    pub fn windows(&self) -> Vec<win::Found> {
        win::windows_of(self.child.id())
    }

    /// 見えているウィンドウのうち、`kind` のもの。
    pub fn visible(&self, kind: Kind) -> Vec<HWND> {
        // バナーと範囲の選択は同じクラスなので、読み上げのためのウィンドウ名で見分ける。
        let matches = |w: &win::Found| match kind {
            Kind::Main => w.class.contains("Main"),
            Kind::Overlay => w.class.contains("Overlay"),
            Kind::Popup => w.class.contains("Popup"),
            Kind::Banner => w.class.contains("Popup") && w.text.starts_with(MESSAGE),
            Kind::Picker => w.class.contains("Popup") && w.text.contains("ドラッグして選択"),
        };
        self.windows()
            .iter()
            .filter(|w| w.visible && matches(w))
            .map(|w| w.hwnd)
            .collect()
    }

    /// `kind` のウィンドウが出ているか。
    pub fn has(&self, kind: Kind) -> bool {
        !self.visible(kind).is_empty()
    }

    /// `kind` のウィンドウが出るまで待つ。
    pub fn wait_open(&self, kind: Kind, limit: Duration) -> Option<Duration> {
        wait_until(limit, || self.has(kind))
    }

    /// `kind` のウィンドウが消えるまで待つ。
    pub fn wait_gone(&self, kind: Kind, limit: Duration) -> Option<Duration> {
        wait_until(limit, || !self.has(kind))
    }

    pub fn main_window(&self) -> HWND {
        let found = self.windows();
        let main = found.iter().find(|w| w.class.contains("Main"));
        main.expect("メインウィンドウ").hwnd
    }

    /// メインウィンドウを、画面の右端の、上から `y` に置く。
    pub fn park_main_window(&self, y: i32) {
        if self.has(Kind::Main) {
            let main = self.main_window();
            let rect = win::window_rect(main);
            win::move_to(main, win::screen_size().0 - (rect.right - rect.left), y);
        }
    }

    /// タイトルバーの、アプリ名の前にある状態。停止中は空。
    pub fn state(&self) -> String {
        let title = win::title(self.main_window());
        let state = title.strip_suffix("Monitoaster").unwrap_or(&title);
        state.trim_end_matches(" - ").to_owned()
    }

    /// 状態と、メインウィンドウに出ている文。
    pub fn status(&self) -> String {
        let mut all = vec![format!("[{}]", self.state())];
        all.extend(
            win::visible_children(self.main_window())
                .into_iter()
                .filter(|part| part.class.contains("Panel") && !part.text.is_empty())
                .map(|part| part.text),
        );
        all.join(" ")
    }

    pub fn is_watching(&self) -> bool {
        self.state() == "監視中"
    }

    pub fn is_notified(&self) -> bool {
        self.state().ends_with("ました")
    }

    /// メインウィンドウに、`part` を含む文字があるか。
    pub fn shows(&self, part: &str) -> bool {
        win::visible_children(self.main_window())
            .iter()
            .any(|found| found.text.contains(part))
    }

    /// メインウィンドウの、見えているボタンのうち、`text` という名前のもの(「名前: 値」を含む)。
    fn button(&self, text: &str) -> HWND {
        self.find_button(text)
            .unwrap_or_else(|| panic!("「{text}」のボタンがない: {}", self.status()))
    }

    fn find_button(&self, name: &str) -> Option<HWND> {
        let named = |text: &str| {
            let rest = text.strip_prefix(name);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
        };
        win::visible_children(self.main_window())
            .into_iter()
            .find(|part| part.is_button() && named(&part.text))
            .map(|part| part.hwnd)
    }

    /// メインウィンドウのボタンを押す。
    pub fn push(&self, text: &str) {
        win::push_button(self.button(text));
    }

    /// 設定を開いて、タブを選ぶ。
    pub fn open_tab(&self, tab: &str) {
        if self.find_button("閉じる").is_none() {
            self.push("設定");
            sleep(ms(300));
        }
        self.push(tab);
        sleep(ms(300));
    }

    pub fn wait_state(&self, state: &str, limit: Duration) -> Option<Duration> {
        wait_until(limit, || self.state() == state)
    }

    pub fn wait_shows(&self, part: &str, limit: Duration) -> Option<Duration> {
        wait_until(limit, || self.shows(part))
    }

    pub fn wait_notified(&self, limit: Duration) -> Option<Duration> {
        wait_until(limit, || self.is_notified())
    }

    /// ショートカットキーで監視を始め、製品が基準の画像を取り込むまで待つ。始まらなければ、台本を止める(あとの確認が
    /// 意味を持たない)。
    pub fn watch(&self) {
        ctrl_alt(b'W');
        let watching = self.wait_state("監視中", 3 * SECOND);
        assert!(watching.is_some(), "監視が始まらない: {}", self.status());
        sleep(SECOND);
    }

    /// 設定ファイルの今の中身。
    pub fn config(&self) -> String {
        fs::read_to_string(self.dir.join("monitoaster.json")).unwrap_or_default()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // 止める前の画面でないと、何が起きたか分からない。
            let name = self.dir.file_name().unwrap_or_default().to_string_lossy();
            // 片付けの途中で落ちると、試験の道具ごと止まってしまう。
            let shot = || save_screen(&self.out, &format!("panic-{name}"));
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(shot));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        sleep(ms(200));
    }
}

/// バナーに出す文。バナーを見分けるのにも使う。
const MESSAGE: &str = "ジョブ完了";

/// 設定ファイルの中身。変えたいものだけを持つ。
#[derive(Clone)]
pub struct Config {
    pub region: Option<(i32, i32, i32, i32)>,
    pub trigger: &'static str,
    pub hold_sec: f64,
    pub after_detect: &'static str,
    pub repeat: bool,
    pub fixed_place: bool,
    pub effects: &'static str,
    pub intensity: &'static str,
    pub sound: bool,
    pub banner: bool,
    pub hide_from_capture: bool,
    pub keep_running: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            region: None,
            trigger: "change",
            hold_sec: 1.0,
            after_detect: "stop",
            repeat: false,
            fixed_place: false,
            effects: "\"cracker\"",
            intensity: "normal",
            sound: true,
            banner: true,
            hide_from_capture: false,
            keep_running: false,
        }
    }
}

impl Config {
    fn to_json(&self) -> String {
        let region = match self.region {
            Some((x, y, w, h)) => format!(r#"{{ "x": {x}, "y": {y}, "w": {w}, "h": {h} }}"#),
            None => "null".into(),
        };
        format!(
            r##"{{
  "version": 1,
  "watches": [{{
    "region": {region}, "trigger": "{}", "sensitivity": 3, "color": "#22aa44", "color_margin": 3,
    "hold_sec": {:.1}, "still_sec": {:.1}, "after_detect": "{}", "fixed_place": {}
  }}],
  "effects": {{
    "selected": [{}], "intensity": "{}", "reduce_flash": false
  }},
  "notify": {{
    "sound": {{ "enabled": {}, "kind": "fanfare", "volume": 20, "wav_path": "" }},
    "banner": {{ "enabled": {}, "message": "{MESSAGE}" }},
    "repeat_until_closed": {}, "quiet_when_full_screen": false, "windows_notification": false
  }},
  "general": {{
    "show_frame": true, "hide_from_capture": {}, "keep_running_when_closed": {},
    "hotkeys": {{ "pick_region": "Ctrl+Alt+R", "toggle_watch": "Ctrl+Alt+W" }}
  }}
}}"##,
            self.trigger,
            self.hold_sec,
            self.hold_sec,
            self.after_detect,
            self.fixed_place,
            self.effects,
            self.intensity,
            self.sound,
            self.banner,
            self.repeat,
            self.hide_from_capture,
            self.keep_running,
        )
    }
}

/// 監視先を置く場所。メインウィンドウと重ならないように、画面の左下に出す。
pub fn open_job() -> Job {
    let (_, h) = win::screen_size();
    Job::open("ジョブ", 40, h - 330, 360, 220)
}

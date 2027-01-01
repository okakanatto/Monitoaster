//! 通知の音、エフェクト、バナーを出し、止める役。app が持ち、状態機械の指示を受けて動かす。
//!
//! 出す順番、前に出したものの片付け、止める時刻、エフェクトを出せなかったときの代わりを、ここで決める。いつ出すか
//! と、出せなかった理由をどこに書くかは app が決める。

#![forbid(unsafe_code)]

use std::hash::{BuildHasher, Hasher, RandomState};

use super::Clock;
use crate::audio::Player;
use crate::config::{self, Settings, Sound};
use crate::effects::{Design, MAX_DURATION_MS, choose, is_rare};
use crate::event::{EffectsEvent, Event, EventSender};
use crate::face::after_notice;
use crate::hub::Hub;
use crate::platform;
use crate::render::{self, Playing, Show};
use crate::session::{Cause, Detection, Outlook};
use crate::text::{self, Notice};
use crate::types::{EffectKind, MonitorInfo, Trigger};
use crate::ui::{Banner, BannerContent, Stay};
use crate::wavfile::WavError;

/// エフェクトが終わるのを待つ上限(ミリ秒)。エフェクトは長くて8秒なので、準備と片付けの分だけ余裕を足す。
const EFFECTS_LIMIT_MS: u64 = 12_000;

/// エフェクトを止めてから、消えるのを待つ上限(ミリ秒)。
const EFFECTS_STOP_LIMIT_MS: u64 = 4_000;

/// 通知1回で伝えること。
#[derive(Clone, Copy, Debug)]
pub struct Occasion {
    /// 起きたことの見出し。伝えると決めたときの条件で作る。エフェクトの代わりのバナーなどをあとから出すまでに、
    /// 条件が変わることがある。
    headline: &'static str,
    /// 検知の記録。テストなら `None`。
    detection: Option<Detection>,
    /// このあと監視がどうなるか。バナーのボタンを決める。テストでは使わない。
    outlook: Outlook,
}

impl Occasion {
    /// 条件 `trigger` での検知。
    pub fn detected(trigger: Trigger, detection: Detection, outlook: Outlook) -> Self {
        Self {
            headline: text::happened(trigger, detection.cause),
            detection: Some(detection),
            outlook,
        }
    }

    /// 「通知をテスト」と、エフェクトの「再生」。条件 `trigger` を満たしたときと同じ見出しにする。
    pub fn trial(trigger: Trigger) -> Self {
        Self {
            headline: text::happened(trigger, Cause::Met),
            detection: None,
            outlook: Outlook::Over,
        }
    }

    /// 監視の今後だけを置き換えたもの。
    pub fn with_outlook(self, outlook: Outlook) -> Self {
        Self { outlook, ..self }
    }

    pub fn headline(&self) -> &'static str {
        self.headline
    }

    /// 利用者がメッセージを決めてあれば、それ。なければ見出し。
    fn title(&self, settings: &Settings) -> String {
        let message = settings.banner_message();
        message.unwrap_or(self.headline).to_owned()
    }

    /// バナーと Windows の通知に書く文。
    pub fn notice(&self, settings: &Settings) -> Notice {
        Notice {
            title: self.title(settings),
            body: self.detection.map_or_else(
                || text::BANNER_TEST.to_owned(),
                |detection| text::banner_detail(&detection, settings.watch().after_detect),
            ),
        }
    }

    fn banner(&self, settings: &Settings) -> BannerContent {
        let notify = &settings.notify;
        let Notice { title, body } = self.notice(settings);
        BannerContent {
            title,
            detail: body,
            primary: self.detection.map(|detection| {
                let stopped = self.outlook == Outlook::Over;
                after_notice(stopped, detection.cause == Cause::Closed)
            }),
            stay: match self.detection {
                None => Stay::Briefly,
                Some(_) if notify.repeat_until_closed && notify.banner.enabled => Stay::UntilClosed,
                Some(_) => Stay::UntilSeen,
            },
            hide_from_capture: settings.general.hide_from_capture,
        }
    }
}

/// 出してみて分かったこと。app が画面に書く。
#[derive(Debug, Default)]
#[must_use]
pub struct Outcome {
    /// 音を鳴らしたなら、選んだ WAV ファイルを使えたか。
    pub sound: Option<Result<(), WavError>>,
    /// エフェクトを出せなかった。
    pub effects_missed: bool,
}

/// 終わらないので、あきらめたエフェクト。
pub struct Abandoned {
    /// 利用者がまだ見ていない通知だったなら、伝えるはずだったこと。
    pub unseen: Option<Occasion>,
}

/// 進行中のエフェクト。エフェクトを出さない通知でも、終わったと伝わるまではある。
struct Current {
    id: u64,
    /// 利用者がまだ見ていない通知。あとでエフェクトを出せないと分かったら、代わりにバナーで伝える。テストと再生では
    /// `None`。
    unseen: Option<Occasion>,
    /// エフェクトを出さなければ `None`。
    running: Option<Running>,
}

/// 描画のスレッド。
struct Running {
    /// 捨てると、描画を止めてスレッドの終わりを待つ。
    playing: Playing,
    /// この時刻を過ぎても終わらなければ、あきらめる。
    give_up_at: u64,
    /// `give_up_at` を一度過ぎた。止めるように伝えて、もう少しだけ待っている。
    last_chance: bool,
}

/// 音、エフェクト、バナーを出し、止める。
///
/// フィールドは上から順に捨てられる。終了するときは、バナー、エフェクト、音の順に片付く。
pub struct Alerter {
    clock: Clock,
    events: EventSender,
    banner: Option<Banner>,
    current: Option<Current>,
    player: Player,
    /// 音を止める時刻。
    silence_at: Option<u64>,
    /// エフェクトが終わらなかったことがある。この起動では、もう出さない。
    effects_stuck: bool,
    next_show_id: u64,
    previous_effect: Option<EffectKind>,
}

impl Alerter {
    pub fn new(clock: Clock, events: EventSender) -> Self {
        Self {
            clock,
            events,
            banner: None,
            current: None,
            player: Player::new(),
            silence_at: None,
            effects_stuck: false,
            next_show_id: 0,
            previous_effect: None,
        }
    }

    // ---- 出す --------------------------------------------------------------------------------

    /// 検知を通知する。音・エフェクト・バナーを同時に出す。`quiet` なら、音とエフェクトは出さない。代わりに、設定で
    /// オフにしてあってもバナーを出す。
    pub fn alert(
        &mut self,
        occasion: &Occasion,
        quiet: bool,
        settings: &Settings,
        hub: &Hub,
    ) -> Outcome {
        let sound = if quiet {
            None
        } else {
            self.play_enabled_sound(settings)
        };
        // エフェクトを後ろに置けるよう、バナーを先に出す。
        if settings.notify.banner.enabled || quiet {
            self.show_banner(occasion, settings);
        } else {
            // 前の通知のバナーは、もう古い。
            self.close_banner();
        }
        let kinds = if quiet {
            Vec::new()
        } else {
            self.choose_effects(settings)
        };
        Outcome {
            sound,
            effects_missed: self.play(kinds, occasion, settings, hub),
        }
    }

    /// 通知を繰り返す。音とエフェクトだけを、もう一度出す。`quiet` なら何も出さない。
    pub fn repeat(
        &mut self,
        occasion: &Occasion,
        quiet: bool,
        settings: &Settings,
        hub: &Hub,
    ) -> Outcome {
        let (sound, kinds) = if quiet {
            (None, Vec::new())
        } else {
            let sound = self.play_enabled_sound(settings);
            (sound, self.choose_effects(settings))
        };
        Outcome {
            sound,
            effects_missed: self.play(kinds, occasion, settings, hub),
        }
    }

    /// 「通知をテスト」。`keep_banner` なら、今のバナーには触れない。
    pub fn test(
        &mut self,
        occasion: &Occasion,
        keep_banner: bool,
        settings: &Settings,
        hub: &Hub,
    ) -> Outcome {
        let sound = self.play_enabled_sound(settings);
        if !keep_banner {
            if settings.notify.banner.enabled {
                self.show_banner(occasion, settings);
            } else {
                self.close_banner();
            }
        }
        let kinds = self.choose_effects(settings);
        Outcome {
            sound,
            effects_missed: self.play(kinds, occasion, settings, hub),
        }
    }

    /// エフェクトの「再生」。1つだけ見せる。
    pub fn play_effect(
        &mut self,
        kind: EffectKind,
        occasion: &Occasion,
        settings: &Settings,
        hub: &Hub,
    ) -> Outcome {
        Outcome {
            sound: None,
            effects_missed: self.play(vec![kind], occasion, settings, hub),
        }
    }

    /// 音を鳴らす。選んだ WAV ファイルを使えたかを返す。
    pub fn play_sound(&mut self, sound: &Sound) -> Result<(), WavError> {
        let played = self.player.play(sound, random_seed());
        // エフェクトと同じく8秒まで。長い WAV が鳴り続けないようにする。
        self.silence_at = Some(self.clock.now() + u64::from(MAX_DURATION_MS));
        played
    }

    /// エフェクトの代わりに、まだ見ていない通知 `unseen` をバナーで伝える。何も出ないと、通知に気付けない。設定で
    /// オンなら、もう出してあるので何もしない。
    pub fn stand_in(&mut self, unseen: &Occasion, settings: &Settings) {
        if !settings.notify.banner.enabled && self.banner.is_none() {
            self.show_banner(unseen, settings);
        }
    }

    fn play_enabled_sound(&mut self, settings: &Settings) -> Option<Result<(), WavError>> {
        let sound = &settings.notify.sound;
        sound.enabled.then(|| self.play_sound(sound))
    }

    /// 前のバナーを閉じて、新しいものを出す。
    fn show_banner(&mut self, occasion: &Occasion, settings: &Settings) {
        self.close_banner();
        // 利用者が見ているはずの、カーソルのある画面に出す。
        let monitors = platform::monitors();
        if let Some(monitor) = MonitorInfo::at(&monitors, platform::cursor_pos()) {
            let content = occasion.banner(settings);
            self.banner = Banner::show(monitor, content, self.events.clone()).ok();
        }
    }

    /// 設定で選んであるものから、今回のエフェクトを決める。
    fn choose_effects(&mut self, settings: &Settings) -> Vec<EffectKind> {
        let effects = &settings.effects;
        let kinds = choose(
            &effects.selected,
            effects.intensity,
            effects.reduce_flash,
            self.previous_effect,
            random_seed(),
        );
        self.previous_effect = kinds.first().copied().or(self.previous_effect);
        kinds
    }

    /// エフェクトを始める。`kinds` が空なら、すぐに終わったことにする。始められないか、前に終わらなかったので
    /// 出さないときも同じだが、代わりのバナーを出して、真を返す。
    fn play(
        &mut self,
        kinds: Vec<EffectKind>,
        occasion: &Occasion,
        settings: &Settings,
        hub: &Hub,
    ) -> bool {
        self.next_show_id += 1;
        let id = self.next_show_id;
        // 前のエフェクトが残っていれば、ここで止まる。
        self.current = None;
        let unseen = occasion.detection.is_some().then_some(*occasion);
        let wanted = !kinds.is_empty();
        let playing = if wanted && !self.effects_stuck {
            let show = self.show(id, kinds, occasion, settings);
            render::play(show, self.events.clone()).ok()
        } else {
            None
        };
        let missed = wanted && playing.is_none();
        if missed && let Some(unseen) = &unseen {
            self.stand_in(unseen, settings);
        }
        let running = playing.map(|playing| {
            // エフェクトの間だけ、Esc で消せるようにする。登録できなくても、8秒以内に終わる。
            hub.set_escape(true);
            Running {
                playing,
                give_up_at: self.clock.now() + EFFECTS_LIMIT_MS,
                last_chance: false,
            }
        });
        if running.is_none() {
            let finished = EffectsEvent::Finished { id };
            self.events.send(Event::Effects(finished));
        }
        self.current = Some(Current {
            id,
            unseen,
            running,
        });
        missed
    }

    /// エフェクト1回分の注文。
    fn show(
        &self,
        id: u64,
        kinds: Vec<EffectKind>,
        occasion: &Occasion,
        settings: &Settings,
    ) -> Show {
        let effects = &settings.effects;
        let seed = random_seed();
        Show {
            id,
            design: Design {
                kinds,
                intensity: effects.intensity,
                rare: is_rare(seed),
                reduce_flash: effects.reduce_flash,
                accent: config::ACCENT,
                message: occasion.title(settings),
            },
            region: settings.watch().region,
            monitors: platform::monitors(),
            behind: self.banner.as_ref().and_then(Banner::id),
            hide_from_capture: settings.general.hide_from_capture,
            seed,
        }
    }

    // ---- 止める ------------------------------------------------------------------------------

    /// エフェクトと音を止める。エフェクトが消えたことは、描画のスレッドが [`EffectsEvent::Finished`] で伝えてくる。
    pub fn stop(&mut self, hub: &Hub) {
        let soon = self.clock.now() + EFFECTS_STOP_LIMIT_MS;
        if let Some(running) = self.running_mut() {
            running.playing.stop();
            running.give_up_at = running.give_up_at.min(soon);
        }
        self.silence();
        // 消したら、Esc をほかのアプリに返す。
        hub.set_escape(false);
    }

    pub fn close_banner(&mut self) {
        self.banner = None;
    }

    /// 利用者が通知を見たので、バナーを閉じる。あとでエフェクトを出せないと分かっても、バナーを出し直さない。
    pub fn close_seen_banner(&mut self) {
        self.close_banner();
        if let Some(current) = &mut self.current {
            current.unseen = None;
        }
    }

    /// 終わったエフェクトを片付ける。
    pub fn finish_effects(&mut self, hub: &Hub) {
        self.current = None;
        hub.set_escape(false);
    }

    fn silence(&mut self) {
        self.silence_at = None;
        self.player.stop();
    }

    // ---- 時刻 --------------------------------------------------------------------------------

    /// 終わるはずの時刻を過ぎても終わらないエフェクト(描画のドライバーが戻らないなど)を止める。
    ///
    /// 一度目は、止めるように伝えて、もう少しだけ待つ。スリープから戻った直後は、エフェクトが片付く前に時刻だけが
    /// 過ぎているため。それでも終わらなければ、あきらめて [`Abandoned`] を返す。同じことを繰り返さないよう、この
    /// 起動ではもう出さない。
    pub fn stop_late_effects(&mut self, now: u64, hub: &Hub) -> Option<Abandoned> {
        let running = self.running_mut().filter(|r| now >= r.give_up_at)?;
        if !running.last_chance {
            running.last_chance = true;
            running.give_up_at = now + EFFECTS_STOP_LIMIT_MS;
            running.playing.stop();
            return None;
        }
        self.effects_stuck = true;
        hub.set_escape(false);
        let unseen = self.current.take().and_then(|current| current.unseen);
        Some(Abandoned { unseen })
    }

    /// 音を止める時刻になっていれば止める。
    pub fn silence_when_due(&mut self, now: u64) {
        if self.silence_at.is_some_and(|at| now >= at) {
            self.silence();
        }
    }

    /// 次に [`Self::stop_late_effects`] か [`Self::silence_when_due`] を呼んでほしい時刻。
    pub fn next_deadline(&self) -> Option<u64> {
        let running = self.current.as_ref().and_then(|c| c.running.as_ref());
        let give_up_at = running.map(|r| r.give_up_at);
        [give_up_at, self.silence_at].into_iter().flatten().min()
    }

    // ---- 様子 --------------------------------------------------------------------------------

    /// 番号 `id` のエフェクトが進行中か。前のエフェクトから遅れて届いた出来事を見分ける。
    pub fn is_current(&self, id: u64) -> bool {
        self.current.as_ref().is_some_and(|c| c.id == id)
    }

    /// 利用者がまだ見ていない、進行中の通知。
    pub fn unseen(&self) -> Option<Occasion> {
        self.current.as_ref().and_then(|c| c.unseen)
    }

    /// エフェクトかバナーを出しているか。
    pub fn is_showing(&self) -> bool {
        self.current.is_some() || self.banner_is_shown()
    }

    /// バナーが見えているか。時間が過ぎて自分で消えたものは含まない。
    pub fn banner_is_shown(&self) -> bool {
        self.banner.as_ref().is_some_and(|b| b.id().is_some())
    }

    /// 離席した(画面のロックなど)か、戻ったかを、バナーに伝える。
    pub fn set_away(&self, away: bool) {
        if let Some(banner) = &self.banner {
            banner.set_away(away);
        }
    }

    fn running_mut(&mut self) -> Option<&mut Running> {
        self.current.as_mut()?.running.as_mut()
    }
}

/// 呼ぶたびに違う乱数の種。依存を増やさないよう、標準ライブラリのハッシュの鍵([`RandomState`])を使う。
fn random_seed() -> u64 {
    RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::Primary;
    use crate::types::ClockTime;

    const MET: Detection = Detection {
        at: ClockTime {
            hour: 14,
            minute: 32,
            second: 10,
        },
        elapsed_ms: 754_000,
        count: 1,
        cause: Cause::Met,
    };
    const CLOSED: Detection = Detection {
        cause: Cause::Closed,
        ..MET
    };

    /// 通知したあとで条件を変えても、見出しは通知したときの条件のまま。エフェクトを出せないと分かってから出す、
    /// 代わりのバナーがこれに当たる。
    #[test]
    fn changing_the_condition_does_not_reword_a_notice() {
        let mut settings = Settings::default();
        settings.watch_mut().trigger = Trigger::Change;
        let occasion = Occasion::detected(Trigger::Change, MET, Outlook::Over);
        let banner = occasion.banner(&settings);
        assert_eq!(banner.title, text::happened(Trigger::Change, Cause::Met));
        settings.watch_mut().trigger = Trigger::Still;
        assert_eq!(occasion.banner(&settings), banner);
        assert_eq!(occasion.notice(&settings).title, banner.title);
    }

    /// バナーのボタンと、残しておく長さは、検知の種類と監視の今後で決まる。
    #[test]
    fn banner_offers_what_can_be_done_next() {
        let mut settings = Settings::default();
        let detected = |detection, outlook| Occasion::detected(Trigger::Change, detection, outlook);
        for (occasion, primary, stay) in [
            (Occasion::trial(Trigger::Change), None, Stay::Briefly),
            (
                detected(MET, Outlook::Over),
                Some(Primary::Again),
                Stay::UntilSeen,
            ),
            (
                detected(MET, Outlook::Returns),
                Some(Primary::Stop),
                Stay::UntilSeen,
            ),
            (
                detected(CLOSED, Outlook::Over),
                Some(Primary::Pick),
                Stay::UntilSeen,
            ),
        ] {
            let banner = occasion.banner(&settings);
            assert_eq!((banner.primary, banner.stay), (primary, stay));
        }
        // 閉じるまで繰り返すなら、バナーも閉じるまで残す。オフのバナーを代わりに出すときは、繰り返さない。
        settings.notify.repeat_until_closed = true;
        let occasion = detected(MET, Outlook::ReturnsWhenDismissed);
        for (enabled, stay) in [(true, Stay::UntilClosed), (false, Stay::UntilSeen)] {
            settings.notify.banner.enabled = enabled;
            assert_eq!(occasion.banner(&settings).stay, stay);
        }
    }

    /// 利用者がメッセージを決めてあれば、見出しの代わりに書く。2行目は変わらない。
    #[test]
    fn own_message_replaces_the_headline() {
        let mut settings = Settings::default();
        let occasion = Occasion::trial(Trigger::Change);
        let headline = occasion.notice(&settings);
        assert_eq!(headline.title, text::happened(Trigger::Change, Cause::Met));
        settings.notify.banner.message = "ビルドが終わりました".into();
        let own = occasion.notice(&settings);
        assert_eq!(own.title, "ビルドが終わりました");
        assert_eq!(own.body, headline.body);
    }
}

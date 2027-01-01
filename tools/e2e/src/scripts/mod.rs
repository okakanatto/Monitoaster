//! 台本の一覧。1つの台本は、製品を新しいフォルダーから起動して始まり、終わりに止める。

mod condition;
mod effects;
mod main_window;
mod notice;
mod overlap;
mod region;

use crate::app::Runner;

type Script = fn(&mut Runner);

/// 台本の名前と中身。足したら、`tools/wine/e2e.sh` の列にも足す(忘れると、その道具が止まって知らせる)。
pub const SCRIPTS: &[(&str, Script)] = &[
    ("window", main_window::appearance),
    ("detect", notice::detect),
    ("banner", notice::banner),
    ("stand-in", notice::stand_in),
    ("pause", region::pause),
    ("hidden-at-once", region::hidden_at_once),
    ("cover", overlap::cover),
    ("partial", overlap::partial),
    ("own-window", overlap::own_window),
    ("change", condition::change),
    ("pick", region::pick),
    ("offscreen", region::offscreen),
    ("neighbor", overlap::neighbor),
    ("disabled", overlap::disabled),
    ("fixed", region::fixed_place),
    ("own-banner", overlap::own_banner),
    ("seen", notice::minimized),
    ("readonly", main_window::readonly),
    ("stopped-image", main_window::stopped_image),
    ("planted", main_window::planted_dll),
    ("continue", notice::keep_watching),
    ("triggers", condition::triggers),
    ("closing", main_window::closing),
    ("keyboard", region::keyboard),
    ("idle", main_window::idle),
    ("effects", effects::every_kind),
    ("exclude", effects::hidden_from_capture),
];

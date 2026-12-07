//! Typed settings on top of the `setting` table (replaces DataStore).

use crate::db::Db;
use crate::logic::day::DEFAULT_RESET_HOUR;
use crate::logic::stats::{OverlayMode, RETENTION_DEFAULT};

pub const DISCLOSURE: &str = "disclosure_state";
pub const DISCLOSURE_AT: &str = "disclosure_accepted_at";
pub const PERMISSIONS_SEEN: &str = "permissions_seen";
pub const THEME: &str = "theme";
pub const PAUSED_UNTIL: &str = "tracking_paused_until";
pub const OVERLAY_X: &str = "overlay_x";
pub const OVERLAY_Y: &str = "overlay_y";
pub const OVERLAY_MODE: &str = "overlay_mode";
pub const OVERLAY_SIZE: &str = "overlay_size";
pub const OVERLAY_OPACITY: &str = "overlay_opacity";
pub const OVERLAY_TIMER: &str = "overlay_show_timer";
pub const RESET_HOUR: &str = "reset_hour";
pub const DAILY_ON: &str = "reminders_daily_on";
pub const DAILY_MIN: &str = "reminders_daily_minute";
pub const WEEKLY_ON: &str = "reminders_weekly_on";
pub const WEEKLY_DAY: &str = "reminders_weekly_day";
pub const NUDGE_MIN: &str = "reminders_nudge_minutes";
pub const NUDGE_VIDEOS: &str = "reminders_nudge_videos";
pub const GOAL_NOTICES: &str = "reminders_goal_notices";
pub const RETENTION: &str = "retention_days";
pub const HEARTBEAT: &str = "service_heartbeat_at";
pub const STOPPED_NOTICE: &str = "stopped_notice_at";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disclosure {
    Unset,
    Accepted,
    Declined,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverlaySettings {
    pub mode: OverlayMode,
    pub size: i32,
    pub opacity_pct: i32,
    pub show_timer: bool,
    pub position: Option<(f64, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reminders {
    pub daily_summary: bool,
    pub daily_summary_minute: i32,
    pub weekly_report: bool,
    pub weekly_report_day: i32,
    pub nudge_minutes: i32,
    pub nudge_videos: i32,
    pub goal_notices: bool,
}

pub fn disclosure(db: &Db) -> Disclosure {
    match db.get(DISCLOSURE).as_deref() {
        Some("ACCEPTED") => Disclosure::Accepted,
        Some("DECLINED") => Disclosure::Declined,
        _ => Disclosure::Unset,
    }
}

pub fn set_disclosure(db: &Db, d: Disclosure, now: i64) {
    let v = match d {
        Disclosure::Accepted => "ACCEPTED",
        Disclosure::Declined => "DECLINED",
        Disclosure::Unset => "UNSET",
    };
    let _ = db.set(DISCLOSURE, v);
    if d == Disclosure::Accepted {
        let _ = db.set(DISCLOSURE_AT, &now.to_string());
    }
}

pub fn reset_hour(db: &Db) -> i32 {
    (db.get_i64(RESET_HOUR, DEFAULT_RESET_HOUR as i64) as i32).clamp(0, 6)
}

pub fn paused_until(db: &Db) -> i64 {
    db.get_i64(PAUSED_UNTIL, 0)
}

pub fn set_paused_until(db: &Db, t: i64) {
    let _ = db.set(PAUSED_UNTIL, &t.to_string());
}

pub fn overlay(db: &Db) -> OverlaySettings {
    let x = db.get(OVERLAY_X).and_then(|v| v.parse::<f64>().ok());
    let y = db.get(OVERLAY_Y).and_then(|v| v.parse::<f64>().ok());
    OverlaySettings {
        mode: OverlayMode::parse(&db.get(OVERLAY_MODE).unwrap_or_default()),
        size: (db.get_i64(OVERLAY_SIZE, 1) as i32).clamp(0, 2),
        opacity_pct: (db.get_i64(OVERLAY_OPACITY, 88) as i32).clamp(60, 100),
        show_timer: db.get_bool(OVERLAY_TIMER, false),
        position: x.zip(y),
    }
}

pub fn set_overlay(db: &Db, s: &OverlaySettings) {
    let _ = db.set(OVERLAY_MODE, s.mode.name());
    let _ = db.set(OVERLAY_SIZE, &s.size.clamp(0, 2).to_string());
    let _ = db.set(OVERLAY_OPACITY, &s.opacity_pct.clamp(60, 100).to_string());
    let _ = db.set(OVERLAY_TIMER, &s.show_timer.to_string());
}

pub fn set_overlay_position(db: &Db, pos: Option<(f64, f64)>) {
    match pos {
        Some((x, y)) => {
            let _ = db.set(OVERLAY_X, &x.clamp(0.0, 1.0).to_string());
            let _ = db.set(OVERLAY_Y, &y.clamp(0.0, 1.0).to_string());
        }
        None => {
            let _ = db.remove(OVERLAY_X);
            let _ = db.remove(OVERLAY_Y);
        }
    }
}

pub fn reminders(db: &Db) -> Reminders {
    Reminders {
        daily_summary: db.get_bool(DAILY_ON, true),
        daily_summary_minute: (db.get_i64(DAILY_MIN, 21 * 60) as i32).clamp(0, 1439),
        weekly_report: db.get_bool(WEEKLY_ON, true),
        weekly_report_day: (db.get_i64(WEEKLY_DAY, 7) as i32).clamp(1, 7),
        nudge_minutes: (db.get_i64(NUDGE_MIN, 20) as i32).clamp(0, 240),
        nudge_videos: (db.get_i64(NUDGE_VIDEOS, 0) as i32).clamp(0, 1000),
        goal_notices: db.get_bool(GOAL_NOTICES, true),
    }
}

pub fn set_reminders(db: &Db, r: &Reminders) {
    let _ = db.set(DAILY_ON, &r.daily_summary.to_string());
    let _ = db.set(DAILY_MIN, &r.daily_summary_minute.clamp(0, 1439).to_string());
    let _ = db.set(WEEKLY_ON, &r.weekly_report.to_string());
    let _ = db.set(WEEKLY_DAY, &r.weekly_report_day.clamp(1, 7).to_string());
    let _ = db.set(NUDGE_MIN, &r.nudge_minutes.clamp(0, 240).to_string());
    let _ = db.set(NUDGE_VIDEOS, &r.nudge_videos.clamp(0, 1000).to_string());
    let _ = db.set(GOAL_NOTICES, &r.goal_notices.to_string());
}

pub fn retention_days(db: &Db) -> i32 {
    db.get_i64(RETENTION, RETENTION_DEFAULT as i64) as i32
}

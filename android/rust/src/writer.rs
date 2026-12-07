//! The write path of the counting service (port of `SessionWriter`): maps
//! engine tokens to session rows, stores counted videos, evaluates goals and
//! decides which apps are blocked. Runs synchronously on the service thread;
//! side effects the service must act on are queued in `effects`.

use crate::db::{Db, NewSession};
use crate::logic::day;
use crate::logic::engine::{EndReason, EngineSink};
use crate::logic::goals::{self, Goal, GoalDecision, GoalLevel};
use crate::strings::{t, tf};
use serde::Serialize;
use std::collections::HashMap;

pub const CH_STATUS: &str = "status";
pub const CH_GOALS: &str = "goals";
pub const CH_REMINDERS: &str = "reminders";
pub const ID_STOPPED: i32 = 1;
pub const ID_SUMMARY: i32 = 2;
pub const ID_WEEKLY: i32 = 3;
pub const ID_NUDGE: i32 = 4;
pub const ID_GOAL_BASE: i32 = 1000;

/// A notification for the shim to post.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Notice {
    pub id: i32,
    pub channel: &'static str,
    pub title: String,
    pub body: String,
    pub route: &'static str,
}

impl Notice {
    pub fn stopped() -> Notice {
        Notice { id: ID_STOPPED, channel: CH_STATUS, title: t("n_stopped_title").into(), body: t("n_stopped_body").into(), route: "recovery" }
    }
    pub fn summary(videos: i64, minutes: i64) -> Notice {
        Notice { id: ID_SUMMARY, channel: CH_REMINDERS, title: t("n_summary_title").into(), body: tf("n_summary_body", &[&videos, &minutes]), route: "stats" }
    }
    pub fn weekly(total: i64, delta: Option<i64>) -> Notice {
        let body = match delta {
            None => tf("n_weekly_body_first", &[&total]),
            Some(d) if d <= 0 => tf("n_weekly_body_down", &[&total, &(-d)]),
            Some(d) => tf("n_weekly_body_up", &[&total, &d]),
        };
        Notice { id: ID_WEEKLY, channel: CH_REMINDERS, title: t("n_weekly_title").into(), body, route: "stats" }
    }
    pub fn nudge(minutes: i64, videos: i64) -> Notice {
        Notice { id: ID_NUDGE, channel: CH_REMINDERS, title: t("n_nudge_title").into(), body: tf("n_nudge_body", &[&videos, &minutes]), route: "today" }
    }
    /// kind: warned | reached | met_day
    pub fn goal(goal_id: i64, kind: &str, used: i64, target: i64, minutes: bool, app: Option<&str>) -> Notice {
        let what = app.unwrap_or(t("all_apps"));
        let unit = t(if minutes { "unit_minutes" } else { "unit_videos" });
        let (title, body, slot) = match kind {
            "warned" => (t("n_goal_warn_title"), tf("n_goal_warn_body", &[&used, &target, &unit, &what]), 0),
            "reached" => (t("n_goal_reached_title"), tf("n_goal_reached_body", &[&target, &unit, &what]), 1),
            _ => (t("n_goal_met_title"), tf("n_goal_met_body", &[&used, &target, &unit, &what]), 2),
        };
        Notice { id: ID_GOAL_BASE + goal_id as i32 * 4 + slot, channel: CH_GOALS, title: title.into(), body, route: "goals" }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Overlay(bool),
    Note(String),
    Opened { token: i64, pkg: String },
    Counted { key: String, at: i64, dwell_ms: i64 },
    Touched { at: i64 },
    Widget,
    Notify(Notice),
    Log(String),
}

struct Meta {
    pkg: String,
    surface: String,
}

#[derive(Default, Clone, Debug)]
pub struct WriteStats {
    pub accepted: i64,
    pub written: i64,
    pub duplicates: i64,
    pub failures: i64,
    pub last_error: Option<String>,
    pub last_write_at: i64,
    pub last_write_ms: i64,
}

pub struct Writer {
    pub db: Db,
    pub rules_version: i32,
    pub reset_hour: i32,
    pub goal_notices: bool,
    pub names: HashMap<String, String>,
    row_ids: HashMap<i64, i64>,
    meta: HashMap<i64, Meta>,
    snoozed_until: HashMap<i64, i64>,
    pub today_total: i64,
    pub reels_goal: Option<Goal>,
    pub blocking: Vec<GoalDecision>,
    last_widget_at: i64,
    pub stats: WriteStats,
    pub effects: Vec<Effect>,
}

impl Writer {
    pub fn new(db: Db, rules_version: i32) -> Writer {
        Writer {
            db,
            rules_version,
            reset_hour: day::DEFAULT_RESET_HOUR,
            goal_notices: true,
            names: HashMap::new(),
            row_ids: HashMap::new(),
            meta: HashMap::new(),
            snoozed_until: HashMap::new(),
            today_total: 0,
            reels_goal: None,
            blocking: Vec::new(),
            last_widget_at: 0,
            stats: WriteStats::default(),
            effects: Vec::new(),
        }
    }

    pub fn day_key(&self, at: i64) -> String {
        day::day_key(at, self.reset_hour)
    }

    fn fail(&mut self, op: &str, e: impl std::fmt::Display) {
        let msg = format!("write failed: {op}: {}", e.to_string().replace('\n', " "));
        self.stats.failures += 1;
        self.stats.last_error = Some(msg.clone());
        self.effects.push(Effect::Log(msg));
    }

    fn insert_row(&mut self, token: i64, at: i64) -> Option<i64> {
        let m = self.meta.get(&token)?;
        let day = day::day_key(at, self.reset_hour);
        let s = NewSession {
            package: &m.pkg,
            surface: &m.surface,
            day_key: &day,
            tz_offset_min: day::offset_minutes(at),
            at,
            rules_version: self.rules_version,
            version_code: None,
        };
        match self.db.insert_session(&s) {
            Ok(id) => {
                self.row_ids.insert(token, id);
                Some(id)
            }
            Err(e) => {
                self.fail("Open", e);
                None
            }
        }
    }

    pub fn close_dangling(&mut self, now: i64) {
        self.row_ids.clear();
        if let Err(e) = self.db.close_dangling(now) {
            self.fail("CloseDangling", e);
        }
    }

    pub fn refresh(&mut self, now: i64) {
        self.today_total = self.db.total_for(&self.day_key(now));
        self.evaluate_goals(now);
    }

    /// Before a delete from the app: close the open row; the next count re-creates one.
    pub fn detach_open_row(&mut self, now: i64) {
        self.close_dangling(now);
    }

    /// Record a snooze if one is left today. True when snoozed.
    pub fn snooze(&mut self, goal_id: i64, now: i64) -> bool {
        let Some(goal) = self.db.goal(goal_id) else { return false };
        let day = self.day_key(now);
        let used = self.db.count_goal_kind(goal_id, &day, "snoozed");
        if used >= goal.snoozes_per_day as i64 {
            return false;
        }
        if let Err(e) = self.db.insert_goal_event(goal_id, &day, now, "snoozed", used + 1, 0) {
            self.fail("Snooze", e);
            return false;
        }
        self.snoozed_until.insert(goal_id, now + goals::SNOOZE_MS);
        self.evaluate_goals(now);
        true
    }

    /// Snoozes made earlier today (in another process run) still hold for their 5 minutes.
    fn snoozed(&self, goal_id: i64, day: &str, now: i64) -> bool {
        if self.snoozed_until.get(&goal_id).copied().unwrap_or(0) > now {
            return true;
        }
        self.db
            .last_goal_event_at(goal_id, day, "snoozed")
            .is_some_and(|at| at + goals::SNOOZE_MS > now)
    }

    pub fn record_blocked(&mut self, goal_id: i64, now: i64) {
        let day = self.day_key(now);
        let _ = self.db.insert_goal_event(goal_id, &day, now, "blocked", 0, 0);
    }

    pub fn evaluate_goals(&mut self, now: i64) {
        let goals_list = match self.db.enabled_goals() {
            Ok(g) => g,
            Err(e) => {
                self.fail("Goals", e);
                return;
            }
        };
        self.reels_goal = goals_list.iter().find(|g| g.package.is_none() && g.metric == goals::METRIC_REELS).cloned();
        if goals_list.is_empty() {
            self.blocking.clear();
            return;
        }
        let day = self.day_key(now);
        let totals = self.db.usage_totals(&day);
        let (dow, minute) = day::clock_of(now);
        let decisions = goals::evaluate(&goals_list, &totals, dow, minute);
        for d in &decisions {
            if d.level == GoalLevel::None {
                continue;
            }
            let g = goals_list.iter().find(|g| g.id == d.goal_id).unwrap();
            let warned_new = self.db.insert_goal_event(d.goal_id, &day, now, "warned", 0, d.used).unwrap_or(false);
            let reached_new = d.level == GoalLevel::Reached
                && self.db.insert_goal_event(d.goal_id, &day, now, "reached", 0, d.used).unwrap_or(false);
            if !self.goal_notices || (!warned_new && !reached_new) {
                continue;
            }
            let app = d.pkg.as_ref().and_then(|p| self.names.get(p)).map(String::as_str);
            let kind = if reached_new { "reached" } else { "warned" };
            self.effects.push(Effect::Notify(Notice::goal(d.goal_id, kind, d.used, d.target, g.is_minutes(), app)));
        }
        self.blocking = decisions
            .into_iter()
            .filter(|d| d.blocks && !self.snoozed(d.goal_id, &day, now))
            .collect();
    }
}

impl EngineSink for Writer {
    fn open_session(&mut self, token: i64, pkg: &str, surface: &str, at: i64) {
        self.meta.insert(token, Meta { pkg: pkg.into(), surface: surface.into() });
        self.insert_row(token, at);
        self.today_total = self.db.total_for(&self.day_key(at));
        self.evaluate_goals(at);
        self.effects.push(Effect::Opened { token, pkg: pkg.into() });
    }

    fn count_video(&mut self, token: i64, key: &str, at: i64, dwell_ms: i64) {
        self.stats.accepted += 1;
        let id = match self.row_ids.get(&token).copied() {
            Some(id) if self.db.session_exists(id) => Some(id),
            _ => {
                self.row_ids.remove(&token);
                self.insert_row(token, at)
            }
        };
        let Some(id) = id else {
            self.fail("Count", format!("no session for token {token}"));
            return;
        };
        let started = day::now_ms();
        match self.db.insert_reel(id, at, key, Some(dwell_ms)) {
            Ok(Some(_)) => {
                let done = day::now_ms();
                self.stats.written += 1;
                self.stats.last_write_at = done;
                self.stats.last_write_ms = done - started;
                self.today_total = self.db.total_for(&self.day_key(at));
                self.evaluate_goals(at);
                if at - self.last_widget_at > 15_000 {
                    self.last_widget_at = at;
                    self.effects.push(Effect::Widget);
                }
                self.effects.push(Effect::Counted { key: key.into(), at, dwell_ms });
            }
            Ok(None) => self.stats.duplicates += 1,
            Err(e) => self.fail("Count", e),
        }
    }

    fn touch_session(&mut self, token: i64, at: i64, active_ms: i64) {
        if let Some(id) = self.row_ids.get(&token).copied() {
            if let Err(e) = self.db.touch_session(id, at, active_ms) {
                self.fail("Touch", e);
            }
            self.evaluate_goals(at);
        }
        self.effects.push(Effect::Touched { at });
    }

    fn close_session(&mut self, token: i64, ended_at: i64, active_ms: i64, reason: EndReason) {
        self.meta.remove(&token);
        if let Some(id) = self.row_ids.remove(&token) {
            if let Err(e) = self.db.close_session(id, ended_at, reason.db(), active_ms.max(0), day::now_ms()) {
                self.fail("Close", e);
            }
            self.effects.push(Effect::Widget);
        }
    }

    fn overlay_visible(&mut self, visible: bool) {
        self.effects.push(Effect::Overlay(visible));
    }

    fn note(&mut self, reason: &str) {
        self.effects.push(Effect::Note(reason.into()));
    }
}

//! Background jobs (port of Workers.kt) and the widget's content. The shim's
//! WorkManager workers call `run`; it posts notices through the same Host.

use crate::db::Db;
use crate::diag;
use crate::logic::day;
use crate::logic::goals::{self, UsageTotals};
use crate::logic::stats::{self, Period, Severity};
use crate::prefs::{self, Disclosure};
use crate::service::{notify, Host};
use crate::strings::{t, tf};
use crate::writer::{Notice, ID_STOPPED};
use serde_json::json;

pub const HEALTH: &str = "health";
pub const PRUNE: &str = "prune";
pub const ROLLOVER: &str = "rollover";
pub const SUMMARY: &str = "daily_summary";
pub const WEEKLY: &str = "weekly_report";
pub const BOOT: &str = "boot";

/// When each clock-time job should next run: `{"rollover": ms, "daily_summary": ms|-1, "weekly_report": ms|-1}`.
pub fn plan(db: &Db, now: i64) -> String {
    let r = prefs::reminders(db);
    let reset = prefs::reset_hour(db);
    json!({
        ROLLOVER: day::delay_to_next(now, reset * 60 + 5, None),
        SUMMARY: if r.daily_summary { day::delay_to_next(now, r.daily_summary_minute, None) } else { -1 },
        WEEKLY: if r.weekly_report { day::delay_to_next(now, r.daily_summary_minute, Some(r.weekly_report_day)) } else { -1 },
    })
    .to_string()
}

/// Run one job. `service_on`: whether the accessibility service is enabled right now.
pub fn run(db: &Db, h: &mut dyn Host, job: &str, service_on: bool, now: i64) {
    match job {
        HEALTH => health(db, h, service_on, now),
        BOOT => {
            // After a reboot or an update: close what the old process left open.
            let n = db.close_dangling(now).unwrap_or(0);
            diag::log(&format!("boot: closed {n} open session(s)"));
            let _ = db.set(prefs::STOPPED_NOTICE, "0");
            health(db, h, service_on, now);
            h.call("widget", "");
        }
        PRUNE => {
            let days = prefs::retention_days(db);
            let n = db.prune_before(stats::retention_cutoff(now, days)).unwrap_or(0);
            diag::log(&format!("prune: {n} events older than {days} days"));
        }
        ROLLOVER => {
            rollover(db, h, now);
            h.call("widget", "");
        }
        SUMMARY => {
            if prefs::reminders(db).daily_summary {
                let reset = prefs::reset_hour(db);
                let t = db.usage_totals(&day::day_key(now, reset));
                notify(h, &Notice::summary(t.reels(None), t.minutes(None)));
            }
        }
        WEEKLY => {
            if prefs::reminders(db).weekly_report {
                let today = day::parse(&day::day_key(now, prefs::reset_hour(db))).unwrap();
                let week = stats::range_for(Period::Week, today, 0);
                let prev = stats::range_for(Period::Week, today, 1);
                let sum = |r: &stats::DayRange| -> i64 {
                    db.stats_range(&r.from_key(), &r.to_key()).unwrap_or_default().iter().map(|s| s.reels).sum()
                };
                let (cur, before) = (sum(&week), sum(&prev));
                notify(h, &Notice::weekly(cur, stats::delta_pct(cur, before)));
            }
        }
        _ => {}
    }
}

/// If counting should be on but the service is not enabled, say so (at most every 6 h).
fn health(db: &Db, h: &mut dyn Host, service_on: bool, now: i64) {
    let wanted = prefs::disclosure(db) == Disclosure::Accepted && prefs::paused_until(db) <= now;
    if !wanted {
        return;
    }
    if service_on {
        h.call("cancel_notify", &ID_STOPPED.to_string());
        return;
    }
    if now - db.get_i64(prefs::STOPPED_NOTICE, 0) >= 6 * 3_600_000 {
        diag::log("health: service not enabled, notice posted");
        notify(h, &Notice::stopped());
        let _ = db.set(prefs::STOPPED_NOTICE, &now.to_string());
    }
}

/// After the reset hour: record whether yesterday met each goal, then apply due reduction steps.
pub fn rollover(db: &Db, h: &mut dyn Host, now: i64) {
    let reset = prefs::reset_hour(db);
    let today = day::day_key(now, reset);
    let Some(today_date) = day::parse(&today) else { return };
    let yesterday = today_date.pred_opt().unwrap();
    let y_key = yesterday.format("%Y-%m-%d").to_string();
    let rows = db.stats_range(&y_key, &y_key).unwrap_or_default();
    let mut totals = UsageTotals::default();
    for r in &rows {
        totals.reels_by_app.insert(r.package.clone(), r.reels);
        totals.active_ms_by_app.insert(r.package.clone(), r.active_ms);
    }
    let names: std::collections::HashMap<String, String> =
        db.apps().unwrap_or_default().into_iter().map(|a| (a.package, a.display_name)).collect();
    let notices = prefs::reminders(db).goal_notices;
    let y_dow = chrono::Datelike::weekday(&yesterday).number_from_monday() as i32;
    for g in db.enabled_goals().unwrap_or_default() {
        if g.days_mask & (1 << (y_dow - 1)) != 0 {
            let used = goals::used(&g, &totals);
            let met = goals::day_met(used, g.value as i64);
            let kind = if met { "met_day" } else { "missed_day" };
            let new = db.insert_goal_event(g.id, &y_key, now, kind, 0, used).unwrap_or(false);
            if new && met && notices {
                let app = g.package.as_ref().and_then(|p| names.get(p)).map(String::as_str);
                notify(h, &Notice::goal(g.id, "met_day", used, g.value as i64, g.is_minutes(), app));
            }
        }
        if let Some(stepped) = goals::apply_due_steps(&g, &today, now) {
            let _ = db.replace_goal(&stepped);
            let _ = db.insert_goal_event(g.id, &today, now, "stepped_down", 0, stepped.value as i64);
            diag::log(&format!("goal {}: target {} -> {}", g.id, g.value, stepped.value));
        }
    }
}

/// The widget's text: `{"count","label","severity","cd"}`.
pub fn widget_data(db: &Db, service_on: bool, now: i64) -> String {
    let total = db.total_for(&day::day_key(now, prefs::reset_hour(db)));
    let goal = db
        .enabled_goals()
        .unwrap_or_default()
        .into_iter()
        .find(|g| g.package.is_none() && g.metric == goals::METRIC_REELS);
    let sev = stats::severity(total, goal.as_ref().map(|g| g.value as i64), goal.as_ref().map(|g| g.warn_at_pct).unwrap_or(80));
    let label = if !service_on {
        t("widget_off").to_string()
    } else if let Some(g) = &goal {
        tf("widget_of_goal", &[&g.value])
    } else {
        t("today_count_label").to_string()
    };
    let word = t(match sev {
        Severity::Low => "severity_low",
        Severity::Mid => "severity_mid",
        Severity::High => "severity_high",
        Severity::Over => {
            if goal.is_some() {
                "severity_over_goal"
            } else {
                "severity_over"
            }
        }
    });
    json!({"count": total.to_string(), "label": label, "severity": word, "cd": format!("{total}. {label}. {word}.")}).to_string()
}

/// Channel names for the shim to create: `[[id, name, importance], ...]`.
pub fn channels() -> String {
    json!([["status", t("ch_status"), 3], ["goals", t("ch_goals"), 3], ["reminders", t("ch_reminders"), 2]]).to_string()
}

//! Pure goal rules (port of `GoalLogic` and `Nudge`).

use super::day;
use std::collections::HashMap;

pub const METRIC_REELS: &str = "reels";
pub const METRIC_MINUTES: &str = "minutes";
pub const ACTION_NOTIFY: &str = "notify";
pub const ACTION_BLOCK: &str = "block";
pub const SNOOZE_MS: i64 = 5 * 60_000;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Goal {
    pub id: i64,
    pub package: Option<String>,
    pub metric: String,
    pub value: i32,
    pub warn_at_pct: i32,
    pub action: String,
    pub days_mask: i32,
    pub active_from_min: Option<i32>,
    pub active_to_min: Option<i32>,
    pub snoozes_per_day: i32,
    pub step_pct: Option<i32>,
    pub floor_value: Option<i32>,
    pub next_step_day: Option<String>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Goal {
    pub fn new(now: i64) -> Goal {
        Goal {
            id: 0,
            package: None,
            metric: METRIC_REELS.into(),
            value: 100,
            warn_at_pct: 80,
            action: ACTION_NOTIFY.into(),
            days_mask: 127,
            active_from_min: None,
            active_to_min: None,
            snoozes_per_day: 1,
            step_pct: None,
            floor_value: None,
            next_step_day: None,
            enabled: true,
            created_at: now,
            updated_at: now,
        }
    }
    pub fn is_minutes(&self) -> bool {
        self.metric == METRIC_MINUTES
    }
}

/// Today's usage, per app (closed sessions + the open one).
#[derive(Clone, Debug, Default)]
pub struct UsageTotals {
    pub reels_by_app: HashMap<String, i64>,
    pub active_ms_by_app: HashMap<String, i64>,
}

impl UsageTotals {
    pub fn reels(&self, pkg: Option<&str>) -> i64 {
        match pkg {
            None => self.reels_by_app.values().sum(),
            Some(p) => *self.reels_by_app.get(p).unwrap_or(&0),
        }
    }
    pub fn minutes(&self, pkg: Option<&str>) -> i64 {
        let ms: i64 = match pkg {
            None => self.active_ms_by_app.values().sum(),
            Some(p) => *self.active_ms_by_app.get(p).unwrap_or(&0),
        };
        ms / 60_000
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalLevel {
    None,
    Warn,
    Reached,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GoalDecision {
    pub goal_id: i64,
    pub pkg: Option<String>,
    pub level: GoalLevel,
    pub used: i64,
    pub target: i64,
    pub blocks: bool,
}

pub fn is_active(g: &Goal, iso_dow: i32, minute_of_day: i32) -> bool {
    if !g.enabled || g.days_mask & (1 << (iso_dow - 1)) == 0 {
        return false;
    }
    match (g.active_from_min, g.active_to_min) {
        (Some(from), Some(to)) if from != to => {
            if from < to {
                minute_of_day >= from && minute_of_day < to
            } else {
                minute_of_day >= from || minute_of_day < to
            }
        }
        _ => true,
    }
}

pub fn used(g: &Goal, t: &UsageTotals) -> i64 {
    if g.is_minutes() { t.minutes(g.package.as_deref()) } else { t.reels(g.package.as_deref()) }
}

pub fn level(used: i64, target: i64, warn_at_pct: i32) -> GoalLevel {
    if target <= 0 {
        GoalLevel::None
    } else if used >= target {
        GoalLevel::Reached
    } else if used * 100 >= target * warn_at_pct as i64 {
        GoalLevel::Warn
    } else {
        GoalLevel::None
    }
}

pub fn evaluate(goals: &[Goal], t: &UsageTotals, iso_dow: i32, minute: i32) -> Vec<GoalDecision> {
    goals
        .iter()
        .filter(|g| is_active(g, iso_dow, minute))
        .map(|g| {
            let u = used(g, t);
            let l = level(u, g.value as i64, g.warn_at_pct);
            GoalDecision {
                goal_id: g.id,
                pkg: g.package.clone(),
                level: l,
                used: u,
                target: g.value as i64,
                blocks: l == GoalLevel::Reached && g.action == ACTION_BLOCK,
            }
        })
        .collect()
}

pub fn day_met(used: i64, target: i64) -> bool {
    used <= target
}

pub fn next_reduced_value(value: i32, step_pct: i32, floor: i32) -> i32 {
    if value <= floor {
        return floor;
    }
    let reduced = (value as f64 * (100 - step_pct) as f64 / 100.0).floor() as i32;
    floor.max((value - 1).min(reduced))
}

/// Applies every reduction step due by `today`. None when nothing changes.
pub fn apply_due_steps(g: &Goal, today: &str, now: i64) -> Option<Goal> {
    let step = g.step_pct?;
    let floor = g.floor_value?;
    let mut next = g.next_step_day.clone()?;
    let mut value = g.value;
    let mut changed = false;
    while next.as_str() <= today {
        value = next_reduced_value(value, step, floor);
        next = (day::parse(&next)? + chrono::Duration::days(7)).to_string();
        changed = true;
    }
    changed.then(|| Goal { value, next_step_day: Some(next), updated_at: now, ..g.clone() })
}

/// Consecutive met days ending yesterday, from (day, met) newest first.
pub fn streak(results_newest_first: &[(String, bool)], today: &str) -> i32 {
    let Some(t) = day::parse(today) else { return 0 };
    let mut expected = t.pred_opt().unwrap();
    let mut n = 0;
    for (d, met) in results_newest_first {
        let Some(d) = day::parse(d) else { break };
        if d >= t {
            continue;
        }
        if d != expected || !met {
            break;
        }
        n += 1;
        expected = expected.pred_opt().unwrap();
    }
    n
}

/// In-session nudge: once per session, after N minutes or N videos (0 = off).
pub fn nudge_due(active_ms: i64, videos: i32, minutes: i32, video_limit: i32, already: bool) -> bool {
    if already {
        return false;
    }
    (minutes > 0 && active_ms >= minutes as i64 * 60_000) || (video_limit > 0 && videos >= video_limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_over_midnight() {
        let mut g = Goal::new(0);
        g.active_from_min = Some(22 * 60);
        g.active_to_min = Some(6 * 60);
        assert!(is_active(&g, 1, 23 * 60));
        assert!(is_active(&g, 1, 60));
        assert!(!is_active(&g, 1, 12 * 60));
        g.days_mask = 0b10;
        assert!(!is_active(&g, 1, 23 * 60));
    }

    #[test]
    fn levels_and_reduction() {
        assert_eq!(level(80, 100, 80), GoalLevel::Warn);
        assert_eq!(level(100, 100, 80), GoalLevel::Reached);
        assert_eq!(level(10, 100, 80), GoalLevel::None);
        assert_eq!(next_reduced_value(100, 10, 30), 90);
        assert_eq!(next_reduced_value(31, 10, 30), 30);
        assert_eq!(next_reduced_value(5, 1, 1), 4);
        let mut g = Goal::new(0);
        g.step_pct = Some(10);
        g.floor_value = Some(50);
        g.next_step_day = Some("2026-01-01".into());
        let s = apply_due_steps(&g, "2026-01-15", 1).unwrap();
        assert_eq!(s.value, 72); // steps on 01-01, 01-08 and 01-15
        assert_eq!(s.next_step_day.as_deref(), Some("2026-01-22"));
        assert!(apply_due_steps(&s, "2026-01-16", 2).is_none());
    }

    #[test]
    fn streaks() {
        let r = vec![("2026-01-09".to_string(), true), ("2026-01-08".to_string(), true), ("2026-01-06".to_string(), true)];
        assert_eq!(streak(&r, "2026-01-10"), 2);
        assert_eq!(streak(&r, "2026-01-11"), 0);
    }

    #[test]
    fn nudge() {
        assert!(nudge_due(20 * 60_000, 0, 20, 0, false));
        assert!(!nudge_due(20 * 60_000, 0, 20, 0, true));
        assert!(nudge_due(0, 50, 0, 50, false));
        assert!(!nudge_due(0, 50, 0, 0, false));
    }
}

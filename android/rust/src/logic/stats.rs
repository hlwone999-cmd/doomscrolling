//! Statistics helpers (port of `StatsLogic`, `Severities`, `OverlayPolicy`, `OemGuides`, `Retention`).

use chrono::{Datelike, Duration, NaiveDate};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Day,
    Week,
    Month,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayRange {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl DayRange {
    pub fn from_key(&self) -> String {
        self.from.to_string()
    }
    pub fn to_key(&self) -> String {
        self.to.to_string()
    }
    pub fn days(&self) -> i64 {
        (self.to - self.from).num_days() + 1
    }
    pub fn dates(&self) -> Vec<NaiveDate> {
        (0..self.days()).map(|i| self.from + Duration::days(i)).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DailyStat {
    pub day_key: String,
    pub package: String,
    pub reels: i64,
    pub active_ms: i64,
    pub sessions: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayTotal {
    pub day: NaiveDate,
    pub reels: i64,
    pub active_ms: i64,
    pub sessions: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PeriodSummary {
    pub total: i64,
    pub active_ms: i64,
    pub sessions: i64,
    pub avg_per_day: i64,
    pub best: Option<DayTotal>,
    pub worst: Option<DayTotal>,
}

fn add_months(d: NaiveDate, months: i32) -> NaiveDate {
    let total = d.year() * 12 + d.month0() as i32 + months;
    NaiveDate::from_ymd_opt(total.div_euclid(12), total.rem_euclid(12) as u32 + 1, 1).unwrap()
}

pub fn range_for(period: Period, today: NaiveDate, offset: i32) -> DayRange {
    match period {
        Period::Day => {
            let d = today - Duration::days(offset as i64);
            DayRange { from: d, to: d }
        }
        Period::Week => {
            let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64) - Duration::weeks(offset as i64);
            DayRange { from: monday, to: monday + Duration::days(6) }
        }
        Period::Month => {
            let first = add_months(NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap(), -offset);
            DayRange { from: first, to: add_months(first, 1) - Duration::days(1) }
        }
    }
}

pub fn daily_series(rows: &[DailyStat], range: &DayRange, pkg: Option<&str>) -> Vec<DayTotal> {
    range
        .dates()
        .into_iter()
        .map(|d| {
            let key = d.to_string();
            let mut t = DayTotal { day: d, reels: 0, active_ms: 0, sessions: 0 };
            for r in rows.iter().filter(|r| r.day_key == key && pkg.is_none_or(|p| p == r.package)) {
                t.reels += r.reels;
                t.active_ms += r.active_ms;
                t.sessions += r.sessions;
            }
            t
        })
        .collect()
}

pub fn summary(series: &[DayTotal], today: NaiveDate) -> PeriodSummary {
    let elapsed: Vec<&DayTotal> = series.iter().filter(|d| d.day <= today).collect();
    let total: i64 = series.iter().map(|d| d.reels).sum();
    let avg = if elapsed.is_empty() { 0 } else { (total as f64 / elapsed.len() as f64).round() as i64 };
    let past: Vec<&&DayTotal> = elapsed.iter().filter(|d| d.day < today || d.reels > 0).collect();
    PeriodSummary {
        total,
        active_ms: series.iter().map(|d| d.active_ms).sum(),
        sessions: series.iter().map(|d| d.sessions).sum(),
        avg_per_day: avg,
        best: past.iter().min_by_key(|d| d.reels).map(|d| ***d),
        worst: past.iter().filter(|d| d.reels > 0).max_by_key(|d| d.reels).map(|d| ***d),
    }
}

pub fn delta_pct(current: i64, previous: i64) -> Option<i64> {
    (previous > 0).then(|| ((current - previous) as f64 * 100.0 / previous as f64).round() as i64)
}

pub fn per_app(rows: &[DailyStat]) -> Vec<(String, i64)> {
    let mut m: Vec<(String, i64)> = Vec::new();
    for r in rows {
        match m.iter_mut().find(|(p, _)| *p == r.package) {
            Some(e) => e.1 += r.reels,
            None => m.push((r.package.clone(), r.reels)),
        }
    }
    m.retain(|e| e.1 > 0);
    m.sort_by(|a, b| b.1.cmp(&a.1));
    m
}

/// Counter timer text: "4:07" or "1:02:09".
pub fn timer(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m}:{sec:02}") }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Low,
    Mid,
    High,
    Over,
}

impl Severity {
    pub fn css(self) -> &'static str {
        match self {
            Severity::Low => "low",
            Severity::Mid => "mid",
            Severity::High => "high",
            Severity::Over => "over",
        }
    }
    /// ARGB of the overlay palette.
    pub fn overlay_argb(self) -> u32 {
        match self {
            Severity::Low => 0xFF4CCB8A,
            Severity::Mid => 0xFFF2B347,
            Severity::High => 0xFFF58A4C,
            Severity::Over => 0xFFF97066,
        }
    }
}

pub const NO_GOAL_THRESHOLDS: [i64; 3] = [50, 150, 300];

pub fn severity(count: i64, goal: Option<i64>, warn_at_pct: i32) -> Severity {
    if let Some(g) = goal.filter(|g| *g > 0) {
        let pct = count * 100 / g;
        return if pct >= 100 {
            Severity::Over
        } else if pct >= 95 {
            Severity::High
        } else if pct >= warn_at_pct as i64 {
            Severity::Mid
        } else {
            Severity::Low
        };
    }
    let [mid, high, over] = NO_GOAL_THRESHOLDS;
    if count >= over {
        Severity::Over
    } else if count >= high {
        Severity::High
    } else if count >= mid {
        Severity::Mid
    } else {
        Severity::Low
    }
}

/// When the floating counter is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayMode {
    Auto,
    Always,
    Off,
}

impl OverlayMode {
    pub fn parse(s: &str) -> OverlayMode {
        match s {
            "ALWAYS" => OverlayMode::Always,
            "OFF" => OverlayMode::Off,
            _ => OverlayMode::Auto,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            OverlayMode::Auto => "AUTO",
            OverlayMode::Always => "ALWAYS",
            OverlayMode::Off => "OFF",
        }
    }
}

pub fn overlay_visible(mode: OverlayMode, engine_wants: bool, in_tracked_app: bool, hidden_until_leave: bool, blocked: bool) -> bool {
    if blocked || hidden_until_leave {
        return false;
    }
    match mode {
        OverlayMode::Off => false,
        OverlayMode::Auto => engine_wants,
        OverlayMode::Always => engine_wants || in_tracked_app,
    }
}

pub fn overlay_scale(size: i32) -> f32 {
    match size {
        0 => 0.85,
        2 => 1.25,
        _ => 1.0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OemFamily {
    Xiaomi,
    Samsung,
    Oppo,
    Vivo,
    Huawei,
    Other,
}

pub fn oem_family(manufacturer: &str) -> OemFamily {
    let m = manufacturer.trim().to_lowercase();
    let has = |xs: &[&str]| xs.iter().any(|x| m.contains(x));
    if has(&["xiaomi", "redmi", "poco"]) {
        OemFamily::Xiaomi
    } else if has(&["samsung"]) {
        OemFamily::Samsung
    } else if has(&["oppo", "realme", "oneplus"]) {
        OemFamily::Oppo
    } else if has(&["vivo", "iqoo"]) {
        OemFamily::Vivo
    } else if has(&["huawei", "honor"]) {
        OemFamily::Huawei
    } else {
        OemFamily::Other
    }
}

pub const RETENTION_CHOICES: [i32; 3] = [30, 90, 365];
pub const RETENTION_DEFAULT: i32 = 90;

pub fn retention_cutoff(now: i64, days: i32) -> i64 {
    now - days as i64 * 86_400_000
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn ranges() {
        let wk = range_for(Period::Week, d("2026-11-26"), 0);
        assert_eq!((wk.from_key(), wk.to_key()), ("2026-11-23".into(), "2026-11-29".into()));
        let m = range_for(Period::Month, d("2026-01-15"), 1);
        assert_eq!((m.from_key(), m.to_key()), ("2025-12-01".into(), "2025-12-31".into()));
        assert_eq!(range_for(Period::Month, d("2026-02-10"), 0).days(), 28);
    }

    #[test]
    fn summary_and_helpers() {
        let rows = vec![
            DailyStat { day_key: "2026-11-23".into(), package: "a".into(), reels: 10, active_ms: 60_000, sessions: 1 },
            DailyStat { day_key: "2026-11-24".into(), package: "a".into(), reels: 30, active_ms: 0, sessions: 2 },
            DailyStat { day_key: "2026-11-24".into(), package: "b".into(), reels: 5, active_ms: 0, sessions: 1 },
        ];
        let r = range_for(Period::Week, d("2026-11-25"), 0);
        let s = summary(&daily_series(&rows, &r, None), d("2026-11-25"));
        assert_eq!(s.total, 45);
        assert_eq!(s.avg_per_day, 15);
        assert_eq!(s.best.unwrap().reels, 10);
        assert_eq!(s.worst.unwrap().reels, 35);
        assert_eq!(per_app(&rows), vec![("a".to_string(), 40), ("b".to_string(), 5)]);
        assert_eq!(delta_pct(50, 100), Some(-50));
        assert_eq!(delta_pct(5, 0), None);
        assert_eq!(timer(247_000), "4:07");
        assert_eq!(timer(3_729_000), "1:02:09");
        assert_eq!(severity(96, Some(100), 80), Severity::High);
        assert_eq!(severity(10, None, 80), Severity::Low);
        assert_eq!(oem_family("Realme"), OemFamily::Oppo);
    }
}

//! The user's own export (port of `CsvFormat`). Counts and times only.
//!
//!   # Tidemark export v1
//!   kind,day,package,videos,active_seconds,sessions,started_at,ended_at,end_reason

use super::stats::DailyStat;

pub const MAGIC: &str = "# Tidemark export v1";
pub const HEADER: &str = "kind,day,package,videos,active_seconds,sessions,started_at,ended_at,end_reason";

pub struct SessionExport {
    pub day_key: String,
    pub package: String,
    pub reel_count: i64,
    pub active_ms: i64,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub ended_reason: Option<String>,
}

fn iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true))
        .unwrap_or_default()
}

pub fn export(daily: &[DailyStat], sessions: &[SessionExport]) -> String {
    let mut s = format!("{MAGIC}\n{HEADER}\n");
    for d in daily {
        s.push_str(&format!("daily,{},{},{},{},{},,,\n", d.day_key, d.package, d.reels, d.active_ms / 1000, d.sessions));
    }
    for x in sessions {
        s.push_str(&format!(
            "session,{},{},{},{},,{},{},{}\n",
            x.day_key,
            x.package,
            x.reel_count,
            x.active_ms / 1000,
            iso(x.started_at),
            x.ended_at.map(iso).unwrap_or_default(),
            x.ended_reason.clone().unwrap_or_default()
        ));
    }
    s
}

pub struct ImportResult {
    pub rows: Vec<DailyStat>,
    pub skipped: usize,
}

fn is_day(s: &str) -> bool {
    s.len() == 10 && super::day::parse(s).is_some()
}
fn is_pkg(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// Reads "daily" rows; anything malformed is skipped and counted, never guessed.
pub fn parse_daily(text: &str) -> ImportResult {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.first() != Some(&MAGIC) {
        return ImportResult { rows: vec![], skipped: lines.len() };
    }
    let mut rows = Vec::new();
    let mut skipped = 0;
    for line in &lines[1..] {
        if *line == HEADER || line.starts_with("session,") {
            continue;
        }
        let f: Vec<&str> = line.split(',').collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<i64>().ok()).filter(|v| *v >= 0);
        let ok = f.len() >= 6 && f[0] == "daily" && is_day(f[1]) && is_pkg(f[2]);
        match (ok, num(3), num(4), num(5)) {
            (true, Some(v), Some(sec), Some(ses)) => rows.push(DailyStat {
                day_key: f[1].into(),
                package: f[2].into(),
                reels: v,
                active_ms: sec * 1000,
                sessions: ses,
            }),
            _ => skipped += 1,
        }
    }
    ImportResult { rows, skipped }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let d = vec![DailyStat { day_key: "2026-11-21".into(), package: "com.instagram.android".into(), reels: 42, active_ms: 1_830_000, sessions: 3 }];
        let s = vec![SessionExport {
            day_key: "2026-11-21".into(),
            package: "com.instagram.android".into(),
            reel_count: 12,
            active_ms: 410_000,
            started_at: 1_763_756_043_000,
            ended_at: Some(1_763_756_453_000),
            ended_reason: Some("left_surface".into()),
        }];
        let text = export(&d, &s);
        assert!(text.contains("daily,2026-11-21,com.instagram.android,42,1830,3,,,"));
        assert!(text.contains("2025-11-21T20:14:03Z"));
        let r = parse_daily(&format!("{text}daily,bad,x,1,1,1\n"));
        assert_eq!(r.rows, d);
        assert_eq!(r.skipped, 1);
        assert_eq!(parse_daily("hello").skipped, 1);
    }
}

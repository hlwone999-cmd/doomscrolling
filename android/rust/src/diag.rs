//! Diagnostics shared between the service process and the app's screens:
//! a live state snapshot (JSON file, written at most every ~500 ms) and a
//! small text log (ring buffer of 500 lines). Structure only, never screen text.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

pub const MAX_LOG_LINES: usize = 500;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DiagState {
    pub connected: bool,
    pub connected_at: i64,
    pub foreground_package: Option<String>,
    pub last_event: Option<String>,
    pub last_event_at: i64,
    pub events_since_connect: i64,
    pub surface: Option<String>,
    pub last_reason: Option<String>,
    pub last_reason_at: i64,
    pub counted_since_connect: i64,
    pub last_count_at: i64,
    pub last_snapshot: Option<String>,
    pub last_snapshot_at: i64,
    pub page_decision: Option<String>,
    pub pager_node: Option<String>,
    pub pager_replaced: i64,
    pub scroll_source: Option<String>,
    pub scroll_verdict: Option<String>,
    pub scroll_accepted: i64,
    pub scroll_ignored: i64,
    pub last_scroll_at: i64,
    pub last_scroll_kind: Option<String>,
    pub feed_context: Option<String>,
    pub scroll_events: i64,
    pub page_changes: i64,
    pub previous_position: Option<i32>,
    pub position: i32,
    pub motion_at: i64,
    pub pending_since: i64,
    pub tail_events: i64,
    pub late_confirmations: i64,
    pub rejected_changes: i64,
    pub last_page_change_at: i64,
    pub writes_accepted: i64,
    pub writes_written: i64,
    pub writes_duplicates: i64,
    pub writes_failures: i64,
    pub last_write_error: Option<String>,
    pub last_write_at: i64,
    pub last_write_ms: i64,
    pub updated_at: i64,
}

struct Files {
    dir: Option<PathBuf>,
}

static FILES: Mutex<Files> = Mutex::new(Files { dir: None });

pub fn set_dir(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    FILES.lock().unwrap_or_else(|e| e.into_inner()).dir = Some(dir);
}

fn path(name: &str) -> Option<PathBuf> {
    FILES.lock().unwrap_or_else(|e| e.into_inner()).dir.as_ref().map(|d| d.join(name))
}

pub fn write_state(s: &DiagState) {
    if let (Some(p), Ok(json)) = (path("diagnostics.json"), serde_json::to_string(s)) {
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

pub fn read_state() -> DiagState {
    path("diagnostics.json")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Append one line ("HH:MM:SS.mmm text") and keep the last MAX_LOG_LINES.
pub fn log(text: &str) {
    let Some(p) = path("diagnostics.log") else { return };
    let now = crate::logic::day::now_ms();
    let line = format!("{} {}", crate::logic::day::hhmmss_ms(now), text.replace('\n', " "));
    let mut lines: Vec<String> = std::fs::read_to_string(&p)
        .map(|s| s.lines().map(str::to_string).collect())
        .unwrap_or_default();
    lines.push(line);
    if lines.len() > MAX_LOG_LINES {
        let cut = lines.len() - MAX_LOG_LINES;
        lines.drain(..cut);
    }
    let _ = std::fs::write(&p, lines.join("\n") + "\n");
}

pub fn read_log() -> Vec<String> {
    path("diagnostics.log")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|s| s.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

pub fn clear_log() {
    if let Some(p) = path("diagnostics.log") {
        let _ = std::fs::remove_file(p);
    }
}

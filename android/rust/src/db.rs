//! The on-device SQLite database (replaces Room + DataStore).
//!
//! Same file name and tables as the earlier Kotlin build (`databases/tidemark.db`),
//! so an existing install keeps its history. Settings live in the `setting`
//! table so the counting service (main process) and the UI (`:ui` process)
//! always read the same values; SQLite handles the two processes.
//! Daily totals are kept in step by triggers that never depend on a conflict
//! clause (see BUG-004 in the old build).

use crate::logic::goals::{Goal, UsageTotals};
use crate::logic::stats::DailyStat;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub type Result<T> = rusqlite::Result<T>;

pub struct Db {
    pub conn: Connection,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS tracked_app (
  package TEXT NOT NULL PRIMARY KEY, display_name TEXT NOT NULL, surface_kind TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 1, last_seen_version_code INTEGER,
  added_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS session (
  id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
  package TEXT NOT NULL REFERENCES tracked_app(package) ON DELETE CASCADE,
  surface_kind TEXT NOT NULL, day_key TEXT NOT NULL, tz_offset_min INTEGER NOT NULL,
  started_at INTEGER NOT NULL, last_event_at INTEGER NOT NULL, ended_at INTEGER,
  reel_count INTEGER NOT NULL DEFAULT 0, active_ms INTEGER NOT NULL DEFAULT 0, ended_reason TEXT,
  rules_version INTEGER NOT NULL, target_version_code INTEGER, is_open INTEGER,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS index_session_package_started_at ON session (package, started_at);
CREATE INDEX IF NOT EXISTS index_session_day_key ON session (day_key);
CREATE INDEX IF NOT EXISTS index_session_started_at ON session (started_at);
CREATE UNIQUE INDEX IF NOT EXISTS index_session_is_open ON session (is_open);
CREATE TABLE IF NOT EXISTS reel_event (
  id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
  session_id INTEGER NOT NULL REFERENCES session(id) ON DELETE CASCADE,
  at INTEGER NOT NULL, item_key TEXT NOT NULL, dwell_ms INTEGER);
CREATE INDEX IF NOT EXISTS index_reel_event_at ON reel_event (at);
CREATE UNIQUE INDEX IF NOT EXISTS index_reel_event_session_id_item_key ON reel_event (session_id, item_key);
CREATE TABLE IF NOT EXISTS daily_stat (
  day_key TEXT NOT NULL, package TEXT NOT NULL REFERENCES tracked_app(package) ON DELETE CASCADE,
  reels INTEGER NOT NULL DEFAULT 0, active_ms INTEGER NOT NULL DEFAULT 0, sessions INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL, PRIMARY KEY (day_key, package));
CREATE INDEX IF NOT EXISTS index_daily_stat_package_day_key ON daily_stat (package, day_key);
CREATE TABLE IF NOT EXISTS goal (
  id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
  package TEXT REFERENCES tracked_app(package) ON DELETE CASCADE,
  metric TEXT NOT NULL, value INTEGER NOT NULL, warn_at_pct INTEGER NOT NULL, action TEXT NOT NULL,
  days_mask INTEGER NOT NULL, active_from_min INTEGER, active_to_min INTEGER,
  snoozes_per_day INTEGER NOT NULL, step_pct INTEGER, floor_value INTEGER, next_step_day TEXT,
  enabled INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS index_goal_package_metric ON goal (package, metric);
CREATE TABLE IF NOT EXISTS goal_event (
  id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
  goal_id INTEGER NOT NULL REFERENCES goal(id) ON DELETE CASCADE,
  day_key TEXT NOT NULL, at INTEGER NOT NULL, kind TEXT NOT NULL, seq INTEGER NOT NULL,
  value_at_event INTEGER NOT NULL);
CREATE UNIQUE INDEX IF NOT EXISTS index_goal_event_goal_id_day_key_kind_seq ON goal_event (goal_id, day_key, kind, seq);
CREATE INDEX IF NOT EXISTS index_goal_event_day_key ON goal_event (day_key);
CREATE TABLE IF NOT EXISTS setting (key TEXT NOT NULL PRIMARY KEY, value TEXT NOT NULL);
"#;

const TRIGGERS: &str = r#"
DROP TRIGGER IF EXISTS reel_event_rollup;
DROP TRIGGER IF EXISTS session_open_rollup;
DROP TRIGGER IF EXISTS session_close_rollup;
CREATE TRIGGER reel_event_rollup AFTER INSERT ON reel_event
BEGIN
  UPDATE session SET reel_count = reel_count + 1,
         last_event_at = MAX(last_event_at, NEW.at), updated_at = NEW.at
   WHERE id = NEW.session_id;
  INSERT INTO daily_stat (day_key, package, reels, active_ms, sessions, updated_at)
    SELECT s.day_key, s.package, 0, 0, 0, NEW.at FROM session s
     WHERE s.id = NEW.session_id
       AND NOT EXISTS (SELECT 1 FROM daily_stat d WHERE d.day_key = s.day_key AND d.package = s.package);
  UPDATE daily_stat SET reels = reels + 1, updated_at = NEW.at
   WHERE day_key = (SELECT day_key FROM session WHERE id = NEW.session_id)
     AND package = (SELECT package FROM session WHERE id = NEW.session_id);
END;
CREATE TRIGGER session_open_rollup AFTER INSERT ON session
BEGIN
  INSERT INTO daily_stat (day_key, package, reels, active_ms, sessions, updated_at)
    SELECT NEW.day_key, NEW.package, 0, 0, 0, NEW.started_at
     WHERE NOT EXISTS (SELECT 1 FROM daily_stat d WHERE d.day_key = NEW.day_key AND d.package = NEW.package);
  UPDATE daily_stat SET sessions = sessions + 1, updated_at = NEW.started_at
   WHERE day_key = NEW.day_key AND package = NEW.package;
END;
CREATE TRIGGER session_close_rollup AFTER UPDATE OF ended_at ON session
WHEN OLD.ended_at IS NULL AND NEW.ended_at IS NOT NULL
BEGIN
  UPDATE daily_stat SET active_ms = active_ms + NEW.active_ms, updated_at = NEW.ended_at
   WHERE day_key = NEW.day_key AND package = NEW.package;
END;
"#;

/// package, name, surface, enabled by default. Facebook and Snapchat are opt-in.
pub const SEED_APPS: [(&str, &str, &str, bool); 6] = [
    ("com.instagram.android", "Instagram", "reels", true),
    ("com.google.android.youtube", "YouTube", "shorts", true),
    ("com.zhiliaoapp.musically", "TikTok", "tiktok_feed", true),
    ("com.ss.android.ugc.trill", "TikTok", "tiktok_feed", true),
    ("com.facebook.katana", "Facebook", "fb_reels", false),
    ("com.snapchat.android", "Snapchat", "spotlight", false),
];

#[derive(Clone, Debug, PartialEq)]
pub struct TrackedApp {
    pub package: String,
    pub display_name: String,
    pub surface_kind: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionRow {
    pub id: i64,
    pub package: String,
    pub day_key: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub reel_count: i64,
    pub active_ms: i64,
    pub ended_reason: Option<String>,
}

pub struct NewSession<'a> {
    pub package: &'a str,
    pub surface: &'a str,
    pub day_key: &'a str,
    pub tz_offset_min: i32,
    pub at: i64,
    pub rules_version: i32,
    pub version_code: Option<i64>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Db> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Db> {
        conn.busy_timeout(std::time::Duration::from_secs(3))?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(TRIGGERS)?;
        let now = crate::logic::day::now_ms();
        for (pkg, name, surface, enabled) in SEED_APPS {
            conn.execute(
                "INSERT OR IGNORE INTO tracked_app (package, display_name, surface_kind, enabled, last_seen_version_code, added_at, updated_at) VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?5)",
                params![pkg, name, surface, enabled as i32, now],
            )?;
        }
        Ok(Db { conn })
    }

    /// Changes whenever another connection (the other process) commits.
    pub fn data_version(&self) -> i64 {
        self.conn.query_row("PRAGMA data_version", [], |r| r.get(0)).unwrap_or(0)
    }

    // ---- settings ----

    pub fn get(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        self.conn
            .execute("INSERT OR REPLACE INTO setting (key, value) VALUES (?1, ?2)", params![key, value])
            .map(|_| ())
    }

    pub fn remove(&self, key: &str) -> Result<()> {
        self.conn.execute("DELETE FROM setting WHERE key = ?1", [key]).map(|_| ())
    }

    pub fn get_i64(&self, key: &str, default: i64) -> i64 {
        self.get(key).and_then(|v| v.parse().ok()).unwrap_or(default)
    }

    pub fn get_bool(&self, key: &str, default: bool) -> bool {
        self.get(key).map(|v| v == "true").unwrap_or(default)
    }

    // ---- tracked apps ----

    pub fn apps(&self) -> Result<Vec<TrackedApp>> {
        let mut st = self.conn.prepare("SELECT package, display_name, surface_kind, enabled FROM tracked_app ORDER BY display_name, package")?;
        let rows = st.query_map([], |r| {
            Ok(TrackedApp { package: r.get(0)?, display_name: r.get(1)?, surface_kind: r.get(2)?, enabled: r.get::<_, i64>(3)? != 0 })
        })?;
        rows.collect()
    }

    pub fn set_app_enabled(&self, pkg: &str, enabled: bool, now: i64) -> Result<()> {
        self.conn
            .execute("UPDATE tracked_app SET enabled = ?1, updated_at = ?2 WHERE package = ?3", params![enabled as i32, now, pkg])
            .map(|_| ())
    }

    pub fn set_app_version(&self, pkg: &str, version: i64, now: i64) -> Result<()> {
        self.conn
            .execute("UPDATE tracked_app SET last_seen_version_code = ?1, updated_at = ?2 WHERE package = ?3", params![version, now, pkg])
            .map(|_| ())
    }

    // ---- sessions ----

    pub fn insert_session(&self, s: &NewSession) -> Result<i64> {
        let ins = |c: &Connection| {
            c.execute(
                "INSERT INTO session (package, surface_kind, day_key, tz_offset_min, started_at, last_event_at, ended_at, reel_count, active_ms, ended_reason, rules_version, target_version_code, is_open, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, NULL, 0, 0, NULL, ?6, ?7, 1, ?5, ?5)",
                params![s.package, s.surface, s.day_key, s.tz_offset_min, s.at, s.rules_version, s.version_code],
            )
        };
        match ins(&self.conn) {
            Ok(_) => Ok(self.conn.last_insert_rowid()),
            Err(e) if e.to_string().contains("session.is_open") => {
                // A session survived a crash: close it, then open ours.
                self.close_dangling(s.at)?;
                ins(&self.conn)?;
                Ok(self.conn.last_insert_rowid())
            }
            Err(e) => Err(e),
        }
    }

    pub fn close_session(&self, id: i64, ended_at: i64, reason: &str, active_ms: i64, now: i64) -> Result<usize> {
        self.conn.execute(
            "UPDATE session SET ended_at = ?1, ended_reason = ?2, active_ms = ?3,
                 last_event_at = MAX(last_event_at, ?1), is_open = NULL, updated_at = ?4
             WHERE id = ?5 AND is_open = 1",
            params![ended_at, reason, active_ms.max(0), now, id],
        )
    }

    pub fn touch_session(&self, id: i64, at: i64, active_ms: i64) -> Result<()> {
        self.conn
            .execute(
                "UPDATE session SET last_event_at = MAX(last_event_at, ?1), active_ms = MAX(active_ms, ?2), updated_at = ?1
                 WHERE id = ?3 AND is_open = 1",
                params![at, active_ms, id],
            )
            .map(|_| ())
    }

    /// Sessions left open by a crash, a kill or a reboot end at their last activity.
    pub fn close_dangling(&self, now: i64) -> Result<usize> {
        self.conn.execute(
            "UPDATE session SET ended_at = last_event_at, ended_reason = 'service_stopped',
                 active_ms = CASE WHEN active_ms > 0 THEN MIN(active_ms, last_event_at - started_at)
                                  ELSE last_event_at - started_at END,
                 is_open = NULL, updated_at = ?1
             WHERE is_open = 1",
            [now],
        )
    }

    pub fn session_exists(&self, id: i64) -> bool {
        self.conn.query_row("SELECT 1 FROM session WHERE id = ?1 AND is_open = 1", [id], |_| Ok(())).is_ok()
    }

    /// (package, active ms) of the open session of a day.
    pub fn open_active(&self, day: &str) -> Result<Option<(String, i64)>> {
        self.conn
            .query_row("SELECT package, active_ms FROM session WHERE is_open = 1 AND day_key = ?1 LIMIT 1", [day], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
    }

    fn session_rows(&self, sql: &str, p: impl rusqlite::Params) -> Result<Vec<SessionRow>> {
        let mut st = self.conn.prepare(sql)?;
        let rows = st.query_map(p, |r| {
            Ok(SessionRow {
                id: r.get(0)?,
                package: r.get(1)?,
                day_key: r.get(2)?,
                started_at: r.get(3)?,
                ended_at: r.get(4)?,
                reel_count: r.get(5)?,
                active_ms: r.get(6)?,
                ended_reason: r.get(7)?,
            })
        })?;
        rows.collect()
    }

    const SESSION_COLS: &'static str = "id, package, day_key, started_at, ended_at, reel_count, active_ms, ended_reason";

    pub fn recent_sessions(&self, limit: i64) -> Result<Vec<SessionRow>> {
        self.session_rows(
            &format!("SELECT {} FROM session WHERE ended_at IS NOT NULL ORDER BY started_at DESC LIMIT ?1", Self::SESSION_COLS),
            [limit],
        )
    }

    pub fn recent_sessions_for(&self, pkg: &str, limit: i64) -> Result<Vec<SessionRow>> {
        self.session_rows(
            &format!("SELECT {} FROM session WHERE ended_at IS NOT NULL AND package = ?1 ORDER BY started_at DESC LIMIT ?2", Self::SESSION_COLS),
            params![pkg, limit],
        )
    }

    pub fn all_closed_sessions(&self) -> Result<Vec<SessionRow>> {
        self.session_rows(&format!("SELECT {} FROM session WHERE ended_at IS NOT NULL ORDER BY started_at", Self::SESSION_COLS), [])
    }

    // ---- reel events ----

    /// None when this (session, key) pair already exists.
    pub fn insert_reel(&self, session_id: i64, at: i64, key: &str, dwell_ms: Option<i64>) -> Result<Option<i64>> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO reel_event (session_id, at, item_key, dwell_ms) VALUES (?1, ?2, ?3, ?4)",
            params![session_id, at, key, dwell_ms],
        )?;
        Ok((n > 0).then(|| self.conn.last_insert_rowid()))
    }

    pub fn prune_before(&self, cutoff: i64) -> Result<usize> {
        self.conn.execute(
            "DELETE FROM reel_event WHERE at < ?1 AND session_id NOT IN (SELECT id FROM session WHERE is_open = 1)",
            [cutoff],
        )
    }

    pub fn count_all_reels(&self) -> i64 {
        self.conn.query_row("SELECT COUNT(*) FROM reel_event", [], |r| r.get(0)).unwrap_or(0)
    }

    pub fn times_for_day(&self, day: &str, pkg: Option<&str>) -> Result<Vec<i64>> {
        let mut st = self.conn.prepare(
            "SELECT r.at FROM reel_event r JOIN session s ON s.id = r.session_id
             WHERE s.day_key = ?1 AND (?2 IS NULL OR s.package = ?2) ORDER BY r.at",
        )?;
        let rows = st.query_map(params![day, pkg], |r| r.get(0))?;
        rows.collect()
    }

    // ---- daily stats ----

    pub fn total_for(&self, day: &str) -> i64 {
        self.conn.query_row("SELECT COALESCE(SUM(reels), 0) FROM daily_stat WHERE day_key = ?1", [day], |r| r.get(0)).unwrap_or(0)
    }

    pub fn stats_range(&self, from: &str, to: &str) -> Result<Vec<DailyStat>> {
        let mut st = self.conn.prepare("SELECT day_key, package, reels, active_ms, sessions FROM daily_stat WHERE day_key BETWEEN ?1 AND ?2 ORDER BY day_key")?;
        let rows = st.query_map(params![from, to], |r| {
            Ok(DailyStat { day_key: r.get(0)?, package: r.get(1)?, reels: r.get(2)?, active_ms: r.get(3)?, sessions: r.get(4)? })
        })?;
        rows.collect()
    }

    pub fn stats_all(&self) -> Result<Vec<DailyStat>> {
        self.stats_range("0000-00-00", "9999-99-99")
    }

    /// Import: adds a day only where none exists. Returns how many were added.
    pub fn import_daily(&self, rows: &[DailyStat], now: i64) -> Result<usize> {
        let known: Vec<String> = SEED_APPS.iter().map(|a| a.0.to_string()).collect();
        let mut n = 0;
        for r in rows.iter().filter(|r| known.contains(&r.package)) {
            n += self.conn.execute(
                "INSERT OR IGNORE INTO daily_stat (day_key, package, reels, active_ms, sessions, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![r.day_key, r.package, r.reels, r.active_ms, r.sessions, now],
            )?;
        }
        Ok(n)
    }

    /// Delete a range of days (closed sessions, totals, goal events). The open session is closed first.
    pub fn delete_days(&self, from: &str, to: &str, now: i64) -> Result<()> {
        self.close_dangling(now)?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM session WHERE day_key BETWEEN ?1 AND ?2 AND is_open IS NULL", params![from, to])?;
        tx.execute("DELETE FROM daily_stat WHERE day_key BETWEEN ?1 AND ?2", params![from, to])?;
        tx.execute("DELETE FROM goal_event WHERE day_key BETWEEN ?1 AND ?2", params![from, to])?;
        tx.commit()
    }

    /// "Delete all data": every record and setting except consent and onboarding.
    pub fn delete_all(&self, now: i64) -> Result<()> {
        self.close_dangling(now)?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM session WHERE is_open IS NULL", [])?;
        tx.execute("DELETE FROM daily_stat", [])?;
        tx.execute("DELETE FROM goal_event", [])?;
        tx.execute("DELETE FROM goal", [])?;
        tx.execute(
            "DELETE FROM setting WHERE key NOT IN ('disclosure_state', 'disclosure_accepted_at', 'permissions_seen')",
            [],
        )?;
        tx.commit()
    }

    /// Today's usage for goals: closed sessions from daily_stat plus the open session's live time.
    pub fn usage_totals(&self, day: &str) -> UsageTotals {
        let mut t = UsageTotals::default();
        for r in self.stats_range(day, day).unwrap_or_default() {
            t.reels_by_app.insert(r.package.clone(), r.reels);
            t.active_ms_by_app.insert(r.package, r.active_ms);
        }
        if let Ok(Some((pkg, ms))) = self.open_active(day) {
            *t.active_ms_by_app.entry(pkg).or_insert(0) += ms;
        }
        t
    }

    // ---- goals ----

    fn goal_rows(&self, sql: &str, p: impl rusqlite::Params) -> Result<Vec<Goal>> {
        let mut st = self.conn.prepare(sql)?;
        let rows = st.query_map(p, |r| {
            Ok(Goal {
                id: r.get(0)?,
                package: r.get(1)?,
                metric: r.get(2)?,
                value: r.get(3)?,
                warn_at_pct: r.get(4)?,
                action: r.get(5)?,
                days_mask: r.get(6)?,
                active_from_min: r.get(7)?,
                active_to_min: r.get(8)?,
                snoozes_per_day: r.get(9)?,
                step_pct: r.get(10)?,
                floor_value: r.get(11)?,
                next_step_day: r.get(12)?,
                enabled: r.get::<_, i64>(13)? != 0,
                created_at: r.get(14)?,
                updated_at: r.get(15)?,
            })
        })?;
        rows.collect()
    }

    const GOAL_COLS: &'static str = "id, package, metric, value, warn_at_pct, action, days_mask, active_from_min, active_to_min, snoozes_per_day, step_pct, floor_value, next_step_day, enabled, created_at, updated_at";

    pub fn goals(&self) -> Result<Vec<Goal>> {
        self.goal_rows(&format!("SELECT {} FROM goal ORDER BY (package IS NOT NULL), package, metric", Self::GOAL_COLS), [])
    }

    pub fn enabled_goals(&self) -> Result<Vec<Goal>> {
        Ok(self.goals()?.into_iter().filter(|g| g.enabled).collect())
    }

    pub fn goal(&self, id: i64) -> Option<Goal> {
        self.goal_rows(&format!("SELECT {} FROM goal WHERE id = ?1", Self::GOAL_COLS), [id]).ok()?.into_iter().next()
    }

    fn update_goal(&self, g: &Goal) -> Result<()> {
        self.conn
            .execute(
                "UPDATE goal SET package=?1, metric=?2, value=?3, warn_at_pct=?4, action=?5, days_mask=?6, active_from_min=?7,
                 active_to_min=?8, snoozes_per_day=?9, step_pct=?10, floor_value=?11, next_step_day=?12, enabled=?13,
                 created_at=?14, updated_at=?15 WHERE id=?16",
                params![
                    g.package, g.metric, g.value, g.warn_at_pct, g.action, g.days_mask, g.active_from_min, g.active_to_min,
                    g.snoozes_per_day, g.step_pct, g.floor_value, g.next_step_day, g.enabled as i32, g.created_at, g.updated_at, g.id
                ],
            )
            .map(|_| ())
    }

    /// One goal per (scope, metric): editing a scope that exists replaces it. Returns the id.
    pub fn save_goal(&self, g: &Goal) -> Result<i64> {
        let clash = self
            .goals()?
            .into_iter()
            .find(|x| x.package == g.package && x.metric == g.metric);
        match (g.id, clash) {
            (id, None) if id != 0 => self.update_goal(g).map(|_| id),
            (id, Some(c)) if id != 0 && c.id == id => self.update_goal(g).map(|_| id),
            (id, Some(c)) if id != 0 => {
                self.delete_goal(c.id)?;
                self.update_goal(g).map(|_| id)
            }
            (_, Some(c)) => {
                self.update_goal(&Goal { id: c.id, created_at: c.created_at, ..g.clone() })?;
                Ok(c.id)
            }
            _ => {
                self.conn.execute(
                    "INSERT INTO goal (package, metric, value, warn_at_pct, action, days_mask, active_from_min, active_to_min,
                     snoozes_per_day, step_pct, floor_value, next_step_day, enabled, created_at, updated_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                    params![
                        g.package, g.metric, g.value, g.warn_at_pct, g.action, g.days_mask, g.active_from_min, g.active_to_min,
                        g.snoozes_per_day, g.step_pct, g.floor_value, g.next_step_day, g.enabled as i32, g.created_at, g.updated_at
                    ],
                )?;
                Ok(self.conn.last_insert_rowid())
            }
        }
    }

    pub fn replace_goal(&self, g: &Goal) -> Result<()> {
        self.update_goal(g)
    }

    pub fn delete_goal(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM goal WHERE id = ?1", [id]).map(|_| ())
    }

    pub fn set_goal_enabled(&self, id: i64, on: bool, now: i64) -> Result<()> {
        self.conn
            .execute("UPDATE goal SET enabled = ?1, updated_at = ?2 WHERE id = ?3", params![on as i32, now, id])
            .map(|_| ())
    }

    /// True when the event is new (each notice fires once per goal per day).
    pub fn insert_goal_event(&self, goal_id: i64, day: &str, at: i64, kind: &str, seq: i64, value: i64) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO goal_event (goal_id, day_key, at, kind, seq, value_at_event) VALUES (?1,?2,?3,?4,?5,?6)",
            params![goal_id, day, at, kind, seq, value],
        )?;
        Ok(n > 0)
    }

    pub fn count_goal_kind(&self, goal_id: i64, day: &str, kind: &str) -> i64 {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM goal_event WHERE goal_id = ?1 AND day_key = ?2 AND kind = ?3",
                params![goal_id, day, kind],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    pub fn last_goal_event_at(&self, goal_id: i64, day: &str, kind: &str) -> Option<i64> {
        self.conn
            .query_row(
                "SELECT MAX(at) FROM goal_event WHERE goal_id = ?1 AND day_key = ?2 AND kind = ?3",
                params![goal_id, day, kind],
                |r| r.get(0),
            )
            .ok()
            .flatten()
    }

    /// (day, met) newest first.
    pub fn day_results(&self, goal_id: i64, limit: i64) -> Result<Vec<(String, bool)>> {
        let mut st = self.conn.prepare(
            "SELECT day_key, kind FROM goal_event WHERE goal_id = ?1 AND kind IN ('met_day','missed_day') ORDER BY day_key DESC LIMIT ?2",
        )?;
        let rows = st.query_map(params![goal_id, limit], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)? == "met_day")))?;
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(db: &Db, pkg: &str, day: &str, at: i64) -> i64 {
        db.insert_session(&NewSession { package: pkg, surface: "reels", day_key: day, tz_offset_min: 0, at, rules_version: 3, version_code: None })
            .unwrap()
    }

    #[test]
    fn triggers_keep_daily_totals_and_second_session_works() {
        let db = Db::open_in_memory().unwrap();
        let a = session(&db, "com.instagram.android", "2026-01-01", 1000);
        assert!(db.insert_reel(a, 1100, "p:1", Some(300)).unwrap().is_some());
        assert!(db.insert_reel(a, 1200, "p:1", None).unwrap().is_none());
        db.insert_reel(a, 1300, "p:2", None).unwrap();
        db.close_session(a, 2000, "left_surface", 900, 2000).unwrap();
        // BUG-004: the second session of the same day and app must not fail.
        let b = session(&db, "com.instagram.android", "2026-01-01", 3000);
        db.insert_reel(b, 3100, "p:1", None).unwrap();
        db.touch_session(b, 3200, 150).unwrap();
        assert_eq!(db.total_for("2026-01-01"), 3);
        let s = db.stats_range("2026-01-01", "2026-01-01").unwrap();
        assert_eq!((s[0].sessions, s[0].active_ms), (2, 900));
        let u = db.usage_totals("2026-01-01");
        assert_eq!(u.reels(None), 3);
        assert_eq!(*u.active_ms_by_app.get("com.instagram.android").unwrap(), 1050);
        // A second open session closes the dangling one first.
        session(&db, "com.google.android.youtube", "2026-01-01", 4000);
        assert_eq!(db.recent_sessions(10).unwrap().len(), 2);
    }

    #[test]
    fn goals_save_by_scope_and_events_once() {
        let db = Db::open_in_memory().unwrap();
        let mut g = Goal::new(1);
        let id = db.save_goal(&g).unwrap();
        g.value = 50;
        assert_eq!(db.save_goal(&g).unwrap(), id, "same scope replaces");
        assert_eq!(db.goals().unwrap().len(), 1);
        assert_eq!(db.goal(id).unwrap().value, 50);
        assert!(db.insert_goal_event(id, "d", 1, "warned", 0, 5).unwrap());
        assert!(!db.insert_goal_event(id, "d", 2, "warned", 0, 6).unwrap());
        assert!(db.insert_goal_event(id, "d", 3, "snoozed", 1, 0).unwrap());
        assert_eq!(db.last_goal_event_at(id, "d", "snoozed"), Some(3));
        db.set("disclosure_state", "ACCEPTED").unwrap();
        db.set("theme", "DARK").unwrap();
        db.delete_all(10).unwrap();
        assert!(db.goals().unwrap().is_empty());
        assert_eq!(db.get("disclosure_state").as_deref(), Some("ACCEPTED"));
        assert_eq!(db.get("theme"), None);
    }

    #[test]
    fn import_never_overwrites() {
        let db = Db::open_in_memory().unwrap();
        let a = session(&db, "com.instagram.android", "2026-01-02", 1);
        db.insert_reel(a, 2, "p:1", None).unwrap();
        let rows = vec![
            DailyStat { day_key: "2026-01-02".into(), package: "com.instagram.android".into(), reels: 99, active_ms: 0, sessions: 1 },
            DailyStat { day_key: "2026-01-01".into(), package: "com.instagram.android".into(), reels: 7, active_ms: 0, sessions: 1 },
            DailyStat { day_key: "2026-01-01".into(), package: "com.unknown".into(), reels: 7, active_ms: 0, sessions: 1 },
        ];
        assert_eq!(db.import_daily(&rows, 5).unwrap(), 1);
        assert_eq!(db.total_for("2026-01-02"), 1);
    }
}

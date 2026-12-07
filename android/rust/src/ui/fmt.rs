//! Dates and times in the phone's language (English or Indonesian).

use crate::logic::day;
use crate::strings::is_indonesian;
use chrono::{Datelike, NaiveDate, Timelike};

const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_ID: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"];
const DAYS_EN: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const DAYS_ID: [&str; 7] = ["Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu", "Minggu"];

/// "21:05" (local time).
pub fn clock(ms: i64) -> String {
    let t = day::local(ms);
    format!("{:02}:{:02}", t.hour(), t.minute())
}

pub fn clock_sec(ms: i64) -> String {
    day::hhmmss_ms(ms)
}

pub fn clock_of_minute(m: i32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// "7 Dec 2026" / "7 Des 2026".
pub fn short_date(d: NaiveDate) -> String {
    let m = if is_indonesian() { MONTHS_ID } else { MONTHS_EN }[d.month0() as usize];
    format!("{} {m} {}", d.day(), d.year())
}

pub fn short_date_key(key: &str) -> String {
    day::parse(key).map(short_date).unwrap_or_else(|| key.to_string())
}

/// ISO weekday 1 = Monday.
pub fn weekday_full(iso: i32) -> &'static str {
    (if is_indonesian() { DAYS_ID } else { DAYS_EN })[((iso - 1).rem_euclid(7)) as usize]
}

pub fn weekday_short(d: NaiveDate) -> String {
    weekday_full(d.weekday().number_from_monday() as i32).chars().take(3).collect()
}

pub fn weekday_narrow(iso: i32) -> String {
    weekday_full(iso).chars().take(if is_indonesian() { 2 } else { 1 }).collect()
}

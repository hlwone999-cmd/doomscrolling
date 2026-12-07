//! Day keys and local clock helpers.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Timelike};

pub const DEFAULT_RESET_HOUR: i32 = 4;

/// Local calendar day for a timestamp, shifted by the reset hour.
/// With reset_hour = 4, 01:30 on the 22nd belongs to the 21st.
pub fn day_key_in<Tz: TimeZone>(epoch_ms: i64, tz: &Tz, reset_hour: i32) -> String {
    let t = tz.timestamp_millis_opt(epoch_ms).single().unwrap_or_else(|| tz.timestamp_millis_opt(0).unwrap());
    (t.naive_local() - Duration::hours(reset_hour as i64)).date().to_string()
}

pub fn day_key(epoch_ms: i64, reset_hour: i32) -> String {
    day_key_in(epoch_ms, &Local, reset_hour)
}

pub fn offset_minutes(epoch_ms: i64) -> i32 {
    local(epoch_ms).offset().local_minus_utc() / 60
}

pub fn local(epoch_ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(epoch_ms).single().unwrap_or_else(Local::now)
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn parse(day: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()
}

pub fn iso_weekday(d: NaiveDate) -> i32 {
    d.weekday().number_from_monday() as i32
}

/// (ISO day of week, minute of day) of a timestamp in local time.
pub fn clock_of(epoch_ms: i64) -> (i32, i32) {
    let t = local(epoch_ms);
    (t.weekday().number_from_monday() as i32, (t.hour() * 60 + t.minute()) as i32)
}

/// "21:05".
pub fn hhmm(epoch_ms: i64) -> String {
    local(epoch_ms).format("%H:%M").to_string()
}

pub fn hhmmss_ms(epoch_ms: i64) -> String {
    local(epoch_ms).format("%H:%M:%S%.3f").to_string()
}

pub fn clock_of_minute(m: i32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

pub fn local_hour(epoch_ms: i64) -> usize {
    local(epoch_ms).hour() as usize
}

/// Epoch ms of `day` at `hour`:00 local time (the start of a day key at the reset hour).
pub fn start_of(day: NaiveDate, hour: i32) -> i64 {
    let naive = day.and_hms_opt(0, 0, 0).unwrap() + Duration::hours(hour as i64);
    Local.from_local_datetime(&naive).earliest().map(|t| t.timestamp_millis()).unwrap_or(0)
}

/// Milliseconds from `now` until the next `minute_of_day` local time, on ISO
/// day `iso_day` if given (weekly). Never 0.
pub fn delay_to_next(now_ms: i64, minute_of_day: i32, iso_day: Option<i32>) -> i64 {
    let now = local(now_ms);
    let mut d = now.date_naive();
    loop {
        let at = start_of(d, 0) + minute_of_day as i64 * 60_000;
        let ok_day = iso_day.is_none_or(|w| iso_weekday(d) == w);
        if at > now_ms && ok_day {
            return at - now_ms;
        }
        d = d.succ_opt().unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    #[test]
    fn reset_hour_shifts_day() {
        let tz = FixedOffset::east_opt(7 * 3600).unwrap();
        let t = tz.with_ymd_and_hms(2026, 11, 22, 1, 30, 0).unwrap().timestamp_millis();
        assert_eq!(day_key_in(t, &tz, 4), "2026-11-21");
        assert_eq!(day_key_in(t, &tz, 0), "2026-11-22");
    }

    #[test]
    fn delay_is_positive() {
        let n = now_ms();
        let d = delay_to_next(n, 21 * 60, None);
        assert!(d > 0 && d <= 86_400_000 + 3_600_000);
        let w = delay_to_next(n, 21 * 60, Some(7));
        assert!(w > 0 && w <= 8 * 86_400_000);
    }
}

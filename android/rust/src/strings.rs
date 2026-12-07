//! UI copy in English and Indonesian, generated from the Android string
//! resources (scripts/gen_strings.py). Placeholders follow Android's
//! `%1$d` / `%1$s` / `%d` / `%s` forms.

use std::sync::atomic::{AtomicBool, Ordering};

#[path = "strings_gen.rs"]
mod generated;

static INDONESIAN: AtomicBool = AtomicBool::new(false);

/// `locale` is a BCP-47 tag or Android's `in_ID` / `id-ID` form.
pub fn set_locale(locale: &str) {
    let l = locale.to_ascii_lowercase();
    INDONESIAN.store(l.starts_with("in") || l.starts_with("id"), Ordering::Relaxed);
}

pub fn is_indonesian() -> bool {
    INDONESIAN.load(Ordering::Relaxed)
}

fn lookup(table: &'static [(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table.binary_search_by(|(k, _)| (*k).cmp(key)).ok().map(|i| table[i].1)
}

/// The string for `key` in the current language (English as fallback, the key itself if missing).
pub fn t(key: &str) -> &'static str {
    if is_indonesian() {
        if let Some(s) = lookup(generated::ID, key) {
            return s;
        }
    }
    lookup(generated::EN, key).unwrap_or_else(|| Box::leak(key.to_string().into_boxed_str()))
}

/// Format with positional arguments.
pub fn tf(key: &str, args: &[&dyn std::fmt::Display]) -> String {
    format_android(t(key), args)
}

pub fn format_android(pattern: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::with_capacity(pattern.len() + 16);
    let b = pattern.as_bytes();
    let mut i = 0;
    let mut next = 0usize;
    while i < b.len() {
        if b[i] == b'%' && i + 1 < b.len() {
            if b[i + 1] == b'%' {
                out.push('%');
                i += 2;
                continue;
            }
            let mut j = i + 1;
            let mut num = 0usize;
            let mut has_num = false;
            while j < b.len() && b[j].is_ascii_digit() {
                num = num * 10 + (b[j] - b'0') as usize;
                has_num = true;
                j += 1;
            }
            let idx = if has_num && j < b.len() && b[j] == b'$' {
                j += 1;
                num.saturating_sub(1)
            } else {
                j = i + 1;
                let k = next;
                next += 1;
                k
            };
            if j < b.len() && matches!(b[j], b'd' | b's' | b'f') {
                if let Some(a) = args.get(idx) {
                    out.push_str(&a.to_string());
                }
                i = j + 1;
                continue;
            }
        }
        let ch = pattern[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_switches_language() {
        assert_eq!(format_android("%1$d of %2$s, %%", &[&3, &"x"]), "3 of x, %");
        assert_eq!(format_android("%d / %s", &[&3, &"y"]), "3 / y");
        set_locale("en-US");
        assert_eq!(t("nav_today"), "Today");
        assert_eq!(tf("card_today", &[&7]), "Today: 7 videos");
        set_locale("in_ID");
        assert_eq!(t("nav_today"), "Hari ini");
        set_locale("en");
    }
}

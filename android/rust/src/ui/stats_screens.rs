//! S08 Stats, S09 one app, S10 history.

use super::fmt::{clock, short_date, short_date_key, weekday_short};
use super::widgets::*;
use super::{today_key, with_db, Ui};
use crate::db::SessionRow;
use crate::logic::stats::{self, DayRange, Period};
use crate::logic::{day, goals};
use crate::strings::{t, tf};
use std::collections::HashMap;
use transcendence::prelude::*;

const PERIODS: [Period; 3] = [Period::Day, Period::Week, Period::Month];

fn range_label(period: Period, r: &DayRange, offset: i32) -> String {
    match (offset, period) {
        (0, Period::Day) => t("today").into(),
        (0, Period::Week) => t("this_week").into(),
        (0, Period::Month) => t("this_month").into(),
        (_, Period::Day) => short_date(r.from),
        _ => format!("{} – {}", short_date(r.from), short_date(r.to)),
    }
}

fn delta_text(pct: i64, period: Period) -> String {
    let vs = t(match period {
        Period::Day => "vs_yesterday",
        Period::Week => "vs_last_week",
        Period::Month => "vs_last_month",
    });
    if pct <= 0 { format!("▼ {}% {vs}", -pct) } else { format!("▲ {pct}% {vs}") }
}

fn names() -> HashMap<String, String> {
    with_db(|db| db.apps().unwrap_or_default().into_iter().map(|a| (a.package, a.display_name)).collect())
}

pub fn stats(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let period = PERIODS[ui.period.get().min(2)];
    let offset = ui.offset.get();
    let selected = ui.selected.get();
    let as_list = ui.as_list.get();
    let today = day::parse(&today_key()).unwrap();
    let range = stats::range_for(period, today, offset);
    let prev = stats::range_for(period, today, offset + 1);
    let (rows, prev_rows, times, reels_goal) = with_db(|db| {
        (
            db.stats_range(&range.from_key(), &range.to_key()).unwrap_or_default(),
            db.stats_range(&prev.from_key(), &prev.to_key()).unwrap_or_default(),
            if period == Period::Day { db.times_for_day(&range.from_key(), None).unwrap_or_default() } else { vec![] },
            db.goals().unwrap_or_default().into_iter().find(|g| g.enabled && g.package.is_none() && g.metric == goals::METRIC_REELS),
        )
    });
    let names = names();
    let series = stats::daily_series(&rows, &range, None);
    let summary = stats::summary(&series, today);
    let prev_total: i64 = prev_rows.iter().map(|r| r.reels).sum();
    let delta = stats::delta_pct(summary.total, prev_total);
    let (values, labels): (Vec<i64>, Vec<String>) = if period == Period::Day {
        let mut hours = [0i64; 24];
        for at in &times {
            hours[day::local_hour(*at).min(23)] += 1;
        }
        (hours.to_vec(), (0..24).map(|h| if h % 6 == 0 { h.to_string() } else { String::new() }).collect())
    } else {
        (
            series.iter().map(|d| d.reels).collect(),
            series
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    if period == Period::Week {
                        weekday_short(d.day)
                    } else if i % 7 == 0 {
                        chrono::Datelike::day(&d.day).to_string()
                    } else {
                        String::new()
                    }
                })
                .collect(),
        )
    };
    let label = range_label(period, &range, offset);
    let mut out: Vec<Node> = Vec::new();
    {
        let (p, o, s) = (ui.period.clone(), ui.offset.clone(), ui.selected.clone());
        out.push(segmented(&[t("period_day"), t("period_week"), t("period_month")], ui.period.get(), move |i| {
            p.set(i);
            o.set(0);
            s.set(None);
        }));
    }
    {
        let (o1, s1, o2, s2) = (ui.offset.clone(), ui.selected.clone(), ui.offset.clone(), ui.selected.clone());
        out.push(
            div()
                .class("row")
                .child(button().class("icon-btn").attr("aria-label", t("previous_period")).on_click(move || {
                    o1.update(|v| *v += 1);
                    s1.set(None);
                }).child("‹"))
                .child(div().class("grow center bold").child(label.clone()))
                .child(
                    button()
                        .class("icon-btn")
                        .attr("aria-label", t("next_period"))
                        .attr_value("disabled", offset == 0)
                        .on_click(move || {
                            if o2.get() > 0 {
                                o2.update(|v| *v -= 1);
                                s2.set(None);
                            }
                        })
                        .child("›"),
                )
                .into(),
        );
    }
    let minutes = (summary.active_ms / 60_000).to_string();
    out.push(
        div()
            .class("grid2")
            .child(stat_card(t("stat_total"), &summary.total.to_string(), delta.map(|d| (delta_text(d, period), Some(d <= 0)))))
            .child(if period == Period::Day {
                stat_card(t("stat_minutes"), &minutes, None)
            } else {
                stat_card(t("stat_avg_day"), &summary.avg_per_day.to_string(), None)
            })
            .into(),
    );
    if period != Period::Day {
        out.push(
            div()
                .class("grid2")
                .child(stat_card(t("stat_minutes"), &minutes, None))
                .child(stat_card(t("stat_sessions"), &summary.sessions.to_string(), None))
                .into(),
        );
    }
    let mut chart: Vec<Node> = Vec::new();
    if summary.total == 0 {
        chart.push(empty("▥", t("stats_empty_title"), t("stats_empty_body")));
    } else if as_list {
        let list: Vec<(String, i64)> = if period == Period::Day {
            values.iter().enumerate().filter(|(_, v)| **v > 0).map(|(h, v)| (format!("{h:02}:00"), *v)).collect()
        } else {
            series.iter().map(|d| (short_date(d.day), d.reels)).collect()
        };
        for (k, v) in list {
            chart.push(div().class("row").style("min-height: 36px").child(div().class("grow small").child(k)).child(span().class("small bold").child(v.to_string())).into());
        }
    } else {
        let s = ui.selected.clone();
        chart.push(bar_chart(
            &values,
            &labels,
            &tf("chart_summary", &[&summary.total, &label]),
            if period != Period::Day { reels_goal.as_ref().map(|g| g.value as i64) } else { None },
            selected,
            move |i| s.set(Some(i)),
        ));
        if let Some(i) = selected {
            let text = if period == Period::Day {
                tf("chart_hour_detail", &[&i, &values.get(i).copied().unwrap_or(0)])
            } else if let Some(d) = series.get(i) {
                tf("chart_day_detail", &[&short_date(d.day), &d.reels, &(d.active_ms / 60_000)])
            } else {
                String::new()
            };
            chart.push(p().class("small").attr("aria-live", "polite").child(text).into());
        }
    }
    {
        let a = ui.as_list.clone();
        chart.push(btn(t(if as_list { "view_chart" } else { "view_list" }), Btn::Ghost, move || a.update(|v| *v = !*v)));
    }
    out.push(card(chart));
    if period != Period::Day && summary.total > 0 {
        let best = summary.best.as_ref().map(|b| stat_card(t("stat_best"), &b.reels.to_string(), Some((short_date(b.day), None))));
        let worst = summary.worst.as_ref().map(|b| stat_card(t("stat_worst"), &b.reels.to_string(), Some((short_date(b.day), None))));
        out.push(div().class("grid2").child(best).child(worst).into());
    }
    let per_app = stats::per_app(&rows);
    if !per_app.is_empty() {
        out.push(section_title(t("today_by_app")));
        let items: Vec<Node> = per_app
            .into_iter()
            .map(|(pkg, n)| {
                let name = names.get(&pkg).cloned().unwrap_or_else(|| pkg.clone());
                let target = format!("/app/{pkg}");
                div()
                    .class("row tap")
                    .attr("role", "button")
                    .on_click(move || navigate(&target))
                    .child(div().class("grow").child(name))
                    .child(span().class("bold").child(n.to_string()))
                    .into()
            })
            .collect();
        out.push(list_card(items));
    }
    out.push(wide(t("open_history"), Btn::Secondary, || navigate("/history")));
    screen(out)
}

fn session_line(s: &SessionRow, app: &str) -> Node {
    div()
        .class("row")
        .style("min-height: 64px")
        .child(
            div()
                .class("grow")
                .child(div().child(format!("{app} · {}", clock(s.started_at))))
                .child(div().class("small muted").child(tf("minutes_short", &[&(s.active_ms / 60_000)]))),
        )
        .child(span().class("bold").child(tf("videos_count", &[&s.reel_count])))
        .into()
}

pub fn app_detail(ui: &Ui, pkg: &str) -> Node {
    let _ = ui.tick.get();
    let today = day::parse(&today_key()).unwrap();
    let period = if ui.detail_period.get() == 0 { Period::Week } else { Period::Month };
    let range = stats::range_for(period, today, 0);
    let (rows, sessions) = with_db(|db| {
        (db.stats_range(&range.from_key(), &range.to_key()).unwrap_or_default(), db.recent_sessions_for(pkg, 50).unwrap_or_default())
    });
    let name = names().get(pkg).cloned().unwrap_or_else(|| pkg.to_string());
    let series = stats::daily_series(&rows, &range, Some(pkg));
    let summary = stats::summary(&series, today);
    let avg_min = if sessions.is_empty() { 0 } else { sessions.iter().map(|s| s.active_ms).sum::<i64>() / sessions.len() as i64 / 60_000 };
    let mut out = vec![top_bar(&name)];
    {
        let d = ui.detail_period.clone();
        out.push(segmented(&[t("period_week"), t("period_month")], ui.detail_period.get(), move |i| d.set(i)));
    }
    out.push(
        div()
            .class("grid2")
            .child(stat_card(t("stat_total"), &summary.total.to_string(), None))
            .child(stat_card(t("stat_avg_session"), &tf("minutes_short", &[&avg_min]), None))
            .into(),
    );
    let labels: Vec<String> = series
        .iter()
        .enumerate()
        .map(|(i, d)| {
            if period == Period::Week {
                weekday_short(d.day)
            } else if i % 7 == 0 {
                chrono::Datelike::day(&d.day).to_string()
            } else {
                String::new()
            }
        })
        .collect();
    let values: Vec<i64> = series.iter().map(|d| d.reels).collect();
    out.push(card(vec![bar_chart(&values, &labels, &tf("chart_summary", &[&summary.total, &name]), None, None, |_| {})]));
    out.push(section_title(t("recent_sessions")));
    if sessions.is_empty() {
        out.push(empty("▶", t("history_empty_title"), t("history_empty_body")));
    } else {
        out.push(list_card(sessions.iter().take(20).map(|s| session_line(s, &name)).collect()));
    }
    screen(out)
}

pub fn history(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let limit = ui.history_limit.get();
    let sessions = with_db(|db| db.recent_sessions(limit).unwrap_or_default());
    let names = names();
    let mut out = vec![top_bar(t("history_title"))];
    if sessions.is_empty() {
        out.push(empty("▶", t("history_empty_title"), t("history_empty_body")));
    }
    let mut days: Vec<(String, Vec<&SessionRow>)> = Vec::new();
    for s in &sessions {
        match days.last_mut() {
            Some((d, list)) if *d == s.day_key => list.push(s),
            _ => days.push((s.day_key.clone(), vec![s])),
        }
    }
    for (d, list) in days {
        let total: i64 = list.iter().map(|s| s.reel_count).sum();
        out.push(section_title(&format!("{} · {}", short_date_key(&d), tf("videos_count", &[&total]))));
        out.push(list_card(
            list.iter().map(|s| session_line(s, names.get(&s.package).map(String::as_str).unwrap_or(&s.package))).collect(),
        ));
    }
    if sessions.len() as i64 >= limit {
        let l = ui.history_limit.clone();
        out.push(wide(t("load_more"), Btn::Secondary, move || l.update(|v| *v += 100)));
    }
    screen(out)
}

//! S05 Today: the day's total in a ring, a severity word, and per-app rows.

use super::widgets::*;
use super::{platform, status, today_key, with_db, Ui};
use crate::logic::{day, goals, stats};
use crate::prefs::{self, Disclosure};
use crate::strings::{t, tf};
use transcendence::prelude::*;

struct Row {
    pkg: String,
    name: String,
    reels: i64,
    active_ms: i64,
    sessions: i64,
}

pub fn today(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let now = day::now_ms();
    let day_key = today_key();
    let (rows, goal, disclosure, paused_until) = with_db(|db| {
        let names: std::collections::HashMap<String, String> =
            db.apps().unwrap_or_default().into_iter().map(|a| (a.package, a.display_name)).collect();
        let closed = db.stats_range(&day_key, &day_key).unwrap_or_default();
        let open = db.open_active(&day_key).unwrap_or(None);
        let mut rows: Vec<Row> = closed
            .iter()
            .map(|r| Row {
                pkg: r.package.clone(),
                name: names.get(&r.package).cloned().unwrap_or_else(|| r.package.clone()),
                reels: r.reels,
                active_ms: r.active_ms,
                sessions: r.sessions,
            })
            .collect();
        if let Some((pkg, ms)) = open {
            match rows.iter_mut().find(|r| r.pkg == pkg) {
                Some(r) => r.active_ms += ms,
                None => rows.push(Row { name: names.get(&pkg).cloned().unwrap_or_else(|| pkg.clone()), pkg, reels: 0, active_ms: ms, sessions: 0 }),
            }
        }
        rows.retain(|r| r.reels > 0 || r.active_ms > 0);
        rows.sort_by(|a, b| b.reels.cmp(&a.reels));
        let goal = db
            .goals()
            .unwrap_or_default()
            .into_iter()
            .find(|g| g.enabled && g.package.is_none() && g.metric == goals::METRIC_REELS);
        (rows, goal, prefs::disclosure(db), prefs::paused_until(db))
    });
    let total: i64 = rows.iter().map(|r| r.reels).sum();
    let minutes = rows.iter().map(|r| r.active_ms).sum::<i64>() / 60_000;
    let sessions: i64 = rows.iter().map(|r| r.sessions).sum();
    let goal_value = goal.as_ref().map(|g| g.value as i64);
    let sev = stats::severity(total, goal_value, goal.as_ref().map(|g| g.warn_at_pct).unwrap_or(80));
    let scale_max = goal_value.unwrap_or(*stats::NO_GOAL_THRESHOLDS.last().unwrap()) as f32;
    let service_on = status().a11y;

    let mut out: Vec<Node> = Vec::new();
    if disclosure == Disclosure::Declined {
        out.push(banner(Banner::Warning, t("banner_tracking_off"), Some((t("banner_review"), Box::new(|| navigate("/disclosure"))))));
    } else if !service_on {
        out.push(banner(Banner::Error, t("banner_service_off"), Some((t("banner_fix"), Box::new(|| navigate("/recovery"))))));
    } else if paused_until > now {
        let u = ui.clone();
        out.push(banner(
            Banner::Info,
            &tf("banner_paused", &[&super::fmt::clock(paused_until)]),
            Some((
                t("resume"),
                Box::new(move || {
                    with_db(|db| prefs::set_paused_until(db, 0));
                    u.refresh();
                }),
            )),
        ));
    }

    let caption = match goal_value {
        Some(v) => tf("of_goal", &[&v]),
        None => t("today_count_label").to_string(),
    };
    let word = severity_word(sev, goal.is_some());
    let mut ring = vec![
        meter(total, total as f32 / scale_max, sev, &caption, &format!("{total}. {caption}. {word}.")),
        div().class("center").child(severity_chip(sev, goal.is_some())).into(),
        p().class("small muted center").child(tf("today_minutes_sessions", &[&minutes, &sessions])).into(),
    ];
    if goal.is_none() {
        ring.push(
            div()
                .class("center")
                .child(button().class("link").on_click(|| transcendence::router::replace("/goals")).child(t("today_set_goal")))
                .into(),
        );
    }
    out.push(card(ring));

    if rows.is_empty() {
        out.push(empty("▶", t("today_empty_title"), t("today_empty_body")));
    } else {
        out.push(section_title(t("today_by_app")));
        for r in rows {
            let target = format!("/app/{}", r.pkg);
            out.push(
                div()
                    .class("card row tap")
                    .attr("role", "button")
                    .on_click(move || navigate(&target))
                    .child(
                        div()
                            .class("grow")
                            .child(div().class("bold").child(r.name.clone()))
                            .child(div().class("small muted").child(tf("today_app_row", &[&r.reels, &(r.active_ms / 60_000)]))),
                    )
                    .child(h2().child(r.reels.to_string()))
                    .into(),
            );
        }
    }
    let _ = platform;
    screen(out)
}

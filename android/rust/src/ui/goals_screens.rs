//! S11 goals: list with today's progress, last 7 days and streak; the editor.

use super::fmt::{clock_of_minute, short_date_key, weekday_narrow};
use super::widgets::*;
use super::{changed, installed, today_key, with_db, Ui};
use crate::logic::goals::{self, Goal, GoalLevel};
use crate::logic::{day, stats};
use crate::strings::{t, tf};
use std::collections::HashMap;
use transcendence::prelude::*;

fn unit(g: &Goal) -> &'static str {
    t(if g.is_minutes() { "unit_minutes" } else { "unit_videos" })
}

fn subtitle(g: &Goal) -> String {
    let mut parts: Vec<String> = vec![t(if g.action == goals::ACTION_BLOCK { "goal_blocks" } else { "goal_notifies" }).into()];
    if g.days_mask != 127 {
        parts.push((1..=7).filter(|d| g.days_mask & (1 << (d - 1)) != 0).map(weekday_narrow).collect::<Vec<_>>().join(" "));
    }
    if let (Some(f), Some(to)) = (g.active_from_min, g.active_to_min) {
        parts.push(format!("{}–{}", clock_of_minute(f), clock_of_minute(to)));
    }
    if let (Some(s), Some(f)) = (g.step_pct, g.floor_value) {
        parts.push(tf("goal_reduction_short", &[&s, &f]));
    }
    parts.join(" · ")
}

pub fn goals(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let today = today_key();
    let (list, names, totals) = with_db(|db| {
        let names: HashMap<String, String> = db.apps().unwrap_or_default().into_iter().map(|a| (a.package, a.display_name)).collect();
        (db.goals().unwrap_or_default(), names, db.usage_totals(&today))
    });
    let mut out = vec![muted(t("goals_intro"))];
    if list.is_empty() {
        out.push(empty("◎", t("goals_empty_title"), t("goals_empty_body")));
    }
    for g in list {
        let results = with_db(|db| db.day_results(g.id, 60).unwrap_or_default());
        let used = goals::used(&g, &totals);
        let level = goals::level(used, g.value as i64, g.warn_at_pct);
        let sev = stats::severity(used, Some(g.value as i64), g.warn_at_pct);
        let streak = goals::streak(&results, &today);
        let scope = g.package.as_ref().map(|p| names.get(p).cloned().unwrap_or_else(|| p.clone())).unwrap_or_else(|| t("all_apps").into());
        let id = g.id;
        let u = ui.clone();
        let edit = move || navigate(&format!("/goal/{id}"));
        let pct = (used as f64 / g.value.max(1) as f64 * 100.0).clamp(0.0, 100.0);
        let progress = if level == GoalLevel::Reached {
            tf("goal_today_over", &[&used, &g.value, &unit(&g)])
        } else {
            tf("goal_today_progress", &[&used, &g.value, &unit(&g)])
        };
        let today_date = day::parse(&today).unwrap();
        let by_day: HashMap<String, bool> = results.iter().cloned().collect();
        let dots: Vec<Node> = (1..=7)
            .rev()
            .map(|n| {
                let d = (today_date - chrono::Duration::days(n)).format("%Y-%m-%d").to_string();
                let met = by_day.get(&d).copied();
                let word = t(match met {
                    Some(true) => "goal_day_met",
                    Some(false) => "goal_day_missed",
                    None => "goal_day_none",
                });
                span()
                    .class("dot")
                    .class_if("met", met == Some(true))
                    .class_if("missed", met == Some(false))
                    .attr("role", "img")
                    .attr("aria-label", format!("{}: {word}", short_date_key(&d)))
                    .into()
            })
            .collect();
        out.push(card(vec![
            div()
                .class("row")
                .child(
                    div()
                        .class("grow")
                        .attr("role", "button")
                        .style("cursor: pointer")
                        .on_click(edit)
                        .child(div().class("bold").child(format!("{scope} · {} {}", g.value, unit(&g))))
                        .child(div().class("small muted").child(subtitle(&g))),
                )
                .child(
                    input()
                        .attr("type", "checkbox")
                        .attr("role", "switch")
                        .class("switch")
                        .attr("aria-label", scope.clone())
                        .attr_value("checked", g.enabled)
                        .on_toggle(move |on| {
                            with_db(|db| {
                                let _ = db.set_goal_enabled(id, on, day::now_ms());
                            });
                            changed(false);
                            u.refresh();
                        }),
                )
                .into(),
            div().class("bar-track").child(div().class(format!("bar-fill {}", sev_class(sev))).style(format!("width: {pct:.0}%"))).into(),
            p().class("small").child(progress).into(),
            div().class("dots").children(dots).child(span().class("small muted").style("margin-left: 8px").child(tf("goal_streak", &[&streak]))).into(),
        ]));
    }
    {
        let d = ui.draft.clone();
        out.push(wide(t("goal_add"), Btn::Primary, move || {
            d.set(None);
            navigate("/goal/0");
        }));
    }
    screen(out)
}

/// The editor works on a draft held in `ui.draft` until Save.
pub fn editor(ui: &Ui, id: i64) -> Node {
    let draft = match ui.draft.get() {
        Some(g) if g.id == id => g,
        _ => {
            let g = if id == 0 { None } else { with_db(|db| db.goal(id)) };
            let g = g.unwrap_or_else(|| Goal::new(day::now_ms()));
            ui.draft.set(Some(g.clone()));
            g
        }
    };
    let g = draft;
    let minutes = g.is_minutes();
    let unit = unit(&g);
    let apps = with_db(|db| db.apps().unwrap_or_default());
    // Apply a change to the draft.
    let set = {
        let d = ui.draft.clone();
        move |f: &dyn Fn(&mut Goal)| {
            d.update(|o| {
                if let Some(g) = o.as_mut() {
                    f(g)
                }
            })
        }
    };
    let mut out = vec![top_bar(t(if id == 0 { "goal_new" } else { "goal_edit" }))];

    out.push(section_title(t("goal_scope")));
    let mut scopes: Vec<(Option<String>, String)> = vec![(None, t("all_apps").into())];
    for a in apps.iter().filter(|a| a.enabled && (installed(&a.package) || g.package.as_deref() == Some(a.package.as_str()))) {
        scopes.push((Some(a.package.clone()), a.display_name.clone()));
    }
    {
        let s = set.clone();
        out.push(card(vec![radio_group(scopes, &g.package, move |p: Option<String>| s(&|g| g.package = p.clone()))]));
    }

    out.push(section_title(t("goal_metric")));
    {
        let s = set.clone();
        out.push(segmented(&[t("unit_videos"), t("unit_minutes")], minutes as usize, move |i| {
            s(&|g| {
                let m = if i == 1 { goals::METRIC_MINUTES } else { goals::METRIC_REELS };
                if g.metric != m {
                    g.metric = m.into();
                    g.value = if i == 1 { 30 } else { 100 };
                    if g.floor_value.is_some() {
                        g.floor_value = Some(if i == 1 { 10 } else { 30 });
                    }
                }
            })
        }));
    }
    {
        let (s1, s2) = (set.clone(), set.clone());
        out.push(card(vec![
            stepper_row(
                t("goal_target"),
                g.value,
                &format!("{} {unit}", g.value),
                if minutes { 5 } else { 10 },
                if minutes { 600 } else { 2000 },
                if minutes { 5 } else { 10 },
                move |v| {
                    s1(&|g| {
                        g.value = v;
                        g.floor_value = g.floor_value.map(|f| f.min(v));
                    })
                },
            ),
            slider_row(t("goal_warn_at"), g.warn_at_pct, &format!("{}%", g.warn_at_pct), 50, 95, 5, move |v| s2(&|g| g.warn_at_pct = v)),
        ]));
    }

    out.push(section_title(t("goal_when_reached")));
    {
        let s = set.clone();
        out.push(segmented(&[t("goal_action_notify"), t("goal_action_block")], (g.action == goals::ACTION_BLOCK) as usize, move |i| {
            s(&|g| g.action = if i == 1 { goals::ACTION_BLOCK } else { goals::ACTION_NOTIFY }.into())
        }));
    }
    if g.action == goals::ACTION_BLOCK {
        let s = set.clone();
        out.push(card(vec![stepper_row(t("goal_snoozes"), g.snoozes_per_day, &g.snoozes_per_day.to_string(), 0, 5, 1, move |v| {
            s(&|g| g.snoozes_per_day = v)
        })]));
    }

    out.push(section_title(t("goal_days")));
    let days: Vec<Node> = (1..=7)
        .map(|d| {
            let on = g.days_mask & (1 << (d - 1)) != 0;
            let s = set.clone();
            button()
                .class_if("on", on)
                .attr("aria-pressed", on.to_string())
                .attr("aria-label", super::fmt::weekday_full(d))
                .on_click(move || {
                    s(&|g| {
                        let m = g.days_mask ^ (1 << (d - 1));
                        if m != 0 {
                            g.days_mask = m;
                        }
                    })
                })
                .child(weekday_narrow(d))
                .into()
        })
        .collect();
    out.push(div().class("days").children(days).into());

    {
        let window_on = g.active_from_min.is_some() && g.active_to_min.is_some();
        let s = set.clone();
        let mut rows = vec![switch_row(t("goal_window"), Some(t("goal_window_hint")), window_on, true, move |on| {
            s(&|g| {
                if on {
                    g.active_from_min = Some(22 * 60);
                    g.active_to_min = Some(6 * 60);
                } else {
                    g.active_from_min = None;
                    g.active_to_min = None;
                }
            })
        })];
        if let (Some(f), Some(to)) = (g.active_from_min, g.active_to_min) {
            let (s1, s2) = (set.clone(), set.clone());
            rows.push(stepper_row(t("goal_from"), f / 60, &clock_of_minute(f), 0, 23, 1, move |h| s1(&|g| g.active_from_min = Some(h * 60))));
            rows.push(stepper_row(t("goal_to"), to / 60, &clock_of_minute(to), 0, 23, 1, move |h| s2(&|g| g.active_to_min = Some(h * 60))));
        }
        out.push(card(rows));
    }
    {
        let s = set.clone();
        let mut rows = vec![switch_row(t("goal_reduce"), Some(t("goal_reduce_hint")), g.step_pct.is_some(), true, move |on| {
            s(&|g| {
                if on {
                    g.step_pct = Some(10);
                    g.floor_value = Some((g.value / 3).max(if g.is_minutes() { 5 } else { 10 }));
                } else {
                    g.step_pct = None;
                    g.floor_value = None;
                    g.next_step_day = None;
                }
            })
        })];
        if let (Some(step), Some(floor)) = (g.step_pct, g.floor_value) {
            let (s1, s2) = (set.clone(), set.clone());
            rows.push(stepper_row(t("goal_reduce_step"), step, &format!("{step}%"), 5, 30, 5, move |v| s1(&|g| g.step_pct = Some(v))));
            let st = if minutes { 5 } else { 10 };
            rows.push(stepper_row(t("goal_reduce_floor"), floor, &format!("{floor} {unit}"), st, g.value, st, move |v| s2(&|g| g.floor_value = Some(v))));
        }
        out.push(card(rows));
    }
    {
        let d = ui.draft.clone();
        out.push(wide(t("save"), Btn::Primary, move || {
            let Some(mut g) = d.get() else { return };
            let now = day::now_ms();
            g.updated_at = now;
            g.next_step_day = if g.step_pct.is_some() {
                g.next_step_day.clone().or_else(|| day::parse(&today_key()).map(|d| (d + chrono::Duration::days(7)).format("%Y-%m-%d").to_string()))
            } else {
                None
            };
            with_db(|db| {
                let _ = db.save_goal(&g);
            });
            changed(false);
            d.set(None);
            transcendence::router::back();
        }));
    }
    if id != 0 {
        let c = ui.confirm.clone();
        out.push(wide(t("goal_delete"), Btn::Danger, move || c.set(Some("goal".into()))));
    }
    if ui.confirm.get().as_deref() == Some("goal") {
        let (c1, c2, d) = (ui.confirm.clone(), ui.confirm.clone(), ui.draft.clone());
        out.push(modal(
            t("goal_delete"),
            t("goal_delete_body"),
            t("delete"),
            true,
            move || {
                with_db(|db| {
                    let _ = db.delete_goal(id);
                });
                changed(false);
                c1.set(None);
                d.set(None);
                transcendence::router::back();
            },
            move || c2.set(None),
        ));
    }
    screen(out)
}

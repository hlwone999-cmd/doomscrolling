//! S14 settings hub and its sub-screens, S15 privacy, diagnostics, breathing break, licences.

use super::fmt::{clock, clock_of_minute, clock_sec, short_date, weekday_full};
use super::widgets::*;
use super::{changed, installed, platform, today_key, version_code, with_db, Ui};
use crate::diag;
use crate::logic::csv::{self, SessionExport};
use crate::logic::rules::Rules;
use crate::logic::stats::{self, OverlayMode, Severity, RETENTION_CHOICES};
use crate::logic::day;
use crate::prefs;
use crate::strings::{t, tf};
use serde_json::json;
use transcendence::prelude::*;

pub fn settings(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let (theme, reset) = with_db(|db| (db.get(prefs::THEME).unwrap_or_else(|| "SYSTEM".into()), prefs::reset_hour(db)));
    let u = ui.clone();
    let u2 = ui.clone();
    screen(vec![
        section_title(t("settings_theme")),
        card(vec![radio_group(
            vec![("SYSTEM".to_string(), t("theme_system").to_string()), ("LIGHT".into(), t("theme_light").into()), ("DARK".into(), t("theme_dark").into())],
            &theme,
            move |v: String| {
                with_db(|db| {
                    let _ = db.set(prefs::THEME, &v);
                });
                u.refresh();
            },
        )]),
        section_title(t("settings_counting")),
        list_card(vec![
            link_row(t("settings_counter"), Some(t("settings_counter_sub")), || navigate("/counter")),
            link_row(t("settings_apps"), Some(t("settings_apps_sub")), || navigate("/apps")),
            stepper_row(t("settings_reset_hour"), reset, &clock_of_minute(reset * 60), 0, 6, 1, move |h| {
                with_db(|db| {
                    let _ = db.set(prefs::RESET_HOUR, &h.to_string());
                });
                changed(true);
                u2.refresh();
            }),
        ]),
        section_title(t("settings_notifications")),
        list_card(vec![link_row(t("settings_reminders"), Some(t("settings_reminders_sub")), || navigate("/reminders"))]),
        section_title(t("settings_privacy_section")),
        list_card(vec![
            link_row(t("settings_privacy"), Some(t("settings_privacy_sub")), || navigate("/privacy")),
            link_row(t("settings_disclosure"), None, || navigate("/disclosure")),
        ]),
        section_title(t("settings_help")),
        list_card(vec![
            link_row(t("settings_permissions"), None, || navigate("/permissions")),
            link_row(t("recovery_title"), None, || navigate("/recovery")),
            link_row(t("diag_title"), Some(t("diag_sub")), || navigate("/diagnostics")),
            link_row(t("settings_licenses"), None, || navigate("/licenses")),
        ]),
        div()
            .class("center stack")
            .style("padding: 16px 0; gap: 0")
            .child(h2().child(t("app_name")))
            .child(p().class("small muted").child(t("about_tagline")))
            .child(p().class("small muted").child(format!("v{}", env!("CARGO_PKG_VERSION"))))
            .into(),
    ])
}

pub fn counter(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let s = with_db(prefs::overlay);
    let save = {
        let u = ui.clone();
        move |n: prefs::OverlaySettings| {
            with_db(|db| prefs::set_overlay(db, &n));
            u.refresh();
        }
    };
    let (s1, s2, s3, s4) = (s.clone(), s.clone(), s.clone(), s.clone());
    let (f1, f2, f3, f4) = (save.clone(), save.clone(), save.clone(), save.clone());
    let u = ui.clone();
    screen(vec![
        top_bar(t("settings_counter")),
        div()
            .class("preview-box")
            .child(pill_preview(128, Severity::Mid.overlay_argb(), if s.show_timer { Some("4:07") } else { None }, stats::overlay_scale(s.size)))
            .into(),
        section_title(t("counter_show")),
        card(vec![radio_group(
            vec![
                (OverlayMode::Auto, t("counter_auto").to_string()),
                (OverlayMode::Always, t("counter_always").to_string()),
                (OverlayMode::Off, t("counter_off").to_string()),
            ],
            &s.mode,
            move |m| f1(prefs::OverlaySettings { mode: m, ..s1.clone() }),
        )]),
        section_title(t("counter_size")),
        segmented(&[t("size_s"), t("size_m"), t("size_l")], s.size as usize, move |i| f2(prefs::OverlaySettings { size: i as i32, ..s2.clone() })),
        card(vec![
            slider_row(t("counter_opacity"), s.opacity_pct, &format!("{}%", s.opacity_pct), 60, 100, 5, move |v| {
                f3(prefs::OverlaySettings { opacity_pct: v, ..s3.clone() })
            }),
            switch_row(t("counter_timer"), Some(t("counter_timer_sub")), s.show_timer, true, move |on| {
                f4(prefs::OverlaySettings { show_timer: on, ..s4.clone() })
            }),
        ]),
        wide(t("counter_reset_position"), Btn::Secondary, move || {
            with_db(|db| prefs::set_overlay_position(db, None));
            u.refresh();
        }),
    ])
}

pub fn reminders(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let r = with_db(prefs::reminders);
    let allowed = super::status().notif;
    let save = {
        let u = ui.clone();
        move |n: prefs::Reminders| {
            with_db(|db| prefs::set_reminders(db, &n));
            changed(true);
            u.refresh();
        }
    };
    let mut out = vec![top_bar(t("settings_reminders"))];
    if !allowed {
        out.push(banner(Banner::Warning, t("reminders_blocked"), Some((t("perm_turn_on"), Box::new(|| {
            platform("request_notif", "");
        })))));
    }
    let (r1, r2, r3, r4, r5, r6, r7) = (r.clone(), r.clone(), r.clone(), r.clone(), r.clone(), r.clone(), r.clone());
    let (f1, f2, f3, f4, f5, f6, f7) = (save.clone(), save.clone(), save.clone(), save.clone(), save.clone(), save.clone(), save.clone());
    let mut daily = vec![switch_row(t("rem_daily"), Some(t("rem_daily_sub")), r.daily_summary, true, move |on| {
        f1(prefs::Reminders { daily_summary: on, ..r1.clone() })
    })];
    if r.daily_summary {
        daily.push(stepper_row(t("rem_time"), r.daily_summary_minute / 60, &clock_of_minute(r.daily_summary_minute), 0, 23, 1, move |h| {
            f2(prefs::Reminders { daily_summary_minute: h * 60, ..r2.clone() })
        }));
    }
    out.push(card(daily));
    let mut weekly = vec![switch_row(t("rem_weekly"), Some(t("rem_weekly_sub")), r.weekly_report, true, move |on| {
        f3(prefs::Reminders { weekly_report: on, ..r3.clone() })
    })];
    if r.weekly_report {
        weekly.push(stepper_row(t("rem_day"), r.weekly_report_day, weekday_full(r.weekly_report_day), 1, 7, 1, move |d| {
            f4(prefs::Reminders { weekly_report_day: d, ..r4.clone() })
        }));
    }
    out.push(card(weekly));
    let off = t("off");
    out.push(card(vec![
        div().class("bold").child(t("rem_nudge_title")).into(),
        muted(t("rem_nudge_sub")),
        stepper_row(
            t("rem_nudge_minutes"),
            r.nudge_minutes,
            &if r.nudge_minutes == 0 { off.to_string() } else { tf("minutes_short", &[&r.nudge_minutes]) },
            0,
            120,
            5,
            move |v| f5(prefs::Reminders { nudge_minutes: v, ..r5.clone() }),
        ),
        stepper_row(
            t("rem_nudge_videos"),
            r.nudge_videos,
            &if r.nudge_videos == 0 { off.to_string() } else { r.nudge_videos.to_string() },
            0,
            500,
            25,
            move |v| f6(prefs::Reminders { nudge_videos: v, ..r6.clone() }),
        ),
    ]));
    out.push(card(vec![switch_row(t("rem_goals"), Some(t("rem_goals_sub")), r.goal_notices, true, move |on| {
        f7(prefs::Reminders { goal_notices: on, ..r7.clone() })
    })]));
    out.push(muted(t("rem_inexact")));
    screen(out)
}

fn surface_name(kind: &str) -> &'static str {
    t(match kind {
        "reels" => "surface_reels",
        "shorts" => "surface_shorts",
        "fb_reels" => "surface_fb_reels",
        "spotlight" => "surface_spotlight",
        _ => "surface_tiktok",
    })
}

pub fn apps(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let apps = with_db(|db| db.apps().unwrap_or_default());
    let rules = Rules::bundled();
    let rows: Vec<Node> = apps
        .into_iter()
        .map(|a| {
            let inst = installed(&a.package);
            let verified = rules.for_package(&a.package).is_some_and(|r| r.is_verified(version_code(&a.package)));
            let sub = format!(
                "{} · {}",
                surface_name(&a.surface_kind),
                if !inst { t("apps_not_installed") } else if verified { t("apps_verified") } else { t("apps_unverified") }
            );
            let pkg = a.package.clone();
            let u = ui.clone();
            switch_row(&a.display_name, Some(&sub), a.enabled, inst || a.enabled, move |on| {
                with_db(|db| {
                    let _ = db.set_app_enabled(&pkg, on, day::now_ms());
                });
                changed(false);
                u.refresh();
            })
        })
        .collect();
    screen(vec![top_bar(t("settings_apps")), muted(t("apps_intro")), list_card(rows)])
}

/// Export / import results come back from Android a moment later.
pub fn on_file_result(ui: &Ui, raw: &str) {
    #[derive(serde::Deserialize)]
    struct R {
        kind: String,
        #[serde(default)]
        text: String,
    }
    let Ok(r) = serde_json::from_str::<R>(raw) else { return };
    let msg = match r.kind.as_str() {
        "export_ok" => t("export_done").to_string(),
        "export_failed" => t("export_failed").to_string(),
        "import" => {
            let parsed = csv::parse_daily(&r.text);
            if parsed.rows.is_empty() && parsed.skipped > 0 {
                t("import_failed").to_string()
            } else {
                let added = with_db(|db| db.import_daily(&parsed.rows, day::now_ms()).unwrap_or(0));
                platform("widget", "");
                tf("import_done", &[&added, &parsed.skipped])
            }
        }
        "import_failed" => t("import_failed").to_string(),
        _ => return,
    };
    ui.message.set(Some(msg));
    ui.refresh();
}

fn export_text() -> String {
    with_db(|db| {
        let daily = db.stats_all().unwrap_or_default();
        let sessions: Vec<SessionExport> = db
            .all_closed_sessions()
            .unwrap_or_default()
            .into_iter()
            .map(|s| SessionExport {
                day_key: s.day_key,
                package: s.package,
                reel_count: s.reel_count,
                active_ms: s.active_ms,
                started_at: s.started_at,
                ended_at: s.ended_at,
                ended_reason: s.ended_reason,
            })
            .collect();
        csv::export(&daily, &sessions)
    })
}

pub fn privacy(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let now = day::now_ms();
    let (paused_until, retention, reset) = with_db(|db| (prefs::paused_until(db), prefs::retention_days(db), prefs::reset_hour(db)));
    let paused = paused_until > now;
    let mut out = vec![top_bar(t("settings_privacy")), card(vec![p().class("small").child(t("privacy_statement")).into()])];
    if let Some(m) = ui.message.get() {
        out.push(p().class("small bold").attr("aria-live", "polite").child(m).into());
    }
    out.push(section_title(t("privacy_pause")));
    {
        let (u1, u2, u3) = (ui.clone(), ui.clone(), ui.clone());
        let mut c = vec![
            para(&if paused { tf("banner_paused", &[&clock(paused_until)]) } else { t("privacy_counting_on").to_string() }),
            div()
                .class("btns")
                .child(btn(t("pause_1h"), Btn::Secondary, move || {
                    with_db(|db| prefs::set_paused_until(db, day::now_ms() + 3_600_000));
                    u1.refresh();
                }))
                .child(btn(t("pause_tomorrow"), Btn::Secondary, move || {
                    let tomorrow = day::parse(&today_key()).unwrap().succ_opt().unwrap();
                    with_db(|db| prefs::set_paused_until(db, day::start_of(tomorrow, reset)));
                    u2.refresh();
                }))
                .into(),
        ];
        if paused {
            c.push(btn(t("resume"), Btn::Primary, move || {
                with_db(|db| prefs::set_paused_until(db, 0));
                u3.refresh();
            }));
        }
        out.push(card(c));
    }
    out.push(section_title(t("privacy_retention")));
    {
        let u = ui.clone();
        out.push(card(vec![
            muted(t("privacy_retention_sub")),
            radio_group(RETENTION_CHOICES.iter().map(|d| (*d, tf("days_n", &[d]))).collect(), &retention, move |d| {
                with_db(|db| {
                    let _ = db.set(prefs::RETENTION, &d.to_string());
                });
                u.refresh();
            }),
        ]));
    }
    out.push(section_title(t("privacy_your_data")));
    out.push(card(vec![
        muted(t("export_sub")),
        wide(t("export_csv"), Btn::Secondary, || {
            let name = format!("tidemark-{}.csv", today_key());
            platform("export", &json!({"name": name, "text": export_text()}).to_string());
        }),
        wide(t("import_csv"), Btn::Secondary, || {
            platform("import", "");
        }),
    ]));
    out.push(section_title(t("privacy_delete")));
    {
        let mk = |what: &'static str| {
            let c = ui.confirm.clone();
            move || c.set(Some(what.into()))
        };
        out.push(card(vec![
            wide(t("delete_today"), Btn::Secondary, mk("today")),
            wide(t("delete_week"), Btn::Secondary, mk("week")),
            wide(t("delete_old"), Btn::Secondary, mk("old")),
            wide(t("delete_all"), Btn::Danger, mk("all")),
        ]));
    }
    out.push(list_card(vec![link_row(t("settings_disclosure"), None, || navigate("/disclosure"))]));

    if let Some(what) = ui.confirm.get().filter(|w| w != "goal") {
        let today = day::parse(&today_key()).unwrap();
        let (from, to) = match what.as_str() {
            "today" => (today, today),
            "week" => (today - chrono::Duration::days(6), today),
            "old" => (chrono::NaiveDate::from_ymd_opt(2000, 1, 1).unwrap(), today - chrono::Duration::days(31)),
            _ => (today, today),
        };
        let all = what == "all";
        let (title, body) = if all {
            (t("delete_all"), t("delete_all_body").to_string())
        } else {
            (t("delete_period_title"), tf("delete_period_body", &[&short_date(from), &short_date(to)]))
        };
        let (c1, c2, u) = (ui.confirm.clone(), ui.confirm.clone(), ui.clone());
        out.push(modal(
            title,
            &body,
            t("delete"),
            true,
            move || {
                c1.set(None);
                let now = day::now_ms();
                let msg = with_db(|db| {
                    if all {
                        let _ = db.delete_all(now);
                        diag::clear_log();
                        t("deleted_all")
                    } else {
                        let _ = db.delete_days(&from.format("%Y-%m-%d").to_string(), &to.format("%Y-%m-%d").to_string(), now);
                        t("deleted_period")
                    }
                });
                changed(true);
                platform("widget", "");
                u.message.set(Some(msg.to_string()));
                u.refresh();
            },
            move || c2.set(None),
        ));
    }
    screen(out)
}

fn diag_line(label: &str, value: String, warn: bool) -> Node {
    div()
        .child(div().class("label muted").child(label.to_string()))
        .child(div().class("mono").style(if warn { "color: var(--warning)" } else { "" }).child(value))
        .into()
}

pub fn diagnostics(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let _ = ui.log_rev.get();
    let live = diag::read_state();
    let lines = diag::read_log();
    let real_total = with_db(|db| db.count_all_reels());
    let none = || t("diag_none").to_string();
    let opt = |v: &Option<String>| v.clone().unwrap_or_else(none);
    let at = |ms: i64| if ms > 0 { clock_sec(ms) } else { none() };
    let mut live_rows = vec![
        diag_line(
            t("diag_connected"),
            if live.connected { tf("diag_yes_since", &[&clock(live.connected_at)]) } else { t("diag_no").into() },
            !live.connected,
        ),
        diag_line(t("diag_foreground"), opt(&live.foreground_package), false),
        diag_line(t("diag_last_event"), live.last_event.as_ref().map(|e| format!("{e} · {}", clock(live.last_event_at))).unwrap_or_else(none), false),
        diag_line(t("diag_surface"), opt(&live.surface), live.surface.as_deref().is_some_and(|s| s.starts_with("none"))),
        diag_line(t("diag_last_reason"), live.last_reason.as_ref().map(|r| format!("{r} · {}", clock(live.last_reason_at))).unwrap_or_else(none), false),
        diag_line(t("diag_scroll_events"), live.scroll_events.to_string(), false),
        diag_line(t("diag_page_changes"), live.page_changes.to_string(), false),
        diag_line(
            t("diag_positions"),
            format!("{} → {}", live.previous_position.map(|p| p.to_string()).unwrap_or_else(|| "–".into()), live.position),
            false,
        ),
        diag_line(t("diag_page_decision"), opt(&live.page_decision), false),
        diag_line(t("diag_feed_context"), opt(&live.feed_context), false),
        diag_line(
            t("diag_t_scroll"),
            if live.last_scroll_at > 0 { format!("{} · {}", clock_sec(live.last_scroll_at), live.last_scroll_kind.clone().unwrap_or_default()) } else { none() },
            false,
        ),
        diag_line(t("diag_scroll_source"), opt(&live.scroll_source), false),
        diag_line(t("diag_scroll_verdict"), opt(&live.scroll_verdict), false),
        diag_line(t("diag_scroll_counts"), format!("{} / {} / {}", live.scroll_accepted, live.scroll_ignored, live.tail_events), false),
        diag_line(t("diag_pager_node"), live.pager_node.as_ref().map(|p| format!("{p} · {}×", live.pager_replaced)).unwrap_or_else(none), false),
        diag_line(t("diag_snapshot"), live.last_snapshot.as_ref().map(|s| format!("{} · {s}", clock_sec(live.last_snapshot_at))).unwrap_or_else(none), false),
        diag_line(t("diag_motion"), if live.motion_at > 0 { clock_sec(live.motion_at) } else { t("diag_no").into() }, false),
        diag_line(t("diag_pending"), if live.pending_since > 0 { clock_sec(live.pending_since) } else { t("diag_no").into() }, false),
        diag_line(t("diag_tracker"), format!("{} / {}", live.late_confirmations, live.rejected_changes), live.rejected_changes > 0),
        diag_line(t("diag_t_page"), at(live.last_page_change_at), false),
        diag_line(t("diag_t_count"), at(live.last_count_at), false),
        diag_line(
            t("diag_t_write"),
            if live.last_write_at > 0 { format!("{} · {} ms", clock_sec(live.last_write_at), live.last_write_ms) } else { none() },
            false,
        ),
        diag_line(t("diag_counted_since"), live.counted_since_connect.to_string(), false),
        diag_line(t("diag_write_accepted"), live.writes_accepted.to_string(), false),
        diag_line(t("diag_write_success"), live.writes_written.to_string(), false),
        diag_line(t("diag_write_duplicates"), live.writes_duplicates.to_string(), false),
        diag_line(t("diag_write_failures"), live.writes_failures.to_string(), live.writes_failures > 0),
    ];
    if let Some(e) = &live.last_write_error {
        live_rows.push(diag_line(t("diag_write_last_error"), e.clone(), true));
    }
    live_rows.push(diag_line(t("diag_total_real"), real_total.to_string(), false));
    live_rows.push(muted(t("diag_live_note")));

    let rules = Rules::bundled();
    let mut detection = vec![muted(&tf("diag_rules_version", &[&rules.version]))];
    for r in &rules.apps {
        let v = version_code(&r.package_name);
        let st = match v {
            None => t("apps_not_installed").to_string(),
            Some(v) if r.is_verified(Some(v)) => tf("diag_verified", &[&v]),
            Some(v) => tf("diag_unverified", &[&v]),
        };
        let warn = v.is_some() && !r.is_verified(v);
        detection.push(p().class("small").style(if warn { "color: var(--warning)" } else { "" }).child(format!("{} ({}): {st}", r.name, r.package_name)).into());
    }
    let shown: Vec<Node> = lines.iter().rev().take(100).map(|l| div().class("mono").child(l.clone()).into()).collect();
    let mut log = vec![muted(t("diag_log_sub"))];
    if shown.is_empty() {
        log.push(muted(t("diag_log_empty")));
    }
    log.extend(shown);
    let share_text = lines.join("\n");
    let has = !lines.is_empty();
    let r = ui.log_rev.clone();
    screen(vec![
        top_bar(t("diag_title")),
        section_title(t("diag_live")),
        card(live_rows),
        section_title(t("diag_detection")),
        card(detection),
        section_title(t("diag_log")),
        card(log),
        div()
            .class("btns")
            .child(button_el(t("diag_share"), Btn::Secondary, false, move || {
                platform("share", &share_text);
            }).attr_value("disabled", !has))
            .child(btn(t("diag_clear"), Btn::Ghost, move || {
                diag::clear_log();
                r.update(|v| *v += 1);
            }))
            .into(),
    ])
}

pub fn breathe(ui: &Ui) -> Node {
    let left = ui.breathe_left.get();
    let inhale = (left / 4) % 2 == 1;
    let word = t(if left == 0 { "breathe_done" } else if inhale { "breathe_in" } else { "breathe_out" });
    div()
        .class("screen center")
        .child(div().class("breathe").attr("aria-hidden", "true"))
        .child(h1().attr("aria-live", "polite").child(word))
        .child(p().class("small muted").child(tf("breathe_left", &[&left])))
        .child(div().child(btn(t("done"), if left == 0 { Btn::Primary } else { Btn::Secondary }, || transcendence::router::replace("/today"))))
        .into()
}

pub const NOTICE: &str = "\
Transcendence framework: MIT or Apache-2.0
wry, tao (Tauri Programme): MIT or Apache-2.0
rusqlite: MIT. SQLite: public domain
serde, serde_json, chrono, jni: MIT or Apache-2.0
cssparser, selectors (Servo, used by wry on Android): MPL-2.0, source at crates.io
AndroidX (AppCompat, WebKit, Lifecycle, WorkManager): Apache-2.0";

pub fn licenses() -> Node {
    screen(vec![
        top_bar(t("settings_licenses")),
        para(t("licenses_intro")),
        card(vec![pre().class("mono license").child(NOTICE).into()]),
    ])
}

use super::*;
use crate::db::NewSession;
use transcendence::testing::TestApp;

fn fake_platform() {
    set_platform(|op, arg| match op {
        "status" => r#"{"a11y":true,"notif":false,"battery":false,"manufacturer":"xiaomi"}"#.into(),
        "installed" => (arg == "com.instagram.android").then(|| "1".to_string()).unwrap_or_default(),
        "version" => "400000000".into(),
        _ => String::new(),
    });
}

fn app_with_data() -> TestApp {
    crate::strings::set_locale("en");
    let db = Db::open_in_memory().unwrap();
    let now = day::now_ms();
    let today = day::day_key(now, 4);
    let id = db
        .insert_session(&NewSession {
            package: "com.instagram.android",
            surface: "reels",
            day_key: &today,
            tz_offset_min: 0,
            at: now - 60_000,
            rules_version: 3,
            version_code: None,
        })
        .unwrap();
    for i in 0..3 {
        db.insert_reel(id, now - 50_000 + i * 1000, &format!("p:{i}"), Some(1000)).unwrap();
    }
    db.close_session(id, now - 1000, "left_surface", 59_000, now).unwrap();
    set_db(db);
    fake_platform();
    TestApp::new(setup)
}

#[test]
fn onboarding_then_every_screen_renders() {
    let app = app_with_data();
    // First run: the disclosure.
    assert!(app.html().contains(t("disclosure_title")), "{}", app.html());
    app.click("button.btn.wide").unwrap(); // Agree
    assert!(app.html().contains(t("perm_title")));
    assert!(app.html().contains("Xiaomi"), "OEM steps shown");
    app.click("button.btn.wide").unwrap(); // Continue
    app.navigate("/today");
    app.settle();
    let html = app.html();
    assert!(html.contains("class=\"nav\""), "tabs shown: {html}");
    assert!(html.contains("Instagram"), "{html}");
    assert!(app.text(".display").as_deref() == Some("3"), "today total: {html}");

    for route in [
        "/stats", "/app/com.instagram.android", "/history", "/goals", "/goal/0", "/settings", "/counter", "/reminders", "/apps",
        "/privacy", "/recovery", "/diagnostics", "/permissions", "/disclosure", "/breathe", "/licenses",
    ] {
        app.navigate(route);
        app.settle();
        let html = app.html();
        assert!(html.len() > 200, "{route} rendered: {html}");
        assert!(!html.contains("tidak ditemukan"), "{route}");
    }
}

#[test]
fn create_goal_and_see_it_listed() {
    let app = app_with_data();
    with_db(|db| {
        prefs::set_disclosure(db, Disclosure::Accepted, 0);
        db.set(prefs::PERMISSIONS_SEEN, "true").unwrap();
    });
    app.navigate("/goals");
    app.settle();
    app.click("button.btn.wide").unwrap(); // Add a goal
    app.settle();
    assert!(app.route().starts_with("/goal/0"), "{}", app.route());
    // Target 100 -> 90.
    app.click(".stepper button").unwrap();
    app.settle();
    let save = app.texts("button.btn.wide").iter().position(|s| s == t("save")).unwrap();
    assert_eq!(save, 0);
    app.click("button.btn.wide").unwrap();
    app.settle();
    let goals = with_db(|db| db.goals().unwrap());
    assert_eq!(goals.len(), 1);
    assert_eq!(goals[0].value, 90);
    app.navigate("/goals");
    app.settle();
    assert!(app.html().contains("90"), "{}", app.html());
}

#[test]
fn stats_period_switch_and_list_view() {
    let app = app_with_data();
    with_db(|db| {
        prefs::set_disclosure(db, Disclosure::Accepted, 0);
        db.set(prefs::PERMISSIONS_SEEN, "true").unwrap();
    });
    app.navigate("/stats");
    app.settle();
    app.click(".seg button").unwrap(); // Day
    app.settle();
    assert!(app.html().contains(t("today")));
    app.click("button.btn.ghost").unwrap(); // list view
    app.settle();
    assert!(app.html().contains(":00"), "{}", app.html());
}

/// Writes static pages for a visual check (cargo test -- --ignored dump_pages).
#[test]
#[ignore]
fn dump_pages() {
    let app = app_with_data();
    with_db(|db| {
        prefs::set_disclosure(db, Disclosure::Accepted, 0);
        db.set(prefs::PERMISSIONS_SEEN, "true").unwrap();
    });
    let dir = std::env::var("PAGES_DIR").unwrap_or_else(|_| "/tmp/tidemark-pages".into());
    std::fs::create_dir_all(&dir).unwrap();
    for route in ["/today", "/stats", "/goals", "/goal/0", "/settings", "/privacy", "/diagnostics"] {
        app.navigate(route);
        app.settle();
        let body = app.html_of(".app").unwrap_or_else(|| app.html());
        let page = format!("<!doctype html><meta name=viewport content='width=device-width'><style>{}</style><body>{body}</body>", style::CSS);
        std::fs::write(format!("{dir}/{}.html", route.trim_start_matches('/').replace('/', "_")), page).unwrap();
    }
}

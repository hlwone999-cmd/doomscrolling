//! The app's screens, written with the Transcendence framework (`view!`,
//! `Signal`, `Router`). They run in the app's own process (":ui") and read
//! the same SQLite database as the counting service.
//!
//! Anything only Android can do (open system settings, ask for the
//! notification permission, pick a file, share text) goes through
//! [`platform`], a single text call into the app's Kotlin `Bridge`.

pub mod fmt;
pub mod style;
pub mod widgets;

mod goals_screens;
mod onboarding;
mod settings_screens;
mod stats_screens;
mod today;

use crate::db::Db;
use crate::logic::day;
use crate::logic::goals::Goal;
use crate::prefs::{self, Disclosure};
use crate::strings::t;
use serde::Deserialize;
use std::cell::RefCell;
use std::rc::Rc;
use transcendence::prelude::*;

type PlatformFn = Rc<dyn Fn(&str, &str) -> String>;

thread_local! {
    static PLATFORM: RefCell<PlatformFn> = RefCell::new(Rc::new(|_, _| String::new()));
    static DB: RefCell<Option<Db>> = const { RefCell::new(None) };
}

/// Install the Android bridge (or a test double).
pub fn set_platform(f: impl Fn(&str, &str) -> String + 'static) {
    PLATFORM.with(|p| *p.borrow_mut() = Rc::new(f));
}

/// One call into the platform. Unknown operations answer "".
pub fn platform(op: &str, arg: &str) -> String {
    let f = PLATFORM.with(|p| p.borrow().clone());
    f(op, arg)
}

pub fn set_db(db: Db) {
    DB.with(|d| *d.borrow_mut() = Some(db));
}

pub fn with_db<R>(f: impl FnOnce(&Db) -> R) -> R {
    DB.with(|d| {
        let d = d.borrow();
        f(d.as_ref().expect("database opened before the UI starts"))
    })
}

/// What Android reports about permissions and the phone.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Status {
    pub a11y: bool,
    pub notif: bool,
    pub battery: bool,
    pub manufacturer: String,
}

pub fn status() -> Status {
    serde_json::from_str(&platform("status", "")).unwrap_or_default()
}

pub fn installed(pkg: &str) -> bool {
    platform("installed", pkg) == "1"
}

pub fn version_code(pkg: &str) -> Option<i64> {
    platform("version", pkg).parse().ok()
}

pub fn today_key() -> String {
    with_db(|db| day::day_key(day::now_ms(), prefs::reset_hour(db)))
}

/// Something changed that the service or the jobs care about.
pub fn changed(replan: bool) {
    platform("changed", if replan { "replan" } else { "" });
}

/// All screen state lives here so the router's closures can share it.
#[derive(Clone)]
pub struct Ui {
    pub tick: Signal<u64>,
    pub period: Signal<usize>,
    pub offset: Signal<i32>,
    pub as_list: Signal<bool>,
    pub selected: Signal<Option<usize>>,
    pub detail_period: Signal<usize>,
    pub history_limit: Signal<i64>,
    pub draft: Signal<Option<Goal>>,
    pub confirm: Signal<Option<String>>,
    pub message: Signal<Option<String>>,
    pub breathe_left: Signal<i32>,
    pub log_rev: Signal<u64>,
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            tick: Signal::new(0),
            period: Signal::new(1),
            offset: Signal::new(0),
            as_list: Signal::new(false),
            selected: Signal::new(None),
            detail_period: Signal::new(0),
            history_limit: Signal::new(100),
            draft: Signal::new(None),
            confirm: Signal::new(None),
            message: Signal::new(None),
            breathe_left: Signal::new(30),
            log_rev: Signal::new(0),
        }
    }

    pub fn refresh(&self) {
        self.tick.update(|n| *n += 1);
    }
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

pub const TABS: [(&str, &str, &str); 4] = [
    ("/today", "nav_today", "◉"),
    ("/stats", "nav_stats", "▥"),
    ("/goals", "nav_goals", "◎"),
    ("/settings", "nav_settings", "⚙"),
];

/// Routes a notification, the counter card or the block screen may open.
pub const EXTERNAL: [&str; 5] = ["today", "stats", "goals", "recovery", "breathe"];

fn path_only(route: &str) -> String {
    route.split('?').next().unwrap_or("/").to_string()
}

fn is_tab(path: &str) -> bool {
    TABS.iter().any(|(p, _, _)| *p == path)
}

/// Android's back button: back through the screens, then to Today, then leave.
pub fn on_back() {
    let path = path_only(&transcendence::router::current());
    if path == "/today" || path == "/" {
        platform("finish", "");
    } else if is_tab(&path) {
        transcendence::router::replace("/today");
    } else {
        transcendence::router::back();
    }
}

pub fn open_route(ui: &Ui, route: &str) {
    if !EXTERNAL.contains(&route) {
        return;
    }
    if route == "breathe" {
        ui.breathe_left.set(30);
    }
    navigate(&format!("/{route}"));
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Poll {
    back: i32,
    route: Option<String>,
    result: Option<String>,
    resumed: bool,
}

/// Messages from Android, checked a few times a second: back presses, a route
/// from a notification, the result of a file pick, the app coming back to the front.
fn poll(ui: &Ui) {
    let s = platform("poll", "");
    if s.is_empty() {
        return;
    }
    let Ok(p) = serde_json::from_str::<Poll>(&s) else { return };
    for _ in 0..p.back {
        on_back();
    }
    if let Some(r) = p.route {
        open_route(ui, &r);
    }
    if let Some(r) = p.result {
        settings_screens::on_file_result(ui, &r);
    }
    if p.resumed {
        ui.refresh();
    }
}

fn nav_bar(current: &str) -> Node {
    let items: Vec<Node> = TABS
        .iter()
        .map(|(path, key, icon)| {
            let on = current == *path;
            let target = path.to_string();
            button()
                .class_if("on", on)
                .attr("aria-current", if on { "page" } else { "false" })
                .on_click(move || transcendence::router::replace(&target))
                .child(span().class("ic").attr("aria-hidden", "true").child(icon.to_string()))
                .child(t(key))
                .into()
        })
        .collect();
    nav().class("nav").children(items).into()
}

fn router(ui: &Ui) -> Router {
    let u = ui.clone();
    let r = Router::new().redirect("/", "/today");
    let r = {
        let u = u.clone();
        r.route("/today", move |_| today::today(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/stats", move |_| stats_screens::stats(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/app/:pkg", move |p| stats_screens::app_detail(&u, p.get("pkg")))
    };
    let r = {
        let u = u.clone();
        r.route("/history", move |_| stats_screens::history(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/goals", move |_| goals_screens::goals(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/goal/:id", move |p| goals_screens::editor(&u, p.get("id").parse().unwrap_or(0)))
    };
    let r = {
        let u = u.clone();
        r.route("/settings", move |_| settings_screens::settings(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/counter", move |_| settings_screens::counter(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/reminders", move |_| settings_screens::reminders(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/apps", move |_| settings_screens::apps(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/privacy", move |_| settings_screens::privacy(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/recovery", move |_| onboarding::recovery(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/diagnostics", move |_| settings_screens::diagnostics(&u))
    };
    let r = {
        let u = u.clone();
        r.route("/permissions", move |_| onboarding::permissions(&u, false))
    };
    let r = {
        let u = u.clone();
        r.route("/disclosure", move |_| onboarding::disclosure(&u, false))
    };
    let r = {
        let u = u.clone();
        r.route("/breathe", move |_| settings_screens::breathe(&u))
    };
    let r = r.route("/licenses", move |_| settings_screens::licenses());
    r.fallback(|| {
        transcendence::router::replace("/today");
        div().into()
    })
}

/// The whole app: onboarding first, then the tabs.
pub fn root(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let (disclosure, seen, theme) = with_db(|db| {
        (
            prefs::disclosure(db),
            db.get_bool(prefs::PERMISSIONS_SEEN, false),
            db.get(prefs::THEME).unwrap_or_else(|| "SYSTEM".into()),
        )
    });
    let dark = match theme.as_str() {
        "DARK" => true,
        "LIGHT" => false,
        _ => platform("dark", "") == "1",
    };
    let current = path_only(&transcendence::router::current());
    let content: Vec<Node> = match disclosure {
        Disclosure::Unset => vec![onboarding::disclosure(ui, true)],
        Disclosure::Accepted if !seen => vec![onboarding::permissions(ui, true)],
        _ => {
            let mut v = vec![router(ui).view()];
            if is_tab(&current) {
                v.push(nav_bar(&current));
            }
            v
        }
    };
    div().class("app").class_if("dark", dark).children(content).into()
}

/// Build the state, timers and render function (what `transcendence::launch` runs).
pub fn setup() -> impl FnMut() -> Node {
    let ui = Ui::new();
    {
        let u = ui.clone();
        interval(300, move || poll(&u));
    }
    {
        // Live numbers (today's count, goal progress, diagnostics) and the day rollover.
        let u = ui.clone();
        interval(2_000, move || u.refresh());
    }
    {
        let u = ui.clone();
        interval(1_000, move || {
            if path_only(&transcendence::router::current()) == "/breathe" && u.breathe_left.get() > 0 {
                u.breathe_left.update(|s| *s -= 1);
            }
        });
    }
    move || root(&ui)
}

/// Start the app (Android: from the activity's native thread).
pub fn launch(db_path: std::path::PathBuf) {
    let db = Db::open(&db_path).expect("open database");
    set_db(db);
    let config = Config::new(t("app_name")).app_id(crate::service::OWN_PACKAGE).size(420.0, 860.0).css(style::CSS);
    transcendence::launch(config, setup);
}

#[cfg(test)]
mod tests;

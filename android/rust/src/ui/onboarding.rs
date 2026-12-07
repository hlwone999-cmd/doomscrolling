//! S02 disclosure, S03 permissions, S16 recovery.

use super::widgets::*;
use super::{changed, platform, status, with_db, Ui};
use crate::logic::day;
use crate::logic::stats::{oem_family, OemFamily};
use crate::prefs::{self, Disclosure};
use crate::strings::{t, tf};
use transcendence::prelude::*;

fn bullet(mark: &str, color: &str, text: &str) -> Node {
    div()
        .class("row")
        .style("align-items: flex-start; min-height: 0; gap: 12px")
        .child(span().attr("aria-hidden", "true").style(format!("color: var({color}); font-weight: 700")).child(mark.to_string()))
        .child(span().class("small").child(text.to_string()))
        .into()
}

/// Play's prominent disclosure: its own screen, an affirmative button, "Not now" equally visible.
pub fn disclosure(ui: &Ui, onboarding: bool) -> Node {
    let u = ui.clone();
    let set = move |d: Disclosure| {
        with_db(|db| {
            prefs::set_disclosure(db, d, day::now_ms());
            if onboarding && d == Disclosure::Declined {
                let _ = db.set(prefs::PERMISSIONS_SEEN, "true");
            }
        });
        changed(false);
        u.refresh();
        if !onboarding {
            transcendence::router::back();
        }
    };
    let (s1, s2) = (set.clone(), set);
    let mut reads = vec![section_title(t("disclosure_reads_title"))];
    for k in ["disclosure_read_1", "disclosure_read_2", "disclosure_read_3", "disclosure_read_4"] {
        reads.push(bullet("✓", "--success", t(k)));
    }
    let mut never = vec![section_title(t("disclosure_never_title"))];
    for k in ["disclosure_never_1", "disclosure_never_2", "disclosure_never_3"] {
        never.push(bullet("✕", "--danger", t(k)));
    }
    div()
        .class("screen plain")
        .child(h1().child(t("disclosure_title")))
        .child(para(t("disclosure_intro")))
        .child(card(reads))
        .child(card(never))
        .child(muted(t("disclosure_where")))
        .child(wide(t("disclosure_agree"), Btn::Primary, move || s1(Disclosure::Accepted)))
        .child(wide(t("disclosure_decline"), Btn::Secondary, move || s2(Disclosure::Declined)))
        .into()
}

pub fn oem_steps(f: OemFamily) -> &'static str {
    t(match f {
        OemFamily::Xiaomi => "oem_xiaomi",
        OemFamily::Samsung => "oem_samsung",
        OemFamily::Oppo => "oem_oppo",
        OemFamily::Vivo => "oem_vivo",
        OemFamily::Huawei => "oem_huawei",
        OemFamily::Other => "oem_other",
    })
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn permission_rows(notif_first: bool) -> Vec<Node> {
    let st = status();
    let a11y = permission_row(t("perm_a11y_title"), t("perm_a11y_body"), st.a11y, || {
        platform("open_a11y", "");
    });
    let notif = permission_row(t("perm_notif_title"), t("perm_notif_body"), st.notif, || {
        platform("request_notif", "");
    });
    let battery = permission_row(t("perm_battery_title"), t("perm_battery_body"), st.battery, || {
        platform("open_battery", "");
    });
    if notif_first { vec![a11y, notif, battery] } else { vec![a11y, battery, notif] }
}

/// Status refreshes every time the user comes back from system settings.
pub fn permissions(ui: &Ui, onboarding: bool) -> Node {
    let _ = ui.tick.get();
    let st = status();
    let mut out = vec![
        h1().child(t("perm_title")).into(),
        p().class("muted").child(t("perm_intro")).into(),
        list_card(permission_rows(true)),
    ];
    let family = oem_family(&st.manufacturer);
    if family != OemFamily::Other {
        out.push(section_title(&tf("oem_title", &[&capitalised(&st.manufacturer)])));
        out.push(card(vec![p().class("small").child(oem_steps(family)).into()]));
    }
    let u = ui.clone();
    out.push(wide(t(if st.a11y { "perm_continue" } else { "perm_later" }), if st.a11y { Btn::Primary } else { Btn::Secondary }, move || {
        if onboarding {
            with_db(|db| {
                let _ = db.set(prefs::PERMISSIONS_SEEN, "true");
            });
            u.refresh();
        } else {
            transcendence::router::back();
        }
    }));
    div().class("screen plain").children(out).into()
}

pub fn recovery(ui: &Ui) -> Node {
    let _ = ui.tick.get();
    let st = status();
    let family = oem_family(&st.manufacturer);
    screen(vec![
        top_bar(t("recovery_title")),
        para(t(if st.a11y { "recovery_ok" } else { "recovery_body" })),
        list_card(permission_rows(false)),
        section_title(&tf("oem_title", &[&capitalised(if st.manufacturer.is_empty() { "Android" } else { &st.manufacturer })])),
        card(vec![p().class("small").child(oem_steps(family)).into()]),
        wide(t("open_app_info"), Btn::Secondary, || {
            platform("open_app_info", "");
        }),
    ])
}

//! Shared building blocks for the screens.

use crate::logic::stats::Severity;
use crate::strings::t;
use transcendence::prelude::*;

pub fn sev_class(s: Severity) -> String {
    format!("sev-{}", s.css())
}

pub fn screen(children: Vec<Node>) -> Node {
    div().class("screen").children(children).into()
}

pub fn top_bar(title: &str) -> Node {
    view! {
        <div class="topbar">
            <button class="icon-btn" aria-label={t("back")} on:click={|| transcendence::router::back()}>"←"</button>
            <h2>{title}</h2>
        </div>
    }
}

pub fn section_title(title: &str) -> Node {
    view! { <div class="section" role="heading">{title}</div> }
}

pub fn card(children: Vec<Node>) -> Node {
    div().class("card stack").children(children).into()
}

pub fn list_card(children: Vec<Node>) -> Node {
    div().class("card flush divided").children(children).into()
}

pub fn muted(text: &str) -> Node {
    view! { <p class="small muted">{text}</p> }
}

pub fn para(text: &str) -> Node {
    view! { <p>{text}</p> }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

pub fn button_el(label: &str, kind: Btn, wide: bool, on: impl Fn() + 'static) -> Element {
    let cls = match kind {
        Btn::Primary => "btn",
        Btn::Secondary => "btn secondary",
        Btn::Ghost => "btn ghost",
        Btn::Danger => "btn danger",
    };
    button().class(cls).class_if("wide", wide).on_click(on).child(label.to_string())
}

pub fn btn(label: &str, kind: Btn, on: impl Fn() + 'static) -> Node {
    button_el(label, kind, false, on).into()
}

pub fn wide(label: &str, kind: Btn, on: impl Fn() + 'static) -> Node {
    button_el(label, kind, true, on).into()
}

pub fn link_row(title: &str, sub: Option<&str>, on: impl Fn() + 'static) -> Node {
    div()
        .class("row tap")
        .attr("role", "button")
        .on_click(on)
        .child(
            div()
                .class("grow")
                .child(div().child(title.to_string()))
                .child(sub.map(|s| Node::from(div().class("small muted").child(s.to_string())))),
        )
        .child(span().class("chev").attr("aria-hidden", "true").child("›"))
        .into()
}

pub fn switch_row(title: &str, sub: Option<&str>, on: bool, enabled: bool, f: impl Fn(bool) + 'static) -> Node {
    label()
        .class("row")
        .child(
            div()
                .class("grow")
                .child(div().child(title.to_string()))
                .child(sub.map(|s| Node::from(div().class("small muted").child(s.to_string())))),
        )
        .child(
            input()
                .attr("type", "checkbox")
                .attr("role", "switch")
                .class("switch")
                .attr("aria-label", title.to_string())
                .attr_value("checked", on)
                .attr_value("disabled", !enabled)
                .on_toggle(f),
        )
        .into()
}

/// A row with -/+ buttons. `value` steps by `step` within `min..=max`.
pub fn stepper_row(title: &str, value: i32, shown: &str, min: i32, max: i32, step: i32, f: impl Fn(i32) + Clone + 'static) -> Node {
    let (down, up) = (f.clone(), f);
    div()
        .class("row")
        .child(div().class("grow").child(title.to_string()))
        .child(
            div()
                .class("stepper")
                .child(
                    button()
                        .attr("aria-label", format!("{title} −"))
                        .attr_value("disabled", value <= min)
                        .on_click(move || down((value - step).max(min)))
                        .child("−"),
                )
                .child(span().class("val").child(shown.to_string()))
                .child(
                    button()
                        .attr("aria-label", format!("{title} +"))
                        .attr_value("disabled", value >= max)
                        .on_click(move || up((value + step).min(max)))
                        .child("+"),
                ),
        )
        .into()
}

pub fn slider_row(title: &str, value: i32, shown: &str, min: i32, max: i32, step: i32, f: impl Fn(i32) + 'static) -> Node {
    div()
        .class("stack")
        .style("padding: 8px 0")
        .child(div().class("row").style("min-height: 24px").child(div().class("grow").child(title.to_string())).child(span().class("bold small").child(shown.to_string())))
        .child(
            input()
                .attr("type", "range")
                .attr("aria-label", title.to_string())
                .attr("min", min.to_string())
                .attr("max", max.to_string())
                .attr("step", step.to_string())
                .attr("value", value.to_string())
                .on_input(move |v: String| {
                    if let Ok(n) = v.parse::<i32>() {
                        f(n)
                    }
                }),
        )
        .into()
}

/// Radio list. `options`: (value, label).
pub fn radio_group<T: Clone + PartialEq + 'static>(options: Vec<(T, String)>, selected: &T, f: impl Fn(T) + Clone + 'static) -> Node {
    let rows: Vec<Node> = options
        .into_iter()
        .map(|(v, l)| {
            let on = &v == selected;
            let f = f.clone();
            label()
                .class("row tap")
                .child(
                    input()
                        .attr("type", "radio")
                        .class("radio")
                        .attr_value("checked", on)
                        .on_toggle(move |_| f(v.clone())),
                )
                .child(div().class("grow").child(l))
                .into()
        })
        .collect();
    div().class("divided").children(rows).into()
}

pub fn segmented(labels: &[&str], selected: usize, f: impl Fn(usize) + Clone + 'static) -> Node {
    let items: Vec<Node> = labels
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let f = f.clone();
            button()
                .class_if("on", i == selected)
                .attr("aria-pressed", (i == selected).to_string())
                .on_click(move || f(i))
                .child(l.to_string())
                .into()
        })
        .collect();
    div().class("seg").attr("role", "group").children(items).into()
}

#[derive(Clone, Copy)]
pub enum Banner {
    Info,
    Warning,
    Error,
}

pub fn banner(kind: Banner, text: &str, action: Option<(&str, Box<dyn Fn()>)>) -> Node {
    let cls = match kind {
        Banner::Info => "banner",
        Banner::Warning => "banner warning",
        Banner::Error => "banner error",
    };
    let mut el = div().class(cls).attr("role", "status").child(div().class("grow").child(text.to_string()));
    if let Some((label, f)) = action {
        el = el.child(button().class("link").on_click(move || f()).child(label.to_string()));
    }
    el.into()
}

pub fn empty(icon: &str, title: &str, body: &str) -> Node {
    view! {
        <div class="empty">
            <div class="icon" aria-hidden="true">{icon}</div>
            <div class="title">{title}</div>
            <div class="small">{body}</div>
        </div>
    }
}

pub fn stat_card(label: &str, value: &str, delta: Option<(String, Option<bool>)>) -> Node {
    let d = delta.map(|(text, good)| {
        let cls = match good {
            Some(true) => "small delta-good",
            Some(false) => "small delta-bad",
            None => "small muted",
        };
        Node::from(div().class(cls).child(text))
    });
    div()
        .class("card")
        .child(div().class("small muted").child(label.to_string()))
        .child(div().class("stat").child(value.to_string()))
        .child(d)
        .into()
}

pub fn severity_word(s: Severity, has_goal: bool) -> &'static str {
    t(match s {
        Severity::Low => "severity_low",
        Severity::Mid => "severity_mid",
        Severity::High => "severity_high",
        Severity::Over => {
            if has_goal {
                "severity_over_goal"
            } else {
                "severity_over"
            }
        }
    })
}

/// The day's count in a ring filled by progress towards the goal (or the no-goal scale).
pub fn meter(count: i64, progress: f32, sev: Severity, caption: &str, description: &str) -> Node {
    let pct = (progress.clamp(0.0, 1.0) * 100.0).round();
    let var = match sev {
        Severity::Low => "--sev-low",
        Severity::Mid => "--sev-mid",
        Severity::High => "--sev-high",
        Severity::Over => "--sev-over",
    };
    div()
        .class("meter")
        .attr("role", "img")
        .attr("aria-label", description.to_string())
        .style(format!("background: conic-gradient(var({var}) {pct}%, var(--surface2) 0)"))
        .child(
            div()
                .class("meter-inner")
                .child(div().class("display").child(count.to_string()))
                .child(div().class("small muted").child(caption.to_string())),
        )
        .into()
}

pub fn severity_chip(s: Severity, has_goal: bool) -> Node {
    span().class(format!("chip {}", sev_class(s))).child(severity_word(s, has_goal)).into()
}

/// Bars with labels; tap a bar to select it. `goal` draws a dashed line.
pub fn bar_chart(values: &[i64], labels: &[String], summary: &str, goal: Option<i64>, selected: Option<usize>, on_select: impl Fn(usize) + Clone + 'static) -> Node {
    let max = values.iter().copied().max().unwrap_or(0).max(goal.unwrap_or(0)).max(1) as f64;
    let cols: Vec<Node> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let f = on_select.clone();
            let h = (*v as f64 / max * 100.0).max(if *v > 0 { 2.0 } else { 0.0 });
            div()
                .class("col")
                .class_if("sel", selected == Some(i))
                .on_click(move || f(i))
                .child(div().class("bar").style(format!("height: {h:.1}%")))
                .into()
        })
        .collect();
    let goal_line = goal.map(|g| Node::from(div().class("goal").style(format!("bottom: {:.1}%", g as f64 / max * 100.0)))).into_iter();
    let labels: Vec<Node> = labels.iter().map(|l| span().child(l.clone()).into()).collect();
    div()
        .class("stack")
        .child(div().class("chart").attr("role", "img").attr("aria-label", summary.to_string()).children(cols).children(goal_line))
        .child(div().class("chart-labels").attr("aria-hidden", "true").children(labels))
        .into()
}

pub fn pill_preview(count: i64, sev_argb: u32, timer: Option<&str>, scale: f32) -> Node {
    let color = format!("#{:06X}", sev_argb & 0xFFFFFF);
    span()
        .class("pill-preview")
        .style(format!("transform: scale({scale})"))
        .child(span().class("pdot").style(format!("background: {color}")))
        .child(count.to_string())
        .child(timer.map(|t| Node::from(span().class("ptimer").child(t.to_string()))))
        .into()
}

pub fn modal(title: &str, body: &str, confirm: &str, danger: bool, on_confirm: impl Fn() + 'static, on_cancel: impl Fn() + 'static) -> Node {
    div()
        .class("modal-bg")
        .child(
            div()
                .class("modal")
                .attr("role", "dialog")
                .child(h2().child(title.to_string()))
                .child(p().class("small").child(body.to_string()))
                .child(
                    div()
                        .class("btns")
                        .style("justify-content: flex-end")
                        .child(btn(t("cancel"), Btn::Ghost, on_cancel))
                        .child(btn(confirm, if danger { Btn::Danger } else { Btn::Primary }, on_confirm)),
                ),
        )
        .into()
}

/// One permission with its state and a button to turn it on.
pub fn permission_row(title: &str, body: &str, on: bool, action: impl Fn() + 'static) -> Node {
    let right: Node = if on {
        span().class("status-on").child(format!("✓ {}", t("perm_on"))).into()
    } else {
        btn(t("perm_turn_on"), Btn::Secondary, action)
    };
    div()
        .class("row")
        .style("padding: 8px 0")
        .child(
            div()
                .class("grow")
                .child(div().class("bold").child(title.to_string()))
                .child(div().class("small muted").child(body.to_string())),
        )
        .child(right)
        .into()
}

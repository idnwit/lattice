//! Worker components: worker card, session row, worker rail, worker panel.

use std::rc::Rc;

use nsh_core::prelude::*;

use super::approval::{Verdict, settle};
use super::controls::{ButtonKind, button, meter, port_chip};
use super::glyph::{Status, state_glyph};
use super::interact::dim;
use super::reason::disabled_reason;
use crate::style::{
    FOCUS_BAR, HAIRLINE, badge, body, hrow, label, meta, mono, selected_state, spacer, typed,
};
use crate::tokens::{color, radius, row, space, state, tint, typo};

/// An agent nested under a session row.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentRow {
    /// Agent name (`claude-code`).
    pub name: String,
    /// Meta text (`approve`, `15/40`, `done 2m`).
    pub meta: String,
    /// Agent state.
    pub status: Status,
}

/// A session row in the worker panel.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// Session name.
    pub name: String,
    /// Enabled port forwards, if any.
    pub ports: Option<u32>,
    /// Tab count.
    pub tabs: u32,
    /// Busiest child state.
    pub status: Status,
    /// Agents running in it.
    pub agents: Vec<AgentRow>,
}

/// A worker as the worker card shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Worker {
    /// Worker name (`build-01`).
    pub name: String,
    /// OS and arch line.
    pub os: String,
    /// Link and latency (`direct · 18ms`).
    pub link: String,
    /// Link state.
    pub status: Status,
    /// CPU load, percent.
    pub cpu_pct: u8,
    /// Memory label (`11/32G`).
    pub mem: String,
    /// Memory use, percent.
    pub mem_pct: u8,
    /// Its sessions.
    pub sessions: Vec<Session>,
}

/// Session row: glyph · name · port chip · tab count; agents nest below.
///
/// `answered` is the approval answer, which settles waiting agents. The row
/// head is a button named after the session: add `.on_press` to the result.
pub(crate) fn session_row(session: &Session, selected: bool, answered: Option<Verdict>) -> View {
    let status = settle(session.status, answered);
    let fg = match (status, selected) {
        (Status::Offline, _) => color::FG_DIM,
        (_, true) => color::FG,
        _ => color::FG_TERM,
    };
    let head = hrow(space::SP_2)
        .h(px(row::ROW_SM))
        .pl(px(space::SP_3))
        .pr(px(space::SP_3))
        .role(AccessibilityRole::Button)
        .label(session.name.clone())
        .accessibility_state(selected_state(selected))
        .when(selected, |r| {
            r.bg(color::BG_3)
                .border_l(px(FOCUS_BAR))
                .border_l_color(color::ACCENT)
        })
        .child(state_glyph(status))
        .child(mono(session.name.clone(), fg).flex_1().truncate())
        .when_some(session.ports, |r, n| r.child(port_chip(n)))
        .child(meta(session.tabs.to_string()));
    view()
        .child(head)
        .children(session.agents.iter().map(|a| agent_row(a, answered)))
}

fn agent_row(agent: &AgentRow, answered: Option<Verdict>) -> View {
    let status = settle(agent.status, answered);
    let meta_text = match (agent.status, answered) {
        (Status::Waiting, Some(v)) => v.done().to_owned(),
        _ => agent.meta.clone(),
    };
    let meta_color = match status {
        Status::Waiting => state::WAITING,
        Status::Error => state::ERROR,
        _ => color::FG_DIM,
    };
    hrow(space::SP_2)
        .h(px(row::ROW_XS))
        .pl(px(space::SP_8))
        .pr(px(space::SP_3))
        .child(state_glyph(status))
        .child(
            meta(agent.name.clone())
                .text_color(tint::AGENT_FG)
                .flex_1()
                .truncate(),
        )
        .child(badge(meta_text, meta_color))
}

/// Worker card: name, OS, link; cpu and mem meters; `+ Session`, `+ Agent`.
pub(crate) fn worker_card(worker: &Worker) -> View {
    let name = typed(text(worker.name.clone()), typo::MONO_UI)
        .text_size(px(typo::HEADING.size))
        .font_weight(FontWeight(typo::HEADING.weight));
    view()
        .gap(px(space::SP_2))
        .p(px(space::SP_3))
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        .child(
            hrow(space::SP_2)
                .child(state_glyph(worker.status))
                .child(name.text_color(color::FG))
                .child(spacer())
                .child(meta(worker.link.clone()).text_color(color::FG_MUTED)),
        )
        .child(meta(worker.os.clone()))
        .child(
            hrow(space::SP_3)
                .child(meter(&format!("cpu {}%", worker.cpu_pct), worker.cpu_pct))
                .child(meter(&format!("mem {}", worker.mem), worker.mem_pct)),
        )
        .child(add_actions(worker))
}

/// `+ Session` and `+ Agent`: disabled, with the reason as text below them. Neither has an
/// action yet; a sleeping worker says why.
fn add_actions(worker: &Worker) -> View {
    let reason = if worker.status == Status::Offline {
        "Worker asleep. Wake it first."
    } else {
        "TBD: no action yet. Which spec owns new sessions and agents?"
    };
    view()
        .gap(px(space::SP_1))
        .child(
            hrow(space::SP_2)
                .child(add_button("+ Session", "⌘T"))
                .child(add_button("+ Agent", "⌘⇧A")),
        )
        .child(disabled_reason("+ Session", reason))
}

fn add_button(label: &str, chord: &str) -> View {
    button(ButtonKind::Secondary, label, Some(chord), row::ROW_SM)
        .flex_1()
        .opacity(dim(true))
        .accessibility_state(AccessibilityState {
            disabled: true,
            ..AccessibilityState::default()
        })
}

/// Worker panel: worker card, filter, the sessions list, chord hints.
///
/// `selected` is the selected session index, `answered` the approval
/// answer; `on_select` hears a session press.
pub fn worker_panel(
    worker: &Worker,
    selected: impl IntoReactive<usize>,
    answered: impl IntoReactive<Option<Verdict>>,
    on_select: impl Fn(usize) + 'static,
) -> View {
    let agents: usize = worker.sessions.iter().map(|s| s.agents.len()).sum();
    let (selected, answered) = (selected.into_reactive(), answered.into_reactive());
    let (list, on_select) = (worker.sessions.clone(), Rc::new(on_select));
    let sessions = dynamic(move || {
        let (picked, answered) = (selected.get(), answered.get());
        list.iter()
            .enumerate()
            .map(|(i, s)| {
                let on_select = on_select.clone();
                session_row(s, i == picked, answered).on_press(move |_: &PressEvent| on_select(i))
            })
            .collect::<Vec<_>>()
    });
    view()
        .flex_1()
        .min_w(px(0.0))
        .bg(color::BG_1)
        .child(worker_card(worker))
        .child(filter(&worker.name))
        .child(
            hrow(space::SP_2)
                .h(px(row::ROW_SM - 2.0))
                .px(px(space::SP_3))
                .child(label("Sessions"))
                .child(meta(format!("{} · {agents} agents", worker.sessions.len()))),
        )
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .child(sessions),
        )
        .child(
            hrow(space::SP_2)
                .flex_none()
                .h(px(row::ROW_SM))
                .px(px(space::SP_3))
                .border_t(px(HAIRLINE))
                .border_color(color::LINE)
                .children(
                    ["⌘1–9 worker", "⌘J session", "⌘B hide"].map(|s| badge(s, color::FG_DIM)),
                ),
        )
}

fn filter(worker: &str) -> View {
    view()
        .px(px(space::SP_2))
        .pt(px(space::SP_2))
        .pb(px(space::SP_1))
        .child(
            hrow(space::SP_2)
                .h(px(row::ROW_SM - 2.0))
                .px(px(space::SP_2))
                .rounded(px(radius::R_3))
                .border(px(HAIRLINE))
                .border_color(color::LINE)
                .bg(color::BG_0)
                .role(AccessibilityRole::Search)
                .child(body(format!("Filter {worker}…"), color::FG_DIM)),
        )
}

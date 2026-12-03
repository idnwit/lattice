//! Settings › Connectivity (patterns.md › Settings; specs/10-settings.md, rules 29–31b;
//! canvas "Settings · Connectivity"). Texts follow the canvas.

use std::rc::Rc;

use nsh_core::prelude::*;

use super::row::{SettingRow, read_only_value, settings_row, text_field};
use super::status::{StatusView, status_block};
use crate::components::action::{ActionState, action_result};
use crate::components::interact::dim;
use crate::components::reason::disabled_reason;
use crate::components::{ButtonKind, button, toggle};
use crate::style::{HAIRLINE, hrow, label, meta};
use crate::tokens::{color, row, space, typo};

/// What the Relay and Path rows show for the selected scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectivityRows {
    /// `User` or `This deck`: the scope the rows edit.
    pub scope: String,
    /// The relay value the field starts from (`none` or a URL).
    pub relay: String,
    /// The scope holds `relay` (rule 24): the default's text.
    pub relay_modified: Option<String>,
    /// The last relay input failed (rule 25): code and message.
    pub relay_error: Option<(String, String)>,
    /// The pin of the current relay, short (`b41d…09ae`); `None` when none is pinned.
    pub relay_id: Option<String>,
    /// The last Re-pin failed: code and message.
    pub relay_id_error: Option<(String, String)>,
    /// `direct` as resolved for the scope.
    pub direct: bool,
    /// The scope holds `direct`: the default's text.
    pub direct_modified: Option<String>,
    /// The last direct write failed: code and message.
    pub direct_error: Option<(String, String)>,
}

/// What the page reports.
#[derive(Clone)]
pub struct ConnectivityActions {
    /// `Test relay`.
    pub on_test: Rc<dyn Fn()>,
    /// Enter in the Home relay field: the text as typed.
    pub on_relay: Rc<dyn Fn(String)>,
    /// `↺` on Home relay.
    pub on_reset_relay: Rc<dyn Fn()>,
    /// `Re-pin`.
    pub on_repin: Rc<dyn Fn()>,
    /// The result of `Re-pin`, shown beside it. The caller reports done or failed.
    pub repin_result: ActionState,
    /// The direct switch, with the new value.
    pub on_direct: Rc<dyn Fn(bool)>,
    /// `↺` on Upgrade to direct path.
    pub on_reset_direct: Rc<dyn Fn()>,
}

/// The page: title, the Status block, then the Relay and Path sections.
pub fn connectivity_page(
    status: Signal<StatusView>,
    rows: Signal<ConnectivityRows>,
    actions: ConnectivityActions,
) -> View {
    let test = Rc::clone(&actions.on_test);
    view()
        .flex_1()
        .min_w(px(0.0))
        .child(
            view()
                .flex_row()
                .items_end()
                .gap(px(space::SP_3))
                .pb(px(space::SP_3))
                .child(crate::style::typed(text("Connectivity"), typo::TITLE).text_color(color::FG))
                .child(meta("lattice.connectivity · 3 settings")),
        )
        .child(dynamic(move || {
            let test = Rc::clone(&test);
            status_block(&status.get(), move || test())
        }))
        .child(sections(rows, &actions))
}

fn section(name: &str) -> View {
    view()
        .pt(px(space::SP_6))
        .pb(px(space::SP_1))
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        .child(label(name.to_owned()))
}

/// The Relay and Path sections. Made once: the rows follow `rows`, and the Home relay
/// field keeps its draft and focus while an error, a tag or a pin changes (rule 25).
fn sections(rows: Signal<ConnectivityRows>, actions: &ConnectivityActions) -> View {
    let draft = signal(rows.with_untracked(|r| r.relay.clone()));
    // The draft follows the stored value only when that value changes: a save, a reset, or
    // another scope.
    let stored_relay = stored(draft.get_untracked());
    effect(move || {
        let relay = rows.with(|r| r.relay.clone());
        if stored_relay.replace(relay.clone()) != relay {
            draft.set(relay);
        }
    });
    let on_relay = Rc::clone(&actions.on_relay);
    let reset_relay = Rc::clone(&actions.on_reset_relay);
    let repin = Rc::clone(&actions.on_repin);
    let repin_result = actions.repin_result;
    let on_direct = Rc::clone(&actions.on_direct);
    let reset_direct = Rc::clone(&actions.on_reset_direct);
    let pinned = computed(move || rows.with(|r| r.relay_id.clone()));
    let relay_id = view()
        .flex_1()
        .flex_row()
        .gap(px(space::SP_1))
        .child(dynamic(move || {
            pinned.with(|p| read_only_value("Relay id", p.as_deref().unwrap_or("—")))
        }))
        .child(dynamic(move || {
            repin_button(
                pinned.with(Option::is_some),
                Rc::clone(&repin),
                repin_result,
            )
        }));
    let switch = dynamic(move || {
        let on = rows.with(|r| r.direct);
        let on_direct = Rc::clone(&on_direct);
        toggle(on, true, "Upgrade to direct path".to_owned())
            .on_press(move |_: &PressEvent| on_direct(!on))
    });
    let invalid = move || rows.with(|r| r.relay_error.is_some());
    view()
        .child(section("Relay"))
        .child(settings_row(
            computed(move || rows.with(relay_row)),
            text_field("Home relay", draft, invalid, move |t| on_relay(t)),
            move || reset_relay(),
        ))
        .child(settings_row(
            computed(move || rows.with(relay_id_row)),
            relay_id,
            || {},
        ))
        .child(section("Path"))
        .child(settings_row(
            computed(move || rows.with(direct_row)),
            view().child(switch),
            move || reset_direct(),
        ))
}

fn relay_row(rows: &ConnectivityRows) -> SettingRow {
    SettingRow {
        section: "Connectivity".to_owned(),
        title: "Home relay".to_owned(),
        key: "lattice.connectivity.relay".to_owned(),
        description: "This deck's own contact point: workers reach it here to pair. A link to \
                  a worker takes that worker's path. Format udp://[<relay id>@]host:port \
                  or none. Default: none (direct only). Applies live: the deck \
                  re-registers at once; links through the old relay stall briefly, then \
                  redial."
            .to_owned(),
        scope: Some(rows.scope.clone()),
        modified: rows.relay_modified.clone(),
        error: rows.relay_error.clone(),
    }
}

/// `Re-pin`: disabled with no pin, as `Test relay` with no relay (rule 31).
fn repin_button(pinned: bool, repin: Rc<dyn Fn()>, result: ActionState) -> View {
    let shown = result;
    let btn = button(ButtonKind::Secondary, "Re-pin", Some("⌘⇧R"), row::ROW_MD)
        .flex_none()
        .accessibility_state(AccessibilityState {
            disabled: !pinned,
            ..AccessibilityState::default()
        })
        .opacity(dim(!pinned))
        .when(!pinned, |b| {
            b.tooltip(text("No pin for this relay: nothing to clear"))
        })
        .when(pinned, |b| {
            b.on_press(move |_: &PressEvent| {
                repin();
            })
        });
    hrow(space::SP_2)
        .child(btn)
        .child(action_result(&shown))
        .when(!pinned, |r| {
            r.child(disabled_reason(
                "Re-pin",
                "No pin for this relay: nothing to clear",
            ))
        })
}

fn relay_id_row(rows: &ConnectivityRows) -> SettingRow {
    SettingRow {
        section: "Connectivity".to_owned(),
        title: "Relay id".to_owned(),
        key: "lattice.connectivity.relay_id".to_owned(),
        description: "Pinned on first contact with the home relay. Shows the pin for the \
                  current relay. Re-pin clears it; the next contact pins again."
            .to_owned(),
        scope: Some("This deck".to_owned()),
        modified: None,
        error: rows.relay_id_error.clone(),
    }
}

fn direct_row(rows: &ConnectivityRows) -> SettingRow {
    SettingRow {
        section: "Connectivity".to_owned(),
        title: "Upgrade to direct path".to_owned(),
        key: "lattice.connectivity.direct".to_owned(),
        description: "Hole-punch to a direct path after connecting. Off: no direct path at \
                  all; links stay on a relay, and the relay you dial through still sees \
                  your IP. With relay none too, this deck has no path: no connection."
            .to_owned(),
        scope: Some(rows.scope.clone()),
        modified: rows.direct_modified.clone(),
        error: rows.direct_error.clone(),
    }
}

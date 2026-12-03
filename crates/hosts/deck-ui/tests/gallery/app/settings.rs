//! Settings › Connectivity with fixture data (canvas "Settings · Connectivity" and
//! "Settings · Connectivity · states"; specs/02-connectivity.md › Relay status).
//!
//! `LATTICE_GALLERY=settings cargo run -p lattice-deck-ui --example gallery`. `⌘⇧T` and
//! `Test relay` start a test; `mod+j` finishes it; `mod+p` writes another pin. The fixture accepts `none` and `udp://`
//! URLs in lower case; the deck checks the real pattern (`lattice-deck-core`).

use std::rc::Rc;

use lattice_deck_ui::components::{ActionState, Status};
use lattice_deck_ui::settings::{
    ConnectivityActions, ConnectivityRows, EditScope, Mark, PeerChip, RttLevel, StatusLine,
    StatusNote, StatusTone, StatusView, TestState, connectivity_page, settings_tab,
};
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

/// Fixture relay (canvas).
const RELAY: &str = "udp://relay.example.com:7400";
/// The pattern mismatch message (canvas "Settings · Connectivity · states").
const MISMATCH: &str =
    "Expected udp://[<relay id>@]host:port or none, host in lower case. Not saved.";

/// What the fixture page holds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fixture {
    relay: String,
    direct: bool,
    test: Test,
    error: bool,
    /// The short pin the Relay id row shows.
    pin: &'static str,
    /// Re-pin failed.
    repin_error: bool,
    /// The direct write failed.
    direct_error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Test {
    Idle,
    Running,
    Done,
}

/// Root: the Settings tab on Connectivity.
#[component]
pub fn SettingsGallery() -> impl IntoElement {
    lattice_deck_ui::fonts::register();
    app_window()
        .id("main")
        .title("Lattice · settings")
        .default_size(super::opening_size())
        .content(screen)
}

#[allow(
    clippy::too_many_lines,
    reason = "the gallery's settings screen wires every connectivity action in one place"
)]
fn screen() -> View {
    super::bring_to_front();
    let scope = signal(EditScope::User);
    let fixture = signal(Fixture {
        relay: RELAY.to_owned(),
        direct: true,
        test: Test::Idle,
        error: false,
        pin: "b41d…09ae",
        repin_error: false,
        direct_error: false,
    });
    let status = signal(status_of(&fixture.get_untracked()));
    let rows = signal(rows_of(&fixture.get_untracked(), scope.get_untracked()));
    effect(move || status.set(status_of(&fixture.get())));
    effect(move || rows.set(rows_of(&fixture.get(), scope.get())));
    let start = move || {
        fixture.update(|f| {
            if f.relay != "none" && f.test != Test::Running {
                f.test = Test::Running;
            }
        });
    };
    on_key("mod+shift+t", move |_| start());
    on_key("mod+j", move |_| {
        fixture.update(|f| {
            if f.test == Test::Running {
                f.test = Test::Done;
            }
        });
    });
    // A pin written on first contact, while the user may be typing (rule 31).
    on_key("mod+p", move |_| fixture.update(|f| f.pin = "9c2e…41aa"));
    let repin_result = ActionState::new();
    let actions = ConnectivityActions {
        on_test: Rc::new(start),
        on_relay: Rc::new(move |t: String| {
            let ok = t == "none" || (t.starts_with("udp://") && t == t.to_lowercase());
            fixture.update(|f| {
                f.error = !ok;
                if ok {
                    f.relay = t;
                }
            });
        }),
        on_reset_relay: Rc::new(move || fixture.update(|f| f.relay = "none".to_owned())),
        // The fixture's disk refuses Re-pin, then every write: each row shows its error.
        on_repin: Rc::new(move || {
            repin_result.pending("Re-pinning");
            fixture.update(|f| f.repin_error = true);
            // TBD: the error code of a failed Re-pin is not in the specs yet.
            repin_result.failed("write", "The relay id pin was not removed.");
        }),
        repin_result,
        on_direct: Rc::new(move |on: bool| {
            fixture.update(|f| {
                if f.repin_error {
                    f.direct_error = true;
                } else {
                    f.direct = on;
                }
            });
        }),
        on_reset_direct: Rc::new(move || fixture.update(|f| f.direct = true)),
    };
    settings_tab(
        scope,
        move || connectivity_page(status, rows, actions.clone()),
        Rc::new(move |s| scope.set(s)),
    )
}

fn line(label: &str, mark: Option<Mark>, text: &str, tone: StatusTone) -> StatusLine {
    StatusLine {
        label: label.to_owned(),
        mark,
        text: text.to_owned(),
        tone,
        suffix: None,
    }
}

/// The Status block of the fixture: registered at the relay, or relay `none`.
fn status_of(f: &Fixture) -> StatusView {
    let normal = StatusTone::Normal;
    let mut rows = vec![line("Home relay", None, &f.relay, normal)];
    let mut notice = None;
    let test = if f.relay == "none" {
        notice = none_rows(f, &mut rows);
        TestState::NoRelay
    } else {
        relay_rows(f, &mut rows)
    };
    StatusView {
        rows,
        peers: vec![
            PeerChip {
                status: Status::Online,
                text: "build-01 · direct · 18ms".to_owned(),
            },
            PeerChip {
                status: Status::Relay,
                text: "gpu-02 · relay · 64ms · via relay-eu.example.com".to_owned(),
            },
        ],
        notice,
        test,
    }
}

/// Rows for relay `none`; the no-path notice when direct is off.
fn none_rows(f: &Fixture, rows: &mut Vec<StatusLine>) -> Option<StatusNote> {
    let (normal, dim) = (StatusTone::Normal, StatusTone::Dim);
    let mut notice = None;
    if f.direct {
        rows.push(line(
            "Registration",
            Some(Mark::State(Status::Offline)),
            "relay none · direct only",
            dim,
        ));
        rows.push(StatusLine {
            suffix: Some("direct".to_owned()),
            ..line("Contact", None, "203.0.113.24:51820 · 7f3a…c91e", normal)
        });
    } else {
        rows.push(line(
            "Registration",
            Some(Mark::State(Status::Error)),
            "no connection",
            StatusTone::Error,
        ));
        rows.push(line("Contact", None, "— none", dim));
        notice = Some(StatusNote {
            status: Status::Error,
            lead: Some("No path to this deck.".to_owned()),
            text: "Relay none and direct off: workers cannot reach it, and links to \
                   workers without a relay fail. Set a home relay, or turn Upgrade to \
                   direct path on."
                .to_owned(),
        });
    }
    rows.push(line("Relay RTT", None, "—", dim));
    rows.push(line("Last keepalive", None, "—", dim));
    notice
}

/// Rows for a registered relay; the test button state.
fn relay_rows(f: &Fixture, rows: &mut Vec<StatusLine>) -> TestState {
    let normal = StatusTone::Normal;
    let host = f.relay.trim_start_matches("udp://");
    rows.push(line(
        "Registration",
        Some(Mark::State(Status::Online)),
        "registered",
        normal,
    ));
    rows.push(line(
        "Public address",
        None,
        &format!("{host} · 7f3a…c91e"),
        normal,
    ));
    rows.push(line(
        "Relay RTT",
        Some(Mark::Rtt(RttLevel::Good)),
        "relay rtt · 42ms",
        normal,
    ));
    rows.push(line("Last keepalive", None, "4s ago", normal));
    if f.test == Test::Done {
        rows.push(StatusLine {
            suffix: Some("at 10:14:02".to_owned()),
            ..line(
                "Test relay",
                Some(Mark::Rtt(RttLevel::Good)),
                "relay ok · 38ms",
                normal,
            )
        });
    }
    if f.test == Test::Running {
        TestState::Running
    } else {
        TestState::Ready
    }
}

fn rows_of(f: &Fixture, scope: EditScope) -> ConnectivityRows {
    ConnectivityRows {
        scope: scope.name().to_owned(),
        relay: f.relay.clone(),
        relay_modified: (f.relay != "none").then(|| "none".to_owned()),
        relay_error: f
            .error
            .then(|| ("settings.pattern_mismatch".to_owned(), MISMATCH.to_owned())),
        relay_id: (f.relay != "none").then(|| f.pin.to_owned()),
        relay_id_error: f.repin_error.then(|| {
            (
                "settings.write".to_owned(),
                "The relay id pin was not removed.".to_owned(),
            )
        }),
        direct: f.direct,
        direct_modified: (!f.direct).then(|| "true".to_owned()),
        direct_error: f.direct_error.then(|| {
            (
                "settings.parse".to_owned(),
                "deck/settings.toml is not TOML. Not saved.".to_owned(),
            )
        }),
    }
}

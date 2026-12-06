//! Settings › Connectivity with fixture data (specs/features/settings.md, Connectivity (deck); D66).
//!
//! `LATTICE_GALLERY=settings cargo run -p lattice-deck-ui --example gallery`. `mod+e` makes
//! the disk refuse writes. The page has the Path row only: the deck has no relay setting and
//! no relay Status block.

use std::rc::Rc;

use lattice_deck_ui::settings::{
    ConnectivityActions, ConnectivityRows, EditScope, connectivity_page, settings_tab,
};
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

/// What the fixture page holds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fixture {
    direct: bool,
    /// The disk refuses writes: the next direct write fails.
    disk_refuses: bool,
    /// The direct write failed.
    direct_error: bool,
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

fn screen() -> View {
    super::bring_to_front();
    let scope = signal(EditScope::User);
    let fixture = signal(Fixture {
        direct: true,
        disk_refuses: false,
        direct_error: false,
    });
    let rows = signal(rows_of(&fixture.get_untracked(), scope.get_untracked()));
    effect(move || rows.set(rows_of(&fixture.get(), scope.get())));
    // The disk starts refusing writes.
    on_key("mod+e", move |_| fixture.update(|f| f.disk_refuses = true));
    let actions = ConnectivityActions {
        on_direct: Rc::new(move |on: bool| {
            fixture.update(|f| {
                if f.disk_refuses {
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
        move || connectivity_page(rows, actions.clone()),
        Rc::new(move |s| scope.set(s)),
    )
}

fn rows_of(f: &Fixture, scope: EditScope) -> ConnectivityRows {
    ConnectivityRows {
        scope: scope.name().to_owned(),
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

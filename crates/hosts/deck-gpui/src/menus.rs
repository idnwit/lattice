//! The macOS menu bar (DK-27 of `docs/specs/operations/06-deck.md`).
//! Its menu and ⌃⌘F give a way out of full screen.

use gpui::{App, KeyBinding, Menu, MenuItem, Window, actions};

actions!(
    lattice_deck,
    [
        /// Quits the deck.
        Quit,
        /// Minimizes the active window.
        Minimize,
        /// Enters or leaves full screen in the active window.
        ToggleFullScreen
    ]
);

/// Installs the menu bar on macOS and does nothing elsewhere.
pub fn install(cx: &mut App) {
    if !cx.platform_info().is_mac() {
        return;
    }
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Minimize, cx| in_active_window(cx, |window| window.minimize_window()));
    cx.on_action(|_: &ToggleFullScreen, cx| {
        in_active_window(cx, |window| window.toggle_fullscreen());
    });
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
    ]);
    cx.set_menus([
        Menu::new("Lattice").items([MenuItem::action("Quit Lattice", Quit)]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Toggle Full Screen", ToggleFullScreen),
        ]),
    ]);
}

/// Runs `f` once the window that dispatches the action is free again.
fn in_active_window(cx: &mut App, f: impl FnOnce(&mut Window) + 'static) {
    cx.defer(move |cx| {
        if let Some(window) = cx.active_window() {
            // Err: the window closed meanwhile.
            window.update(cx, |_, window, _| f(window)).ok();
        }
    });
}

use gpui::{Empty, TestAppContext};

#[gpui::test]
fn dk_27_the_full_screen_chord_works_both_ways(cx: &mut TestAppContext) {
    cx.update(crate::menus::install);
    let window = cx.add_window(|_, _| Empty);
    let full = |cx: &mut TestAppContext| window.update(cx, |_, w, _| w.is_fullscreen());
    window.update(cx, |_, w, _| w.activate_window()).unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes(window.into(), "ctrl-cmd-f");
    assert_eq!(
        full(cx).ok(),
        Some(cx.update(|cx| cx.platform_info().is_mac()))
    );
    cx.simulate_keystrokes(window.into(), "ctrl-cmd-f");
    assert_eq!(full(cx).ok(), Some(false));
}

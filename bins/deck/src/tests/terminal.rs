//! Viewer clipboard writes in the deck window: the focus gate and the notice.
//! The real terminal viewer's copy is covered in
//! `crates/hosts/deck-session/tests/terminal_viewer.rs`.

use std::time::Duration;

use gpui::{Modifiers, VisualTestContext};

use super::*;

/// The fixture's demo placement.
const NOTICE: &str = "clipboard-notice:placement-1";
/// Longer than the notice stays (TO-7).
const NOTICE_GONE: Duration = Duration::from_secs(3);

struct Lab {
    host: Entity<DeckHost<MemoryConn>>,
    cx: VisualTestContext,
}

/// The demo deck in an active window with its pane not yet focused.
fn lab() -> Lab {
    let (deck, _probe) = connect();
    let (host, cx) = open(deck);
    let mut lab = Lab { host, cx };
    for _ in 0..MAX_ROUNDS {
        lab.cx.run_until_parked();
        if lab.cx.debug_bounds("header:placement-1").is_some() {
            break;
        }
        std::thread::sleep(ROUND_SLEEP);
    }
    lab.cx.update(|window, _| window.activate_window());
    lab.cx.run_until_parked();
    lab
}

impl Lab {
    fn focus_pane(&mut self) {
        let header = self.cx.debug_bounds("header:placement-1").expect("pane");
        self.cx.simulate_click(header.center(), Modifiers::none());
        self.cx.run_until_parked();
    }

    /// The clipboard after the demo viewer writes `text`.
    fn copy(&mut self, text: &str) -> Option<String> {
        self.host.update(&mut self.cx, |host, cx| {
            host.viewer_copies(demo_iid(), text, cx);
        });
        self.cx.run_until_parked();
        self.cx.read_from_clipboard().and_then(|item| item.text())
    }

    fn notice(&mut self) -> bool {
        self.cx.debug_bounds(NOTICE).is_some()
    }
}

// EF-30 to EF-33, TO-5, TO-14: only the focused pane of an active window
// writes, and only a write is confirmed.
#[test]
fn a_viewer_writes_the_clipboard_only_while_its_pane_and_window_are_focused() {
    let mut lab = lab();
    assert_eq!(lab.copy("early"), None, "case=unfocused-pane");
    assert!(!lab.notice(), "case=unfocused-notice");
    lab.focus_pane();
    assert_eq!(lab.copy("hello").as_deref(), Some("hello"), "case=focused");
    assert!(lab.notice(), "case=notice");
    lab.cx.executor().advance_clock(NOTICE_GONE);
    lab.cx.run_until_parked();
    assert!(!lab.notice(), "case=notice-expires");
    lab.cx.deactivate_window();
    assert_eq!(
        lab.copy("secret").as_deref(),
        Some("hello"),
        "case=background"
    );
    assert!(!lab.notice(), "case=background-notice");
}

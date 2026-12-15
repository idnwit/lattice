use lattice_deck_model::{LinkPath, LinkState};

use super::*;
use crate::describe::glyph::GlyphShape;
use crate::describe::tree::NodeKind;
use crate::fixtures::{Fixture, demo_nodes, direct, terminal_nodes};
use crate::tokens::{color, state};

fn ready() -> Fixture {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.tree(0, demo_nodes());
    fixture
}

#[test]
fn ready_pane_renders_its_tree_without_stale_treatment() {
    let pane = describe_pane(&ready().placement(0));
    assert!(matches!(&pane.body, PaneBody::Tree(nodes) if !nodes.is_empty()));
    assert_eq!(pane.header.title, "demo");
    assert_eq!(pane.header.state, None);
    assert_eq!(pane.header.link, None);
    assert!(!pane.dimmed);
    assert_eq!(pane.border, PaneBorder::Plain);
    assert_eq!(pane.header.instance, "01234567");
}

#[test]
fn content_states_map_to_their_placeholders() {
    let mut fixture = Fixture::new(&[(0, Some("running")), (1, None), (2, Some("failed"))]);
    let cases = [
        (0, "loading", "Loading"),
        (1, "missing instance", "Instance unavailable"),
        (2, "demo failed", "Instance failed"),
    ];
    for (index, title, placeholder) in cases {
        let pane = describe_pane(&fixture.placement(index));
        assert_eq!(pane.header.title, title, "case={title}");
        assert!(
            matches!(pane.body, PaneBody::Placeholder { title, .. } if title == placeholder),
            "case={title}: {:?}",
            pane.body
        );
    }
    fixture.incompatible(0);
    let pane = describe_pane(&fixture.placement(0));
    assert_eq!(pane.header.title, "incompatible UI");
    assert!(matches!(
        pane.body,
        PaneBody::Placeholder {
            title: "Unsupported UI version",
            ..
        }
    ));
}

#[test]
fn failed_pane_keeps_its_last_tree_with_the_error_square() {
    let mut fixture = Fixture::new(&[(0, Some("failed"))]);
    fixture.tree(0, demo_nodes());
    let pane = describe_pane(&fixture.placement(0));
    assert!(matches!(&pane.body, PaneBody::Tree(nodes) if !nodes.is_empty()));
    assert_eq!(pane.header.title, "demo failed");
    let glyph = pane.header.state.expect("failed glyph");
    assert_eq!((glyph.shape, glyph.hue), (GlyphShape::Square, state::ERROR));
    assert!(!pane.dimmed, "a failed pane keeps full opacity");
}

#[test]
fn stalled_pane_dims_and_takes_the_wait_border_and_header_bar() {
    let mut fixture = ready();
    fixture.link(LinkState::Stalled {
        path: LinkPath::Direct,
    });
    let pane = describe_pane(&fixture.placement(0));
    assert!(pane.dimmed);
    assert_eq!(pane.border, PaneBorder::Stalled);
    let (glyph, label) = pane.header.link.expect("stale header link");
    assert_eq!(
        (glyph.shape, glyph.hue, label),
        (GlyphShape::Bar, color::STATUS_WAIT, "stalled")
    );
    assert!(matches!(pane.body, PaneBody::Tree(_)), "content stays");
}

#[test]
fn offline_connecting_and_asleep_panes_dim_with_their_link_glyph() {
    let cases = [
        (
            LinkState::Offline {
                code: "reliable.unreachable",
            },
            GlyphShape::Square,
            "offline",
        ),
        (LinkState::Connecting, GlyphShape::Bar, "connecting"),
        (LinkState::Asleep, GlyphShape::DimRing, "asleep"),
    ];
    for (link, shape, label) in cases {
        let mut fixture = ready();
        fixture.link(link);
        let pane = describe_pane(&fixture.placement(0));
        assert!(pane.dimmed, "case={label}");
        assert_eq!(pane.border, PaneBorder::Plain, "case={label}");
        let (glyph, got) = pane.header.link.expect("stale header link");
        assert_eq!((glyph.shape, got), (shape, label), "case={label}");
        assert!(matches!(pane.body, PaneBody::Tree(_)), "case={label}");
    }
}

#[test]
fn focus_and_notice_follow_the_model() {
    let mut fixture = ready();
    assert!(!describe_pane(&fixture.placement(0)).focused);
    fixture
        .model
        .route_input(lattice_deck_model::ShellInput::Chrome(
            lattice_deck_model::ChromeInput::FocusPlacement {
                placement_id: "placement-0".to_owned(),
            },
        ))
        .expect("placement exists");
    fixture.link(LinkState::Offline { code: "x" });
    let refused = fixture
        .model
        .route_input(lattice_deck_model::ShellInput::Viewer(
            lattice_deck_model::ViewerInput::new(
                crate::fixtures::iid(0),
                lattice_deck_model::ShellSurface::Main,
                "increment",
                lattice_input_events::InputEvent::Press,
            ),
        ));
    assert!(refused.is_err());
    fixture.link(direct());
    let pane = describe_pane(&fixture.placement(0));
    assert!(pane.focused);
    let notice = pane.notice.expect("refusal notice");
    assert_eq!(
        notice.copy,
        "link lost · 1 inputs not delivered · not resent"
    );
    assert_eq!(notice.labels, "increment");
}

#[test]
fn terminal_pane_renders_the_v1_tree_and_keeps_state_placeholders() {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, terminal_nodes());
    let pane = describe_pane(&fixture.placement(0));
    let PaneBody::Tree(nodes) = &pane.body else {
        panic!("terminal tree renders: {:?}", pane.body);
    };
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].key, "terminal");
    assert!(matches!(nodes[0].kind, NodeKind::Terminal(_)));
    fixture
        .model
        .set_viewer_unavailable(&crate::fixtures::worker(), &crate::fixtures::iid(0), true)
        .expect("known instance");
    assert!(matches!(
        describe_pane(&fixture.placement(0)).body,
        PaneBody::Placeholder {
            title: "Viewer unavailable",
            ..
        }
    ));
    fixture.incompatible(0);
    assert!(matches!(
        describe_pane(&fixture.placement(0)).body,
        PaneBody::Placeholder {
            title: "Unsupported UI version",
            ..
        }
    ));
}

#[test]
fn unavailable_viewer_shows_the_interim_copy_with_an_empty_body() {
    let mut fixture = ready();
    fixture
        .model
        .set_viewer_unavailable(&crate::fixtures::worker(), &crate::fixtures::iid(0), true)
        .expect("known instance");
    let pane = describe_pane(&fixture.placement(0));
    assert_eq!(pane.header.title, "Viewer unavailable");
    assert_eq!(
        pane.body,
        PaneBody::Placeholder {
            title: "Viewer unavailable",
            detail: ""
        }
    );
}

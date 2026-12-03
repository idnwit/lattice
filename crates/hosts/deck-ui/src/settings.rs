//! The Settings tab (patterns.md › Settings; specs/10-settings.md, rules 20–30a): header
//! with the scope switch, the section tree, and the Connectivity page.

mod connectivity;
mod row;
mod status;

use std::rc::Rc;

use nsh_core::prelude::*;

pub use connectivity::{ConnectivityActions, ConnectivityRows, connectivity_page};
pub use status::{
    Mark, PeerChip, RttLevel, StatusLine, StatusNote, StatusTone, StatusView, TestState,
};

use crate::style::{FOCUS_BAR, HAIRLINE, body, hrow, meta, selected_state};
use crate::tokens::{color, radius, space};

/// Tree width (patterns.md › Settings: 232). Not a token.
const TREE_W: f32 = 232.0;
/// Content width cap (patterns.md › Settings: 820). Not a token.
const CONTENT_MAX: f32 = 820.0;
/// Segment height (components.md › Segmented control: 24px). Not a token.
const SEGMENT_H: f32 = 24.0;

/// The scope the editor writes (specs/10-settings.md, rule 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditScope {
    /// `User`.
    User,
    /// `This deck`.
    Device,
}

impl EditScope {
    /// The segment and scope-tag text.
    pub fn name(self) -> &'static str {
        match self {
            Self::User => "User",
            Self::Device => "This deck",
        }
    }

    /// The scope note. User: `Not synced yet` until the `user/meta` Doc (rule 11).
    fn note(self) -> &'static str {
        match self {
            Self::User => "Not synced yet",
            Self::Device => "Overrides User on this deck only",
        }
    }
}

/// The Settings tab: header (scope switch and note), tree, and `page`.
pub fn settings_tab(
    scope: Signal<EditScope>,
    page: impl Fn() -> View + 'static,
    on_scope: Rc<dyn Fn(EditScope)>,
) -> View {
    view()
        .flex_1()
        .min_h(px(0.0))
        .bg(color::BG_0)
        .label("Settings".to_owned())
        .child(dynamic(move || header(scope.get(), &on_scope)))
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .flex_row()
                .child(tree())
                .child(
                    nsh_core::element::scroll().flex_1().min_w(px(0.0)).child(
                        view()
                            .pt(px(space::SP_4))
                            .px(px(space::SP_8))
                            .pb(px(space::SP_8))
                            .child(view().max_w(px(CONTENT_MAX)).child(dynamic(page))),
                    ),
                ),
        )
}

fn header(scope: EditScope, on_scope: &Rc<dyn Fn(EditScope)>) -> View {
    let segments = [EditScope::User, EditScope::Device].map(|item| {
        let on = item == scope;
        let pick = Rc::clone(on_scope);
        view()
            .h(px(SEGMENT_H))
            .justify_center()
            .px(px(space::SP_3))
            .rounded(px(radius::R_3))
            .when(on, |s| s.bg(color::BG_3))
            .role(AccessibilityRole::Tab)
            .accessibility_state(selected_state(on))
            .label(item.name().to_owned())
            .child(body(
                item.name(),
                if on { color::FG } else { color::FG_MUTED },
            ))
            .on_press(move |_: &PressEvent| pick(item))
    });
    hrow(space::SP_3)
        .flex_none()
        .py(px(space::SP_2))
        .px(px(space::SP_4))
        .bg(color::BG_1)
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        .child(
            hrow(HAIRLINE)
                .p(px(HAIRLINE))
                .rounded(px(radius::R_3))
                .border(px(HAIRLINE))
                .border_color(color::LINE)
                .bg(color::BG_0)
                .role(AccessibilityRole::Tablist)
                .label("Scope".to_owned())
                .children(segments),
        )
        .child(meta(scope.note()))
}

/// The tree: only Connectivity exists so far (rule 22 lists the others).
fn tree() -> View {
    view()
        .flex_none()
        .w(px(TREE_W))
        .py(px(space::SP_2))
        .bg(color::BG_1)
        .border_r(px(HAIRLINE))
        .border_color(color::LINE)
        .label("Settings sections".to_owned())
        .child(
            hrow(space::SP_2)
                .h(px(crate::tokens::row::ROW_SM))
                .px(px(space::SP_4))
                .bg(color::BG_3)
                .border_l(px(FOCUS_BAR))
                .border_l_color(color::FG_MUTED)
                .role(AccessibilityRole::Tab)
                .accessibility_state(selected_state(true))
                .label("Connectivity".to_owned())
                .child(body("Connectivity", color::FG)),
        )
}

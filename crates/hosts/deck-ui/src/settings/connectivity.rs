//! Settings › Connectivity (patterns.md › Settings; specs/features/settings.md, Connectivity (deck);
//! canvas "Settings · Connectivity"). Texts follow the canvas.

use std::rc::Rc;

use nsh_core::prelude::*;

use super::row::{SettingRow, settings_row};
use crate::components::toggle;
use crate::style::{HAIRLINE, label, meta};
use crate::tokens::{color, space, typo};

/// What the Path row shows for the selected scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectivityRows {
    /// `User` or `This deck`: the scope the rows edit.
    pub scope: String,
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
    /// The direct switch, with the new value.
    pub on_direct: Rc<dyn Fn(bool)>,
    /// `↺` on Upgrade to direct path.
    pub on_reset_direct: Rc<dyn Fn()>,
}

/// The page: title, then the Path section. The deck has no relay rows and no relay Status
/// block (D66).
pub fn connectivity_page(rows: Signal<ConnectivityRows>, actions: ConnectivityActions) -> View {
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
                .child(meta("lattice.connectivity · 1 setting")),
        )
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

/// The Path section. Made once: the row follows `rows`.
fn sections(rows: Signal<ConnectivityRows>, actions: &ConnectivityActions) -> View {
    let on_direct = Rc::clone(&actions.on_direct);
    let reset_direct = Rc::clone(&actions.on_reset_direct);
    let switch = dynamic(move || {
        let on = rows.with(|r| r.direct);
        let on_direct = Rc::clone(&on_direct);
        toggle(on, true, "Upgrade to direct path".to_owned())
            .on_press(move |_: &PressEvent| on_direct(!on))
    });
    view().child(section("Path")).child(settings_row(
        computed(move || rows.with(direct_row)),
        view().child(switch),
        move || reset_direct(),
    ))
}

fn direct_row(rows: &ConnectivityRows) -> SettingRow {
    SettingRow {
        section: "Connectivity".to_owned(),
        title: "Upgrade to direct path".to_owned(),
        key: "lattice.connectivity.direct".to_owned(),
        description: "Hole-punch to a direct path after connecting. Off: no direct path at \
                  all; links stay on a relay, and the relay you dial through still sees \
                  your IP. A worker without a relay is unreachable."
            .to_owned(),
        scope: Some(rows.scope.clone()),
        modified: rows.direct_modified.clone(),
        error: rows.direct_error.clone(),
    }
}

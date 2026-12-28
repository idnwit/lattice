//! The placeholder of content that another window shows
//! (`components.md › Moved placeholder`).

use gpui::{ClickEvent, Div, InteractiveElement, ParentElement, StatefulInteractiveElement};
use lattice_deck_model::{ChromeInput, ShellInput};

use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::pane::empty_state;
use crate::tokens::row;

/// Debug selector of the placeholder.
pub(crate) const MOVED_SELECTOR: &str = "chrome:moved";
/// Focus scope and debug selector of its `Bring back` button.
pub(crate) const BRING_BACK_SCOPE: &str = "chrome:moved-bring-back";

/// Fills the place of content that another window shows (WN-8); its button
/// sends `back`.
pub(crate) fn placeholder(back: ChromeInput, ui: &mut Ui) -> Div {
    let back = ShellInput::Chrome(back);
    let button = styled_button(
        BRING_BACK_SCOPE,
        "Bring back",
        ButtonVariant::Primary,
        row::ROW_SM,
        true,
        ui,
    )
    .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
        let _delivery = view.emit(back.clone(), cx);
    }));
    empty_state("Shown in another window", "")
        .debug_selector(|| MOVED_SELECTOR.to_owned())
        .child(button)
}

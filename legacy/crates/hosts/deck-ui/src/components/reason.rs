//! Inline disabled reason (patterns.md › Inline disabled reason): the reason is text
//! beside the control, always visible, not only in a tooltip.

use nsh_core::prelude::*;

use crate::style::{hrow, meta};
use crate::tokens::space;

/// The reason line: `label · reason`.
pub(crate) fn reason_text(label: &str, reason: &str) -> String {
    format!("{label} · {reason}")
}

/// The reason as a view beside a disabled control (`mono/meta`, `fg/dim`).
pub(crate) fn disabled_reason(label: &str, reason: &str) -> View {
    hrow(space::SP_1).child(meta(reason_text(label, reason)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_reads_label_dot_reason() {
        assert_eq!(
            reason_text("Test relay", "relay is none"),
            "Test relay · relay is none"
        );
    }
}

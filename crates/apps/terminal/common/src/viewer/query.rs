//! The one pending query of a viewer and its results (TV-15, TV-16, TV-36).

use super::copy::{CopyJob, CopyStep};
use super::viewport::Position;
use super::{Outputs, ViewerLogic, ViewerQuery, cache};
use crate::query_wire::{
    ClipboardTextRequest, ClipboardTextResult, ScrollbackBeforeRequest, ScrollbackPage,
    ScrollbackResult, WireTermError,
};

const SCROLLBACK: &str = "scrollback_before";
const CLIPBOARD: &str = "clipboard_text";

/// The query the host holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pending {
    /// A page, with the id of the copy it was asked for.
    Page {
        epoch: u64,
        copy: Option<u64>,
    },
    Clipboard,
}

impl Pending {
    const fn method(self) -> &'static str {
        match self {
            Self::Page { .. } => SCROLLBACK,
            Self::Clipboard => CLIPBOARD,
        }
    }
}

impl ViewerLogic {
    /// The next query to queue: a program's clipboard text first, then rows of
    /// a copy, then rows to show.
    pub(super) fn next_query(&mut self) -> Option<ViewerQuery> {
        if self.pending.is_some() {
            return None;
        }
        let state = self.state.as_ref()?;
        let (epoch, clipboard_seq) = (state.epoch(), state.clipboard_seq());
        if std::mem::take(&mut self.clipboard_wanted) {
            self.pending = Some(Pending::Clipboard);
            let request = ClipboardTextRequest { seq: clipboard_seq };
            return Some(ViewerQuery {
                method: CLIPBOARD,
                payload: request.encode(),
            });
        }
        let copied = match self.copy.as_ref().map(CopyJob::step) {
            Some(CopyStep::Fetch(before)) => Some(before),
            _ => None,
        };
        let before = copied.or_else(|| self.shown_page())?;
        let copy = copied.and(self.copy.as_ref().map(|job| job.id));
        self.pending = Some(Pending::Page { epoch, copy });
        let request = ScrollbackBeforeRequest::new(epoch, before, cache::PAGE_ROWS);
        Some(ViewerQuery {
            method: SCROLLBACK,
            payload: request.encode(),
        })
    }

    /// Rows are only paged while scrolled, so live output queries nothing.
    fn shown_page(&self) -> Option<u64> {
        if self.position == Position::Live {
            return None;
        }
        let frame = self.frame();
        let top = self.position.top(frame);
        self.cache
            .wanted(top..top + u64::from(self.size().1), frame)
    }

    /// Takes the result of the pending query; `None` is a failed call.
    pub fn query_result(&mut self, method: &str, response: Option<&[u8]>) -> Outputs {
        let mut out = Outputs::default();
        let Some(pending) = self.pending.filter(|pending| pending.method() == method) else {
            return out;
        };
        self.pending = None;
        let ask_again = match pending {
            Pending::Clipboard => {
                if let Some(Ok(ClipboardTextResult::Ok(text))) =
                    response.map(ClipboardTextResult::decode)
                {
                    out.clipboard = Some(text);
                }
                true
            }
            Pending::Page { epoch, copy } => self.take_result(epoch, copy, response, &mut out),
        };
        self.report_lost_copy(&mut out);
        // A result that brought nothing is not asked again until new input.
        if ask_again || self.copy.is_some() {
            out.query = self.next_query();
        }
        out
    }

    /// The host refused to queue the query just returned. The outputs carry
    /// the notice of a copy this ends (TV-54).
    pub fn query_refused(&mut self) -> Outputs {
        match self.pending.take() {
            Some(Pending::Clipboard) => self.clipboard_wanted = true,
            Some(Pending::Page { copy: Some(id), .. }) => self.lose_copy_of(id),
            Some(Pending::Page { .. }) | None => {}
        }
        let mut out = Outputs::default();
        self.report_lost_copy(&mut out);
        out
    }

    /// Ends the copy `id`; a replaced one is already gone (TV-53).
    fn lose_copy_of(&mut self, id: u64) {
        if self.copy.as_ref().is_some_and(|job| job.id == id) {
            self.lose_copy();
        }
    }

    fn take_result(
        &mut self,
        epoch: u64,
        copy: Option<u64>,
        response: Option<&[u8]>,
        out: &mut Outputs,
    ) -> bool {
        if self
            .state
            .as_ref()
            .is_none_or(|state| state.epoch() != epoch)
        {
            return true;
        }
        match response.map(ScrollbackResult::decode) {
            Some(Ok(ScrollbackResult::Ok(page))) => self.take_page(page, copy, out),
            Some(Ok(ScrollbackResult::Error(WireTermError::BadEpoch))) => {
                self.reset_history();
                false
            }
            _ => {
                if let Some(id) = copy {
                    self.lose_copy_of(id);
                }
                false
            }
        }
    }

    fn take_page(&mut self, page: ScrollbackPage, copy: Option<u64>, out: &mut Outputs) -> bool {
        let copied = self
            .copy
            .as_mut()
            .is_some_and(|job| job.add_page(&page.rows));
        if let Some(id) = copy.filter(|_| !copied) {
            self.lose_copy_of(id);
        }
        self.advance_copy(out);
        let top = self.position.top(self.frame());
        let shown = top..top + u64::from(self.size().1);
        let added = self.cache.insert(page.rows, shown);
        self.check_selection();
        added || copied
    }
}

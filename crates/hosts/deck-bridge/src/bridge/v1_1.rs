//! 1.1.0 viewer lifecycle methods: pending queries, query-result delivery,
//! and settings snapshot replacement (ST-39, WH-67, WH-68).

use lattice_app_package::SettingsSnapshot;
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::validate_query_response;

use super::DeckBridge;
use crate::error::QueryResultError;
use crate::outcome::{AppQuery, ViewerUnavailable};

impl DeckBridge {
    /// Generation of the current viewer instance; changes on every
    /// creation or retirement of the underlying component instance.
    pub const fn viewer_generation(&self) -> u64 {
        self.viewer_generation
    }

    /// Drops the live component instance, widening the viewer generation so
    /// stale query replies are ignored, and clears pending surface state.
    pub(super) fn invalidate_viewer(&mut self) {
        if self.viewer.take().is_some() {
            self.viewer_generation = self.viewer_generation.saturating_add(1);
        }
        self.surfaced_query = None;
        self.surfaced_query_generation = None;
        self.viewer_ready = false;
    }

    /// Surfaces the pending 1.1.0 read-only app query once (WH-67).
    ///
    /// The query stays pending in the viewer until
    /// [`Self::deliver_query_result`] delivers its result; repeated calls
    /// return `None` for the same pending query (WR-50). The method segment
    /// is the final `<action>`; the caller forms the wire method (WR-45).
    pub fn take_pending_query(&mut self) -> Option<AppQuery> {
        if !self.viewer_ready {
            return None;
        }
        let viewer = self.viewer.as_mut()?;
        let Some((method, payload)) = viewer.pending_query() else {
            self.surfaced_query = None;
            self.surfaced_query_generation = None;
            return None;
        };
        let query = AppQuery::new(method, payload);
        if self.surfaced_query.as_ref() == Some(&query)
            && self.surfaced_query_generation == Some(self.viewer_generation)
        {
            return None;
        }
        self.surfaced_query = Some(query.clone());
        self.surfaced_query_generation = Some(self.viewer_generation);
        Some(query)
    }

    /// Delivers one one-shot query result, or `None` for a failed call
    /// (WH-68, WH-69).
    ///
    /// A successful delivery schedules the render the spec requires after
    /// `query-result`. A failed export follows the viewer failure policy:
    /// the viewer is retired or marked unavailable per WR-49 and WR-70.
    ///
    /// # Errors
    ///
    /// [`QueryResultError::Unavailable`] when no ready viewer exists, or
    /// [`QueryResultError::Viewer`] for a failed `query-result` export.
    pub fn deliver_query_result(
        &mut self,
        method: &str,
        response: Option<&[u8]>,
    ) -> Result<(), QueryResultError> {
        let generation = self.viewer_generation;
        self.deliver_query_result_for(generation, method, response)
    }

    /// Delivers one one-shot query result bound to `generation` (WH-68).
    ///
    /// A reply carrying a different viewer generation, or arriving when no
    /// query of this generation was surfaced, is dropped as stale without
    /// invoking or changing the current viewer. An over-bound response is
    /// delivered as `None` per WH-68. Every path clears the surfaced query
    /// marker for the matching generation.
    ///
    /// # Errors
    ///
    /// [`QueryResultError::Unavailable`] when no ready viewer exists, or
    /// [`QueryResultError::Viewer`] for a failed `query-result` export.
    pub fn deliver_query_result_for(
        &mut self,
        generation: u64,
        method: &str,
        response: Option<&[u8]>,
    ) -> Result<(), QueryResultError> {
        if generation != self.viewer_generation
            || self.surfaced_query_generation != Some(generation)
        {
            return Ok(());
        }
        self.surfaced_query = None;
        self.surfaced_query_generation = None;
        if !self.viewer_ready {
            return Err(QueryResultError::Unavailable(
                ViewerUnavailable::ViewerNotReady,
            ));
        }
        let response = response.filter(|bytes| validate_query_response(bytes).is_ok());
        let Some(viewer) = self.viewer.as_mut() else {
            return Err(QueryResultError::Unavailable(
                ViewerUnavailable::ViewerNotReady,
            ));
        };
        let result = viewer.query_result(method, response);
        match result {
            Ok(()) => {
                self.render_pending = true;
                Ok(())
            }
            Err(error) => {
                if matches!(error, WasmEngineError::Contract(_)) {
                    self.invalidate_viewer();
                } else {
                    self.retire_after_error(&error);
                    self.viewer_ready = false;
                }
                Err(QueryResultError::Viewer(error))
            }
        }
    }

    /// Replaces the cached settings snapshot and notifies the viewer when
    /// the canonical bytes changed (ST-39).
    ///
    /// Returns whether the snapshot changed and `settings-changed` was
    /// invoked. Before the first load the replacement is cached for the
    /// next instance and delivered after that load; a failed export follows
    /// the viewer failure policy.
    ///
    /// # Errors
    ///
    /// The viewer's `settings-changed` failure after the host accepted the
    /// changed snapshot.
    pub fn replace_settings_snapshot(
        &mut self,
        snapshot: Vec<u8>,
    ) -> Result<bool, WasmEngineError> {
        let Ok(parsed) = SettingsSnapshot::decode(&snapshot) else {
            return Ok(false);
        };
        let snapshot = parsed.encode();
        self.pending_settings_snapshot = Some(snapshot.clone());
        let Some(viewer) = self.viewer.as_mut() else {
            return Ok(false);
        };
        if !viewer.replace_settings_snapshot(snapshot) || !self.viewer_ready {
            return Ok(false);
        }
        let result = viewer.settings_changed();
        match result {
            Ok(()) => {
                self.render_pending = true;
                Ok(true)
            }
            Err(error) => {
                self.viewer_ready = false;
                self.retire_after_error(&error);
                Err(error)
            }
        }
    }
}

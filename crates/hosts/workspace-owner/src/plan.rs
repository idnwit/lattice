//! Per-action validation in WSR-9 order and the delta batch of each.

use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path, Segment};
use lattice_workspace::{
    PlacementAttachRequest, PlacementDetachRequest, SessionCreateRequest, TabCreateRequest,
    WorkspaceError,
};

use crate::call::WorkspaceCall;
use crate::model::{Model, Placement, PlacementAt, Session, Tab, TabAt};
use crate::observed::Observed;
use crate::owner::{Change, WorkspaceOwner};

impl WorkspaceOwner {
    /// Validates `call` and builds its change; nothing is applied here.
    pub(crate) fn plan(
        &self,
        call: &WorkspaceCall,
        observed: &Observed<'_>,
    ) -> Result<Change, WorkspaceError> {
        match call {
            WorkspaceCall::SessionCreate(request) => self.plan_session(request, observed),
            WorkspaceCall::TabCreate(request) => self.plan_tab(request),
            WorkspaceCall::PlacementAttach(request) => self.plan_attach(request, observed),
            WorkspaceCall::PlacementDetach(request) => self.plan_detach(request),
        }
    }

    fn plan_session(
        &self,
        request: &SessionCreateRequest,
        observed: &Observed<'_>,
    ) -> Result<Change, WorkspaceError> {
        if !observed.has_project(&request.project) {
            return Err(WorkspaceError::UnknownProject);
        }
        let session = Session {
            id: self.next_id('s'),
            project: request.project.clone(),
            title: request.title.clone(),
            tabs: Vec::new(),
        };
        let mut next = self.model().clone();
        let path = Path::new(vec![Segment::key("sessions")]);
        let op = append(&next.sessions, session.to_node())?;
        let created = session.id.clone();
        next.sessions.push(session);
        self.created(next, path, op, created)
    }

    fn plan_tab(&self, request: &TabCreateRequest) -> Result<Change, WorkspaceError> {
        let s = self
            .model()
            .session(&request.session)
            .ok_or(WorkspaceError::UnknownSession)?;
        let tab = Tab {
            id: self.next_id('t'),
            title: request.title.clone(),
            placements: Vec::new(),
        };
        let mut next = self.model().clone();
        let tabs = &mut next
            .sessions
            .get_mut(s)
            .ok_or(WorkspaceError::UnknownSession)?
            .tabs;
        let op = append(tabs, tab.to_node())?;
        let created = tab.id.clone();
        tabs.push(tab);
        let path = Path::new(vec![
            Segment::key("sessions"),
            index(s)?,
            Segment::key("tabs"),
        ]);
        self.created(next, path, op, created)
    }

    fn plan_attach(
        &self,
        request: &PlacementAttachRequest,
        observed: &Observed<'_>,
    ) -> Result<Change, WorkspaceError> {
        let at = self
            .model()
            .tab(&request.tab)
            .ok_or(WorkspaceError::UnknownTab)?;
        let record = observed
            .instance(&request.instance)
            .ok_or(WorkspaceError::UnknownInstance)?;
        if record.closing {
            return Err(WorkspaceError::InstanceClosing);
        }
        let session_project = self.model().sessions.get(at.0).map(|s| s.project.as_str());
        if record.pane && record.project != session_project {
            return Err(WorkspaceError::ProjectMismatch);
        }
        let tab = self.model().tab_at(at).ok_or(WorkspaceError::UnknownTab)?;
        if tab
            .placements
            .iter()
            .any(|p| p.instance == request.instance)
        {
            return Err(WorkspaceError::DuplicateAttachment);
        }
        let placement = Placement {
            id: self.next_id('p'),
            instance: request.instance.clone(),
        };
        let mut next = self.model().clone();
        let placements = &mut next
            .tab_at_mut(at)
            .ok_or(WorkspaceError::UnknownTab)?
            .placements;
        let op = append(placements, placement.to_node())?;
        let created = placement.id.clone();
        placements.push(placement);
        self.created(next, placements_path(at)?, op, created)
    }

    fn plan_detach(&self, request: &PlacementDetachRequest) -> Result<Change, WorkspaceError> {
        let (s, t, p): PlacementAt = self
            .model()
            .placement(&request.placement)
            .ok_or(WorkspaceError::UnknownPlacement)?;
        let mut next = self.model().clone();
        let placements = &mut next
            .tab_at_mut((s, t))
            .ok_or(WorkspaceError::UnknownPlacement)?
            .placements;
        if p >= placements.len() {
            return Err(WorkspaceError::UnknownPlacement);
        }
        let removed = placements.remove(p);
        let unplaced = (!next.attaches(&removed.instance)).then_some(removed.instance);
        let op = DeltaOp::new(
            placements_path((s, t))?,
            Op::ListRemove { idx: position(p)? },
        );
        Ok(Change {
            next,
            batch: Batch::new(vec![op]),
            created: None,
            unplaced,
        })
    }

    /// The change of a create action, once `next` passes the bounds check
    /// (WSR-9 row 6).
    fn created(
        &self,
        next: Model,
        path: Path,
        op: Op,
        created: String,
    ) -> Result<Change, WorkspaceError> {
        if !self.within_bounds(&next) {
            return Err(WorkspaceError::BoundsExceeded);
        }
        Ok(Change {
            next,
            batch: Batch::new(vec![DeltaOp::new(path, op)]),
            created: Some(created),
            unplaced: None,
        })
    }
}

/// The list insert appending `node` after the `list`'s current elements.
fn append<T>(list: &[T], node: Node) -> Result<Op, WorkspaceError> {
    Ok(Op::ListInsert {
        idx: position(list.len())?,
        node,
    })
}

fn placements_path((s, t): TabAt) -> Result<Path, WorkspaceError> {
    Ok(Path::new(vec![
        Segment::key("sessions"),
        index(s)?,
        Segment::key("tabs"),
        index(t)?,
        Segment::key("placements"),
    ]))
}

fn index(value: usize) -> Result<Segment, WorkspaceError> {
    Ok(Segment::Index(position(value)?))
}

/// A list position on the wire; the WSPC bounds keep every one far below
/// `u32::MAX`.
fn position(value: usize) -> Result<u32, WorkspaceError> {
    u32::try_from(value).map_err(|_| WorkspaceError::BoundsExceeded)
}

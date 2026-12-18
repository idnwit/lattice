//! Atomic project mutations (`PJR-10`, `PJR-15`): validation against the
//! store and `/workspace`, durable store write before `/projects` delta
//! (`PJ-38`, `PJ-39`), and host folder updates.

use bytes::Bytes;
use lattice_app_host::{AppHost, ProjectId};
use lattice_app_service::Entropy;
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path, Segment};
use lattice_workspace::{
    PRJ_MAX_PROJECTS, PROJECTS_STREAM, ProjectCreateResponse, ProjectError, ProjectRemoveResponse,
    ProjectRenameResponse, encode_canonical,
};

use crate::workspace::Workspace;

use super::service::{Applied, Projects};
use super::store::{ProjectStore, project_node};

/// Draws of a colliding project id before allocation gives up; a random
/// 128-bit id collides only against the up to 256 stored ones, so a second
/// draw practically never happens.
const MAX_ID_DRAWS: usize = 8;

impl Projects {
    pub(super) fn apply_create(
        &mut self,
        host: &mut AppHost,
        entropy: &mut Entropy,
        name: &str,
        canonical: &str,
    ) -> Applied {
        let reject = |error| Applied::Answered(encode(&ProjectCreateResponse::Error(error)));
        if !self.roots.allows(canonical) {
            return reject(ProjectError::FolderDenied);
        }
        if self.store.len() >= PRJ_MAX_PROJECTS {
            return reject(ProjectError::BoundsExceeded);
        }
        if self.store.has_name(name) {
            return reject(ProjectError::DuplicateName);
        }
        let Some(id) = allocate_id(entropy, &self.store) else {
            return Applied::Reset;
        };
        let created = self.store.max_created().saturating_add(1);
        #[expect(
            clippy::cast_precision_loss,
            reason = "created is bounded by 2^53 through the whole-tree validation"
        )]
        let node = project_node(name.to_owned(), canonical.to_owned(), created as f64);
        let Ok(candidate) = self.store.inserted(&id, name, canonical, created) else {
            return Applied::Reset;
        };
        let batch = Batch::new(vec![DeltaOp::new(
            Path::new(Vec::new()),
            Op::MapSet {
                key: id.as_str().to_owned(),
                node,
            },
        )]);
        if !self.commit_store(host, candidate, &batch) {
            return Applied::Reset;
        }
        host.set_project_folder(&id, canonical.to_owned());
        Applied::Created(
            id.clone(),
            encode(&ProjectCreateResponse::Ok(id.as_str().to_owned())),
        )
    }

    pub(super) fn apply_rename(
        &mut self,
        host: &mut AppHost,
        project: &str,
        name: &str,
    ) -> Applied {
        let reject = |error| Applied::Answered(encode(&ProjectRenameResponse::Error(error)));
        let Some(id) = self.present_id(project) else {
            return reject(ProjectError::UnknownProject);
        };
        if self.store.has_other_name(&id, name) {
            return reject(ProjectError::DuplicateName);
        }
        // PJR-16, PJ-34: renaming to the current name is a no-op.
        if self.store.name_of(&id) == Some(name) {
            return Applied::Answered(encode(&ProjectRenameResponse::Ok));
        }
        let Ok(candidate) = self.store.renamed(&id, name) else {
            return Applied::Reset;
        };
        let batch = Batch::new(vec![DeltaOp::new(
            Path::new(vec![Segment::key(id.as_str())]),
            Op::ObjectSet {
                field: "name".to_owned(),
                node: Node::String(name.to_owned()),
            },
        )]);
        if !self.commit_store(host, candidate, &batch) {
            return Applied::Reset;
        }
        Applied::Answered(encode(&ProjectRenameResponse::Ok))
    }

    pub(super) fn apply_remove(
        &mut self,
        host: &mut AppHost,
        workspace: &Workspace,
        project: &str,
    ) -> Applied {
        let reject = |error| Applied::Answered(encode(&ProjectRemoveResponse::Error(error)));
        let Some(id) = self.present_id(project) else {
            return reject(ProjectError::UnknownProject);
        };
        if workspace.has_session_for_project(&id) {
            return reject(ProjectError::HasSessions);
        }
        let Ok(candidate) = self.store.removed(&id) else {
            return Applied::Reset;
        };
        let batch = Batch::new(vec![DeltaOp::new(
            Path::new(Vec::new()),
            Op::MapRemove {
                key: id.as_str().to_owned(),
            },
        )]);
        if !self.commit_store(host, candidate, &batch) {
            return Applied::Reset;
        }
        host.set_project_folders(self.store.folders());
        Applied::Removed(id, encode(&ProjectRemoveResponse::Ok))
    }

    fn present_id(&self, project: &str) -> Option<ProjectId> {
        ProjectId::new(project).filter(|id| self.store.ids().contains(id))
    }

    /// Writes `candidate` atomically before publishing `batch` to `/projects`
    /// (`PJ-38`, `PJ-39`, `PJ-40`).
    fn commit_store(&mut self, host: &mut AppHost, candidate: ProjectStore, batch: &Batch) -> bool {
        if candidate.write().is_err() {
            return false;
        }
        if host.commit_platform_stream(PROJECTS_STREAM, batch).is_err() {
            return false;
        }
        self.store = candidate;
        true
    }
}

fn encode<T: serde::Serialize>(response: &T) -> Bytes {
    Bytes::from(encode_canonical(response))
}

/// Allocates a random 16-byte project id not already in the store
/// (PJ-19, PJ-27); `None` only when the random source fails.
fn allocate_id(entropy: &mut Entropy, store: &ProjectStore) -> Option<ProjectId> {
    for _ in 0..MAX_ID_DRAWS {
        let mut bytes = [0_u8; 16];
        if !entropy(&mut bytes) {
            return None;
        }
        let id = ProjectId::new(&hex_encode(&bytes))?;
        if !store.ids().contains(&id) {
            return Some(id);
        }
    }
    None
}

/// Lowercase hexadecimal encoding of the raw id bytes (ID-25).
fn hex_encode(bytes: &[u8; 16]) -> String {
    let mut out = String::with_capacity(32);
    for byte in bytes {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 0xf), 16).unwrap_or('0'));
    }
    out
}

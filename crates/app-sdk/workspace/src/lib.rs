#![doc = include_str!("../README.md")]

mod bounds;
mod id;
mod instance_rpc;
mod project;
mod rpc;
mod schema;
mod streams;
mod validate;

#[cfg(test)]
mod tests;

pub use bounds::{
    IDIR_MAX_APP_BYTES, IDIR_MAX_EXTENSION_POINTS, IDIR_MAX_INSTANCES, IDIR_MAX_PACKAGE_BYTES,
    IDIR_MAX_PARAMS_BYTES, WSPC_MAX_ID_BYTES, WSPC_MAX_PLACEMENTS, WSPC_MAX_SESSIONS,
    WSPC_MAX_SURFACE_BYTES, WSPC_MAX_TABS, WSPC_MAX_TITLE_BYTES,
};
pub use id::{ID_LEN, InstanceId, is_valid_id_encoding};
pub use instance_rpc::{
    InstanceCloseRequest, InstanceCloseResponse, InstanceCreateRequest, InstanceCreateResponse,
    InstanceError, METHOD_INSTANCE_CLOSE, METHOD_INSTANCE_CREATE,
};
pub use project::{
    METHOD_PROJECT_CREATE, METHOD_PROJECT_REMOVE, METHOD_PROJECT_RENAME, PRJ_MAX_FOLDER_BYTES,
    PRJ_MAX_NAME_BYTES, PRJ_MAX_PROJECTS, PROJECTS_STREAM, ProjectCreateRequest,
    ProjectCreateResponse, ProjectError, ProjectRemoveRequest, ProjectRemoveResponse,
    ProjectRenameRequest, ProjectRenameResponse, projects_registry_v1, validate_projects_v1,
};
pub use rpc::{
    METHOD_PLACEMENT_ATTACH, METHOD_PLACEMENT_DETACH, METHOD_SESSION_CREATE, METHOD_SESSION_KILL,
    METHOD_SESSION_RENAME, METHOD_TAB_CLOSE, METHOD_TAB_CREATE, METHOD_TAB_KILL, METHOD_TAB_RENAME,
    PlacementAttachRequest, PlacementAttachResponse, PlacementDetachRequest,
    PlacementDetachResponse, RpcCodecError, SessionCreateRequest, SessionCreateResponse,
    SessionKillRequest, SessionKillResponse, SessionRenameRequest, SessionRenameResponse,
    TabCloseRequest, TabCloseResponse, TabCreateRequest, TabCreateResponse, TabKillRequest,
    TabKillResponse, TabRenameRequest, TabRenameResponse, WorkspaceError, decode_canonical,
    encode_canonical,
};
pub use schema::{
    InstanceSchema, PlacementSchema, SessionSchema, TabSchema, WorkspaceSchema,
    instances_registry_v1, workspace_registry_v1,
};
pub use streams::{INSTANCES_STREAM, WORKSPACE_STREAM, instance_state_stream_name};
pub use validate::{
    INSTANCE_MODES, INSTANCE_PHASES, InstanceDirectoryValidatorV1, WorkspaceValidatorV1,
    validate_instance_directory_v1, validate_workspace_v1,
};

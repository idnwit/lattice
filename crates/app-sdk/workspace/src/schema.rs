//! Object schemas of the instance-directory record table (ID-2) and the
//! workspace schema table (WSPC-2), plus the schema-version-1 registries.

use lattice_sync_state::{FieldType, NodeKind, ObjectSchema, Registry};

use crate::validate::{InstanceDirectoryValidatorV1, WorkspaceValidatorV1};

/// Object schema of one `/instances` directory record: object type
/// `instance` per the record table of
/// `docs/specs/app_sdk/11-instance-directory.md`. `project` is the only
/// optional field (ID-23).
pub struct InstanceSchema;

impl ObjectSchema for InstanceSchema {
    fn type_name(&self) -> &'static str {
        "instance"
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("app", FieldType::Required(NodeKind::String)),
            ("package", FieldType::Required(NodeKind::String)),
            ("mode", FieldType::Required(NodeKind::String)),
            ("project", FieldType::Optional(NodeKind::String)),
            ("phase", FieldType::Required(NodeKind::String)),
            ("params", FieldType::Required(NodeKind::String)),
            ("extension_points", FieldType::Required(NodeKind::List)),
        ]
    }
}

/// Object schema of the `/workspace` root object: type `workspace` with
/// `sessions`, a list of `session` objects.
pub struct WorkspaceSchema;

impl ObjectSchema for WorkspaceSchema {
    fn type_name(&self) -> &'static str {
        "workspace"
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[("sessions", FieldType::Required(NodeKind::List))]
    }
}

/// Object schema of one session: type `session`. Every field is required
/// (WSPC-20); no optional fields exist in schema version 1 (WSPC-21).
/// `project` names the session's project (WSPC-36).
pub struct SessionSchema;

impl ObjectSchema for SessionSchema {
    fn type_name(&self) -> &'static str {
        "session"
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("id", FieldType::Required(NodeKind::String)),
            ("project", FieldType::Required(NodeKind::String)),
            ("title", FieldType::Required(NodeKind::String)),
            ("tabs", FieldType::Required(NodeKind::List)),
        ]
    }
}

/// Object schema of one tab: type `tab`.
pub struct TabSchema;

impl ObjectSchema for TabSchema {
    fn type_name(&self) -> &'static str {
        "tab"
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("id", FieldType::Required(NodeKind::String)),
            ("title", FieldType::Required(NodeKind::String)),
            ("placements", FieldType::Required(NodeKind::List)),
        ]
    }
}

/// Object schema of one pane placement: type `placement`.
pub struct PlacementSchema;

impl ObjectSchema for PlacementSchema {
    fn type_name(&self) -> &'static str {
        "placement"
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("id", FieldType::Required(NodeKind::String)),
            ("instance", FieldType::Required(NodeKind::String)),
            ("surface", FieldType::Required(NodeKind::String)),
        ]
    }
}

/// The `/instances` stream family's schema-version-1 registry (ID-34):
/// the `instance` object schema plus the whole-tree validator of
/// [`crate::validate_instance_directory_v1`].
pub fn instances_registry_v1() -> Registry {
    Registry::new()
        .with_object(InstanceSchema)
        .with_stream_validator(InstanceDirectoryValidatorV1)
}

/// The `/workspace` stream family's schema-version-1 registry (WSPC-29):
/// the four object schemas plus the whole-tree validator of
/// [`crate::validate_workspace_v1`].
pub fn workspace_registry_v1() -> Registry {
    Registry::new()
        .with_object(WorkspaceSchema)
        .with_object(SessionSchema)
        .with_object(TabSchema)
        .with_object(PlacementSchema)
        .with_stream_validator(WorkspaceValidatorV1)
}

use std::collections::BTreeMap;

use crate::node::{Node, NodeKind};

/// Presence rule and fixed primitive node kind of one schema object field
/// (SP-48); the kind constrains only the primitive taxonomy, never an
/// object type name or a domain type and version (SP-90).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldType {
    /// Always present; `clear` is corruption.
    Required(NodeKind),
    /// May be absent; only `clear` removes it.
    Optional(NodeKind),
}

impl FieldType {
    /// The fixed kind of the field's value.
    pub(crate) fn kind(self) -> NodeKind {
        match self {
            Self::Required(kind) | Self::Optional(kind) => kind,
        }
    }
}

/// Schema of one object type: fixed fields with fixed types (SP-47).
///
/// A minimal mock:
///
/// ```rust
/// use lattice_sync_state::{FieldType, NodeKind, ObjectSchema};
///
/// struct SessionSchema;
/// impl ObjectSchema for SessionSchema {
///     fn type_name(&self) -> &'static str {
///         "session"
///     }
///     fn fields(&self) -> &'static [(&'static str, FieldType)] {
///         &[
///             ("title", FieldType::Required(NodeKind::String)),
///             ("note", FieldType::Optional(NodeKind::String)),
///         ]
///     }
/// }
/// ```
///
/// `Send + Sync` are supertraits because registries live inside owner and
/// replica engines driven across threads and tasks.
pub trait ObjectSchema: Send + Sync {
    /// The object type name this schema defines.
    fn type_name(&self) -> &'static str;
    /// Every field the schema defines, required and optional. This is the
    /// single source of truth for the schema's shape.
    fn fields(&self) -> &'static [(&'static str, FieldType)];
    /// The fixed type of `field`, or `None` when the schema has no such
    /// field. Provided lookup over [`ObjectSchema::fields`], so the two
    /// never diverge.
    fn field(&self, field: &str) -> Option<FieldType> {
        self.fields()
            .iter()
            .find(|entry| entry.0 == field)
            .map(|entry| entry.1)
    }
}

/// One versioned domain type: canonical encoding, validation, pure patch
/// apply, and bounds, all owned by the type's spec (SP-40).
///
/// A minimal mock:
///
/// ```rust
/// use lattice_sync_state::DomainType;
///
/// struct CounterV1;
/// impl DomainType for CounterV1 {
///     fn type_name(&self) -> &'static str {
///         "counter"
///     }
///     fn version(&self) -> u32 {
///         1
///     }
///     fn validate(&self, payload: &[u8]) -> bool {
///         payload.len() == 8
///     }
///     fn apply_patch(&self, state: &[u8], patch: &[u8]) -> Option<Vec<u8>> {
///         if patch.len() != 8 || !self.validate(state) {
///             return None;
///         }
///         Some(patch.to_vec())
///     }
/// }
/// ```
///
/// `Send + Sync` are supertraits because registries live inside owner and
/// replica engines driven across threads and tasks.
pub trait DomainType: Send + Sync {
    /// The domain type name.
    fn type_name(&self) -> &'static str;
    /// The encoding version this implementation serves.
    fn version(&self) -> u32;
    /// Whether `payload` is a valid canonical snapshot within the type's bounds.
    fn validate(&self, payload: &[u8]) -> bool;
    /// Pure patch apply: the new snapshot encoding, or `None` when the patch
    /// or the state is invalid. An output that fails [`DomainType::validate`]
    /// is corruption at apply; patch outputs never bypass validation (SP-92).
    fn apply_patch(&self, state: &[u8], patch: &[u8]) -> Option<Vec<u8>>;
}

/// The stream family's optional whole-tree validator (SP-116): one hook
/// over the complete state tree, able to express cross-node invariants.
///
/// The hook runs only on the complete resulting tree at root-state
/// boundaries — after snapshot decode and after atomic batch application —
/// never on embedded op payload subtrees and never on intermediate states
/// inside a batch. It runs only on trees that already passed structural
/// validation, so its scan is bounded by the tree bounds (SP-117). It must be
/// a pure deterministic function of the tree and never read mutable external
/// state, or owner and replica can diverge on identical input.
///
/// A minimal mock:
///
/// ```rust
/// use lattice_sync_state::{Node, StreamValidator};
///
/// struct RequireKeyA;
/// impl StreamValidator for RequireKeyA {
///     fn validate(&self, root: &Node) -> bool {
///         matches!(root, Node::Map(map) if map.contains_key("a"))
///     }
/// }
/// ```
///
/// `Send + Sync` are supertraits because registries live inside owner and
/// replica engines driven across threads and tasks.
pub trait StreamValidator: Send + Sync {
    /// Whether the complete state tree satisfies the stream family's
    /// whole-tree invariants.
    fn validate(&self, root: &Node) -> bool;
}

/// The stream family's schemas: object types by name, domain types by
/// `(name, version)`, and one optional whole-tree validator.
///
/// Pure lookup data with one owner; registration is builder-style and
/// lookup is shared, so no mutation or locking exists after construction.
#[derive(Default)]
pub struct Registry {
    objects: BTreeMap<&'static str, Box<dyn ObjectSchema>>,
    domains: BTreeMap<&'static str, BTreeMap<u32, Box<dyn DomainType>>>,
    validator: Option<Box<dyn StreamValidator>>,
}

impl Registry {
    /// An empty registry: every object type and domain type is unknown.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one object schema; a duplicate type name is dropped.
    pub fn with_object(mut self, schema: impl ObjectSchema + 'static) -> Self {
        self.objects.insert(schema.type_name(), Box::new(schema));
        self
    }

    /// Registers one domain type version; a duplicate key is dropped.
    pub fn with_domain(mut self, domain: impl DomainType + 'static) -> Self {
        self.domains
            .entry(domain.type_name())
            .or_default()
            .insert(domain.version(), Box::new(domain));
        self
    }

    /// Registers the stream family's single whole-tree validator (SP-116);
    /// a second registration replaces the first.
    pub fn with_stream_validator(mut self, validator: impl StreamValidator + 'static) -> Self {
        self.validator = Some(Box::new(validator));
        self
    }

    /// The object schema for `type_name`, when registered.
    pub(crate) fn object(&self, type_name: &str) -> Option<&dyn ObjectSchema> {
        self.objects.get(type_name).map(AsRef::as_ref)
    }

    /// The whole-tree validator, when registered.
    pub(crate) fn stream_validator(&self) -> Option<&dyn StreamValidator> {
        self.validator.as_deref()
    }

    /// The domain type for `(type_name, version)`, when registered.
    pub(crate) fn domain(&self, type_name: &str, version: u32) -> Option<&dyn DomainType> {
        self.domains
            .get(type_name)
            .and_then(|versions| versions.get(&version))
            .map(AsRef::as_ref)
    }
}

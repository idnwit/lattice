//! Bounds of the constants table of `docs/specs/core/04-sync-state.md`.

/// Largest string node or op payload text in bytes.
pub const MAX_STRING_BYTES: usize = 64 * 1024;
/// Largest map key or object field name in bytes.
pub const MAX_KEY_BYTES: usize = 256;
/// Largest object or domain type name in bytes (SP-94).
///
/// Type names are schema identifiers owned by stream families and domain
/// specs, never user data, so they carry a bound tighter than dynamic map
/// keys: 128 bytes fits any dotted namespaced identifier an app spec
/// would ever define, with generous headroom.
pub const MAX_TYPE_NAME_BYTES: usize = 128;
/// Largest list node length.
pub const MAX_LIST_LEN: usize = 4096;
/// Largest map node length.
pub const MAX_MAP_LEN: usize = 4096;
/// Most segments in one op path.
pub const MAX_PATH_DEPTH: usize = 32;
/// Largest serialized op path in bytes.
pub const MAX_PATH_BYTES: usize = 1024;
/// Most ops in one batch; mirrors `MAX_BATCH_OPS` of the resume spec.
pub const MAX_BATCH_OPS: usize = 256;
/// Deepest nesting of one node tree (SP-91).
///
/// Conservative: far beyond any schema-fixed nesting a stream family
/// writes by hand, small enough that depth-guarded decode recursion of at
/// most this many frames never approaches the stack limit.
pub const MAX_NODE_DEPTH: usize = 64;
/// Most nodes in one node tree in total (SP-91).
///
/// Conservative: caps memory and canonical re-encoding cost of one tree;
/// bulk data such as terminal output belongs in opaque domain payloads
/// with their own owner bounds (SP-40), not in primitive nodes.
pub const MAX_NODES: usize = 16 * 1024;

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{
    DeserializeSeed, EnumAccess, Error as _, MapAccess, SeqAccess, VariantAccess, Visitor,
};
use serde::{Deserialize, Deserializer, Serialize};

use crate::bounds::MAX_NODE_DEPTH;
use crate::number::Number;

/// One node of the replicated state tree (SP-79 variant order).
///
/// Construction is unchecked; every wire and apply entry point validates
/// against the bounds and the stream family's [`crate::Registry`].
///
/// Deserialization is depth-guarded (SP-91): a wire tree nested deeper
/// than [`crate::MAX_NODE_DEPTH`] fails decode instead of recursing
/// unbounded, so adversarial bytes cannot overflow the stack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Node {
    /// The null leaf, valid anywhere a value is expected.
    Null,
    /// Boolean leaf.
    Bool(bool),
    /// Canonical f64 leaf.
    Number(Number),
    /// UTF-8 string leaf, at most `MAX_STRING_BYTES` when validated.
    String(String),
    /// Ordered list node.
    List(Vec<Node>),
    /// Dynamic-key map node; canonical encoding sorts keys.
    Map(BTreeMap<String, Node>),
    /// Schema-fixed object node.
    Object(ObjectNode),
    /// Opaque versioned domain node.
    Domain(DomainNode),
}

/// Schema-fixed object node: `type_name` selects the object schema.
///
/// No `Deserialize` impl: object nodes decode only as part of [`Node`],
/// whose depth guard must cover the field values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ObjectNode {
    /// Object type name owned by the stream family's schema.
    pub type_name: String,
    /// Present fields; required fields must be present when validated.
    pub fields: BTreeMap<String, Node>,
}

/// Opaque domain node; generic path resolution never descends inside (SP-39).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainNode {
    /// Domain type name owned by exactly one app or capability spec (SP-38).
    pub type_name: String,
    /// Version of the domain type's encoding.
    pub version: u32,
    /// Canonical snapshot encoding defined by the domain type's owner (SP-40).
    pub payload: Vec<u8>,
}

/// The variant category of a node, used for schema field type checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// `null`.
    Null,
    /// `bool`.
    Bool,
    /// `number`.
    Number,
    /// `string`.
    String,
    /// `list`.
    List,
    /// `map`.
    Map,
    /// `object` of any type.
    Object,
    /// `domain` of any type.
    Domain,
}

impl Node {
    /// Convenience constructor for a string leaf.
    pub fn string(text: &str) -> Self {
        Self::String(text.to_owned())
    }

    /// Convenience constructor for a number leaf.
    ///
    /// # Errors
    ///
    /// [`crate::SyncStateError::Nan`] when `value` is NaN.
    pub fn number(value: f64) -> Result<Self, crate::SyncStateError> {
        Ok(Self::Number(Number::try_new(value)?))
    }

    /// The variant category of this node.
    pub fn kind(&self) -> NodeKind {
        match self {
            Self::Null => NodeKind::Null,
            Self::Bool(_) => NodeKind::Bool,
            Self::Number(_) => NodeKind::Number,
            Self::String(_) => NodeKind::String,
            Self::List(_) => NodeKind::List,
            Self::Map(_) => NodeKind::Map,
            Self::Object(_) => NodeKind::Object,
            Self::Domain(_) => NodeKind::Domain,
        }
    }
}

const VARIANTS: &[&str] = &[
    "null", "bool", "number", "string", "list", "map", "object", "domain",
];

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        NodeSeed(MAX_NODE_DEPTH).deserialize(deserializer)
    }
}

/// Depth-carrying seed: `0` is the remaining nesting budget of this node.
///
/// serde threads no state through derived recursion, so the budget travels
/// in the seed types; every nested node position decodes through
/// [`NodeSeed`] and the recursion stops at the bound rather than at the
/// stack limit.
struct NodeSeed(usize);

impl<'de> DeserializeSeed<'de> for NodeSeed {
    type Value = Node;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        if self.0 == 0 {
            return Err(D::Error::custom("node tree deeper than MAX_NODE_DEPTH"));
        }
        deserializer.deserialize_enum("Node", VARIANTS, NodeVisitor(self.0 - 1))
    }
}

/// Enum visitor carrying the nesting budget left for child nodes.
struct NodeVisitor(usize);

impl<'de> Visitor<'de> for NodeVisitor {
    type Value = Node;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a state tree node")
    }

    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
        let (index, access) = data.variant::<u32>()?;
        match index {
            0 => {
                access.unit_variant()?;
                Ok(Node::Null)
            }
            1 => access.newtype_variant().map(Node::Bool),
            2 => access.newtype_variant().map(Node::Number),
            3 => access.newtype_variant().map(Node::String),
            4 => access
                .newtype_variant_seed(ListSeed(self.0))
                .map(Node::List),
            5 => access.newtype_variant_seed(MapSeed(self.0)).map(Node::Map),
            6 => access
                .newtype_variant_seed(ObjectSeed(self.0))
                .map(Node::Object),
            7 => access.newtype_variant().map(Node::Domain),
            _ => Err(A::Error::custom("unknown node variant")),
        }
    }
}

/// Seed decoding one object node with budgeted field values.
struct ObjectSeed(usize);

impl<'de> DeserializeSeed<'de> for ObjectSeed {
    type Value = ObjectNode;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_struct(
            "ObjectNode",
            &["type_name", "fields"],
            ObjectVisitor(self.0),
        )
    }
}

/// Struct visitor for the object node's `type_name` then `fields` order.
struct ObjectVisitor(usize);

impl<'de> Visitor<'de> for ObjectVisitor {
    type Value = ObjectNode;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object node")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let type_name = seq
            .next_element::<String>()?
            .ok_or_else(|| A::Error::invalid_length(0, &self))?;
        let fields = seq
            .next_element_seed(MapSeed(self.0))?
            .ok_or_else(|| A::Error::invalid_length(1, &self))?;
        Ok(ObjectNode { type_name, fields })
    }
}

/// Seed decoding a list node's items with the budget of `0`.
struct ListSeed(usize);

impl<'de> DeserializeSeed<'de> for ListSeed {
    type Value = Vec<Node>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_seq(ListVisitor(self.0))
    }
}

struct ListVisitor(usize);

impl<'de> Visitor<'de> for ListVisitor {
    type Value = Vec<Node>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a list node")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(NodeSeed(self.0))? {
            items.push(item);
        }
        Ok(items)
    }
}

/// Seed decoding a map node's entries with the budget of `0`.
struct MapSeed(usize);

impl<'de> DeserializeSeed<'de> for MapSeed {
    type Value = BTreeMap<String, Node>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(MapVisitor(self.0))
    }
}

struct MapVisitor(usize);

impl<'de> Visitor<'de> for MapVisitor {
    type Value = BTreeMap<String, Node>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a map node")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut entries = BTreeMap::new();
        while let Some((key, value)) = map.next_entry_seed(StringSeed, NodeSeed(self.0))? {
            entries.insert(key, value);
        }
        Ok(entries)
    }
}

/// Seed decoding a plain string map key.
struct StringSeed;

impl<'de> DeserializeSeed<'de> for StringSeed {
    type Value = String;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        String::deserialize(deserializer)
    }
}

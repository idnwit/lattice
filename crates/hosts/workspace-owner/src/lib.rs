#![doc = include_str!("../README.md")]

mod call;
mod model;
mod observed;
mod owner;
mod plan;

#[cfg(test)]
mod tests;

pub use call::{WORKSPACE_METHODS, WorkspaceAnswer, WorkspaceCall};
pub use observed::Observed;
pub use owner::{Handled, WORKSPACE_SCHEMA_VERSION, WorkspaceOwner};

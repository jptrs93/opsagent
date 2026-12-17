//! Typed projection leaves. The runtime stores paths, never nested snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeProfileLeaf {
    pub profile: crate::generated::entities::core::NodeProfile,
    pub version: u64,
}
mod node_projection_tree;
mod viewer_core;
mod viewer_reported;

pub use node_projection_tree::*;
pub use viewer_core::*;
pub use viewer_reported::*;

//! Typed projection leaves. The runtime stores paths, never nested snapshots.
// The profile leaf uses the same fields and encoding as the reconciler.
pub use crate::reconciliator_contract::DesiredProfile as NodeProfileLeaf;
mod node_projection_tree;
mod viewer_core;
mod viewer_reported;

pub use node_projection_tree::*;
pub use viewer_core::*;
pub use viewer_reported::*;

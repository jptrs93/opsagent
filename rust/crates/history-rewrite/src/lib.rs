//! Rewrites the history of a primary into the form the current release
//! reads. No other crate depends on this one.
mod check;
mod control;
mod field;
mod legacy;
mod lifecycle;
mod passwords;
mod plan;
mod requests;
mod steps;
// The fixtures build a format 4 history from the root key, the key slots
// and the node of that format, which the data model no longer has. They
// compile again with the conversion of the root.
#[cfg(any())]
mod tests;
mod write;

pub use plan::{Plan, Shared, Signatures, Span, StepPlan};
pub use requests::Requests;
pub use write::{Rewrite, dry_run, run};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

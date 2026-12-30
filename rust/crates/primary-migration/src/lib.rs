//! Converts the history of a Go primary into the block log of the Rust
//! primary.
#[allow(
    unreachable_pub,
    missing_debug_implementations,
    clippy::all,
    rustdoc::all
)]
mod access;
mod arrange;
mod check;
mod companions;
mod convert;
mod deployment;
mod entities;
mod founding;
mod history;
mod keys;
mod legacy;
pub mod schema;
mod settings;
pub mod source;
mod users;

pub use check::{Opened, check, check_secrets};
pub use convert::{Founding, Report, Shared, convert};
pub use founding::prepared;
pub use keys::Keys;
pub use settings::Copied;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[cfg(test)]
mod tests;

//! Copy-on-write state files. Format 5 uses the byte layouts in [pages].
//!
//! [Database] pairs the storage in [MatState] with concrete [Indexes].
//! By default each configured series has a [KeyIndex]. Queries take
//! the state directly. [Database::scan] also works without any index.
//!
//! ```no_run
//! use matstate::{Database, Error, PageSize, SeriesSpec};
//! # fn example() -> Result<(), Error> {
//! let series = [SeriesSpec { id: 1, key_length: 4 }];
//! let db = Database::open("state.db", PageSize::new(4096).unwrap(), &series)?;
//! let keys = &db.indexes[&1];
//! let record = keys.get(&db.state, b"abcd")?;
//! let matching = keys.prefix(&db.state, b"ab")?;
//! for batch in db.scan(1) {
//!     let records = batch?;
//! }
//! # Ok(())
//! # }
//! ```
//!
//! A [Write] stages one batch per changed series. [Write::commit] writes
//! data pages and publishes immutable metadata in memory. [Database::sync]
//! makes the latest commit durable through the alternate root slot.
//! Dropping a write before commit discards its changes.
//!
//! A [QueryMark] pins file pages for a query. Keep it until all reads
//! through the selected [ChunkReader]s have finished. The readers retain
//! their own immutable metadata even across commits.

mod buffer;
mod checksum;
mod chunk_index;
mod compaction;
mod database;
mod error;
#[cfg(test)]
mod fixtures;
mod free;
mod index;
mod page;
pub mod pages;
mod query;
mod record;
mod series;
mod state;
mod write;
mod write_ordered;

pub use buffer::{PageCache, PagePool};
pub use compaction::{Compacted, Compaction, DeadShare, SeriesView, Step, Strategy};
pub use database::{Database, key_indexes};
pub use error::{Corrupt, CorruptReason, Error};
pub use free::FreePages;
pub use index::{Index, Indexes, KeyIndex, KeyIndexes, ResolvedChanges};
pub use page::{PageFile, PageSize, Slot};
pub use query::{ChunkReader, number_range, numbers_of};
pub use record::Record;
pub use series::{Orphans, SeriesTree};
pub use state::{MatState, QueryMark, SeriesSpec};
pub use write::{Changes, Removed, Write};

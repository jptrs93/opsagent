use std::path::Path;

use crate::{Error, Indexes, KeyIndex, KeyIndexes, MatState, PageSize, Record, SeriesSpec};

/// The application owns the shape of the index collection. Its concrete
/// fields expose the queries, while the database coordinates maintenance.
#[derive(Debug)]
pub struct Database<I = KeyIndexes> {
    pub state: MatState,
    pub indexes: I,
}

pub fn key_indexes(table: &[SeriesSpec]) -> KeyIndexes {
    table
        .iter()
        .map(|s| {
            (
                s.id,
                KeyIndex {
                    series: s.id,
                    entries: Default::default(),
                },
            )
        })
        .collect()
}

impl Database {
    /// The standard configuration has one in-memory key index per series.
    pub fn create(
        path: impl AsRef<Path>,
        page_size: PageSize,
        table: &[SeriesSpec],
    ) -> Result<Self, Error> {
        Self::create_with_indexes(path, page_size, table, key_indexes(table))
    }

    pub fn open(
        path: impl AsRef<Path>,
        page_size: PageSize,
        table: &[SeriesSpec],
    ) -> Result<Self, Error> {
        Self::open_with_indexes(path, page_size, table, key_indexes(table))
    }
}

impl<I: Indexes> Database<I> {
    pub fn create_with_indexes(
        path: impl AsRef<Path>,
        page_size: PageSize,
        table: &[SeriesSpec],
        indexes: I,
    ) -> Result<Self, Error> {
        Self::load(MatState::create(path, page_size, table)?, indexes)
    }

    pub fn open_with_indexes(
        path: impl AsRef<Path>,
        page_size: PageSize,
        table: &[SeriesSpec],
        indexes: I,
    ) -> Result<Self, Error> {
        Self::load(MatState::open(path, page_size, table)?, indexes)
    }

    fn load(state: MatState, mut indexes: I) -> Result<Self, Error> {
        for index in indexes.all() {
            index.open(&state)?;
        }
        Ok(Self { state, indexes })
    }

    /// Stream all live records, one chunk at a time. The borrow holds
    /// the current state for the duration of the scan.
    pub fn scan(&self, series: u32) -> impl Iterator<Item = Result<Vec<Record>, Error>> + '_ {
        self.state.chunks(series).map(|chunk| chunk.read_all())
    }

    /// Publish required index snapshots in the same slot as their sources.
    /// After a sync I/O error reopen the database to learn which slot won.
    pub fn sync(&mut self) -> Result<(), Error> {
        if self.state.root_seq == self.state.durable_root_seq {
            return Ok(());
        }
        self.begin_write().publish_checkpoints()?;
        self.state.sync()?;
        for index in self.indexes.all() {
            index.synced();
        }
        Ok(())
    }
}

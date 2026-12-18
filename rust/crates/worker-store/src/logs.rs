//! The identity of a file in log.db is (deployment, UTC day, sequence).
//! Store the variants together under that same key. SQLite's surrogate id
//! only joins the two tables and has no meaning outside that database.
use super::{Batch, Shared, series::*};
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct File {
    pub deployment: u64,
    pub day: u32,
    pub seq: i64,
    pub level: u32,
    pub node: u64,
    pub min_time: i64,
    pub max_time: i64,
    pub rows: u64,
    pub size: u64,
    pub created_at: i64,
    pub sha256: String,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Variant {
    pub key: String,
    pub kind: u8,
    pub placement: u8,
    pub rows: u64,
}
#[derive(Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct Marker {
    pub day: u32,
    pub bucket: u32,
    pub record_time: i64,
    pub byte_offset: u64,
    pub updated_at: i64,
    pub file: String,
}
impl File {
    pub fn key(&self) -> Vec<u8> {
        [
            &self.deployment.to_be_bytes()[..],
            &self.day.to_be_bytes(),
            &self.seq.to_be_bytes(),
        ]
        .concat()
    }
    pub fn name(&self) -> String {
        format!(
            "L{}_{}-{}_n{}_{}.parquet",
            self.level,
            self.min_time / 1_000_000,
            self.max_time / 1_000_000,
            self.node,
            self.seq
        )
    }
    pub fn insert(&self, batch: &mut Batch, keys: &[Variant]) -> io::Result<()> {
        batch.put(LOG_FILES, self.key(), serde_json::to_vec(self)?);
        batch.put(LOG_FILE_KEYS, self.key(), serde_json::to_vec(keys)?);
        Ok(())
    }
    pub fn delete(&self, batch: &mut Batch) {
        batch.delete(LOG_FILES, self.key());
        batch.delete(LOG_FILE_KEYS, self.key());
        batch.delete(LOG_FILE_AGGREGATES, self.key());
    }
    pub fn variants(&self, db: &Shared) -> io::Result<Vec<Variant>> {
        let bytes = db
            .get(LOG_FILE_KEYS, &self.key())?
            .ok_or(io::ErrorKind::InvalidData)?;
        Ok(serde_json::from_slice(&bytes)?)
    }
}
impl Marker {
    pub fn save(&self, batch: &mut Batch, deployment: u64) -> io::Result<()> {
        batch.put(
            LOG_MARKERS,
            deployment.to_be_bytes(),
            serde_json::to_vec(self)?,
        );
        Ok(())
    }
    pub fn load(db: &Shared, deployment: u64) -> io::Result<Option<Self>> {
        db.get(LOG_MARKERS, &deployment.to_be_bytes())?
            .map(|b| Ok(serde_json::from_slice(&b)?))
            .transpose()
    }
}
pub fn files(db: &Shared, prefix: &[u8]) -> io::Result<Vec<File>> {
    db.records(LOG_FILES, prefix)?
        .into_iter()
        .map(|r| Ok(serde_json::from_slice(&r.bytes)?))
        .collect()
}

//! A format 4 cluster is founded on a statement, and its material is bound
//! to the digest of that statement. The control model founds a cluster on a
//! decision, and the conversion of the one into the other is not built.
use crate::Result;
use engine::Engine;
use std::path::Path;

pub(crate) struct Keys;

impl Keys {
    pub(crate) fn read(_source: &Path, _root: &Path) -> Result<Self> {
        Ok(Self)
    }

    /// The fingerprint of the cluster CA that the control state of the new
    /// history pins.
    pub(crate) fn prepare(&self, _engine: &Engine, _tenant: &[u8; 32]) -> Result<[u8; 32]> {
        Err(crate::legacy::NOT_WRITTEN.into())
    }
}

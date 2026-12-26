//! The keys of the new history. The machine key of the data directory of
//! the Go primary opens its master key, which opens each secret of the
//! source. The conversion does not write the keys of the new history yet.
use crate::{Result, legacy::NOT_WRITTEN, source::Source};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use std::path::Path;
use zeroize::Zeroizing;

const MACHINE_SLOT: &[u8] = b"opendeploy-keyslot:machine";
const MACHINE_KEYSLOT: i64 = 1;

fn open(key: &[u8], nonce: &[u8], msg: &[u8], aad: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    if nonce.len() != 24 {
        return None;
    }
    XChaCha20Poly1305::new_from_slice(key)
        .ok()?
        .decrypt(XNonce::from_slice(nonce), Payload { aad, msg })
        .ok()
        .map(Zeroizing::new)
}

#[derive(Debug)]
pub struct Keys;

impl Keys {
    /// Opens the keys of the store at `source` with the machine key of the
    /// data directory `data` of its Go primary. Both are read alone.
    pub fn open(source: &Path, data: &Path) -> Result<Self> {
        let source = Source::open(source)?;
        let leader = source.primary_node()?;
        let machine = Zeroizing::new(
            std::fs::read(data.join("machine.key"))
                .map_err(|e| format!("reading the machine key of the Go primary: {e}"))?,
        );
        let (wrapped, nonce) = source
            .keyslot(MACHINE_KEYSLOT, leader)?
            .ok_or("the Go primary holds no keyslot of its machine key")?;
        open(&machine, &nonce, &wrapped, MACHINE_SLOT).ok_or(
            "the secrets of the Go primary are locked: its machine key does not open its master key",
        )?;
        Err(NOT_WRITTEN.into())
    }
}

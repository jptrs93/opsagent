//! Operational keys live outside the log. A point identifies a private
//! share and a distinct file. Publish the file before its public record.
use super::*;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Default)]
pub(super) struct LocalKeys {
    directory: Option<PathBuf>,
    shares: BTreeMap<[u8; 32], Arc<Share>>,
}

fn filename(dir: &Path, point: [u8; 32]) -> PathBuf {
    dir.join(data_encoding::HEXLOWER.encode(&point))
}

impl Master {
    pub fn attach_store(&self, dir: &Path) -> io::Result<()> {
        let mut store = self.local.lock().unwrap();
        fs::create_dir_all(dir)?;
        for share in store.shares.values() {
            self.persist(dir, share)?;
        }
        store.directory = Some(dir.into());
        Ok(())
    }
    fn persist(&self, dir: &Path, share: &Share) -> io::Result<()> {
        let point = share.public();
        let path = filename(dir, point);
        let (ciphertext, nonce) = seal(
            XChaCha20Poly1305::new_from_slice(&self.machine.0).unwrap(),
            &point,
            &share.material(),
        )
        .ok_or_else(|| io::Error::other("cannot seal local material"))?;
        let mut file = fs::File::create(path.with_extension("new"))?;
        file.write_all(&SymmetricWrap { ciphertext, nonce }.encoded())?;
        file.sync_all()?;
        fs::rename(path.with_extension("new"), path)?;
        fs::File::open(dir)?.sync_all()
    }
    pub fn keep(&self, share: Share) -> io::Result<()> {
        let mut store = self.local.lock().unwrap();
        if let Some(dir) = &store.directory {
            self.persist(dir, &share)?;
        }
        store.shares.insert(share.public(), Arc::new(share));
        Ok(())
    }
    // Startup loads every usable point. Changes enter the cache before the
    // public record. Enumerate only the points belonging to live records.
    pub fn inventory(
        &self,
        node: u64,
        keys: &[CustodialKey],
        pairs: &[CustodianPair],
        slots: &[SecretKeyslot],
    ) -> KeyMaterialStatus {
        let mut status = KeyMaterialStatus {
            machine_slots: slots
                .iter()
                .filter_map(|s| match &s.unredacted.recipient {
                    datamodel::partitions::unredacted::SecretKeyslotRecipient::Machine(m)
                        if m.node_id == node =>
                    {
                        Some(s.unredacted.id)
                    }
                    _ => None,
                })
                .collect(),
            private_keys: vec![],
            primary_shares: vec![],
            custodian_shares: vec![],
        };
        let store = self.local.lock().unwrap();
        let points = &store.shares;
        for key in keys {
            if self.suite == CustodySuite::Standard
                && key.public_key().is_some_and(|p| points.contains_key(&p))
            {
                status.private_keys.push(key.id)
            }
        }
        for pair in pairs {
            if points.contains_key(&pair.primary_point) {
                status.primary_shares.push(pair.id)
            }
            if points.contains_key(&pair.custodian_point) {
                status.custodian_shares.push(pair.id)
            }
        }
        status
    }

    pub fn share(&self, point: [u8; 32]) -> Option<Arc<Share>> {
        let mut store = self.local.lock().unwrap();
        if let Some(share) = store.shares.get(&point) {
            return Some(share.clone());
        }
        let wrap =
            SymmetricWrap::decode(&fs::read(filename(store.directory.as_ref()?, point)).ok()?)
                .ok()?;
        let data = Zeroizing::new(open(
            XChaCha20Poly1305::new_from_slice(&self.machine.0).ok()?,
            &point,
            &wrap.nonce.0,
            &wrap.ciphertext.0,
        )?);
        let share = Arc::new(Share::restore(self.suite, &data)?);
        if share.public() != point {
            return None;
        }
        store.shares.insert(point, share.clone());
        Some(share)
    }
    /// Complete a retirement interrupted after publication, or drop
    /// material written by an establishment that never committed.
    pub fn sweep(&self, live: &std::collections::BTreeSet<[u8; 32]>) -> io::Result<()> {
        let store = self.local.lock().unwrap();
        let Some(dir) = &store.directory else {
            return Ok(());
        };
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let raw = name.strip_suffix(".new").unwrap_or(name);
            let mut point = [0; 32];
            if raw.len() == 64
                && data_encoding::HEXLOWER
                    .decode_mut(raw.as_bytes(), &mut point)
                    .is_ok()
                && (raw != name || !live.contains(&point))
            {
                fs::remove_file(entry.path())?;
            }
        }
        fs::File::open(dir)?.sync_all()
    }

    /// Only remove files after the retirement block has committed.
    pub fn retire(&self, point: [u8; 32]) -> io::Result<()> {
        let mut store = self.local.lock().unwrap();
        store.shares.remove(&point);
        if let Some(dir) = &store.directory {
            let path = filename(dir, point);
            if path.try_exists()? {
                fs::remove_file(path)?;
                fs::File::open(dir)?.sync_all()?;
            }
        }
        Ok(())
    }
}

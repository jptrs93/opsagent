//! Operational keys live outside the log. A point identifies a private
//! share and a distinct file, and a version identifies a guard key and its
//! file. Publish the file before its public record.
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
    guards: BTreeMap<PositiveU32, Arc<Guard>>,
}

fn guard_file(dir: &Path, version: PositiveU32) -> PathBuf {
    dir.join(format!("guard-{}", version.0))
}

fn guard_label(version: PositiveU32) -> Vec<u8> {
    [
        b"OpenDeploy/guard-key/local/v1".as_slice(),
        &version.0.to_be_bytes(),
    ]
    .concat()
}

fn filename(dir: &Path, point: [u8; 32]) -> PathBuf {
    dir.join(data_encoding::HEXLOWER.encode(&point))
}

impl NodeKeys {
    pub fn attach_store(&self, dir: &Path) -> io::Result<()> {
        let mut store = self.local.lock().unwrap();
        fs::create_dir_all(dir)?;
        for share in store.shares.values() {
            self.persist(dir, share)?;
        }
        for (version, guard) in &store.guards {
            self.write(
                dir,
                guard_file(dir, *version),
                &guard_label(*version),
                &guard.material.0,
            )?;
        }
        store.directory = Some(dir.into());
        Ok(())
    }
    fn write(&self, dir: &Path, path: PathBuf, label: &[u8], material: &[u8]) -> io::Result<()> {
        let (ciphertext, nonce) = seal(
            XChaCha20Poly1305::new((&*self.machine_keys.machine_key()).into()),
            label,
            material,
        )
        .ok_or_else(|| io::Error::other("cannot seal local material"))?;
        let mut file = fs::File::create(path.with_extension("new"))?;
        file.write_all(&[&nonce.0[..], &ciphertext.0].concat())?;
        file.sync_all()?;
        fs::rename(path.with_extension("new"), path)?;
        fs::File::open(dir)?.sync_all()
    }
    fn read(&self, path: PathBuf, label: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        let content = fs::read(path).ok()?;
        let (nonce, ciphertext) = content.split_at_checked(24)?;
        Some(Zeroizing::new(open(
            XChaCha20Poly1305::new((&*self.machine_keys.machine_key()).into()),
            label,
            nonce,
            ciphertext,
        )?))
    }
    fn persist(&self, dir: &Path, share: &Share) -> io::Result<()> {
        let point = share.public();
        self.write(dir, filename(dir, point), &point, &share.material())
    }

    /// Generate the key of a guard version and keep it. The caller then
    /// publishes its commitment.
    pub fn generate_guard(&self, version: PositiveU32) -> io::Result<[u8; 32]> {
        let material = Credential::generate().map_err(io::Error::other)?;
        let commitment = custody::guard_commitment(&material.0);
        self.store_guard(version, material)?;
        Ok(commitment)
    }

    /// Keep a guard version received from another holder. False when the
    /// key is not the one the record commits to.
    pub fn keep_guard(&self, key: &GuardKey, material: &[u8]) -> io::Result<bool> {
        if material.len() != 32 || key.commitment != Some(custody::guard_commitment(material)) {
            return Ok(false);
        }
        self.store_guard(key.version, Credential(material.to_vec()))?;
        Ok(true)
    }

    fn store_guard(&self, version: PositiveU32, material: Credential) -> io::Result<()> {
        let mut store = self.local.lock().unwrap();
        if let Some(dir) = &store.directory {
            self.write(
                dir,
                guard_file(dir, version),
                &guard_label(version),
                &material.0,
            )?;
        }
        store.guards.insert(version, Arc::new(Guard { material }));
        Ok(())
    }

    pub(super) fn guard(&self, version: PositiveU32) -> Option<Arc<Guard>> {
        let mut store = self.local.lock().unwrap();
        if let Some(guard) = store.guards.get(&version) {
            return Some(guard.clone());
        }
        let dir = store.directory.as_ref()?;
        let material = self.read(guard_file(dir, version), &guard_label(version))?;
        let guard = Arc::new(Guard {
            material: Credential(material.to_vec()),
        });
        store.guards.insert(version, guard.clone());
        Some(guard)
    }

    /// The node holds the key that the record commits to.
    pub fn holds_guard(&self, key: &GuardKey) -> bool {
        self.guard(key.version)
            .is_some_and(|g| key.commitment == Some(custody::guard_commitment(&g.material.0)))
    }

    /// The copy of a guard version for one version of the guard recipient.
    pub fn guard_copy(
        &self,
        cluster: &[u8; 32],
        version: PositiveU32,
        recipient: &datamodel::control::RecipientEntry,
    ) -> Option<SealedCopy> {
        custody::seal_guard_copy(
            recipient,
            cluster,
            version,
            &self.guard(version)?.material.0,
        )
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
        keys: &[CustodialKey],
        pairs: &[CustodianPair],
        guards: &[GuardKey],
    ) -> KeyMaterialStatus {
        let mut status = KeyMaterialStatus {
            guard_keys: guards
                .iter()
                .filter(|g| self.holds_guard(g))
                .map(|g| g.id)
                .collect(),
            private_keys: vec![],
            leader_shares: vec![],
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
            if points.contains_key(&pair.leader_point) {
                status.leader_shares.push(pair.id)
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
        let data = self.read(filename(store.directory.as_ref()?, point), &point)?;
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

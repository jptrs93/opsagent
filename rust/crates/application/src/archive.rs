//! One object storage target per configured tenant. The secondary uploads
//! directly. Only verified content may be confirmed in the registry.
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt::Debug, io, sync::Mutex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub size: u64,
    pub sha256: [u8; 32],
}

pub struct Destination {
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

// The signed URL and headers authorize an upload.
impl Debug for Destination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Destination").finish_non_exhaustive()
    }
}

#[async_trait::async_trait]
pub trait Target: Debug + Send + Sync {
    async fn head(&self, key: &str) -> io::Result<Option<Object>>;
    fn presign_put(&self, key: &str, expected: &Object) -> io::Result<Destination>;
}

/// Test target. A successful PUT has the same size and checksum the
/// primary authorized. Only the digest and size are needed by HEAD.
#[derive(Debug, Default)]
pub struct Memory {
    objects: Mutex<BTreeMap<String, Object>>,
    grants: Mutex<BTreeMap<String, Object>>,
}
impl Memory {
    pub fn put(&self, url: &str, bytes: &[u8]) -> io::Result<()> {
        let key = url
            .strip_prefix("memory://")
            .ok_or(io::ErrorKind::InvalidInput)?;
        let object = Object {
            size: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        };
        if self.grants.lock().unwrap().get(key) != Some(&object) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.objects.lock().unwrap().insert(key.to_owned(), object);
        Ok(())
    }
}
#[async_trait::async_trait]
impl Target for Memory {
    async fn head(&self, key: &str) -> io::Result<Option<Object>> {
        Ok(self.objects.lock().unwrap().get(key).cloned())
    }
    fn presign_put(&self, key: &str, expected: &Object) -> io::Result<Destination> {
        self.grants
            .lock()
            .unwrap()
            .insert(key.to_owned(), expected.clone());
        Ok(Destination {
            url: format!("memory://{key}"),
            headers: BTreeMap::new(),
        })
    }
}

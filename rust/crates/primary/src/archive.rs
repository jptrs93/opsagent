//! The worker archive uses the host store or its own bucket.
//! Replace the client when a new settings version is published. Never
//! hold the lock while waiting for S3.
use blocklog::TenantId;
use engine::{Engine, Result};
use runtime::{
    Credential, Host,
    archive::{ArchiveBucket, Destination, Object, Target},
    assets::Bucket,
};
use std::{
    io,
    sync::{Arc, RwLock},
};

#[derive(Debug, Default)]
pub(super) struct Archive(RwLock<Option<Arc<ArchiveBucket>>>);

impl Archive {
    pub(super) fn refresh(&self, engine: &Engine, tenant: TenantId, host: &impl Host) {
        let current = match Self::resolve(engine, tenant, host) {
            Ok(bucket) => bucket,
            Err(e) => {
                log::warn!(target: "opendeploy", "Worker archive unavailable: {e}");
                None
            }
        };
        *self.0.write().unwrap() = current;
    }

    fn resolve(
        engine: &Engine,
        tenant: TenantId,
        host: &impl Host,
    ) -> Result<Option<Arc<ArchiveBucket>>> {
        let Some(b) = engine.archive_bucket()? else {
            return Ok(None);
        };
        let bucket = Bucket {
            endpoint: b.endpoint,
            region: b.region,
            name: b.name,
            prefix: b.prefix,
            access_key: b.access_key,
            secret: Credential(runtime::leader::open(
                engine,
                tenant,
                host,
                b.secret.0,
                &b.secret.1,
            )?),
        };
        Ok(Some(Arc::new(ArchiveBucket::new(bucket)?)))
    }

    fn current(&self) -> io::Result<Arc<ArchiveBucket>> {
        self.0
            .read()
            .unwrap()
            .clone()
            .ok_or_else(|| io::Error::other("worker archive unavailable"))
    }
}

#[async_trait::async_trait]
impl Target for Archive {
    async fn head(&self, key: &str) -> io::Result<Option<Object>> {
        self.current()?.head(key).await
    }

    fn presign_put(&self, key: &str, expected: &Object) -> io::Result<Destination> {
        self.current()?.presign_put(key, expected)
    }
}

//! Admission of settings writes and publication of committed backup settings.
use datamodel::entities::core::SystemConfig;
use engine::law;
use engine::{Change, Engine, EntityView, Error, Operation, Result};

/// A session changes the settings by an update alone.
pub(super) fn admit(engine: &Engine, operation: &Operation) -> Result<()> {
    for change in &operation.changes {
        let Change::Update {
            entity: EntityView::SystemConfig(new),
            ..
        } = change
        else {
            continue;
        };
        let committed = engine.latest_view::<SystemConfig>(1)?.and_then(|v| v.value);
        if committed.as_ref().is_none_or(|c| {
            c.unredacted().settings().host() != new.unredacted().settings().host()
                || c.redacted().settings().host() != new.redacted().settings().host()
        }) {
            return Err(Error::Law(&law::SYSTEM_CONFIG_HOST_KIND_FIXED));
        }
    }
    Ok(())
}

/// The only mutable source is the committed settings row. References in
/// that row pin versions. A bucket error cannot fail block publication.
#[derive(Debug)]
pub(super) struct Backup {
    config: tokio::sync::watch::Sender<crate::backup::Config>,
    current: Option<engine::assets::Bucket>,
}

impl Backup {
    pub(super) fn new(config: tokio::sync::watch::Sender<crate::backup::Config>) -> Self {
        Self {
            config,
            current: None,
        }
    }

    pub(super) fn refresh(
        &mut self,
        tenant: blocklog::TenantId,
        engine: &Engine,
        host: &impl crate::Host,
    ) {
        use crate::{
            Credential,
            assets::{ArchiveBucket, Bucket},
            backup::Config,
        };
        let resolve = |b: &engine::assets::Bucket| -> Result<Config> {
            let secret = Credential(crate::secrets::leader::open(
                engine,
                tenant,
                host,
                b.secret.0,
                &b.secret.1,
            )?);
            let bucket = ArchiveBucket::new(Bucket {
                endpoint: b.endpoint.clone(),
                region: b.region.clone(),
                name: b.name.clone(),
                prefix: b.prefix.clone(),
                access_key: b.access_key.clone(),
                secret,
            })?;
            Ok(Config::Enabled(std::sync::Arc::new(bucket)))
        };
        // An unrelated settings change must not cancel an upload or reset
        // the inventory. Keep only the sealed reference for comparison.
        let config = match engine.backup_bucket() {
            Ok(Some(b)) if self.current.as_ref() == Some(&b) => return,
            Ok(Some(b)) => resolve(&b).inspect(|_| self.current = Some(b)),
            Ok(None) => Ok(Config::Disabled),
            Err(e) => Err(e),
        };
        if !matches!(config, Ok(Config::Enabled(_))) {
            self.current = None;
        }
        self.config
            .send_replace(config.unwrap_or_else(|e| Config::Unavailable(e.to_string())));
    }
}

/// Only a dedicated self-hosted primary exposes physical backup progress.
/// The uploader tracks byte offsets, the viewer counts complete outer blocks.
pub(super) struct Progress {
    pub tenant: blocklog::TenantId,
    pub log: std::sync::Arc<blocklog::Physical>,
    pub updates: tokio::sync::watch::Receiver<crate::backup::Status>,
}

impl Progress {
    pub(super) fn read(&mut self) -> datamodel::wire::BackupStatus {
        let status = self.updates.borrow_and_update().clone();
        let local = self.log.durable();
        let millis = |t: std::time::SystemTime| {
            t.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
        };
        datamodel::wire::BackupStatus {
            configured: status.configured,
            running: status.running,
            in_sync: status.running && local == status.uploaded && status.upload_error.is_none(),
            last_sync_at: status.last_upload.map(millis),
            error: status
                .upload_error
                .or(status.compaction_error)
                .unwrap_or_default(),
            asset_pending: 0,
            asset_target_s3: false,
            asset_error: String::new(),
            asset_keep_local: false,
            db_size_bytes: local,
            local_block_seq: self.log.blocks_through(local) as i64,
            remote_block_seq: self.log.blocks_through(status.uploaded) as i64,
            format: 1,
            other_formats: vec![],
            files: status.files as u32,
            last_compaction_at: status.last_compaction.map(millis),
        }
    }
}

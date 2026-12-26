//! The application stores bytes first. Registration and attachment are
//! separate writes so neither bucket I/O nor upload buffers enter the engine.
use crate::{
    Caller, Engine, Error, Mutation, Result, WriteContext,
    operations::system,
    permissions::{State, internal_key},
    series::ASSET_CONTENT,
};
use crate::{hold, law};
use datamodel::views::{
    core as view, redacted::ClusterSettingsHostView as Host, redacted::ClusterSettingsView,
};
use datamodel::{entities::core::*, protocols::StoredContent};

#[derive(Debug, PartialEq, Eq)]
pub struct Bucket {
    pub endpoint: String,
    pub region: String,
    pub name: String,
    pub prefix: String,
    pub access_key: String,
    pub secret: (u64, CustodialSealed),
}

/// Held by the application across the storage operation.
#[derive(Debug)]
pub struct Upload {
    caller: Caller,
    config: Option<PositiveU32>,
    archive: Option<AssetArchive>,
    keep_local: bool,
}

impl Upload {
    pub fn keep_local(&self) -> bool {
        self.keep_local
    }
}

fn backup<'a>(settings: &ClusterSettingsView<&'a [u8]>) -> Option<view::BackupOnView<&'a [u8]>> {
    if let Host::SelfHosted(h) = settings.host()
        && let view::SelfHostedBackupView::BackupOn(b) = h.backup()
    {
        return Some(b);
    }
    None
}

impl Engine {
    pub(crate) fn string_setting(&self, s: view::StringSettingView<&[u8]>) -> Result<String> {
        match s.value() {
            view::StringSettingValueView::String(value) => Ok(value.to_owned()),
            view::StringSettingValueView::PlainValueRef(r) => self
                .version_view::<PlainValue>(r.plain_value_id(), r.version().0)?
                .and_then(|v| v.value)
                .map(|v| v.redacted().value().to_owned())
                .ok_or(Error::Unavailable),
        }
    }

    fn asset_bucket(&self, settings: ClusterSettingsView<&[u8]>) -> Result<Option<Bucket>> {
        let (target, path) = match settings.assets() {
            view::ClusterSettingsAssetsView::S3Target(t) => (t, t.path()),
            view::ClusterSettingsAssetsView::HostStore(_) => {
                let Some(b) = backup(&settings) else {
                    return Ok(None);
                };
                (b.target(), b.assets_path())
            }
        };
        self.resolve_bucket(target, path).map(Some)
    }

    pub fn backup_bucket(&self) -> Result<Option<Bucket>> {
        let Some(c) = self
            .latest_view::<SystemConfig>(1)?
            .and_then(|row| row.value)
        else {
            return Ok(None);
        };
        backup(&c.redacted().settings())
            .map(|b| self.resolve_bucket(b.target(), b.target().path()))
            .transpose()
    }

    pub fn archive_bucket(&self) -> Result<Option<Bucket>> {
        let Some(c) = self.latest_view::<SystemConfig>(1)?.and_then(|c| c.value) else {
            return Ok(None);
        };
        let hidden = c.redacted();
        let settings = hidden.settings();
        let view::ClusterSettingsArchiveView::ArchiveOn(on) = settings.archive() else {
            return Ok(None);
        };
        let (target, path) = match on.store() {
            view::ArchiveOnStoreView::S3Target(t) => (t, t.path()),
            view::ArchiveOnStoreView::HostStore(_) => {
                let Some(b) = backup(&settings) else {
                    return Ok(None);
                };
                (b.target(), b.archive_path())
            }
        };
        self.resolve_bucket(target, path).map(Some)
    }

    fn resolve_bucket(
        &self,
        target: view::S3TargetView<&[u8]>,
        path: view::StringSettingView<&[u8]>,
    ) -> Result<Bucket> {
        let r = target.secret_access_key().ok_or(Error::Unavailable)?;
        Ok(Bucket {
            endpoint: self.string_setting(target.endpoint())?,
            region: self.string_setting(target.region())?,
            name: self.string_setting(target.bucket())?,
            access_key: self.string_setting(target.access_key_id())?,
            secret: (r.secret_id(), self.setting_secret(&r.owned())?),
            prefix: self.string_setting(path)?,
        })
    }

    pub fn setting_secret(&self, r: &SecretRef) -> Result<CustodialSealed> {
        let secret = self
            .version_view::<Secret>(r.secret_id, r.version.0)?
            .and_then(|v| v.value)
            .filter(|s| {
                let visible = s.unredacted();
                !internal_key(visible.space_id(), visible.key())
            })
            .ok_or(Error::Unavailable)?;
        Ok(secret
            .redacted()
            .sealed()
            .ok_or(Error::Unavailable)?
            .to_owned_record()?)
    }

    pub fn authorize_upload(&self, caller: Caller, now: i64) -> Result<()> {
        State::Committed(self)
            .authorize_upload(caller, now)
            .map(|_| ())
    }

    pub fn prepare_upload(&self, caller: Caller, now: i64) -> Result<(Upload, Option<Bucket>)> {
        State::Committed(self).authorize_upload(caller, now)?;
        let config = self.latest_view::<SystemConfig>(1)?;
        let mut upload = Upload {
            caller,
            config: config.as_ref().map(|v| v.metadata.authorship.version),
            archive: None,
            keep_local: true,
        };
        let mut bucket = None;
        if let Some(c) = config.and_then(|v| v.value) {
            let hidden = c.redacted();
            let settings = hidden.settings();
            let keep = match settings.host() {
                Host::SelfHosted(h) => State::Committed(self).setting(h.keep_local_copy())?,
                Host::ManagedHost(_) => false,
            };
            bucket = self.asset_bucket(settings)?;
            if bucket.is_some() {
                upload.archive = Some(AssetArchive {
                    settings_version: upload.config.unwrap(),
                });
                upload.keep_local = keep;
            }
        }
        Ok((upload, bucket))
    }

    pub fn register_asset_content(
        &mut self,
        caller: Caller,
        now: i64,
        upload: Upload,
        storage_key: String,
        sha256: [u8; 32],
        size_bytes: u64,
    ) -> Result<StoredContent> {
        self.write(now, |w| {
            if caller != upload.caller {
                return Err(Error::Denied);
            }
            let expiry = State::Writer(w).authorize_upload(caller, now)?;
            if w.latest_view::<SystemConfig>(1)?
                .map(|v| v.metadata.authorship.version)
                != upload.config
            {
                return Err(Error::Request("settings changed during upload"));
            }
            let (session_kind, session_id) = match caller {
                Caller::UserSession(id) => (UploadSessionKind::User, id),
                Caller::AgentSession(id) => (UploadSessionKind::Agent, id),
                Caller::InstanceSession(id) => (UploadSessionKind::Instance, id),
                _ => unreachable!(),
            };
            let content_id = w.next_id(ASSET_CONTENT);
            let expires_at = expiry.min(now.saturating_add(24 * 3_600_000));
            let content = AssetContent::from(LogicalAssetContent {
                id: content_id,
                storage_key: NonEmptyString(storage_key),
                sha256,
                size_bytes,
                archive: upload.archive,
                state: AssetContentState::Unclaimed(Unclaimed {
                    session_kind,
                    session_id,
                    expires_at,
                }),
            });
            let delta = w.prepare_changes([Mutation::Create(content.into())])?;
            w.apply(w.leader_header(system::REGISTER_ASSET_CONTENT), None, delta)?;
            Ok(StoredContent {
                content_id,
                sha256,
                size_bytes,
                expires_at,
            })
        })
    }

    /// Called only after authorizing the exact asset version.
    pub fn asset_content(&self, asset: Asset) -> Result<(AssetContent, Option<Bucket>)> {
        let content = self
            .latest_view::<AssetContent>(asset.unredacted.content_id)?
            .and_then(|v| v.value)
            .ok_or(Error::Unavailable)?;
        if !matches!(
            content.unredacted().state(),
            view::AssetContentStateView::Attached(_)
        ) {
            return Err(Error::Denied);
        }
        let bucket = if let Some(archive) = content.redacted().archive() {
            let config = self
                .version_view::<SystemConfig>(1, archive.settings_version().0)?
                .and_then(|v| v.value)
                .ok_or(Error::Unavailable)?;
            self.asset_bucket(config.redacted().settings())?
        } else {
            None
        };
        Ok((content.to_owned_record()?, bucket))
    }
}

impl WriteContext<'_> {
    pub(crate) fn claim_asset(&self, id: u64, caller: Caller) -> Result<Mutation> {
        let mut content = self
            .view()
            .latest::<AssetContent>(id)?
            .ok_or(Error::Denied)?;
        let AssetContentState::Unclaimed(u) = &content.unredacted.state else {
            return Err(Error::Denied);
        };
        let expected = match u.session_kind {
            UploadSessionKind::User => Caller::UserSession(u.session_id),
            UploadSessionKind::Agent => Caller::AgentSession(u.session_id),
            UploadSessionKind::Instance => Caller::InstanceSession(u.session_id),
        };
        if caller != expected || self.now >= u.expires_at {
            return Err(Error::Denied);
        }
        content.unredacted.state = AssetContentState::Attached(Attached {});
        self.put(content)
    }
}

pub(crate) fn validate(
    v: &view::AssetContentView,
    before: Option<&view::AssetContentView>,
) -> Result<()> {
    match before {
        Some(old) => {
            hold(
                old.redacted().storage_key() == v.redacted().storage_key(),
                &law::ASSET_CONTENT_FIXED_CONTENT,
            )?;
            if old.redacted() != v.redacted() {
                return Err(Error::Invalid("asset content archive changed"));
            }
        }
        None => {
            let key = v.redacted().storage_key();
            if key.len() != 64
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(Error::Invalid("storage key is not a digest"));
            }
        }
    }
    visible_transition_view(&v.unredacted(), before.map(|old| old.unredacted()).as_ref())
}

pub(crate) fn visible_transition(
    v: &datamodel::partitions::unredacted::AssetContent,
    before: Option<&datamodel::partitions::unredacted::AssetContent>,
) -> Result<()> {
    use AssetContentState::*;
    match (before, &v.state) {
        (None, Unclaimed(_)) => Ok(()),
        (Some(old), Attached(_)) if matches!(old.state, Unclaimed(_)) => hold(
            old.sha256 == v.sha256 && old.size_bytes == v.size_bytes,
            &law::ASSET_CONTENT_FIXED_CONTENT,
        ),
        _ => Err(Error::Law(&law::ASSET_CONTENT_LIFECYCLE)),
    }
}

pub(crate) fn visible_transition_view(
    v: &datamodel::views::unredacted::AssetContentView<&[u8]>,
    before: Option<&datamodel::views::unredacted::AssetContentView<&[u8]>>,
) -> Result<()> {
    use view::AssetContentStateView::*;
    match (before, v.state()) {
        (None, Unclaimed(_)) => Ok(()),
        (Some(old), Attached(_)) if matches!(old.state(), Unclaimed(_)) => hold(
            old.sha256() == v.sha256() && old.size_bytes() == v.size_bytes(),
            &law::ASSET_CONTENT_FIXED_CONTENT,
        ),
        _ => Err(Error::Law(&law::ASSET_CONTENT_LIFECYCLE)),
    }
}

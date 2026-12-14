//! The application stores bytes first. Registration and attachment are
//! separate writes so neither bucket I/O nor upload buffers enter the engine.
use crate::{
    Caller, Engine, Error, Mutation, Result, WriteContext,
    operations::system,
    permissions::{State, internal_secret},
    series::ASSET_CONTENT,
};
use datamodel::{block::EventHeaderSession, entities::core::*, protocols::StoredContent};

#[derive(Debug, PartialEq, Eq)]
pub struct Bucket {
    pub endpoint: String,
    pub region: String,
    pub name: String,
    pub prefix: String,
    pub access_key: String,
    pub secret: (u64, SealedSecret),
}

/// Held by the application across the storage operation.
#[derive(Debug)]
pub struct Upload {
    caller: Caller,
    config: Option<PositiveU32>,
    archive: Option<AssetArchive>,
}

impl Upload {
    pub fn keep_local(&self) -> bool {
        self.archive.as_ref().is_none_or(|a| a.keep_local_copy)
    }
}

impl Engine {
    pub(crate) fn string_setting(&self, s: StringSetting) -> Result<String> {
        match s.value {
            StringSettingValue::String(value) => Ok(value),
            StringSettingValue::PlainValueRef(r) => self
                .version::<PlainValue>(r.plain_value_id, r.version.0)?
                .and_then(|v| v.value)
                .map(|v| v.value)
                .ok_or(Error::Unavailable),
        }
    }

    fn asset_bucket(&self, settings: ClusterSettings) -> Result<Bucket> {
        let b = settings.backup;
        let a = settings.large_assets;
        let (endpoint, region, name, access_key, secret) =
            if State::Committed(self).setting(a.use_separate_s3)? {
                (
                    a.s3_endpoint,
                    a.s3_region,
                    a.s3_bucket,
                    a.s3_access_key_id,
                    a.s3_secret_access_key,
                )
            } else {
                (
                    b.s3_endpoint,
                    b.s3_region,
                    b.s3_bucket,
                    b.s3_access_key_id,
                    b.s3_secret_access_key,
                )
            };
        self.resolve_bucket(endpoint, region, name, access_key, secret, a.s3_path)
    }

    /// Trusted host lookup at one committed head. All setting references
    /// are version pins. The host unseals the key outside of the engine.
    pub fn backup_bucket(&self) -> Result<Option<Bucket>> {
        let Some(settings) = self
            .latest::<SystemConfig>(1)?
            .and_then(|v| v.value)
            .map(|v| v.settings.backup)
        else {
            return Ok(None);
        };
        if !State::Committed(self).setting(settings.enabled)? {
            return Ok(None);
        }
        self.resolve_bucket(
            settings.s3_endpoint,
            settings.s3_region,
            settings.s3_bucket,
            settings.s3_access_key_id,
            settings.s3_secret_access_key,
            settings.s3_path,
        )
        .map(Some)
    }

    /// The archive shares the backup credentials, but writes under its
    /// own path. A version pin gives both lookups the same committed view.
    pub fn archive_bucket(&self) -> Result<Option<Bucket>> {
        let Some(settings) = self
            .latest::<SystemConfig>(1)?
            .and_then(|c| c.value)
            .map(|c| c.settings)
        else {
            return Ok(None);
        };
        let state = State::Committed(self);
        let b = settings.backup;
        if !state.setting(b.enabled)? || !state.setting(settings.archive.enabled)? {
            return Ok(None);
        }
        self.resolve_bucket(
            b.s3_endpoint,
            b.s3_region,
            b.s3_bucket,
            b.s3_access_key_id,
            b.s3_secret_access_key,
            settings.archive.s3_path,
        )
        .map(Some)
    }

    fn resolve_bucket(
        &self,
        endpoint: StringSetting,
        region: StringSetting,
        name: StringSetting,
        access_key: StringSetting,
        secret: Option<SecretRef>,
        path: StringSetting,
    ) -> Result<Bucket> {
        let r = secret.ok_or(Error::Unavailable)?;
        let sealed = self
            .version::<Secret>(r.secret_id, r.version.0)?
            .and_then(|v| v.value)
            .filter(|s| !internal_secret(s))
            .and_then(|s| s.sealed)
            .ok_or(Error::Unavailable)?;
        Ok(Bucket {
            endpoint: self.string_setting(endpoint)?,
            region: self.string_setting(region)?,
            name: self.string_setting(name)?,
            access_key: self.string_setting(access_key)?,
            secret: (r.secret_id, sealed),
            prefix: self.string_setting(path)?,
        })
    }

    pub fn authorize_upload(&self, caller: Caller, now: i64) -> Result<()> {
        State::Committed(self)
            .authorize_upload(caller, now)
            .map(|_| ())
    }

    pub fn prepare_upload(&self, caller: Caller, now: i64) -> Result<(Upload, Option<Bucket>)> {
        State::Committed(self).authorize_upload(caller, now)?;
        let config = self.latest::<SystemConfig>(1)?;
        let mut upload = Upload {
            caller,
            config: config.as_ref().map(|v| v.metadata.authorship.version),
            archive: None,
        };
        let mut bucket = None;
        if let Some(settings) = config.and_then(|v| v.value).map(|c| c.settings)
            && State::Committed(self).setting(settings.backup.enabled.clone())?
        {
            upload.archive = Some(AssetArchive {
                settings_version: upload.config.unwrap(),
                keep_local_copy: State::Committed(self)
                    .setting(settings.large_assets.keep_local_copy.clone())?,
            });
            bucket = Some(self.asset_bucket(settings)?);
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
            if w.latest::<SystemConfig>(1)?
                .map(|v| v.metadata.authorship.version)
                != upload.config
            {
                return Err(Error::Invalid("settings changed during upload"));
            }
            let (session_kind, session_id) = match caller {
                Caller::UserSession(id) => (UploadSessionKind::User, id),
                Caller::AgentSession(id) => (UploadSessionKind::Agent, id),
                Caller::InstanceSession(id) => (UploadSessionKind::Instance, id),
                _ => unreachable!(),
            };
            let content_id = w.next_id(ASSET_CONTENT);
            let expires_at = expiry.min(now.saturating_add(24 * 3_600_000));
            let content = AssetContent {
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
            };
            let delta = w.prepare_changes([Mutation::Create(content.into())])?;
            w.apply(
                w.primary_header(system::REGISTER_ASSET_CONTENT),
                None,
                delta,
            )?;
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
            .latest::<AssetContent>(asset.content_id)?
            .and_then(|v| v.value)
            .ok_or(Error::Unavailable)?;
        if !matches!(content.state, AssetContentState::Attached(_)) {
            return Err(Error::Denied);
        }
        let bucket = if let Some(archive) = &content.archive {
            let config = self
                .version::<SystemConfig>(1, archive.settings_version.0)?
                .and_then(|v| v.value)
                .ok_or(Error::Unavailable)?;
            Some(self.asset_bucket(config.settings)?)
        } else {
            None
        };
        Ok((content, bucket))
    }
}

impl WriteContext<'_> {
    pub(crate) fn claim_asset(
        &self,
        id: u64,
        session: Option<&EventHeaderSession>,
    ) -> Result<Mutation> {
        let mut content = self
            .view()
            .latest::<AssetContent>(id)?
            .ok_or(Error::Denied)?;
        let AssetContentState::Unclaimed(u) = &content.state else {
            return Err(Error::Denied);
        };
        let expected = match u.session_kind {
            UploadSessionKind::User => EventHeaderSession::UserSessionId(u.session_id),
            UploadSessionKind::Agent => EventHeaderSession::AgentSessionId(u.session_id),
            UploadSessionKind::Instance => EventHeaderSession::InstanceSessionId(u.session_id),
        };
        if session != Some(&expected) || self.now >= u.expires_at {
            return Err(Error::Denied);
        }
        content.state = AssetContentState::Attached(Attached {});
        self.put(content)
    }
}

pub(crate) fn validate(v: &AssetContent, before: Option<&AssetContent>) -> Result<()> {
    use AssetContentState::*;
    match (before, &v.state) {
        (None, Unclaimed(_))
            if v.storage_key.0.len() == 64
                && v.storage_key
                    .0
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
        {
            Ok(())
        }
        (Some(old), Attached(_))
            if matches!(old.state, Unclaimed(_))
                && old.storage_key == v.storage_key
                && old.sha256 == v.sha256
                && old.size_bytes == v.size_bytes
                && old.archive == v.archive =>
        {
            Ok(())
        }
        _ => Err(Error::Invalid("invalid asset content transition")),
    }
}

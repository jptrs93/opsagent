// @generated from datamodel/entities/core/system_config.dm. Do not edit.

use super::{PlainValueRef, SecretRef, SingletonId};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SystemConfig {
    pub id: SingletonId,
    pub settings: ClusterSettings,
    pub network_ula_prefix: [u8; 6],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterSettings {
    pub http_web: HttpWebSettings,
    pub https_web: HttpsWebSettings,
    pub cluster: ClusterListenSettings,
    pub repo: RepoSettings,
    pub backup: BackupSettings,
    pub large_assets: LargeAssetsSettings,
    pub auth: AuthSettings,
    pub archive: ArchiveSettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HttpWebSettings {
    pub enabled: BoolSetting,
    pub listen: StringSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HttpsWebSettings {
    pub enabled: BoolSetting,
    pub listen: StringSetting,
    pub tls_self_managed: BoolSetting,
    pub tls_cert_pem: Option<SecretRef>,
    pub acme_hosts: StringSetting,
    pub acme_email: StringSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterListenSettings {
    pub listen: StringSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoSettings {
    pub github_token: Option<SecretRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BackupSettings {
    pub enabled: BoolSetting,
    pub s3_access_key_id: StringSetting,
    pub s3_secret_access_key: Option<SecretRef>,
    pub s3_bucket: StringSetting,
    pub s3_path: StringSetting,
    pub s3_region: StringSetting,
    pub s3_endpoint: StringSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LargeAssetsSettings {
    pub use_separate_s3: BoolSetting,
    pub s3_access_key_id: StringSetting,
    pub s3_secret_access_key: Option<SecretRef>,
    pub s3_bucket: StringSetting,
    pub s3_path: StringSetting,
    pub s3_region: StringSetting,
    pub s3_endpoint: StringSetting,
    pub keep_local_copy: BoolSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuthSettings {
    pub password_login_enabled: BoolSetting,
    pub require_passkey: BoolSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ArchiveSettings {
    pub enabled: BoolSetting,
    pub s3_path: StringSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StringSetting {
    pub value: StringSettingValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StringSettingValue {
    String(String),
    PlainValueRef(PlainValueRef),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BoolSetting {
    pub value: BoolSettingValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BoolSettingValue {
    Bool(bool),
    PlainValueRef(PlainValueRef),
}

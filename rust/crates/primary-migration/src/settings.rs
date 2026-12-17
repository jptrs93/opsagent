//! The settings of the cluster, as the host and the stores they name.
//!
//! A Rust primary opens the secret of a setting with its master, which
//! seals a system secret alone, and the settings of a Go primary name
//! secrets of a space. A secret of a space the settings alone name is a
//! system secret in the new history, from its first version. A secret a
//! deployment names too stays in its space: the versions of the settings
//! leave it out, and the last block copies the value to a system secret
//! and states a version of the settings that names the copy.
use crate::{
    Result,
    convert::{Converter, create},
    deployment::{PLAIN_VALUE, SECRET},
    history::DEPLOYMENT,
    schema::{self as old, core_entity::Value},
    source,
};
use datamodel::{
    block::{AuthorKind, EventHeader, MutationKind, WriteEvent},
    entities::core::*,
    operation_id::{client, system},
    operations::EntityType,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    net::{IpAddr, SocketAddr},
};

const INTERNAL: &str = "internal.";

/// How a version of the settings states the secrets it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    /// As the Go primary stated them.
    Stated,
    /// A version of the history, which names no secret of a space.
    History,
    /// The version of the last block, which names the copies.
    Closing,
}

/// A version of a secret of a space the last block copied to a system
/// secret, because the settings at the cut and a deployment both name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Copied {
    pub source: u64,
    pub source_version: u32,
    pub copy: u64,
    pub version: u32,
}

#[derive(Debug, Default)]
pub(crate) struct SettingSecrets {
    /// Each version of the settings the Go primary stated, in order.
    stated: Vec<old::SystemConfig>,
    /// The space and the names of each secret of the source.
    secrets: HashMap<u64, (u64, Vec<String>)>,
    /// The deployments that name each secret.
    workloads: HashMap<u64, HashSet<u64>>,
    /// The secrets of a space the settings alone name.
    pub(crate) system: HashSet<u64>,
    /// The secrets of a space the settings and a deployment name.
    pub(crate) shared: HashSet<u64>,
    /// The seal the Go primary gave each version of a shared secret.
    pub(crate) seals: HashMap<(u64, u32), old::SealedSecret>,
    copies: BTreeMap<(u64, u32), (u64, u32)>,
    /// Whether the last block states a version of the settings.
    closing: bool,
    /// The header of the last write of the settings in the source.
    pub(crate) author: Option<EventHeader>,
}

/// The secrets a deployment names: in its environment and as the
/// certificate of a route.
fn workload_secrets(d: &old::Deployment) -> Vec<u64> {
    use old::{
        cert_source::Value as Cert, env_var::Value as Env, ingress_config::Value as Config,
        workload::Value as Workload,
    };
    let Some(spec) = &d.spec else {
        return vec![];
    };
    let mut ids = vec![];
    if let Some(Workload::Container(c)) = spec.workload.as_ref().and_then(|w| w.value.as_ref()) {
        for variable in c.runtime.iter().flat_map(|r| r.env_vars.values()) {
            if let Some(Env::Secret(s)) = &variable.value {
                ids.extend(s.secret.as_ref().map(|r| r.secret_id));
            }
        }
    }
    for route in spec.networking.iter().flat_map(|n| &n.ingress) {
        let Some(Config::Https(https)) = route.config.as_ref().and_then(|c| c.value.as_ref())
        else {
            continue;
        };
        if let Some(Cert::Secret(s)) = https.cert_source.as_ref().and_then(|s| s.value.as_ref()) {
            ids.extend(s.secret.as_ref().map(|r| r.secret_id));
        }
    }
    ids
}

impl SettingSecrets {
    pub(crate) fn note(&mut self, m: &source::Mutation) {
        match &m.value {
            Some(Value::SystemConfig(x)) => self.stated.push(x.clone()),
            Some(Value::Secret(x)) => {
                let (_, names) = self
                    .secrets
                    .entry(m.entity_id)
                    .or_insert((x.space_id, vec![]));
                let name = x.fs.as_ref().map(|fs| fs.key.clone()).unwrap_or_default();
                if names.last() != Some(&name) {
                    names.push(name);
                }
            }
            Some(Value::Deployment(d)) => {
                for secret in workload_secrets(d) {
                    self.workloads
                        .entry(secret)
                        .or_default()
                        .insert(m.entity_id);
                }
            }
            _ => {}
        }
    }
}

fn secret_pins(config: LogicalSystemConfig) -> BTreeSet<(u64, u32)> {
    let mut pins = BTreeSet::new();
    engine::settings_pins(&SystemConfig::from(config), |series, id, version| {
        if series == EntityType::Secret as u32 {
            pins.insert((id, version.0));
        }
    });
    pins
}

fn listener(stated: &str) -> Result<ListenAddress> {
    if let Some(port) = stated.strip_prefix(':') {
        return Ok(ListenAddress {
            address: ListenAddressAddress::AnyAddress(AnyAddress {}),
            port: Port(port.parse::<u16>().map_err(|_| "invalid listener")?.into()),
        });
    }
    let at: SocketAddr = stated
        .parse()
        .map_err(|_| "listener must bind an IP address")?;
    Ok(ListenAddress {
        address: match at.ip() {
            IpAddr::V4(ip) => ListenAddressAddress::IPv4Address(IPv4Address {
                octets: ip.octets(),
            }),
            IpAddr::V6(ip) => ListenAddressAddress::IPv6Address(IPv6Address {
                octets: ip.octets(),
            }),
        },
        port: Port(at.port().into()),
    })
}

impl Converter<'_> {
    /// A setting with no stated value holds the empty string.
    fn string_setting(&mut self, s: Option<old::StringSetting>) -> Result<StringSetting> {
        self.string_setting_or(s, "")
    }

    fn string_setting_or(
        &mut self,
        s: Option<old::StringSetting>,
        default: &str,
    ) -> Result<StringSetting> {
        use old::string_setting_value::Value;
        Ok(StringSetting {
            value: match s.and_then(|s| s.value).and_then(|v| v.value) {
                Some(Value::Literal(v)) => StringSettingValue::String(v),
                Some(Value::PlainValueRef(r)) => StringSettingValue::PlainValueRef(self.plain(r)?),
                None => StringSettingValue::String(default.into()),
            },
        })
    }

    /// A setting with no stated value is off.
    fn bool_setting(&mut self, s: Option<old::BoolSetting>) -> Result<BoolSetting> {
        use old::bool_setting_value::Value;
        Ok(BoolSetting {
            value: match s.and_then(|s| s.value).and_then(|v| v.value) {
                Some(Value::Literal(v)) => BoolSettingValue::Bool(v),
                Some(Value::PlainValueRef(r)) => BoolSettingValue::PlainValueRef(self.plain(r)?),
                None => BoolSettingValue::Bool(false),
            },
        })
    }

    /// The secret a setting names at a stage. A secret the history leaves
    /// out is named at none.
    fn setting_secret(
        &mut self,
        r: Option<old::SecretRef>,
        stage: Stage,
    ) -> Result<Option<SecretRef>> {
        let Some(r) = r else {
            return Ok(None);
        };
        if self.history.dropped((SECRET, r.secret_id)) {
            return Ok(None);
        }
        let r = self.secret(r)?;
        let secrets = &self.setting_secrets;
        Ok(match stage {
            Stage::Stated => Some(r),
            Stage::History => (!secrets.shared.contains(&r.secret_id)).then_some(r),
            Stage::Closing => Some(match secrets.copies.get(&(r.secret_id, r.version.0)) {
                Some(&(secret_id, version)) => SecretRef {
                    secret_id,
                    version: PositiveU32(version),
                },
                None => r,
            }),
        })
    }

    /// Sorts the secrets of a space the settings name into those the
    /// settings alone name and those a deployment names too, once every
    /// block up to the cut is noted.
    pub(crate) fn sort_setting_secrets(&mut self) -> Result<()> {
        let mut named = BTreeSet::new();
        let mut last = BTreeSet::new();
        for stated in self.setting_secrets.stated.clone() {
            last = secret_pins(self.settings(stated, Stage::Stated)?);
            named.extend(last.iter().map(|pin| pin.0));
        }
        let (secrets, history) = (&mut self.setting_secrets, &self.history);
        let mut held: HashSet<String> = secrets
            .secrets
            .iter()
            .filter(|(id, (space, _))| *space == 0 && !history.dropped((SECRET, **id)))
            .flat_map(|(_, (_, names))| names.iter().cloned())
            .collect();
        for id in named {
            let (space, names) = &secrets.secrets[&id];
            if *space == 0 {
                continue;
            }
            let shared = secrets.workloads.get(&id).is_some_and(|deployments| {
                deployments
                    .iter()
                    .any(|d| !history.dropped((DEPLOYMENT, *d)))
            });
            // The copy of a shared secret takes the last name alone.
            let taken = if shared {
                &names[names.len() - 1..]
            } else {
                &names[..]
            };
            for name in taken {
                if name.starts_with(INTERNAL) {
                    return Err(format!(
                        "the settings name secret {id}, whose name starts with {INTERNAL}: a system secret of such a name is one the platform keeps"
                    )
                    .into());
                }
                if !held.insert(name.clone()) {
                    return Err(format!(
                        "the settings name secret {id}, whose name a system secret holds already"
                    )
                    .into());
                }
            }
            if shared {
                secrets.shared.insert(id);
            } else {
                secrets.system.insert(id);
            }
        }
        if last.iter().any(|pin| secrets.shared.contains(&pin.0)) {
            secrets.closing = true;
            self.final_settings += 1;
        }
        Ok(())
    }

    /// The events that close the history for the settings: a system secret
    /// that holds each version of a shared secret the settings at the cut
    /// name, and the version of the settings that names the copies. The
    /// author of the last write of the settings is the author of these.
    pub(crate) fn close_settings(&mut self, at: i64) -> Result<Vec<WriteEvent>> {
        if !self.setting_secrets.closing {
            return Ok(vec![]);
        }
        let stated = self.setting_secrets.stated.last().unwrap().clone();
        let pins = secret_pins(self.settings(stated.clone(), Stage::Stated)?);
        let author = self.setting_secrets.author.clone().unwrap();
        let user = author.author_kind == AuthorKind::User;
        let primary = self.primary;
        let header = |operation_id| EventHeader {
            author_time: at,
            operation_id,
            ..if user {
                author.clone()
            } else {
                EventHeader {
                    author_kind: AuthorKind::Node,
                    author: primary,
                    session: None,
                    author_time: at,
                    operation_id,
                }
            }
        };
        let mut next = 1 + *self
            .setting_secrets
            .secrets
            .keys()
            .filter(|id| !self.history.dropped((SECRET, **id)))
            .max()
            .unwrap();
        let mut held: HashMap<u64, (u64, u32)> = HashMap::new();
        let mut events = vec![];
        for (source, source_version) in pins {
            if !self.setting_secrets.shared.contains(&source) {
                continue;
            }
            let (copy, version) = *held
                .entry(source)
                .and_modify(|(_, version)| *version += 1)
                .or_insert_with(|| {
                    next += 1;
                    (next - 1, 1)
                });
            let seal = &self.setting_secrets.seals[&(source, source_version)];
            let sealed = match self.keys {
                Some(keys) => keys.seal(copy, None, &keys.value(source, seal)?)?,
                None => SecretSealed::PrimarySealed(PrimarySealed {
                    master_key_version: PositiveU32(seal.smk_version),
                    ciphertext: NonEmptyBytes(seal.ciphertext.clone()),
                    nonce: NonEmptyBytes(seal.nonce.clone()),
                }),
            };
            let name = self.setting_secrets.secrets[&source]
                .1
                .last()
                .unwrap()
                .clone();
            let mut change = create(
                Secret::from(LogicalSecret {
                    id: copy,
                    key: FileName(name),
                    space_id: None,
                    sealed: Some(sealed),
                    value: None,
                    directory_id: None,
                })
                .into(),
            );
            if version > 1 {
                change.header.kind = MutationKind::Update;
                change.header.version = version;
            }
            events.push(WriteEvent {
                header: header(if user {
                    client::SECRET_VALUE
                } else {
                    system::BOOTSTRAP_CLUSTER
                }),
                mutations: vec![change],
                signature: None,
            });
            self.setting_secrets
                .copies
                .insert((source, source_version), (copy, version));
            self.report.copied_secrets.push(Copied {
                source,
                source_version,
                copy,
                version,
            });
        }
        let mut change = create(SystemConfig::from(self.settings(stated, Stage::Closing)?).into());
        change.header.kind = MutationKind::Update;
        change.header.version = self.final_settings;
        events.push(WriteEvent {
            header: header(client::ENTITY_WRITES),
            mutations: vec![change],
            signature: None,
        });
        Ok(events)
    }

    /// The content of the plain value version a setting names.
    fn named(&self, r: &old::PlainValueRef) -> Result<&str> {
        self.pins
            .get(&(PLAIN_VALUE, r.plain_value_id))
            .and_then(|p| p.plain.get((r.version as usize).wrapping_sub(1)))
            .map(String::as_str)
            .ok_or_else(|| "a setting names a plain value version the history does not hold".into())
    }

    /// The value a setting holds, through the plain value it names.
    fn string(&self, s: &Option<old::StringSetting>) -> Result<String> {
        use old::string_setting_value::Value;
        Ok(
            match s
                .as_ref()
                .and_then(|s| s.value.as_ref())
                .and_then(|v| v.value.as_ref())
            {
                Some(Value::Literal(v)) => v.clone(),
                Some(Value::PlainValueRef(r)) => self.named(r)?.to_owned(),
                None => String::new(),
            },
        )
    }

    fn enabled(&self, s: &Option<old::BoolSetting>) -> Result<bool> {
        use old::bool_setting_value::Value;
        Ok(
            match s
                .as_ref()
                .and_then(|s| s.value.as_ref())
                .and_then(|v| v.value.as_ref())
            {
                Some(Value::Literal(v)) => *v,
                Some(Value::PlainValueRef(r)) => match self.named(r)?.trim() {
                    "1" | "t" | "T" | "true" | "TRUE" | "True" => true,
                    "0" | "f" | "F" | "false" | "FALSE" | "False" => false,
                    _ => {
                        return Err(
                            "a setting names a plain value that is not true or false".into()
                        );
                    }
                },
                None => false,
            },
        )
    }

    pub(crate) fn settings(
        &mut self,
        x: old::SystemConfig,
        stage: Stage,
    ) -> Result<LogicalSystemConfig> {
        let s = x.settings.ok_or("a system config of no settings")?;
        let (http, https) = (
            s.http_web.unwrap_or_default(),
            s.https_web.unwrap_or_default(),
        );
        let (backup, assets) = (
            s.backup.unwrap_or_default(),
            s.large_assets.unwrap_or_default(),
        );
        let archive = s.archive.unwrap_or_default();
        let tls;
        let listen;
        if self.enabled(&https.enabled)? {
            listen = listener(&self.string(&https.listen)?)?;
            tls = if let Some(bundle) = self.setting_secret(https.tls_cert_pem, stage)? {
                PublicListenerTls::CertificateSecret(CertificateSecret { bundle })
            } else if self.enabled(&https.tls_self_managed)? {
                PublicListenerTls::LocalCa(LocalCa {})
            } else {
                PublicListenerTls::Acme(Acme {
                    email: self.string_setting(https.acme_email)?,
                })
            };
        } else {
            listen = listener(&self.string(&http.listen)?)?;
            tls = PublicListenerTls::PlainHttp(PlainHttp {});
        }
        let cluster = listener(&self.string(&s.cluster.unwrap_or_default().listen)?)?;
        let host_backup = if self.enabled(&backup.enabled)? {
            SelfHostedBackup::BackupOn(BackupOn {
                target: S3Target {
                    access_key_id: self.string_setting(backup.s3_access_key_id)?,
                    secret_access_key: self.setting_secret(backup.s3_secret_access_key, stage)?,
                    bucket: self.string_setting(backup.s3_bucket)?,
                    path: self.string_setting(backup.s3_path)?,
                    region: self.string_setting(backup.s3_region)?,
                    endpoint: self.string_setting(backup.s3_endpoint)?,
                },
                assets_path: self.string_setting(assets.s3_path.clone())?,
                // The path the Go primary used when none was stated.
                archive_path: self.string_setting_or(archive.s3_path, "opendeploy/archive")?,
            })
        } else {
            SelfHostedBackup::BackupOff(BackupOff {})
        };
        let separate = self.enabled(&assets.use_separate_s3)?;
        let forever = || Retention {
            keep: RetentionKeep::Forever(Forever {}),
        };
        Ok(LogicalSystemConfig {
            id: SingletonId(x.id.try_into()?),
            settings: ClusterSettings {
                repo: RepoSettings {
                    github_token: self
                        .setting_secret(s.repo.unwrap_or_default().github_token, stage)?,
                },
                auth: AuthSettings {
                    require_passkey: self
                        .bool_setting(s.auth.unwrap_or_default().require_passkey)?,
                },
                archive: if self.enabled(&archive.enabled)? {
                    ClusterSettingsArchive::ArchiveOn(ArchiveOn {
                        store: ArchiveOnStore::HostStore(HostStore {}),
                    })
                } else {
                    ClusterSettingsArchive::ArchiveOff(ArchiveOff {})
                },
                host: ClusterSettingsHost::SelfHosted(SelfHosted {
                    public: PublicListener {
                        listen,
                        hostnames: self.string_setting(https.acme_hosts)?,
                        tls,
                    },
                    cluster: ClusterListener { listen: cluster },
                    backup: host_backup,
                    keep_local_copy: self.bool_setting(assets.keep_local_copy)?,
                }),
                assets: if separate {
                    ClusterSettingsAssets::S3Target(S3Target {
                        access_key_id: self.string_setting(assets.s3_access_key_id)?,
                        secret_access_key: self
                            .setting_secret(assets.s3_secret_access_key, stage)?,
                        bucket: self.string_setting(assets.s3_bucket)?,
                        path: self.string_setting(assets.s3_path)?,
                        region: self.string_setting(assets.s3_region)?,
                        endpoint: self.string_setting(assets.s3_endpoint)?,
                    })
                } else {
                    ClusterSettingsAssets::HostStore(HostStore {})
                },
                retention: RetentionPolicy {
                    configuration: forever(),
                    instances: forever(),
                    statuses: forever(),
                    logs: forever(),
                    metrics: forever(),
                },
            },
            network_ula_prefix: x
                .network_ula_prefix
                .as_slice()
                .try_into()
                .map_err(|_| "invalid network prefix")?,
            custody_suite: CustodySuite::Standard,
        })
    }
}

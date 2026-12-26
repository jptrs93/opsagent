//! The entity each stored value of the Go primary states in the new shapes.
use crate::{
    Result,
    convert::Converter,
    legacy::NOT_WRITTEN,
    schema::{self as old, core_entity::Value},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use datamodel::{
    entities::{core::*, reported::*},
    operations::Entity,
};

// The tag of a node profile in the source.
const NODE_PROFILE: u32 = 31;

/// A number of the source as the named case of the new enum.
macro_rules! case {
    ($value:expr, $source:ident => $target:ident { $($name:ident),+ $(,)? }) => {
        match old::$source::try_from($value) {
            $(Ok(old::$source::$name) => $target::$name,)+
            _ => return Err(format!(concat!(stringify!($source), " {}"), $value).into()),
        }
    };
}

/// As `case!`, with no case for the unspecified number.
macro_rules! optional_case {
    ($value:expr, $source:ident => $target:ident { $($name:ident),+ $(,)? }) => {
        match old::$source::try_from($value) {
            Ok(old::$source::Unspecified) => None,
            $(Ok(old::$source::$name) => Some($target::$name),)+
            _ => return Err(format!(concat!(stringify!($source), " {}"), $value).into()),
        }
    };
}

impl Converter<'_> {
    /// The entity of a stored value, and the asset content it brings into
    /// the history.
    pub(crate) fn entity(
        &mut self,
        id: u64,
        version: u32,
        value: Value,
        accepted_at: i64,
    ) -> Result<(Entity, Option<LogicalAssetContent>)> {
        let entity: Entity = match value {
            Value::Instance(x) => {
                let deployment = x.deployment.ok_or("an instance of no deployment")?;
                Instance {
                    id,
                    node_id: x.node_id,
                    instance_ordinal: x.instance_ordinal,
                    state: case!(x.state, InstanceTarget => InstanceTarget {
                        RunServing, Terminate, Finalized, RunStandby, RunDraining, Pending,
                    }),
                    deployment: DeploymentRef {
                        deployment_id: deployment.deployment_id,
                        version: PositiveU32(deployment.version),
                    },
                    pending_resource: optional_case!(x.pending_resource, PendingResource => PendingResource {
                        Memory, Cpu, NvidiaGpu,
                    }),
                    // An instance that ended before the ending was recorded
                    // states none.
                    ending: optional_case!(x.ending, InstanceEnding => InstanceEnding {
                        Confirmed, NeverPlaced, NodeEvicted,
                    })
                    .or((x.state == old::InstanceTarget::Finalized as i32)
                        .then_some(InstanceEnding::Confirmed)),
                }
                .into()
            }
            Value::Node(x) => {
                let node = self.node(id, &x)?;
                self.nodes.insert(id, (version, node.clone()));
                Node::from(node).into()
            }
            Value::PlainValue(x) => {
                let fs = x.fs.ok_or("a plain value of no name")?;
                PlainValue::from(LogicalPlainValue {
                    id,
                    key: FileName(fs.key),
                    space_id: SpaceNumber(x.space_id),
                    value: x.value,
                    directory_id: fs.directory_id,
                })
                .into()
            }
            Value::Asset(x) => return self.asset(id, x),
            Value::Space(x) => Space {
                id: SpaceNumber(id),
                name: Label(x.name),
            }
            .into(),
            Value::VaultDirectory(x) => VaultDirectory::from(LogicalVaultDirectory {
                id,
                space_id: SpaceNumber(x.space_id),
                key: FileName(x.key),
                parent_id: x.parent_id,
            })
            .into(),
            Value::AssetDirectory(x) => AssetDirectory::from(LogicalAssetDirectory {
                id,
                space_id: SpaceNumber(x.space_id),
                key: FileName(x.key),
                parent_id: x.parent_id,
            })
            .into(),
            Value::ServiceAccount(x) => ServiceAccount {
                id,
                name: Label(x.name),
            }
            .into(),
            Value::NixStoreReset(x) => NixStoreGeneration {
                id,
                repo: NonEmptyString(x.repo),
            }
            .into(),
            Value::NodeProfile(x) => {
                self.profiles.insert(id, version);
                NodeProfile::from(LogicalNodeProfile {
                    id,
                    name: Label(x.name),
                    ssh: x.ssh.map(ssh).transpose()?,
                    sudo: x.sudo.map(|s| Sudo {
                        passwordless_users: s
                            .passwordless_users
                            .into_iter()
                            .map(NonEmptyString)
                            .collect(),
                    }),
                })
                .into()
            }
            Value::InstanceSession(x) => InstanceSession::from(LogicalInstanceSession {
                id,
                service_account_id: x.service_account_id,
                instance_id: x.instance_id,
                node_id: x.node_id,
                secret_hash: digest(&x.secret_hash, "session hash")?,
                signing_public_key: None,
            })
            .into(),
            Value::NodeInvite(x) => NodeInvite::from(LogicalNodeInvite {
                id,
                label: label(x.label),
                max_uses: limit(x.max_uses),
                uses: x.uses,
                expires_at: x.expires_at,
                status: if x.revoked_at.is_some() {
                    NodeInviteStatus::Revoked
                } else {
                    NodeInviteStatus::Active
                },
            })
            .into(),
            Value::AgentSessionInvite(x) => AgentSessionInvite::from(LogicalAgentSessionInvite {
                id,
                label: label(x.label),
                max_uses: limit(x.max_uses),
                uses: x.uses,
                expires_at: x.expires_at,
                status: if x.revoked_at.is_some() {
                    AgentSessionInviteStatus::Revoked
                } else {
                    AgentSessionInviteStatus::Active
                },
                user_id: x.user_id,
            })
            .into(),
            Value::UserRecovery(x) => UserRecovery {
                id,
                user_id: x.user_id,
                expires_at: x.expires_at,
                status: match (x.revoked_at, x.redeemed_at) {
                    (None, None) => UserRecoveryStatus::Active,
                    (Some(_), None) => UserRecoveryStatus::Revoked,
                    (None, Some(_)) => UserRecoveryStatus::Redeemed,
                    (Some(_), Some(_)) => {
                        return Err(
                            format!("user recovery {id} is both revoked and redeemed").into()
                        );
                    }
                },
            }
            .into(),
            Value::InstanceStatus(x) => InstanceStatus::from(LogicalInstanceStatus {
                instance_id: id,
                updated_at: millis(x.updated_at),
                preparer: x.preparer.map(preparer).transpose()?,
                runner: x.runner.map(runner).transpose()?,
            })
            .into(),
            Value::NodeObservedStatus(x) => NodeObservedStatus::from(LogicalNodeObservedStatus {
                node_id: id,
                updated_at: millis(x.updated_at),
                is_connected: x.is_connected,
                last_connected_at: x.last_connected_at,
                remote_address: x.remote_address,
            })
            .into(),
            Value::NodeReportedStatus(x) => {
                let mut failures = ReconcileFailures::default();
                for f in x.failures {
                    let free = match old::ReconcilePart::try_from(f.part) {
                        Ok(old::ReconcilePart::Agent) => {
                            failures.release.replace(ReleaseFailure::Unknown).is_none()
                        }
                        Ok(old::ReconcilePart::Proxy) => {
                            failures.proxy.replace(proxy_failure(&f.reason)).is_none()
                        }
                        Ok(old::ReconcilePart::ProfileSsh) => failures
                            .profile_ssh
                            .replace(ProfileSshFailure::Unknown)
                            .is_none(),
                        Ok(old::ReconcilePart::ProfileSudo) => failures
                            .profile_sudo
                            .replace(ProfileSudoFailure::Unknown)
                            .is_none(),
                        _ => return Err(format!("ReconcilePart {}", f.part).into()),
                    };
                    if !free {
                        return Err(format!("node status {id}: two failures of one part").into());
                    }
                }
                let accounts = x.profile.map(|p| p.missing_accounts).unwrap_or_default();
                NodeReportedStatus::from(LogicalNodeReportedStatus {
                    node_id: id,
                    node_version: PositiveU32(x.node_version),
                    missing_accounts: accounts.into_iter().map(AccountName).collect(),
                    failures,
                    proxy: match x.proxy {
                        Some(p) => Some(ProxyStatus {
                            version: SoftwareVersion(p.version),
                            preparer: p.preparer.map(preparer).transpose()?,
                            runner: p.runner.map(runner).transpose()?,
                        }),
                        None => None,
                    },
                    runtime_versions: runtime_versions(&x.runtime_versions).ok_or_else(|| {
                        format!(
                            "node status {id}: the runtime versions are not the line of containerd and runc"
                        )
                    })?,
                    nvidia_driver_version: stated(x.nvidia_driver_version).map(SoftwareVersion),
                    nvidia_container_toolkit_version: stated(x.nvidia_container_toolkit_version)
                        .map(SoftwareVersion),
                })
                .into()
            }
            Value::LogChunk(x) => LogChunk::from(LogicalLogChunk {
                id,
                deployment_id: x.deployment_id,
                node_id: x.node_id,
                day: x.day,
                level: x.level,
                seq: x.seq,
                min_time: x.min_time,
                max_time: x.max_time,
                row_count: ChunkRows(x.row_count),
                size_bytes: ChunkBytes(x.size_bytes),
                sha256: digest(&x.sha256, "log digest")?,
                location: self.location(x.location),
            })
            .into(),
            Value::DeploymentMetricsChunk(x) => {
                DeploymentMetricsChunk::from(LogicalDeploymentMetricsChunk {
                    id,
                    deployment_id: x.deployment_id,
                    node_id: x.node_id,
                    day: x.day,
                    seq: PositiveU32(x.seq),
                    min_time: x.min_time,
                    max_time: x.max_time,
                    row_count: ChunkRows(x.row_count),
                    size_bytes: ChunkBytes(x.size_bytes),
                    sha256: digest(&x.sha256, "metrics digest")?,
                    location: self.location(x.location),
                })
                .into()
            }
            Value::NodeMetricsChunk(x) => NodeMetricsChunk::from(LogicalNodeMetricsChunk {
                id,
                node_id: x.node_id,
                day: x.day,
                seq: PositiveU32(x.seq),
                min_time: x.min_time,
                max_time: x.max_time,
                row_count: ChunkRows(x.row_count),
                size_bytes: ChunkBytes(x.size_bytes),
                sha256: digest(&x.sha256, "metrics digest")?,
                location: self.location(x.location),
            })
            .into(),
            Value::Deployment(x) => Deployment::from(self.deployment(id, x)?).into(),
            Value::User(x) => User::from(self.user(id, x)?).into(),
            Value::UserSession(x) => {
                UserSession::from(self.user_session(id, x, accepted_at)?).into()
            }
            Value::AgentSession(x) => {
                AgentSession::from(self.agent_session(id, x, accepted_at)?).into()
            }
            Value::UserInvite(x) => UserInvite::from(self.user_invite(id, x)?).into(),
            Value::AcmeIssuanceAttempt(x) => self.acme_attempt(id, x)?.into(),
            Value::SystemConfig(x) => {
                SystemConfig::from(self.settings(x, crate::settings::Stage::History)?).into()
            }
            Value::Secret(x) => Secret::from(self.sealed_secret(id, version, x)?).into(),
            Value::AuthzGrantTemplate(x) => self.grant_template(id, x)?.into(),
            Value::AuthzGrant(x) => self.grant(id, x)?.into(),
            Value::NetworkPolicy(x) => self.network_policy(id, x)?.into(),
            Value::NodeAccessPolicy(x) => self.node_access_policy(id, x)?.into(),
            Value::SpaceDomainPolicy(x) => self.space_domain_policy(id, x)?.into(),
            Value::RootKey(_) | Value::SecretKeyslot(_) => {
                return Err("a key record of the Go primary has no place in the history".into());
            }
        };
        Ok((entity, None))
    }

    /// Every asset of one storage key shares one content, which the first
    /// of them brings.
    fn asset(&mut self, id: u64, x: old::Asset) -> Result<(Entity, Option<LogicalAssetContent>)> {
        let sha256 = digest(&x.sha256, "asset digest")?;
        let fs = x.fs.ok_or("an asset of no name")?;
        let mut added = None;
        let content = match self.contents.get(&x.storage_key) {
            Some(content) => {
                if content.sha256 != sha256 || content.size_bytes != x.size_bytes {
                    return Err("two assets of one storage key state different contents".into());
                }
                content.id
            }
            None => {
                self.report.contents += 1;
                let archived = self.archives.contains(&x.storage_key);
                self.report.archived += u64::from(archived);
                let content = LogicalAssetContent {
                    id: self.report.contents,
                    storage_key: NonEmptyString(x.storage_key.clone()),
                    sha256,
                    size_bytes: x.size_bytes,
                    archive: archived.then_some(AssetArchive {
                        settings_version: PositiveU32(self.final_settings),
                    }),
                    state: AssetContentState::Attached(Attached {}),
                };
                self.contents.insert(x.storage_key, content.clone());
                added = Some(content);
                self.report.contents
            }
        };
        let asset = Asset::from(LogicalAsset {
            id,
            key: FileName(fs.key),
            space_id: SpaceNumber(x.space_id),
            content_id: content,
            directory_id: fs.directory_id,
        });
        Ok((asset.into(), added))
    }

    /// The secret sealed again to the key of its scope, which the
    /// conversion does not write yet.
    fn sealed_secret(&mut self, id: u64, version: u32, x: old::Secret) -> Result<LogicalSecret> {
        // A secret of a space the settings alone name is a system secret.
        let system = self.setting_secrets.system.contains(&id);
        let (Some(_), true) = (&x.sealed, x.value.is_empty()) else {
            return Err("expected sealed secret".into());
        };
        self.report.system_secrets += u64::from(system && version == 1);
        let fs = x.fs.ok_or("a secret of no name")?;
        Ok(LogicalSecret {
            id,
            key: FileName(fs.key),
            space_id: (x.space_id != 0 && !system).then_some(SpaceNumber(x.space_id)),
            sealed: Some(Err(NOT_WRITTEN)?),
            directory_id: fs.directory_id.filter(|_| !system),
        })
    }

    /// The Go primary finds an archived chunk by the settings in force, so
    /// each names the settings at the cut.
    fn location(&self, v: Option<old::ChunkLocation>) -> ChunkLocation {
        let v = v.unwrap_or_default();
        ChunkLocation {
            local: v.local,
            archive: v.archive.map(|_| ChunkArchive {
                settings_version: PositiveU32(self.final_settings),
            }),
        }
    }

    pub(crate) fn node(&mut self, id: u64, x: &old::Node) -> Result<LogicalNode> {
        use old::NodeLifecycleStatus as Status;
        let operator = x.operator.clone().unwrap_or_default();
        let reported = x.reported.clone().unwrap_or_default();
        if !self.founding.node_signing_public_keys.contains_key(&id) {
            return Err(format!("node {id} has no signing key").into());
        }
        // The seed of a node gives its keys, and a node of the Go primary has
        // none. The founding decision gives the principal of the primary node.
        let (signing_key, tls_key_fingerprint, enrollment_signature, principal_id) =
            Err(NOT_WRITTEN)?;
        // The Go primary runs the workloads of its own node in process, and
        // states no worker role for it.
        let containers =
            id == self.primary || operator.roles.contains(&(old::NodeRole::Secondary as i32));
        let profile = match x.profile {
            Some(profile) if !self.history.dropped((NODE_PROFILE, profile)) => {
                let version = *self
                    .profiles
                    .get(&profile)
                    .ok_or_else(|| format!("node profile {profile} is not in the history yet"))?;
                Some(NodeProfileChoice::NodeProfileReference(
                    NodeProfileReference {
                        profile_id: profile,
                        version: PositiveU32(version),
                    },
                ))
            }
            _ => None,
        };
        Ok(LogicalNode {
            id,
            status: match Status::try_from(x.status) {
                Ok(Status::EnrollmentRequested) => NodeLifecycleStatus::EnrollmentRequested,
                Ok(Status::EnrollmentCancelled) => NodeLifecycleStatus::EnrollmentCancelled,
                Ok(Status::MemberNormal | Status::MemberUnhealthy | Status::MemberMissing) => {
                    NodeLifecycleStatus::MemberActive
                }
                Ok(Status::MemberDraining) => NodeLifecycleStatus::MemberDraining,
                Ok(Status::MemberEvicted) => NodeLifecycleStatus::MemberEvicted,
                _ => return Err(format!("node status {}", x.status).into()),
            },
            operator: NodeOperator {
                name: Label(operator.name),
                enrolled_time: operator.enrolled_time,
            },
            reported: NodeReported {
                tls_key_fingerprint,
                underlay_address: match address(reported.underlay_address)? {
                    Address::V4(a) => NodeReportedUnderlayAddress::IPv4Address(a),
                    Address::V6(a) => NodeReportedUnderlayAddress::IPv6Address(a),
                },
                wg_public_key: STANDARD
                    .decode(&reported.wg_public_key)
                    .ok()
                    .and_then(|key| key.try_into().ok())
                    .ok_or_else(|| format!("node {id} has no WireGuard key of 32 bytes"))?,
                host_addresses: reported
                    .host_addresses
                    .into_iter()
                    .map(|a| {
                        Ok(match address(Some(a))? {
                            Address::V4(a) => NodeReportedHostAddresses::IPv4Address(a),
                            Address::V6(a) => NodeReportedHostAddresses::IPv6Address(a),
                        })
                    })
                    .collect::<Result<_>>()?,
                architecture: match reported.architecture {
                    Some(a) => {
                        optional_case!(a, CpuArchitecture => CpuArchitecture { Amd64, Arm64 })
                    }
                    None => None,
                },
                capacity: match reported.capacity {
                    Some(c) => Some(NodeCapacity {
                        cpu_count: PositiveU32(c.cpu_count),
                        memory_bytes: PositiveU64(c.memory_bytes),
                        disk_bytes: PositiveU64(c.disk_bytes),
                        devices: c
                            .devices
                            .into_iter()
                            .map(|d| {
                                Ok(NodeDevice {
                                    kind: case!(d.kind, DeviceKind => DeviceKind { NvidiaGpu }),
                                    id: DeviceId(d.id),
                                    model: DeviceModel(d.model),
                                    memory_bytes: d.memory_bytes.map(PositiveU64),
                                })
                            })
                            .collect::<Result<_>>()?,
                    }),
                    None => None,
                },
                // The Go agent is the release the node runs until the Rust
                // node is installed on the machine.
                release: match reported.agent {
                    Some(a) => Some(RunningRelease {
                        version: SoftwareVersion(a.version),
                        sha256: digest(&a.sha256, "agent digest")?,
                        external_time: None,
                    }),
                    None => None,
                },
                key_material: None,
            },
            invite: x.invite,
            release: None,
            profile,
            signing_key,
            capabilities: NodeCapabilities {
                containers: containers.then_some(ContainerCapability { proxy: None }),
            },
            enrollment_signature,
            principal_id,
        })
    }
}

enum Address {
    V4(IPv4Address),
    V6(IPv6Address),
}

fn address(v: Option<old::IpAddress>) -> Result<Address> {
    use old::ip_address::Value;
    Ok(match v.and_then(|a| a.value) {
        Some(Value::Ipv4(a)) => Address::V4(IPv4Address {
            octets: a.octets.as_slice().try_into()?,
        }),
        Some(Value::Ipv6(a)) => Address::V6(IPv6Address {
            octets: a.octets.as_slice().try_into()?,
        }),
        None => return Err("a node of no address".into()),
    })
}

fn ssh(s: old::SshServer) -> Result<SshServer> {
    Ok(SshServer {
        password_authentication: s.password_authentication,
        mode: case!(s.mode, SshKeysMode => SshKeysMode { Added, Exact }),
        access: s
            .access
            .into_iter()
            .map(|a| SshAccess {
                users: a.users.into_iter().map(NonEmptyString).collect(),
                authorized_keys: a
                    .authorized_keys
                    .into_iter()
                    .map(|k| AuthorizedKey {
                        key: NonEmptyString(k.key),
                        comment: k.comment,
                    })
                    .collect(),
            })
            .collect(),
    })
}

/// A text of the source, where the empty text states nothing.
fn stated(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// The two texts the reconciler stated whole of a proxy have a value, and
/// every other text is Unknown.
fn proxy_failure(reason: &str) -> ProxyFailure {
    match reason {
        "the proxy crashed" => ProxyFailure::Crashed,
        "the image of the proxy could not be prepared" => ProxyFailure::ImageFailed,
        _ => ProxyFailure::Unknown,
    }
}

/// The versions of the line the reconciler made of the runtimes of a
/// machine, `containerd 2.3.7, runc 1.5.3` with a runtime that is not
/// installed left out. No line states no runtime.
fn runtime_versions(line: &str) -> Option<RuntimeVersions> {
    let mut versions = RuntimeVersions::default();
    if line.is_empty() {
        return Some(versions);
    }
    let mut parts = line.split(", ").peekable();
    let mut version = |name: &str| {
        let part = parts.next_if(|part| part.starts_with(name))?;
        Some(SoftwareVersion(part[name.len()..].into()))
    };
    versions.containerd = version("containerd ");
    versions.runc = version("runc ");
    (parts.next().is_none() && versions != RuntimeVersions::default()).then_some(versions)
}

fn preparer(x: old::PreparerStatus) -> Result<PreparerStatus> {
    Ok(PreparerStatus {
        artifact: stated(x.artifact).map(ImageReference),
        inputs: case!(x.inputs, InputsStatus => InputsStatus { Resolving, Ready, Failed }),
        image: match x.image {
            Some(image) => optional_case!(image, ImageStatus => ImageStatus {
                Building, Pulling, Downloading, Ready, Failed,
            }),
            None => None,
        },
    })
}

fn runner(x: old::RunnerStatus) -> Result<RunnerStatus> {
    Ok(RunnerStatus {
        running_pid: x.running_pid.map(PositiveU32),
        running_artifact: stated(x.running_artifact).map(ImageReference),
        status: case!(x.status, RunningStatus => RunningStatus {
            NoDeployment, Running, Stopped, Starting, Crashed,
        }),
        number_of_restarts: x.number_of_restarts,
        last_restart_at: x.last_restart_at,
        exit_code: x.exit_code,
        crash_reason: optional_case!(x.crash_reason, CrashReason => CrashReason {
            NetworkRecoveryFailed, NetworkPublishFailed, ReadinessListenerFailed,
            ReadinessTimedOut, StartFailed, OomKilled, NodeOutOfMemory, DeviceUnavailable,
        }),
        devices: x.devices.into_iter().map(DeviceId).collect(),
    })
}

/// A link of before the limit of uses states none, and the new history
/// gives it the largest.
pub(crate) fn limit(max_uses: Option<u32>) -> Option<PositiveU32> {
    Some(PositiveU32(max_uses.unwrap_or(1000)))
}

pub(crate) fn label(v: String) -> Option<Label> {
    (!v.is_empty()).then_some(Label(v))
}

pub(crate) fn digest(v: &[u8], what: &str) -> Result<[u8; 32]> {
    v.try_into().map_err(|_| format!("invalid {what}").into())
}

/// The time in milliseconds, 0 for none.
pub(crate) fn millis(t: Option<prost_types::Timestamp>) -> i64 {
    t.map_or(0, |t| t.seconds * 1000 + i64::from(t.nanos) / 1_000_000)
}

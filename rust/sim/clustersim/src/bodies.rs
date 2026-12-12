use std::collections::BTreeMap;

use datamodel::block::MutationKind;

use crate::encode::Fields;
use crate::types::{Change, EntityType, Write};

pub(crate) trait Body {
    const TYPE: EntityType;
    fn id(&self) -> u64;
    fn encode(&self, fields: &mut Fields<'_>);
}

pub(crate) fn encoded<T: Body>(body: &T) -> Vec<u8> {
    let mut out = Vec::new();
    body.encode(&mut Fields::new(&mut out));
    out
}

pub(crate) trait Put {
    fn create<T: Body>(&mut self, body: &T);
    fn update<T: Body>(&mut self, body: &T);
    fn remove(&mut self, entity_type: EntityType, id: u64);
}

impl Put for Write {
    fn create<T: Body>(&mut self, body: &T) {
        self.changes.push(Change {
            entity_type: T::TYPE,
            kind: MutationKind::Create,
            id: body.id(),
            payload: Some(encoded(body)),
        });
    }

    fn update<T: Body>(&mut self, body: &T) {
        self.changes.push(Change {
            entity_type: T::TYPE,
            kind: MutationKind::Update,
            id: body.id(),
            payload: Some(encoded(body)),
        });
    }

    fn remove(&mut self, entity_type: EntityType, id: u64) {
        self.changes.push(Change {
            entity_type,
            kind: MutationKind::Delete,
            id,
            payload: None,
        });
    }
}

pub(crate) const USER_UNAPPROVED: u64 = 1;
pub(crate) const USER_APPROVED: u64 = 2;
pub(crate) const INVITE_OPEN: u64 = 1;
pub(crate) const INVITE_USED: u64 = 2;
pub(crate) const NODE_REQUESTED: u64 = 1;
pub(crate) const NODE_ACCEPTED: u64 = 2;

pub(crate) const RUN_SERVING: u64 = 0;
pub(crate) const TERMINATE: u64 = 1;
pub(crate) const FINALIZED: u64 = 2;
pub(crate) const RUN_DRAINING: u64 = 4;
pub(crate) const ENDING_CONFIRMED: u64 = 1;
pub(crate) const ENDING_NEVER_PLACED: u64 = 2;
pub(crate) const AGENT_REQUESTED: u64 = 1;
pub(crate) const AGENT_ACTIVE: u64 = 2;
pub(crate) const AGENT_ENDED: u64 = 3;

pub(crate) const INPUTS_FETCHING: u64 = 1;
pub(crate) const INPUTS_READY: u64 = 2;
pub(crate) const IMAGE_BUILDING: u64 = 1;
pub(crate) const IMAGE_READY: u64 = 2;
pub(crate) const RUNNER_STARTING: u64 = 1;
pub(crate) const RUNNER_RUNNING: u64 = 2;
pub(crate) const RUNNER_CRASHED: u64 = 3;
pub(crate) const RUNNER_STOPPING: u64 = 4;
pub(crate) const RUNNER_STOPPED: u64 = 5;
pub(crate) const RUNNER_NODE_LOST: u64 = 6;

#[derive(Debug, Clone)]
pub(crate) struct Space {
    pub(crate) id: u64,
    pub(crate) name: String,
}

impl Body for Space {
    const TYPE: EntityType = EntityType::Space;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields.uint(1, self.id).text(2, &self.name);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Passkey {
    pub(crate) credential_id: Vec<u8>,
    pub(crate) public_key: Vec<u8>,
    pub(crate) sign_count: u64,
    pub(crate) name: String,
    pub(crate) created_at: i64,
}

#[derive(Debug, Clone)]
pub(crate) struct User {
    pub(crate) id: u64,
    pub(crate) username: String,
    pub(crate) display_name: String,
    pub(crate) status: u64,
    pub(crate) password_hash: String,
    pub(crate) passkeys: Vec<Passkey>,
    pub(crate) preferences: String,
    pub(crate) created_at: i64,
    pub(crate) approved_at: Option<i64>,
}

impl Body for User {
    const TYPE: EntityType = EntityType::User;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.username)
            .text(3, &self.display_name)
            .uint(4, self.status)
            .text(5, &self.password_hash)
            .records(6, &self.passkeys, |fields, passkey| {
                fields
                    .bytes(1, &passkey.credential_id)
                    .bytes(2, &passkey.public_key)
                    .uint(3, passkey.sign_count)
                    .text(4, &passkey.name)
                    .int(5, passkey.created_at);
            })
            .text(7, &self.preferences)
            .int(8, self.created_at)
            .some_int(9, self.approved_at);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct UserInvite {
    pub(crate) id: u64,
    pub(crate) link_key: String,
    pub(crate) created_by: u64,
    pub(crate) created_at: i64,
    pub(crate) expires_at: i64,
    pub(crate) status: u64,
    pub(crate) user_id: Option<u64>,
}

impl Body for UserInvite {
    const TYPE: EntityType = EntityType::UserInvite;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.link_key)
            .uint(3, self.created_by)
            .int(4, self.created_at)
            .int(5, self.expires_at)
            .uint(6, self.status)
            .some_uint(7, self.user_id);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct UserSession {
    pub(crate) id: u64,
    pub(crate) session_id: String,
    pub(crate) user_id: u64,
    pub(crate) expires_at: i64,
    pub(crate) revoked_at: Option<i64>,
    pub(crate) requesting_address: String,
    pub(crate) user_agent: String,
    pub(crate) token_hash: Vec<u8>,
}

impl Body for UserSession {
    const TYPE: EntityType = EntityType::UserSession;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.session_id)
            .uint(3, self.user_id)
            .int(5, self.expires_at)
            .some_int(6, self.revoked_at)
            .text(7, &self.requesting_address)
            .text(8, &self.user_agent)
            .bytes(9, &self.token_hash);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct AgentSessionInvite {
    pub(crate) id: u64,
    pub(crate) user_id: u64,
    pub(crate) link_key: String,
    pub(crate) name: String,
    pub(crate) created_at: i64,
    pub(crate) expires_at: i64,
    pub(crate) status: u64,
}

impl Body for AgentSessionInvite {
    const TYPE: EntityType = EntityType::AgentSessionInvite;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .uint(2, self.user_id)
            .text(3, &self.link_key)
            .text(4, &self.name)
            .int(5, self.created_at)
            .int(6, self.expires_at)
            .uint(7, self.status);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct AgentSession {
    pub(crate) id: u64,
    pub(crate) user_id: u64,
    pub(crate) invite_id: u64,
    pub(crate) name: String,
    pub(crate) status: u64,
    pub(crate) created_at: i64,
    pub(crate) last_used_at: i64,
    pub(crate) expires_at: i64,
    pub(crate) requesting_address: String,
    pub(crate) client: String,
}

impl Body for AgentSession {
    const TYPE: EntityType = EntityType::AgentSession;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .uint(2, self.user_id)
            .uint(3, self.invite_id)
            .text(4, &self.name)
            .uint(5, self.status)
            .int(6, self.created_at)
            .int(7, self.last_used_at)
            .int(8, self.expires_at)
            .text(9, &self.requesting_address)
            .text(10, &self.client);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct AuthzGrant {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) users: Vec<u64>,
    pub(crate) spaces: Vec<u64>,
    pub(crate) permissions: Vec<u64>,
}

impl Body for AuthzGrant {
    const TYPE: EntityType = EntityType::AuthzGrant;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.name)
            .uints(3, &self.users)
            .uints(4, &self.spaces)
            .uints(5, &self.permissions);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Backup {
    pub(crate) endpoint: String,
    pub(crate) bucket: String,
    pub(crate) region: String,
    pub(crate) prefix: String,
    pub(crate) interval_seconds: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct SystemConfig {
    pub(crate) id: u64,
    pub(crate) cluster_name: String,
    pub(crate) web_domain: String,
    pub(crate) acme_email: String,
    pub(crate) ula_prefix: String,
    pub(crate) dns_servers: Vec<String>,
    pub(crate) log_retention_days: u64,
    pub(crate) metrics_retention_days: u64,
    pub(crate) require_passkey: bool,
    pub(crate) backup: Backup,
    pub(crate) ntp_servers: Vec<String>,
    pub(crate) banner: String,
}

impl Body for SystemConfig {
    const TYPE: EntityType = EntityType::SystemConfig;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.cluster_name)
            .text(3, &self.web_domain)
            .text(4, &self.acme_email)
            .text(5, &self.ula_prefix)
            .texts(6, &self.dns_servers)
            .uint(7, self.log_retention_days)
            .uint(8, self.metrics_retention_days)
            .flag(9, self.require_passkey)
            .record(10, |fields| {
                fields
                    .text(1, &self.backup.endpoint)
                    .text(2, &self.backup.bucket)
                    .text(3, &self.backup.region)
                    .text(4, &self.backup.prefix)
                    .uint(5, self.backup.interval_seconds);
            })
            .texts(11, &self.ntp_servers)
            .text(12, &self.banner);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RootKey {
    pub(crate) id: u64,
    pub(crate) created_at: i64,
    pub(crate) wrap: Vec<u8>,
    pub(crate) fingerprint: Vec<u8>,
}

impl Body for RootKey {
    const TYPE: EntityType = EntityType::RootKey;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .int(2, self.created_at)
            .bytes(3, &self.wrap)
            .bytes(4, &self.fingerprint);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ProfileUser {
    pub(crate) name: String,
    pub(crate) keys: Vec<String>,
    pub(crate) shell: String,
}

#[derive(Debug, Clone)]
pub(crate) struct NodeProfile {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) version: u64,
    pub(crate) group: String,
    pub(crate) users: Vec<ProfileUser>,
    pub(crate) sudo: Vec<String>,
    pub(crate) packages: Vec<String>,
}

impl Body for NodeProfile {
    const TYPE: EntityType = EntityType::NodeProfile;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.name)
            .uint(3, self.version)
            .record(4, |fields| {
                fields
                    .text(1, &self.group)
                    .records(2, &self.users, |fields, user| {
                        fields
                            .text(1, &user.name)
                            .texts(2, &user.keys)
                            .text(3, &user.shell);
                    });
            })
            .texts(5, &self.sudo)
            .texts(6, &self.packages);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct NodeInvite {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) link_key: String,
    pub(crate) created_by: u64,
    pub(crate) created_at: i64,
    pub(crate) expires_at: i64,
    pub(crate) status: u64,
    pub(crate) node_id: Option<u64>,
}

impl Body for NodeInvite {
    const TYPE: EntityType = EntityType::NodeInvite;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.name)
            .text(3, &self.link_key)
            .uint(4, self.created_by)
            .int(5, self.created_at)
            .int(6, self.expires_at)
            .uint(7, self.status)
            .some_uint(8, self.node_id);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) status: u64,
    pub(crate) address: String,
    pub(crate) wireguard_key: String,
    pub(crate) profile_id: u64,
    pub(crate) software_version: String,
    pub(crate) software_path: String,
    pub(crate) cpus: u64,
    pub(crate) memory_mib: u64,
    pub(crate) disk_gib: u64,
    pub(crate) gpus: Vec<String>,
    pub(crate) labels: Vec<String>,
    pub(crate) enrolled_at: i64,
    pub(crate) invite_id: u64,
    pub(crate) overlay_address: String,
}

impl Body for Node {
    const TYPE: EntityType = EntityType::Node;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.name)
            .uint(3, self.status)
            .text(4, &self.address)
            .text(5, &self.wireguard_key)
            .uint(6, self.profile_id)
            .record(7, |fields| {
                fields
                    .text(1, &self.software_version)
                    .text(2, &self.software_path);
            })
            .record(8, |fields| {
                fields
                    .uint(1, self.cpus)
                    .uint(2, self.memory_mib)
                    .uint(3, self.disk_gib)
                    .texts(4, &self.gpus);
            })
            .texts(9, &self.labels)
            .int(10, self.enrolled_at)
            .uint(11, self.invite_id)
            .text(12, &self.overlay_address);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct NodeObservedStatus {
    pub(crate) node_id: u64,
    pub(crate) updated_at: i64,
    pub(crate) is_connected: bool,
    pub(crate) last_connected_at: Option<i64>,
    pub(crate) remote_address: String,
}

impl Body for NodeObservedStatus {
    const TYPE: EntityType = EntityType::NodeObservedStatus;

    fn id(&self) -> u64 {
        self.node_id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.node_id)
            .int(2, self.updated_at)
            .flag(3, self.is_connected)
            .some_int(4, self.last_connected_at)
            .text(5, &self.remote_address);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct NodeReportedStatus {
    pub(crate) node_id: u64,
    pub(crate) updated_at: i64,
    pub(crate) software_version: String,
    pub(crate) kernel: String,
    pub(crate) booted_at: i64,
    pub(crate) disk_total: u64,
    pub(crate) disk_free: u64,
    pub(crate) memory_total: u64,
    pub(crate) memory_available: u64,
    pub(crate) load: [u64; 3],
    pub(crate) store_bytes: u64,
}

impl Body for NodeReportedStatus {
    const TYPE: EntityType = EntityType::NodeReportedStatus;

    fn id(&self) -> u64 {
        self.node_id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.node_id)
            .int(2, self.updated_at)
            .text(3, &self.software_version)
            .text(4, &self.kernel)
            .int(5, self.booted_at)
            .record(6, |fields| {
                fields.uint(1, self.disk_total).uint(2, self.disk_free);
            })
            .record(7, |fields| {
                fields
                    .uint(1, self.memory_total)
                    .uint(2, self.memory_available);
            })
            .uints(8, &self.load)
            .uint(9, self.store_bytes);
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Source {
    Nix {
        repo: String,
        flake: String,
        target: String,
    },
    Remote {
        image: String,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum EnvValue {
    Literal(String),
    Secret(u64),
    PlainValue(u64),
    Asset(u64),
    Address { deployment_id: u64, space_id: u64 },
}

#[derive(Debug, Clone)]
pub(crate) struct Port {
    pub(crate) container_port: u64,
    pub(crate) protocol: u64,
    pub(crate) hostname: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Deployment {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) space_id: u64,
    pub(crate) source: Source,
    pub(crate) user: String,
    pub(crate) env: BTreeMap<String, EnvValue>,
    pub(crate) command: Vec<String>,
    pub(crate) working_dir: String,
    pub(crate) volume_path: String,
    pub(crate) version: Option<String>,
    pub(crate) ports: Vec<Port>,
    pub(crate) service_account: Option<u64>,
    pub(crate) running: bool,
    pub(crate) placement: Vec<u64>,
    pub(crate) restart_generation: u64,
    pub(crate) volume_id: Option<u64>,
}

impl Body for Deployment {
    const TYPE: EntityType = EntityType::Deployment;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        let env: Vec<(&String, &EnvValue)> = self.env.iter().collect();
        fields
            .uint(1, self.id)
            .text(2, &self.name)
            .uint(3, self.space_id)
            .record(4, |spec| {
                spec.record(1, |workload| {
                    match &self.source {
                        Source::Nix {
                            repo,
                            flake,
                            target,
                        } => workload.choice(1, 1, |source| {
                            source.text(1, repo).text(2, flake).text(3, target);
                        }),
                        Source::Remote { image } => workload.choice(1, 2, |source| {
                            source.text(1, image);
                        }),
                    };
                    workload
                        .record(2, |runtime| {
                            runtime
                                .text(1, &self.user)
                                .records(2, &env, |entry, (key, value)| {
                                    entry.text(1, key);
                                    match value {
                                        EnvValue::Literal(text) => entry.choice(2, 1, |value| {
                                            value.text(1, text);
                                        }),
                                        EnvValue::Secret(id) => entry.choice(2, 2, |value| {
                                            value.record(1, |reference| {
                                                reference.uint(1, *id);
                                            });
                                        }),
                                        EnvValue::PlainValue(id) => entry.choice(2, 3, |value| {
                                            value.record(1, |reference| {
                                                reference.uint(1, *id);
                                            });
                                        }),
                                        EnvValue::Asset(id) => entry.choice(2, 4, |value| {
                                            value.record(2, |reference| {
                                                reference.uint(1, *id);
                                            });
                                        }),
                                        EnvValue::Address {
                                            deployment_id,
                                            space_id,
                                        } => entry.choice(2, 5, |value| {
                                            value.uint(1, *deployment_id).uint(2, *space_id);
                                        }),
                                    };
                                })
                                .texts(3, &self.command)
                                .text(4, &self.working_dir)
                                .record(5, |volume| {
                                    volume.text(1, &self.volume_path);
                                });
                        })
                        .text(3, self.version.as_deref().unwrap_or(""));
                })
                .record(2, |networking| {
                    networking.records(1, &self.ports, |port, value| {
                        port.uint(1, value.container_port)
                            .uint(2, value.protocol)
                            .text(3, &value.hostname);
                    });
                })
                .some_uint(3, self.service_account);
            })
            .record(5, |scheduling| {
                scheduling
                    .flag(1, self.running)
                    .record(2, |placement| {
                        placement.uints(1, &self.placement);
                    })
                    .uint(3, self.restart_generation);
            })
            .some_uint(6, self.volume_id);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ServiceAccount {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) space_id: u64,
    pub(crate) description: String,
    pub(crate) created_at: i64,
}

impl Body for ServiceAccount {
    const TYPE: EntityType = EntityType::ServiceAccount;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.name)
            .uint(3, self.space_id)
            .text(4, &self.description)
            .int(5, self.created_at);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Instance {
    pub(crate) id: u64,
    pub(crate) node_id: u64,
    pub(crate) ordinal: u64,
    pub(crate) state: u64,
    pub(crate) deployment_id: u64,
    pub(crate) deployment_version: u64,
    pub(crate) ending: Option<u64>,
}

impl Body for Instance {
    const TYPE: EntityType = EntityType::Instance;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .uint(2, self.node_id)
            .uint(3, self.ordinal)
            .uint(4, self.state)
            .record(6, |deployment| {
                deployment
                    .uint(1, self.deployment_id)
                    .uint(2, self.deployment_version);
            })
            .some_uint(8, self.ending);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct InstanceSession {
    pub(crate) id: u64,
    pub(crate) instance_id: u64,
    pub(crate) service_account_id: u64,
    pub(crate) node_id: u64,
    pub(crate) created_at: i64,
    pub(crate) key_hash: Vec<u8>,
}

impl Body for InstanceSession {
    const TYPE: EntityType = EntityType::InstanceSession;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .uint(2, self.instance_id)
            .uint(3, self.service_account_id)
            .uint(4, self.node_id)
            .int(5, self.created_at)
            .bytes(6, &self.key_hash);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Preparer {
    pub(crate) artifact: String,
    pub(crate) inputs: u64,
    pub(crate) image: Option<u64>,
}

#[derive(Debug, Clone)]
pub(crate) struct Runner {
    pub(crate) pid: Option<u64>,
    pub(crate) artifact: String,
    pub(crate) status: u64,
    pub(crate) restarts: u64,
    pub(crate) last_restart_at: Option<i64>,
    pub(crate) diagnostics: Vec<String>,
    pub(crate) exit_code: Option<i64>,
    pub(crate) crash_reason: Option<u64>,
}

#[derive(Debug, Clone)]
pub(crate) struct InstanceStatus {
    pub(crate) instance_id: u64,
    pub(crate) updated_at: i64,
    pub(crate) preparer: Option<Preparer>,
    pub(crate) runner: Option<Runner>,
}

impl Body for InstanceStatus {
    const TYPE: EntityType = EntityType::InstanceStatus;

    fn id(&self) -> u64 {
        self.instance_id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.instance_id)
            .int(2, self.updated_at)
            .some_record(3, self.preparer.as_ref(), |fields, preparer| {
                fields
                    .text(2, &preparer.artifact)
                    .uint(3, preparer.inputs)
                    .some_uint(4, preparer.image);
            })
            .some_record(4, self.runner.as_ref(), |fields, runner| {
                fields
                    .some_uint(2, runner.pid)
                    .text(3, &runner.artifact)
                    .uint(4, runner.status)
                    .uint(5, runner.restarts)
                    .some_int(6, runner.last_restart_at)
                    .texts(7, &runner.diagnostics)
                    .some_int(8, runner.exit_code)
                    .some_uint(9, runner.crash_reason);
            });
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Secret {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) space_id: u64,
    pub(crate) value_version: u64,
    pub(crate) ciphertext: Vec<u8>,
    pub(crate) nonce: Vec<u8>,
    pub(crate) keyslot_id: u64,
    pub(crate) updated_at: i64,
    pub(crate) updated_by: u64,
}

impl Body for Secret {
    const TYPE: EntityType = EntityType::Secret;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.name)
            .uint(3, self.space_id)
            .uint(4, self.value_version)
            .bytes(5, &self.ciphertext)
            .bytes(6, &self.nonce)
            .uint(7, self.keyslot_id)
            .int(8, self.updated_at)
            .uint(9, self.updated_by);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PlainValue {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) space_id: u64,
    pub(crate) value: String,
    pub(crate) updated_at: i64,
}

impl Body for PlainValue {
    const TYPE: EntityType = EntityType::PlainValue;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.name)
            .uint(3, self.space_id)
            .text(4, &self.value)
            .int(5, self.updated_at);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Asset {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) space_id: u64,
    pub(crate) storage_key: String,
    pub(crate) sha256: Vec<u8>,
    pub(crate) size_bytes: u64,
    pub(crate) content_type: String,
    pub(crate) updated_at: i64,
}

impl Body for Asset {
    const TYPE: EntityType = EntityType::Asset;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .text(2, &self.name)
            .uint(3, self.space_id)
            .text(5, &self.storage_key)
            .bytes(6, &self.sha256)
            .uint(7, self.size_bytes)
            .text(8, &self.content_type)
            .int(9, self.updated_at);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LogChunk {
    pub(crate) id: u64,
    pub(crate) deployment_id: u64,
    pub(crate) node_id: u64,
    pub(crate) day: u64,
    pub(crate) level: u64,
    pub(crate) seq: i64,
    pub(crate) min_time: i64,
    pub(crate) max_time: i64,
    pub(crate) row_count: u64,
    pub(crate) size_bytes: u64,
    pub(crate) path: String,
}

impl Body for LogChunk {
    const TYPE: EntityType = EntityType::LogChunk;

    fn id(&self) -> u64 {
        self.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        fields
            .uint(1, self.id)
            .uint(2, self.deployment_id)
            .uint(3, self.node_id)
            .uint(4, self.day)
            .uint(5, self.level)
            .int(6, self.seq)
            .int(7, self.min_time)
            .int(8, self.max_time)
            .uint(9, self.row_count)
            .uint(10, self.size_bytes)
            .record(12, |location| {
                location.text(1, &self.path);
            });
    }
}

#[derive(Debug, Clone)]
pub(crate) struct MetricsChunk {
    pub(crate) id: u64,
    pub(crate) deployment_id: Option<u64>,
    pub(crate) node_id: u64,
    pub(crate) day: u64,
    pub(crate) min_time: i64,
    pub(crate) max_time: i64,
    pub(crate) row_count: u64,
    pub(crate) size_bytes: u64,
    pub(crate) path: String,
}

#[derive(Debug, Clone)]
pub(crate) struct DeploymentMetricsChunk(pub(crate) MetricsChunk);

#[derive(Debug, Clone)]
pub(crate) struct NodeMetricsChunk(pub(crate) MetricsChunk);

fn encode_metrics_chunk(chunk: &MetricsChunk, fields: &mut Fields<'_>) {
    fields
        .uint(1, chunk.id)
        .some_uint(2, chunk.deployment_id)
        .uint(3, chunk.node_id)
        .uint(4, chunk.day)
        .int(5, chunk.min_time)
        .int(6, chunk.max_time)
        .uint(7, chunk.row_count)
        .uint(8, chunk.size_bytes)
        .record(9, |location| {
            location.text(1, &chunk.path);
        });
}

impl Body for DeploymentMetricsChunk {
    const TYPE: EntityType = EntityType::DeploymentMetricsChunk;

    fn id(&self) -> u64 {
        self.0.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        encode_metrics_chunk(&self.0, fields);
    }
}

impl Body for NodeMetricsChunk {
    const TYPE: EntityType = EntityType::NodeMetricsChunk;

    fn id(&self) -> u64 {
        self.0.id
    }

    fn encode(&self, fields: &mut Fields<'_>) {
        encode_metrics_chunk(&self.0, fields);
    }
}

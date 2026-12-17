//! Create all initial entities inside a single committer turn.
use crate::{LocalHost, Options};
use application::local::wireguard;
use datamodel::entities::core::*;
use engine::Engine;
use runtime::enrollment;
use std::net::IpAddr;

pub(super) fn provision(
    engine: &mut Engine,
    host: &LocalHost,
    options: &Options,
    root: datamodel::protocols::PreparedRoot,
    control: ControlRecord,
    identifier: String,
    now: i64,
) -> engine::Result<()> {
    let id = control.statement.digest();
    let mut initial = vec![root.root.into()];
    for (i, mut slot) in root.slots.into_iter().enumerate() {
        slot.unredacted.id = i as u64 + 1;
        initial.push(slot.into());
    }

    let primary = node(
        identifier,
        control.statement.leader.signing_public_key.clone(),
        options.underlay_address,
        wireguard(&options.data)?,
        now,
        options.local_worker,
    );
    engine.apply_control(now, &id, control, vec![primary.clone()])?;
    engine.bootstrap_access(now, initial)?;
    engine.provision_settings(now, settings(options, id[..6].try_into().unwrap())?)?;
    enrollment::bootstrap(engine, id, host, primary)?;
    engine.provision_defaults(now)
}

fn node(
    identifier: String,
    signing_public_key: NonEmptyBytes,
    address: IpAddr,
    wg_public_key: String,
    now: i64,
    worker: bool,
) -> Node {
    Node::from(LogicalNode {
        signing_public_key,
        id: 1,
        status: NodeLifecycleStatus::MemberActive,
        operator: NodeOperator {
            name: Label("primary".into()),
            enrolled_time: Some(now),
        },
        reported: NodeReported {
            key_material: None,
            identifier,
            underlay_address: match address {
                IpAddr::V4(addr) => NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                    octets: addr.octets(),
                }),
                IpAddr::V6(addr) => NodeReportedUnderlayAddress::IPv6Address(IPv6Address {
                    octets: addr.octets(),
                }),
            },
            wg_public_key,
            host_addresses: vec![],
            architecture: Some(if cfg!(target_arch = "aarch64") {
                CpuArchitecture::Arm64
            } else {
                CpuArchitecture::Amd64
            }),
            capacity: None,
            release: None,
        },
        invite: None,
        release: None,
        profile: None,
        capabilities: NodeCapabilities::of(worker),
    })
}

fn settings(options: &Options, mut prefix: [u8; 6]) -> engine::Result<SystemConfig> {
    if options.http.is_some() && options.https.is_some() {
        return Err(engine::Error::Request("choose one public listener"));
    }
    prefix[0] = 0xfd;
    let http = options
        .http
        .as_deref()
        .or_else(|| options.https.is_none().then_some("127.0.0.1:8080"));
    let flag = |value| BoolSetting {
        value: BoolSettingValue::Bool(value),
    };
    let text = |value: &str| StringSetting {
        value: StringSettingValue::String(value.into()),
    };
    Ok(SystemConfig::from(LogicalSystemConfig {
        custody_suite: options.custody.unwrap_or(CustodySuite::Standard),
        id: SingletonId(1),
        network_ula_prefix: prefix,
        settings: ClusterSettings {
            retention: RetentionPolicy::forever(),
            repo: RepoSettings { github_token: None },
            assets: ClusterSettingsAssets::HostStore(HostStore {}),
            archive: ClusterSettingsArchive::ArchiveOff(ArchiveOff {}),
            auth: AuthSettings {
                require_passkey: flag(false),
            },
            host: ClusterSettingsHost::SelfHosted(SelfHosted {
                keep_local_copy: BoolSetting {
                    value: BoolSettingValue::Bool(false),
                },
                public: PublicListener {
                    hostnames: text("localhost"),
                    listen: listen(http.or(options.https.as_deref()).unwrap())?,
                    tls: if http.is_some() {
                        PublicListenerTls::PlainHttp(PlainHttp {})
                    } else {
                        PublicListenerTls::LocalCa(LocalCa {})
                    },
                },
                cluster: ClusterListener {
                    listen: listen(options.cluster.as_deref().unwrap_or("127.0.0.1:9443"))?,
                },
                backup: SelfHostedBackup::BackupOff(BackupOff {}),
            }),
        },
    }))
}
fn listen(value: &str) -> engine::Result<ListenAddress> {
    value
        .parse()
        .map_err(|_| engine::Error::Request("invalid listen address"))
}

pub(super) fn control(
    master: &runtime::vault::Master,
    code: &runtime::Credential,
    nonce: [u8; 32],
    root: &RootKey,
    write_trust: datamodel::entities::core::WriteTrust,
) -> ControlRecord {
    use ring::signature::KeyPair;
    let founder = runtime::vault::founder(code);
    let statement = ControlStatement {
        sequence: PositiveU64(1),
        parent: ControlStatementParent::ControlGenesis(ControlGenesis {
            nonce,
            root_commitment: root.initial_commitment(),
        }),
        leader: ControlMember {
            node_id: 1,
            signing_public_key: master.signing_public_key(),
        },
        standbys: vec![],
        policy: ControlPolicy {
            write_trust,
            root_signing_public_key: NonEmptyBytes(founder.public_key().as_ref().to_vec()),
            authorities: vec![],
            promotion_quorum: None,
        },
    };
    let signature = NonEmptyBytes(founder.sign(&statement.digest()).as_ref().to_vec());
    ControlRecord {
        id: 0,
        statement,
        signatures: vec![ControlSignature {
            signer: ControlSignatureSigner::ControlRootSigner(ControlRootSigner {}),
            signature,
        }],
    }
}

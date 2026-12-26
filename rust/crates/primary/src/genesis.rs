//! Create all initial entities inside a single committer turn.
use crate::{LocalHost, Options};
use datamodel::entities::core::*;
use engine::{Engine, control::ControlInput};
use runtime::{enrollment, vault::NodeKeys};
use std::net::IpAddr;

pub(super) struct Foundation {
    pub founding: control::Founding,
    pub ca: runtime::pki::Authority,
    /// The first guard version and its copy for the guard recipient.
    pub guard: GuardKey,
    pub guard_copy: GuardKeyRecovery,
}

pub(super) fn provision(
    engine: &mut Engine,
    host: &LocalHost,
    options: &Options,
    Foundation {
        founding,
        ca,
        guard,
        guard_copy,
    }: Foundation,
    node_keys: &NodeKeys,
    tls_key_fingerprint: [u8; 32],
    now: i64,
) -> engine::Result<()> {
    let changes = founding.changes();
    let founded = control::genesis(&changes, &[])?;
    let id = founded.cluster_id;
    let leader = node(
        tls_key_fingerprint,
        node_keys.signing_key(),
        options.underlay_address,
        node_keys.seed().wireguard_public_key(),
        now,
        options.local_worker,
    );
    let write = ControlWrite {
        changes,
        signatures: vec![],
    };
    let input = ControlInput {
        nodes: vec![leader],
        leader: None,
        seal: None,
    };
    engine.apply_control(now, 1, write, input)?;
    engine.bootstrap_access(now, vec![guard.into(), guard_copy.into()])?;
    engine.provision_settings(now, settings(options, id[..6].try_into().unwrap())?)?;
    enrollment::bootstrap(engine, id, host, &founded, &tls_key_fingerprint, ca)?;
    engine.provision_defaults(now)
}

fn node(
    tls_key_fingerprint: [u8; 32],
    signing_key: NodeSigningKey,
    address: IpAddr,
    wg_public_key: [u8; 32],
    now: i64,
    worker: bool,
) -> Node {
    Node::from(LogicalNode {
        signing_key,
        enrollment_signature: None,
        id: 1,
        status: NodeLifecycleStatus::MemberActive,
        operator: NodeOperator {
            name: Label("primary".into()),
            enrolled_time: Some(now),
        },
        reported: NodeReported {
            key_material: None,
            tls_key_fingerprint,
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
        principal_id: None,
    })
}

fn settings(options: &Options, mut prefix: [u8; 6]) -> engine::Result<SystemConfig> {
    if options.http.is_some() && options.https.is_some() {
        return Err(engine::Error::Request("choose one public listener"));
    }
    let public_origin = options
        .origin
        .as_deref()
        .map(|origin| {
            let url = runtime::passkey::Url::parse(origin)
                .map_err(|_| engine::Error::Request("invalid public origin"))?;
            if !matches!(url.scheme(), "http" | "https")
                || !url.username().is_empty()
                || url.password().is_some()
                || url.path() != "/"
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(engine::Error::Request("expected an HTTP or HTTPS origin"));
            }
            if url.domain().is_none()
                || (url.scheme() == "http" && url.domain() != Some("localhost"))
            {
                return Ok(None);
            }
            let canonical = url.origin().ascii_serialization();
            engine::public_origin(&canonical)?;
            Ok(Some(canonical))
        })
        .transpose()?
        .flatten();
    prefix[0] = 0xfd;
    let http = options
        .http
        .as_deref()
        .or_else(|| options.https.is_none().then_some("127.0.0.1:8080"));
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
            auth: AuthSettings { public_origin },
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

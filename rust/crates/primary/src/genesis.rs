//! Create all initial entities inside a single committer turn.
use crate::{LocalHost, Options};
use application::local::wireguard;
use blocklog::TenantId;
use datamodel::entities::core::*;
use engine::Engine;
use runtime::enrollment;
use std::net::IpAddr;

pub(super) fn provision(
    engine: &mut Engine,
    id: TenantId,
    host: &LocalHost,
    options: &Options,
    root: RootKey,
    identifier: String,
    now: i64,
) -> engine::Result<()> {
    engine.bootstrap_access(now, vec![root.into()])?;
    engine.provision_settings(now, settings(options, id[..6].try_into().unwrap()))?;
    let primary = node(
        identifier,
        options.underlay_address,
        wireguard(&options.data)?,
        now,
        options.local_worker,
    );
    enrollment::bootstrap(engine, id, host, primary)?;
    engine.provision_defaults(now)
}

fn node(
    identifier: String,
    address: IpAddr,
    wg_public_key: String,
    now: i64,
    worker: bool,
) -> Node {
    Node {
        id: 1,
        status: NodeLifecycleStatus::MemberNormal,
        operator: NodeOperator {
            name: Label("primary".into()),
            roles: if worker {
                vec![NodeRole::Primary, NodeRole::Secondary]
            } else {
                vec![NodeRole::Primary]
            },
            enrolled_time: Some(now),
        },
        reported: NodeReported {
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
            agent: None,
        },
        invite: None,
        software: None,
        profile: None,
    }
}

fn settings(options: &Options, mut prefix: [u8; 6]) -> SystemConfig {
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
    SystemConfig {
        id: SingletonId(1),
        network_ula_prefix: prefix,
        settings: ClusterSettings {
            http_web: HttpWebSettings {
                enabled: flag(http.is_some()),
                listen: text(http.unwrap_or(":8080")),
            },
            https_web: HttpsWebSettings {
                enabled: flag(options.https.is_some()),
                listen: text(options.https.as_deref().unwrap_or(":8443")),
                tls_self_managed: flag(false),
                tls_cert_pem: None,
                acme_hosts: text(""),
                acme_email: text(""),
            },
            cluster: ClusterListenSettings {
                listen: text(options.cluster.as_deref().unwrap_or("127.0.0.1:9443")),
            },
            repo: RepoSettings { github_token: None },
            backup: BackupSettings {
                enabled: flag(false),
                s3_access_key_id: text(""),
                s3_secret_access_key: None,
                s3_bucket: text(""),
                s3_path: text(""),
                s3_region: text(""),
                s3_endpoint: text(""),
            },
            large_assets: LargeAssetsSettings {
                use_separate_s3: flag(false),
                s3_access_key_id: text(""),
                s3_secret_access_key: None,
                s3_bucket: text(""),
                s3_path: text(""),
                s3_region: text(""),
                s3_endpoint: text(""),
                keep_local_copy: flag(false),
            },
            auth: AuthSettings {
                require_passkey: flag(false),
            },
            archive: ArchiveSettings {
                enabled: flag(false),
                s3_path: text(""),
            },
        },
    }
}

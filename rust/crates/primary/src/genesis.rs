use crate::Options;
use datamodel::entities::core::*;
use std::net::IpAddr;

// Human admins have a wider grant than the one they may delegate. In
// particular an agent cannot get at existing secrets through logs.
pub(super) fn access() -> ([AuthzGrantTemplate; 2], AuthzGrant) {
    let spaces = |excluded| {
        AuthzTemplateSelectorSpaces::AuthzSpaceSelector(AuthzSpaceSelector {
            exact_spaces: None,
            all_spaces_excluding: Some(excluded),
        })
    };
    let argument = AuthzTemplateSelectorSpaces::AuthzArgument(AuthzArgument {
        argument_id: PositiveU32(1),
    });
    let cluster = AuthzGrantTemplate {
        id: 1,
        name: Identifier("cluster_admin".into()),
        builtin: true,
        spec: AuthzGrantTemplateSpec {
            arguments: vec![],
            rules: admin_rules(vec![], spaces(vec![]), spaces(vec![SpaceNumber(0)])),
        },
    };
    let space = AuthzGrantTemplate {
        id: 2,
        name: Identifier("space_admin".into()),
        builtin: true,
        spec: AuthzGrantTemplateSpec {
            arguments: vec![AuthzTemplateArgument {
                id: PositiveU32(1),
                name: Identifier("spaces".into()),
                kind: AuthzArgumentKind::Space,
            }],
            rules: admin_rules(host_permissions(), argument.clone(), argument),
        },
    };
    let roster = AuthzGrant {
        id: 1,
        name: Some(Identifier("default_user_visibility".into())),
        disabled: false,
        builtin: AuthzGrantBuiltin::UserVisibility,
        users: AuthzUserSelector {
            exact_users: None,
            all_users_excluding: Some(vec![]),
            exact_service_accounts: None,
        },
        grant: AuthzGrantGrant::AuthzRule(AuthzRule {
            effect: AuthzRuleEffect::AuthzAllow(AuthzAllow {
                delegation_allowed: true,
            }),
            selector: AuthzSelector {
                permissions: AuthzPermissionSelector {
                    exact_verbs: Some(vec![AuthzVerb::View]),
                    all_verbs_excluding: None,
                },
                spaces: AuthzSpaceSelector {
                    exact_spaces: Some(vec![SpaceNumber(0)]),
                    all_spaces_excluding: None,
                },
                entity_types: AuthzEntityTypeSelector {
                    exact_entity_types: Some(vec![AuthzEntityKind::User]),
                    all_entity_types_excluding: None,
                },
                entity_refs: all_refs(),
            },
        }),
    };
    ([cluster, space], roster)
}

fn all_refs() -> AuthzEntityRefSelector {
    AuthzEntityRefSelector {
        exact_entity_refs: None,
        all_entity_refs_excluding: Some(vec![]),
    }
}

fn host_permissions() -> Vec<AuthzVerb> {
    vec![
        AuthzVerb::UseHostMounts,
        AuthzVerb::UseHostNetwork,
        AuthzVerb::UsePrivilegedPorts,
    ]
}

fn admin_rules(
    excluded: Vec<AuthzVerb>,
    human: AuthzTemplateSelectorSpaces,
    agent: AuthzTemplateSelectorSpaces,
) -> Vec<AuthzTemplateRule> {
    let rule = |delegation_allowed, spaces, permissions, types| AuthzTemplateRule {
        effect: AuthzTemplateRuleEffect::AuthzAllow(AuthzAllow { delegation_allowed }),
        selector: AuthzTemplateSelector {
            permissions: AuthzTemplateSelectorPermissions::AuthzPermissionSelector(permissions),
            spaces,
            entity_types: AuthzTemplateSelectorEntityTypes::AuthzEntityTypeSelector(types),
            entity_refs: AuthzTemplateSelectorEntityRefs::AuthzEntityRefSelector(all_refs()),
        },
    };
    let except = |verbs| AuthzPermissionSelector {
        exact_verbs: None,
        all_verbs_excluding: Some(verbs),
    };
    let mut restricted = host_permissions();
    restricted.push(AuthzVerb::ViewLogs);
    vec![
        rule(
            false,
            human,
            except(excluded),
            AuthzEntityTypeSelector {
                exact_entity_types: None,
                all_entity_types_excluding: Some(vec![]),
            },
        ),
        rule(
            true,
            agent.clone(),
            except(restricted),
            AuthzEntityTypeSelector {
                exact_entity_types: None,
                all_entity_types_excluding: Some(vec![AuthzEntityKind::Secret]),
            },
        ),
        rule(
            true,
            agent,
            AuthzPermissionSelector {
                exact_verbs: Some(vec![AuthzVerb::View, AuthzVerb::Create]),
                all_verbs_excluding: None,
            },
            AuthzEntityTypeSelector {
                exact_entity_types: Some(vec![AuthzEntityKind::Secret]),
                all_entity_types_excluding: None,
            },
        ),
    ]
}

pub(super) fn node(identifier: String, address: IpAddr, wg_public_key: String, now: i64) -> Node {
    Node {
        id: 1,
        status: NodeLifecycleStatus::MemberNormal,
        operator: NodeOperator {
            name: Label("primary".into()),
            roles: vec![NodeRole::Primary, NodeRole::Secondary],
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

pub(super) fn settings(options: &Options, mut prefix: [u8; 6]) -> SystemConfig {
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
                password_login_enabled: flag(true),
                require_passkey: flag(false),
            },
            archive: ArchiveSettings {
                enabled: flag(false),
                s3_path: text(""),
            },
        },
    }
}

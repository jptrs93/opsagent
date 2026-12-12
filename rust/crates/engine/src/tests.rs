use super::*;
use crate::series::*;
use datamodel::entities::core::*;
use matstate::{Changes, Database, PageSize};

fn release(laws: &mut LawIndexes, old: Entity) {
    laws.stage_mutation(&old, false);
    laws.apply_committed();
}

impl LawIndexes {
    fn insert(&mut self, v: &Entity) {
        self.stage_mutation(v, true);
        self.apply_committed();
    }
}

pub(super) fn deployment(id: u64, space: u64, node: u64) -> Deployment {
    Deployment {
        id,
        name: NonEmptyString("web".into()),
        space_id: SpaceNumber(space),
        volume_id: None,
        scheduling: Scheduling {
            running: true,
            placement: SchedulingPlacement::DedicatedNodesScheduling(DedicatedNodesScheduling {
                nodes: vec![node],
            }),
            restart_generation: 0,
        },
        spec: DeploymentSpec {
            service_account: None,
            networking: NetworkingConfig {
                mode: NetworkingMode::Virtual,
                port_forwarding: vec![],
                ingress: vec![],
            },
            workload: DeploymentSpecWorkload::ContainerSpec(ContainerSpec {
                source: ContainerSpecSource::RemoteImage(RemoteImage {
                    image: "nginx".into(),
                }),
                version: "1".into(),
                upgrade_strategy: ContainerUpgradeStrategy::Recreate,
                readiness_signal: None,
                runtime: ContainerRuntime {
                    user: String::new(),
                    env_vars: Default::default(),
                    override_command: vec![],
                    override_working_dir: String::new(),
                    default_volume: DefaultVolumeMount {
                        container_path: "/data".into(),
                        disabled: false,
                    },
                    cross_deployment_mounts: vec![],
                    mounts: vec![],
                    asset_mounts: vec![],
                    dev_shm_size_kb: None,
                    file_descriptor_limit: None,
                    issued_tls_mount: None,
                    resources: None,
                },
            }),
        },
    }
}

#[test]
fn a_deployment_claims_a_space_wide_name_and_a_cluster_wide_volume() {
    let mut laws = LawIndexes::default();
    let web = deployment(10, 2, 1);
    laws.insert(&web.clone().into());
    assert!(!laws.deployments.name_taken(&web));
    assert!(laws.deployments.name_taken(&deployment(11, 2, 1)));
    assert!(laws.deployments.name_taken(&deployment(11, 2, 2)));
    assert!(!laws.deployments.name_taken(&deployment(11, 3, 1)));
    assert_eq!(laws.deployments.volumes[&10], 10);
    assert_eq!(
        laws.referring_to(NODE, 1).collect::<Vec<_>>(),
        [(DEPLOYMENT, 10)]
    );
    release(&mut laws, web.clone().into());
    assert_eq!(laws, LawIndexes::default());
}

pub(super) fn https(path: &str) -> Ingress {
    Ingress {
        hostname: Hostname("example.org".into()),
        listen: vec![],
        config: IngressConfig::HttpsConfig(HttpsConfig {
            container_port: Port(3000),
            path_prefix: path.into(),
            strip_prefix: false,
            backend_protocol: HttpBackendProtocol::Http1,
            max_request_body_bytes: None,
            flush_interval_ms: None,
            cert_source: None,
        }),
    }
}

#[test]
fn removing_a_deployment_releases_only_its_routes_and_certificate_claims() {
    let mut laws = LawIndexes::default();
    let mut web = deployment(10, 2, 1);
    web.spec.networking.ingress = vec![https("/"), https("/web")];
    let mut api = deployment(11, 3, 1);
    api.spec.networking.ingress = vec![https("/api")];
    api.volume_id = Some(52);
    api.spec.networking.port_forwarding.push(PortForward {
        protocol: PortForwardProtocol::Udp,
        host_port: Port(443),
        container_port: Port(5000),
        ip_filter: vec![],
    });
    for d in [&web, &api] {
        laws.insert(&d.clone().into());
    }
    let host = Hostname("example.org".into());
    assert_eq!(
        laws.deployments
            .ingress_owners(1, Port(443))
            .collect::<Vec<_>>(),
        [10, 11]
    );
    assert_eq!(laws.deployments.acme[&host][&10], AcmeChallenge::Http01);
    assert_eq!(laws.deployments.volumes[&52], 11);
    assert_eq!(
        laws.deployments.forwards[&(1, PortForwardProtocol::Udp, Port(443))],
        11
    );
    release(&mut laws, web.clone().into());
    assert_eq!(
        laws.deployments
            .ingress_owners(1, Port(80))
            .collect::<Vec<_>>(),
        [11]
    );
    assert_eq!(laws.deployments.certificates[&(1, host)].len(), 1);
    assert_eq!(laws.deployments.https.len(), 1);
    release(&mut laws, api.clone().into());
    assert_eq!(laws, LawIndexes::default());
}

#[test]
fn stopping_service_releases_the_ordinal_but_keeps_the_deployment_version_pinned() {
    let mut laws = LawIndexes::default();
    let mut previous = None;
    for state in [
        InstanceTarget::RunServing,
        InstanceTarget::RunDraining,
        InstanceTarget::Terminate,
        InstanceTarget::Finalized,
    ] {
        let i = Instance {
            id: 17,
            node_id: 3,
            instance_ordinal: 2,
            state,
            deployment: DeploymentRef {
                deployment_id: 8,
                version: PositiveU32(4),
            },
            pending_resource: None,
            ending: (state == InstanceTarget::Finalized).then_some(InstanceEnding::Confirmed),
        };
        if let Some(old) = previous {
            release(&mut laws, old);
        }
        let current = i.into();
        laws.insert(&current);
        previous = Some(current);
        assert_eq!(
            laws.deployments.serving.contains_key(&(8, 2)),
            state == InstanceTarget::RunServing
        );
        assert_eq!(
            laws.deployments.pins.contains(&(8, PositiveU32(4), 17)),
            state != InstanceTarget::Finalized
        );
    }
}

#[test]
fn rejection_releases_the_user_name_and_email_but_keeps_the_credential_claim() {
    let mut laws = LawIndexes::default();
    let mut user = User {
        id: 7,
        name: Some(NonEmptyString("Lee".into())),
        email: Some(NonEmptyString("lee@example.org".into())),
        status: UserStatus::UnapprovedLocked,
        invite: Some(8),
        password_hash: None,
        authentication: UserAuthentication {
            web_authn_id: vec![1],
            credentials: vec![WebAuthnCredential {
                id: NonEmptyBytes(vec![2]),
                data: NonEmptyBytes(vec![3]),
                label: "key".into(),
                created_at: 10,
                last_used_at: None,
            }],
        },
    };
    laws.insert(&user.clone().into());
    assert_eq!(laws.access.users.len(), 1);
    assert_eq!(laws.access.emails.len(), 1);
    assert!(laws.access.approved_users.is_empty());
    release(&mut laws, user.clone().into());
    user.status = UserStatus::Rejected;
    laws.insert(&user.clone().into());
    assert!(laws.access.users.is_empty());
    assert!(laws.access.emails.is_empty());
    assert_eq!(laws.access.credentials[&NonEmptyBytes(vec![2])], 7);
    assert_eq!(laws.referring_to(USER_INVITE, 8).next(), Some((USER, 7)));
}

// Each fixture value selects a sibling key. MatDB stores the actual version
// key, Element framing and tombstone representation.
fn element(series: u32, name: Option<&str>) -> Vec<u8> {
    let value = name.map(|name| {
        let space_id = SpaceNumber(2);
        let key = FileName(name.into());
        let entity = match series {
            PLAIN_VALUE => Entity::from(PlainValue {
                id: 7,
                space_id,
                fs: PlainValueFs {
                    key,
                    directory_id: None,
                },
                value: String::new(),
            }),
            ASSET => Entity::from(Asset {
                id: 7,
                space_id,
                fs: AssetFs {
                    key,
                    directory_id: None,
                },
                size_bytes: 1,
                sha256: [1; 32],
                storage_key: NonEmptyString("asset".into()),
            }),
            SECRET => Entity::from(Secret {
                id: 9,
                space_id,
                fs: SecretFs {
                    key,
                    directory_id: None,
                },
                value: None,
                sealed: Some(SealedSecret {
                    smk_version: PositiveU32(1),
                    ciphertext: NonEmptyBytes(vec![1]),
                    nonce: NonEmptyBytes(vec![2]),
                }),
            }),
            _ => unreachable!(),
        };
        NonEmptyBytes(entity.encoded())
    });
    let mut bytes = Vec::new();
    Element {
        metadata: NonEmptyBytes(vec![1]),
        value,
    }
    .encode(&mut bytes);
    bytes
}

#[test]
fn committed_claims_survive_history_pruning_and_rebuild_from_the_latest_version() {
    let path = std::env::temp_dir().join(format!("tenant-indexes-{}", std::process::id()));
    let page = PageSize::new(16384).unwrap();
    let mut db =
        Database::create_with_indexes(&path, page, &series(), TenantIndexes::default()).unwrap();
    let mut w = db.begin_write();
    for series in [PLAIN_VALUE, ASSET] {
        w.apply(
            series,
            Changes {
                adds: &[(&key(7, 1), &element(series, Some("config")))],
                ..Default::default()
            },
        )
        .unwrap();
    }
    w.commit(vec![]).unwrap();
    let sibling = (SpaceNumber(2), None, FileName("config".into()));
    assert_eq!(db.indexes.laws.files.assets[&sibling], AssetEntry::Asset(7));
    assert_eq!(
        db.indexes.laws.files.vault[&sibling],
        VaultEntry::PlainValue(7)
    );
    let mut w = db.begin_write();
    w.apply(
        PLAIN_VALUE,
        Changes {
            adds: &[(&key(7, 2), &element(PLAIN_VALUE, None))],
            ..Default::default()
        },
    )
    .unwrap();
    drop(w);
    assert_eq!(
        db.indexes.laws.files.vault[&sibling],
        VaultEntry::PlainValue(7)
    );

    let mut w = db.begin_write();
    w.apply(
        SECRET,
        Changes {
            adds: &[(&key(9, 1), &element(SECRET, Some("config")))],
            ..Default::default()
        },
    )
    .unwrap();
    w.apply(
        PLAIN_VALUE,
        Changes {
            adds: &[(&key(7, 2), &element(PLAIN_VALUE, None))],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    assert_eq!(db.indexes.laws.files.vault[&sibling], VaultEntry::Secret(9));
    assert!(
        db.indexes
            .version(&db.state, PLAIN_VALUE, 7, 1)
            .unwrap()
            .unwrap()
            .value
            .is_some()
    );
    assert!(
        db.indexes
            .version(&db.state, PLAIN_VALUE, 7, 2)
            .unwrap()
            .unwrap()
            .value
            .is_none()
    );
    db.sync().unwrap();
    let reopen =
        || Database::open_with_indexes(&path, page, &series(), TenantIndexes::default()).unwrap();
    let expected = db.indexes.laws;
    let mut db = reopen();
    assert_eq!(db.indexes.laws, expected);
    let mut w = db.begin_write();
    w.apply(
        PLAIN_VALUE,
        Changes {
            prunes: &[&key(7, 1), &key(7, 2)],
            ..Default::default()
        },
    )
    .unwrap();
    w.apply(
        SECRET,
        Changes {
            adds: &[
                (&key(9, 2), &element(SECRET, Some("new"))),
                (&key(9, 3), &element(SECRET, Some("last"))),
            ],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    let mut w = db.begin_write();
    w.apply(
        SECRET,
        Changes {
            prunes: &[&key(9, 1)],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    assert_eq!(db.indexes.laws.files.vault.len(), 1);
    assert_eq!(
        db.indexes.laws.files.vault[&(SpaceNumber(2), None, FileName("last".into()))],
        VaultEntry::Secret(9)
    );
    let mut w = db.begin_write();
    w.apply(
        SECRET,
        Changes {
            prunes: &[&key(9, 3)],
            adds: &[(&key(9, 4), &element(SECRET, Some("moved")))],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    assert_eq!(db.indexes.laws.files.vault.len(), 1);
    assert_eq!(
        db.indexes.laws.files.vault[&(SpaceNumber(2), None, FileName("moved".into()))],
        VaultEntry::Secret(9)
    );
    db.sync().unwrap();
    assert_eq!(reopen().indexes.laws, db.indexes.laws);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn grant_changes_can_find_the_users_template_and_spaces_to_recheck() {
    let mut laws = LawIndexes::default();
    let grant = AuthzGrant {
        id: 4,
        name: None,
        disabled: false,
        builtin: AuthzGrantBuiltin::None,
        users: AuthzUserSelector {
            exact_users: Some(vec![7]),
            all_users_excluding: None,
            exact_service_accounts: None,
        },
        grant: AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
            template_id: 2,
            args: vec![AuthzArgumentBinding {
                argument_id: PositiveU32(1),
                values: AuthzArgumentBindingValues::AuthzSpaceValues(AuthzSpaceValues {
                    values: vec![SpaceNumber(3)],
                }),
            }],
        }),
    };
    laws.insert(&grant.clone().into());
    assert!(laws.access.grants.is_empty());
    assert!(laws.access.enabled_grants.contains(&4));
    for (series, id) in [(USER, 7), (GRANT_TEMPLATE, 2), (SPACE, 3)] {
        assert_eq!(
            laws.referring_to(series, id).collect::<Vec<_>>(),
            [(GRANT, 4)]
        );
    }
    release(&mut laws, grant.clone().into());
    assert_eq!(laws, LawIndexes::default());
}

#[test]
fn a_failed_issuance_releases_its_hostname_and_keeps_its_node_references() {
    let mut laws = LawIndexes::default();
    let mut attempt = AcmeIssuanceAttempt {
        id: 5,
        hostname: Hostname("web.example.org".into()),
        attempt: PositiveU32(1),
        method: AcmeChallenge::Http01,
        initiator: 7,
        answering_nodes: vec![7, 9],
        state: AcmeIssuanceState::Requested,
        challenge: None,
        certificate: None,
        failure: None,
        ready_reports: vec![],
    };
    laws.insert(&attempt.clone().into());
    assert_eq!(laws.names.issuances[&attempt.hostname], 5);
    release(&mut laws, attempt.clone().into());
    attempt.state = AcmeIssuanceState::Failed;
    attempt.failure = Some(AcmeIssuanceFailure {
        reason: "timed out".into(),
        retry_after: 60,
    });
    laws.insert(&attempt.clone().into());
    assert!(laws.names.issuances.is_empty());
    assert_eq!(
        laws.referring_to(NODE, 7).collect::<Vec<_>>(),
        [(ACME_ISSUANCE, 5)]
    );
    release(&mut laws, attempt.clone().into());
    assert_eq!(laws, LawIndexes::default());
}

#[test]
fn reports_keep_separate_log_and_metric_sequences_and_only_reference_the_node() {
    let mut laws = LawIndexes::default();
    use datamodel::entities::reported::*;
    let location = ChunkLocation {
        local: true,
        archive: None,
    };
    laws.insert(
        &LogChunk {
            id: 20,
            node_id: 2,
            deployment_id: 3,
            day: 12,
            level: 1,
            seq: 1,
            min_time: 0,
            max_time: 1,
            row_count: ChunkRows(1),
            size_bytes: ChunkBytes(20),
            sha256: [0; 32],
            location: location.clone(),
        }
        .into(),
    );
    laws.insert(
        &DeploymentMetricsChunk {
            id: 30,
            node_id: 2,
            deployment_id: 3,
            day: 12,
            seq: PositiveU32(1),
            min_time: 0,
            max_time: 1,
            row_count: ChunkRows(1),
            size_bytes: ChunkBytes(20),
            sha256: [0; 32],
            location: location.clone(),
        }
        .into(),
    );
    laws.insert(
        &NodeMetricsChunk {
            id: 40,
            node_id: 2,
            day: 12,
            seq: PositiveU32(1),
            min_time: 0,
            max_time: 1,
            row_count: ChunkRows(1),
            size_bytes: ChunkBytes(20),
            sha256: [0; 32],
            location,
        }
        .into(),
    );
    assert_eq!(laws.reports.logs[&(2, 3, 12, 1)], 20);
    assert_eq!(
        laws.reports.deployment_metrics[&(2, 3, 12, PositiveU32(1))],
        30
    );
    assert_eq!(laws.reports.node_metrics[&(2, 12, PositiveU32(1))], 40);
    assert_eq!(laws.referring_to(NODE, 2).count(), 3);
    assert_eq!(laws.referring_to(DEPLOYMENT, 3).count(), 0);
}

#[test]
fn matdb_callback_ignores_accepted_and_unaccepted_staging() {
    let path = std::env::temp_dir().join(format!("staging-callback-{}", std::process::id()));
    let page = PageSize::new(16384).unwrap();
    let mut db =
        Database::create_with_indexes(&path, page, &series(), TenantIndexes::default()).unwrap();
    let laws = &mut db.indexes.laws;
    let accepted = deployment(6, 2, 1);
    let mut pending = deployment(7, 2, 1);
    pending.name = NonEmptyString("api".into());
    laws.stage_mutation(&accepted.clone().into(), true);
    laws.accept_operation();
    laws.stage_mutation(&pending.clone().into(), true);
    assert_eq!(
        laws.deployments
            .names
            .owner(accepted.space_id, &accepted.name),
        Some(6)
    );
    assert_eq!(
        laws.deployments
            .names
            .owner(pending.space_id, &pending.name),
        Some(7)
    );
    assert!(laws.deployments.names.committed.is_empty());
    // The only record in this commit is a plain value. No deployment
    // entry from either part of the staging buffer may survive.
    let mut w = db.begin_write();
    w.apply(
        PLAIN_VALUE,
        Changes {
            adds: &[(&key(7, 1), &element(PLAIN_VALUE, Some("committed")))],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    assert_eq!(db.indexes.laws.deployments, Deployments::default());
    assert_eq!(db.indexes.laws.referring_to(NODE, 1).count(), 0);
    assert_eq!(
        db.indexes
            .laws
            .files
            .vault_entry(&(SpaceNumber(2), None, FileName("committed".into()))),
        Some(VaultEntry::PlainValue(7))
    );
    db.sync().unwrap();
    let reopened =
        Database::open_with_indexes(&path, page, &series(), TenantIndexes::default()).unwrap();
    assert_eq!(db.indexes.laws, reopened.indexes.laws);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn rejected_certificate_change_preserves_the_accepted_owners() {
    let mut laws = LawIndexes::default();
    let make = |id, path: &str, challenge| {
        let mut d = deployment(id, id, 1);
        let mut route = https(path);
        let IngressConfig::HttpsConfig(h) = &mut route.config else {
            unreachable!()
        };
        h.cert_source = Some(HttpsConfigCertSource::AcmeCertSource(AcmeCertSource {
            challenge,
        }));
        d.spec.networking.ingress.push(route);
        Entity::from(d)
    };
    let a = make(2, "/a", AcmeChallenge::Http01);
    let b = make(3, "/b", AcmeChallenge::Http01);
    let new_b = make(3, "/b", AcmeChallenge::TlsAlpn01);
    let new_c = make(4, "/c", AcmeChallenge::TlsAlpn01);
    laws.insert(&a);
    laws.stage_mutation(&b, true);
    laws.deployments.check_certificates().unwrap();
    laws.accept_operation();
    laws.stage_mutation(&b, false);
    laws.stage_mutation(&new_b, true);
    assert!(laws.deployments.check_certificates().is_err());
    laws.discard_operation();
    // Removing the committed owner still leaves the accepted owner.
    laws.stage_mutation(&a, false);
    laws.stage_mutation(&new_c, true);
    assert!(laws.deployments.check_certificates().is_err());
    laws.discard_operation();
    assert_eq!(
        laws.deployments
            .ingress_owners(1, Port(443))
            .collect::<Vec<_>>(),
        [2, 3]
    );
    laws.stage_mutation(&a, false);
    laws.stage_mutation(&b, false);
    laws.stage_mutation(&new_b, true);
    laws.stage_mutation(&new_c, true);
    laws.deployments.check_certificates().unwrap();
    laws.accept_operation();
    assert_eq!(
        laws.deployments
            .ingress_owners(1, Port(443))
            .collect::<Vec<_>>(),
        [3, 4]
    );
    laws.discard_block();
    assert_eq!(
        laws.deployments
            .ingress_owners(1, Port(443))
            .collect::<Vec<_>>(),
        [2]
    );
}

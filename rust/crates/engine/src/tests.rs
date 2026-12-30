use super::*;
use crate::series::*;
use datamodel::entities::core::*;
use matstate::{Changes, Database, PageSize};

// The fixtures found first: key 1 is ingress, key 2 the leader scope and
// key s + 2 belongs to space s.
pub(super) fn ingress_content() -> CustodialSealed {
    CustodialSealed {
        key_id: 1,
        ..content(None)
    }
}

pub(super) fn content(space: Option<SpaceNumber>) -> CustodialSealed {
    CustodialSealed {
        key_id: space.map_or(2, |s| s.0 + 2),
        encrypted_value: NonEmptyBytes(vec![3; 64]),
        wrap_hash: [4; 32],
        sealed_dek_wrap: GuardSeal {
            guard_key_version: PositiveU32(1),
            nonce: NonEmptyBytes(vec![2]),
            ciphertext: NonEmptyBytes(vec![8]),
        },
    }
}

fn view(v: &Entity) -> EntityView {
    EntityView::trusted(v.series(), v.encoded().into()).unwrap()
}

fn release(laws: &mut LawIndexes, old: Entity) {
    laws.stage_mutation(&view(&old), false);
    laws.apply_committed();
}

impl LawIndexes {
    fn insert(&mut self, v: &Entity) {
        self.stage_mutation(&view(v), true);
        self.apply_committed();
    }
}

pub(super) fn source(spaces: &[u64]) -> Source {
    Source {
        id: 1,
        space_id: None,
        name: Label("web image".into()),
        available_to: spaces.iter().copied().map(SpaceNumber).collect(),
        origin: SourceOrigin::SourceImage(SourceImage {
            image: NonEmptyString("nginx".into()),
        }),
        verification: SourceVerification::PinnedInput(PinnedInput {}),
        credential: None,
    }
}

pub(super) fn deployment(id: u64, space: u64, node: u64) -> Deployment {
    let source = ContainerSource::RemoteImage(RemoteImage {
        image: NonEmptyString("nginx".into()),
        version: Some(NonEmptyString("1".into())),
    });
    Deployment::from(LogicalDeployment {
        id,
        name: DeploymentName("web".into()),
        space_id: SpaceNumber(space),
        volume_id: None,
        scheduling: Scheduling {
            running: true,
            placement: SchedulingPlacement::DedicatedNodesScheduling(DedicatedNodesScheduling {
                nodes: vec![node],
            }),
            restart_generation: 0,
        },
        spec: DeploymentSpec::ContainerSpec(ContainerSpec {
            source_ref: SourceRef {
                source_id: 1,
                version: PositiveU32(1),
            },
            input_digest: datamodel::signing::input_digest(&source),
            artifact_sha256: Some([0xAB; 32]),
            input_signature: None,
            uses_host_mounts: false,
            service_account: None,
            networking: NetworkingConfig {
                connects_to: vec![],
                mode: NetworkingMode::Virtual,
                port_forwarding: vec![],
            },
            upgrade_strategy: ContainerSpecUpgradeStrategy::Recreate(Recreate {}),
            container: Container {
                source,
                runtime: ContainerRuntime {
                    user: None,
                    env_vars: Default::default(),
                    override_command: vec![],
                    override_working_dir: None,
                    default_volume: ContainerRuntimeDefaultVolume::DefaultPath(DefaultPath {}),
                    cross_deployment_mounts: vec![],
                    host_mounts: vec![],
                    asset_mounts: vec![],
                    dev_shm_size_bytes: None,
                    file_descriptor_limit: None,
                    resources: None,
                },
            },
        }),
        dependencies: Default::default(),
    })
}

#[test]
fn a_deployment_claims_a_space_wide_name_and_a_cluster_wide_volume() {
    let mut laws = LawIndexes::default();
    let web = deployment(10, 2, 1);
    laws.insert(&web.clone().into());
    let taken = |d: &Deployment| laws.deployments.name_taken(&datamodel::views::of(d));
    assert!(!taken(&web));
    assert!(taken(&deployment(11, 2, 1)));
    assert!(taken(&deployment(11, 2, 2)));
    assert!(!taken(&deployment(11, 3, 1)));
    assert_eq!(laws.deployments.volumes[&10], 10);
    assert_eq!(
        laws.referring_to(NODE, 1).collect::<Vec<_>>(),
        [(DEPLOYMENT, 10)]
    );
    release(&mut laws, web.clone().into());
    assert_eq!(laws, LawIndexes::default());
}

pub(super) fn https(target: u64, path: &str) -> Ingress {
    Ingress {
        id: 0,
        hostname: Hostname("example.org".into()),
        listen: vec![],
        config: IngressConfig::HttpsConfig(HttpsConfig {
            cert_source: None,
            routes: vec![HttpsRoute {
                target: IngressTarget {
                    deployment_id: target,
                    container_port: Port(3000),
                },
                path_prefix: path.into(),
                strip_prefix: false,
                backend_protocol: HttpBackendProtocol::Http1,
                max_request_body_bytes: None,
                flush_interval_ms: None,
            }],
        }),
    }
}

pub(super) fn certificate_ingress(id: u64, secret_id: u64) -> Ingress {
    let mut i = https(2, "/");
    i.id = id;
    let IngressConfig::HttpsConfig(h) = &mut i.config else {
        unreachable!()
    };
    h.cert_source = Some(HttpsConfigCertSource::SecretCertSource(SecretCertSource {
        secret: SecretRef {
            secret_id,
            version: PositiveU32(1),
        },
    }));
    i
}

#[test]
fn removing_an_ingress_releases_only_its_hostname_and_references() {
    let mut laws = LawIndexes::default();
    laws.insert(&deployment(10, 2, 1).into());
    let mut web = https(10, "/");
    web.id = 1;
    let mut api = https(10, "/api");
    api.id = 2;
    api.hostname = Hostname("api.example.org".into());
    laws.insert(&web.clone().into());
    laws.insert(&api.clone().into());
    assert_eq!(laws.ingresses_on(1).collect::<Vec<_>>(), [1, 2]);
    release(&mut laws, web.clone().into());
    assert_eq!(laws.ingresses_on(1).collect::<Vec<_>>(), [2]);
    assert_eq!(laws.names.ingress(&web.hostname), None);
    assert_eq!(laws.names.ingress(&api.hostname), Some(2));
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
    let mut user = User::from(LogicalUser {
        id: 7,
        status: UserStatus::UnapprovedLocked,
        invite: Some(8),
        web_authn_id: vec![1],
    });
    laws.insert(&user.clone().into());
    laws.insert(
        &UserProfile::from(LogicalUserProfile {
            user_id: 7,
            name: Some(NonEmptyString("Lee".into())),
            email: Some(NonEmptyString("lee@example.org".into())),
        })
        .into(),
    );
    laws.insert(
        &UserKey {
            id: 1,
            user_id: 7,
            material: UserKeyMaterial::WebAuthnKey(WebAuthnKey {
                credential_id: NonEmptyBytes(vec![2]),
                public_key: NonEmptyBytes(vec![3]),
            }),
            status: UserKeyStatus::Active,
            label: "key".into(),
        }
        .into(),
    );
    assert_eq!(laws.access.users.len(), 1);
    assert_eq!(laws.access.emails.len(), 1);
    assert!(laws.access.approved_users.is_empty());
    laws.stage_mutation(&view(&user.clone().into()), false);
    user.unredacted.status = UserStatus::Rejected;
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
            PLAIN_VALUE_PLACEMENT => {
                Entity::from(PlainValuePlacement::from(LogicalPlainValuePlacement {
                    plain_value_id: 7,
                    space_id,
                    key,
                    directory_id: None,
                }))
            }
            ASSET_PLACEMENT => Entity::from(AssetPlacement::from(LogicalAssetPlacement {
                asset_id: 7,
                space_id,
                key,
                directory_id: None,
            })),
            SECRET_PLACEMENT => Entity::from(SecretPlacement::from(LogicalSecretPlacement {
                secret_id: 9,
                space_id: Some(space_id),
                key,
                directory_id: None,
            })),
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
    for series in [PLAIN_VALUE_PLACEMENT, ASSET_PLACEMENT] {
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
    let sibling = (Some(SpaceNumber(2)), None, FileName("config".into()));
    assert_eq!(
        db.indexes.laws.files.vault[&sibling],
        VaultEntry::PlainValue(7)
    );
    let mut w = db.begin_write();
    w.apply(
        PLAIN_VALUE_PLACEMENT,
        Changes {
            adds: &[(&key(7, 2), &element(PLAIN_VALUE_PLACEMENT, None))],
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
        SECRET_PLACEMENT,
        Changes {
            adds: &[(&key(9, 1), &element(SECRET_PLACEMENT, Some("config")))],
            ..Default::default()
        },
    )
    .unwrap();
    w.apply(
        PLAIN_VALUE_PLACEMENT,
        Changes {
            adds: &[(&key(7, 2), &element(PLAIN_VALUE_PLACEMENT, None))],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    assert_eq!(db.indexes.laws.files.vault[&sibling], VaultEntry::Secret(9));
    assert!(
        db.indexes
            .version(&db.state, PLAIN_VALUE_PLACEMENT, 7, 1)
            .unwrap()
            .unwrap()
            .value
            .is_some()
    );
    assert!(
        db.indexes
            .version(&db.state, PLAIN_VALUE_PLACEMENT, 7, 2)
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
        PLAIN_VALUE_PLACEMENT,
        Changes {
            prunes: &[&key(7, 1), &key(7, 2)],
            ..Default::default()
        },
    )
    .unwrap();
    w.apply(
        SECRET_PLACEMENT,
        Changes {
            adds: &[
                (&key(9, 2), &element(SECRET_PLACEMENT, Some("new"))),
                (&key(9, 3), &element(SECRET_PLACEMENT, Some("last"))),
            ],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    let mut w = db.begin_write();
    w.apply(
        SECRET_PLACEMENT,
        Changes {
            prunes: &[&key(9, 1)],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    assert_eq!(db.indexes.laws.files.vault.len(), 1);
    assert_eq!(
        db.indexes.laws.files.vault[&(Some(SpaceNumber(2)), None, FileName("last".into()))],
        VaultEntry::Secret(9)
    );
    let mut w = db.begin_write();
    w.apply(
        SECRET_PLACEMENT,
        Changes {
            prunes: &[&key(9, 3)],
            adds: &[(&key(9, 4), &element(SECRET_PLACEMENT, Some("moved")))],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    assert_eq!(db.indexes.laws.files.vault.len(), 1);
    assert_eq!(
        db.indexes.laws.files.vault[&(Some(SpaceNumber(2)), None, FileName("moved".into()))],
        VaultEntry::Secret(9)
    );
    db.sync().unwrap();
    assert_eq!(reopen().indexes.laws, db.indexes.laws);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn grant_changes_can_find_the_users_template_and_spaces_to_recheck() {
    let mut laws = LawIndexes::default();
    let grant = SpaceGrant {
        id: 4,
        space_id: SpaceNumber(3),
        name: None,
        disabled: false,
        subjects: SpaceGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![7] }),
        terms: SpaceGrantTerms {
            grant: SpaceGrantTermsGrant::SpaceTemplateBinding(SpaceTemplateBinding {
                template_id: 2,
                deployments: None,
                service_accounts: None,
                sources: None,
            }),
        },
    };
    laws.insert(&grant.clone().into());
    assert!(laws.access.space_grants.is_empty());
    assert!(!laws.access.enabled_grants.contains(&4));
    for (series, id) in [(USER, 7), (SPACE_GRANT_TEMPLATE, 2), (SPACE, 3)] {
        assert_eq!(
            laws.referring_to(series, id).collect::<Vec<_>>(),
            [(SPACE_GRANT, 4)]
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
        reason: AcmeFailureReason::DeadlineExceeded,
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
        &LogChunk::from(datamodel::entities::reported::LogicalLogChunk {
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
        })
        .into(),
    );
    laws.insert(
        &DeploymentMetricsChunk::from(
            datamodel::entities::reported::LogicalDeploymentMetricsChunk {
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
            },
        )
        .into(),
    );
    laws.insert(
        &NodeMetricsChunk::from(datamodel::entities::reported::LogicalNodeMetricsChunk {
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
        })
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
    pending.unredacted.name = DeploymentName("api".into());
    laws.stage_mutation(&view(&accepted.clone().into()), true);
    laws.accept_operation();
    laws.stage_mutation(&view(&pending.clone().into()), true);
    assert_eq!(
        laws.deployments
            .names
            .owner(accepted.unredacted.space_id, &accepted.unredacted.name),
        Some(6)
    );
    assert_eq!(
        laws.deployments
            .names
            .owner(pending.unredacted.space_id, &pending.unredacted.name),
        Some(7)
    );
    assert!(laws.deployments.names.committed.is_empty());
    // The only record in this commit is a plain value. No deployment
    // entry from either part of the staging buffer may survive.
    let mut w = db.begin_write();
    w.apply(
        PLAIN_VALUE_PLACEMENT,
        Changes {
            adds: &[(
                &key(7, 1),
                &element(PLAIN_VALUE_PLACEMENT, Some("committed")),
            )],
            ..Default::default()
        },
    )
    .unwrap();
    w.commit(vec![]).unwrap();
    assert_eq!(db.indexes.laws.deployments, Deployments::default());
    assert_eq!(db.indexes.laws.referring_to(NODE, 1).count(), 0);
    assert_eq!(
        db.indexes.laws.files.vault_entry(&(
            Some(SpaceNumber(2)),
            None,
            FileName("committed".into())
        )),
        Some(VaultEntry::PlainValue(7))
    );
    db.sync().unwrap();
    let reopened =
        Database::open_with_indexes(&path, page, &series(), TenantIndexes::default()).unwrap();
    assert_eq!(db.indexes.laws, reopened.indexes.laws);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn rejected_hostname_claim_preserves_accepted_retargeting() {
    let mut laws = LawIndexes::default();
    let mut a = https(2, "/");
    a.id = 1;
    let mut b = https(3, "/b");
    b.id = 1;
    laws.insert(&a.clone().into());
    laws.stage_mutation(&view(&a.clone().into()), false);
    laws.stage_mutation(&view(&b.into()), true);
    laws.names.check_unique().unwrap();
    laws.accept_operation();
    let mut duplicate = https(4, "/c");
    duplicate.id = 2;
    laws.stage_mutation(&view(&duplicate.into()), true);
    assert!(laws.names.check_unique().is_err());
    laws.discard_operation();
    assert_eq!(laws.names.ingress(&a.hostname), Some(1));
    assert_eq!(laws.ingresses_for(3).collect::<Vec<_>>(), [1]);
    assert_eq!(laws.ingresses_for(2).next(), None);
    laws.discard_block();
    assert_eq!(laws.ingresses_for(2).collect::<Vec<_>>(), [1]);
    assert_eq!(laws.ingresses_for(3).next(), None);
}

#[test]
fn a_redacted_move_reconstructs_the_author_digest_and_binds_private_deployment_fields() {
    use datamodel::{
        Record, block::WriteEvent, operation_id::client, protocols::*, wire::CoreEvent,
    };
    let mut parts = CustodialWriteParts {
        custody: CustodyKeyContext {
            cluster: [1; 32],
            suite: CustodySuite::Standard,
            key: CustodialKey {
                id: 3,
                scope: datamodel::custody::Scope::Space(SpaceNumber(2)).into(),
                epoch: PositiveU64(1),
                state: CustodialKeyState::Established(Established {
                    public_key: [2; 32],
                }),
            },
        },
        encrypted_value: NonEmptyBytes(vec![9; 72]),
        wrap: DataKeyWrap {
            point: [1; 32],
            ciphertext: vec![2; 72],
            challenge: [3; 32],
            second: None,
            origin: [5; 32],
            response: [4; 32],
        },
    };
    let changes = |parts: &CustodialWriteParts, id, image: &str| {
        let clone = Secret::from(LogicalSecret {
            id,
            purpose: None,
            ingress_hostname: None,
            space_id: Some(SpaceNumber(2)),
            sealed: (id != 0).then(|| CustodialSealed {
                key_id: parts.custody.key.id,
                encrypted_value: parts.encrypted_value.clone(),
                wrap_hash: sha2::Sha256::digest(parts.wrap.encoded()).into(),
                sealed_dek_wrap: GuardSeal {
                    guard_key_version: PositiveU32(1),
                    nonce: NonEmptyBytes(vec![8; 24]),
                    ciphertext: NonEmptyBytes(vec![11; 80]),
                },
            }),
        });
        let mut d = deployment(5, 2, 1);
        d.unredacted.dependencies.secrets.push(SecretRef {
            secret_id: if id == 0 { 1 << 52 } else { id },
            version: PositiveU32(1),
        });
        let c = &mut d.redacted.spec.as_container_mut().container;
        c.source = ContainerSource::RemoteImage(RemoteImage {
            image: NonEmptyString(image.into()),
            version: None,
        });
        c.runtime.env_vars.insert(
            EnvKey("TOKEN".into()),
            ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index: 0 }),
        );
        let mut ingress = https(5, "/");
        ingress.id = 9;
        let IngressConfig::HttpsConfig(h) = &mut ingress.config else {
            unreachable!()
        };
        h.cert_source = Some(HttpsConfigCertSource::SecretCertSource(SecretCertSource {
            secret: SecretRef {
                secret_id: if id == 0 { 1 << 52 } else { id },
                version: PositiveU32(1),
            },
        }));
        [
            Mutation::Clone {
                entity: clone.into(),
                source_id: 6,
            },
            Mutation::Create(
                SecretPlacement::from(LogicalSecretPlacement {
                    secret_id: id,
                    space_id: Some(SpaceNumber(2)),
                    key: FileName("token".into()),
                    directory_id: None,
                })
                .into(),
            ),
            Mutation::Update {
                entity: d.into(),
                version: 3,
            },
            Mutation::Update {
                entity: ingress.into(),
                version: 2,
            },
            Mutation::Delete {
                entity_type: EntityType::SecretPlacement,
                id: 6,
                version: 2,
            },
            Mutation::Delete {
                entity_type: EntityType::Secret,
                id: 6,
                version: 2,
            },
        ]
    };
    use sha2::Digest;
    let author = SessionInfo {
        cluster: [0; 32],
        write_trust: datamodel::control::WriteTrust::TrustedLeader,
        observed_block: 0,
        kind: SessionKind::User,
        principal_id: 1,
        session_id: 1,
        expires_at: 90,
    };
    let write = author.write(client::SECRET_MOVE, 2, changes(&parts, 0, "example"));
    parts.wrap.origin = write.custody_origin().unwrap();
    let proof = datamodel::authority::WriteProof {
        key_id: 9,
        scheme: datamodel::authority::ProofScheme::Ed25519,
        signature: vec![],
    };
    let digest = |e: &CoreEvent| proof.challenge(&author.cluster, e, None).unwrap();
    let expected = digest(&write.signing_event(Some(&parts)).unwrap());
    let frame = |id, image| {
        CoreEvent::from_full(&WriteEvent {
            header: write.header.clone().into(),
            mutations: changes(&parts, id, image)
                .into_iter()
                .map(Into::into)
                .collect(),
            signature: None,
        })
    };
    let redacted = frame(12, "example");
    assert_eq!(digest(&redacted), expected);
    let accepted = &redacted.mutations[2];
    let authored = &frame(0, "example").mutations[2];
    assert_eq!(accepted.commitments.len(), 1);
    assert_eq!(accepted.commitments, authored.commitments);
    assert_ne!(accepted.unredacted, authored.unredacted);
    let public = datamodel::partitions::unredacted::Deployment::decode(
        accepted.unredacted.as_deref().unwrap(),
    )
    .unwrap();
    assert_eq!(
        public.dependencies.secrets,
        [SecretRef {
            secret_id: 12,
            version: PositiveU32(1)
        }]
    );
    let mut tampered = redacted.clone();
    let mut wrong = public;
    wrong.dependencies.secrets[0].secret_id = 13;
    tampered.mutations[2].unredacted = Some(wrong.encoded());
    assert_ne!(digest(&tampered), expected);
    let changed = frame(12, "other");
    assert_eq!(
        changed.mutations[2].unredacted,
        redacted.mutations[2].unredacted
    );
    assert_ne!(digest(&changed), expected);
}

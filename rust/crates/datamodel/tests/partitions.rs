use datamodel::{
    Record,
    codec::Malformed,
    entities::{core::*, reported::*},
    operations::{EntityRecord, EntityType},
    partitions::{is_split, merge, redacted, split, unredacted},
};

fn round_trip<T: EntityRecord>(entity: &T) -> (Vec<u8>, Vec<u8>) {
    let ty = T::TYPE as u32;
    let bytes = entity.encoded();
    let (hidden, visible) = split(ty, &bytes).unwrap();
    assert_eq!(merge(ty, hidden, visible).unwrap(), bytes);
    (hidden.to_vec(), visible.to_vec())
}

#[test]
fn original_tags_are_preserved_and_cross_partition_fields_are_rejected() {
    let plain = PlainValue::from(LogicalPlainValue {
        id: 9,
        key: FileName("A".into()),
        space_id: SpaceNumber(5),
        value: "B".into(),
        directory_id: Some(1),
    });
    let (hidden, visible) = round_trip(&plain);
    assert_eq!(hidden, [18, 1, b'A', 34, 1, b'B']);
    assert_eq!(visible, [8, 9, 24, 5, 40, 1]);
    assert!(is_split(EntityType::PlainValue as u32));
    assert_eq!(
        merge(EntityType::PlainValue as u32, &visible, &hidden),
        Err(Malformed)
    );
}

#[test]
fn a_deployment_keeps_resources_visible_inside_its_hidden_container() {
    let mut deployment = Deployment::from(LogicalDeployment {
        id: 17,
        name: DeploymentName("web".into()),
        space_id: SpaceNumber(3),
        volume_id: None,
        scheduling: Scheduling {
            running: true,
            placement: SchedulingPlacement::DedicatedNodesScheduling(DedicatedNodesScheduling {
                nodes: vec![7],
            }),
            restart_generation: 2,
        },
        spec: DeploymentSpec::ContainerSpec(ContainerSpec {
            uses_host_mounts: false,
            service_account: Some(10),
            networking: NetworkingConfig {
                mode: NetworkingMode::Virtual,
                port_forwarding: vec![],
            },
            upgrade_strategy: ContainerSpecUpgradeStrategy::Recreate(Recreate {}),
            container: Container {
                source: ContainerSource::RemoteImage(RemoteImage {
                    image: NonEmptyString("nginx".into()),
                    version: Some(NonEmptyString("1".into())),
                }),
                runtime: ContainerRuntime {
                    user: None,
                    env_vars: [(
                        EnvKey("PASSWORD".into()),
                        ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index: 0 }),
                    )]
                    .into(),
                    override_command: vec!["private-command".into()],
                    override_working_dir: None,
                    default_volume: ContainerRuntimeDefaultVolume::AtPath(AtPath {
                        container_path: ContainerPath("/private/path".into()),
                    }),
                    cross_deployment_mounts: vec![],
                    host_mounts: vec![],
                    asset_mounts: vec![],
                    dev_shm_size_bytes: None,
                    file_descriptor_limit: None,
                    resources: None,
                },
            },
        }),
        dependencies: DeploymentDependencies {
            secrets: vec![SecretRef {
                secret_id: 42,
                version: PositiveU32(6),
            }],
            ..Default::default()
        },
    });
    let (hidden, visible) = round_trip(&deployment);
    let logical = LogicalDeployment::try_from(deployment.clone()).unwrap();
    assert_eq!(Deployment::from(logical), deployment);
    assert!(hidden.windows(13).any(|b| b == b"/private/path"));
    assert!(!visible.windows(13).any(|b| b == b"/private/path"));
    let mut inconsistent = deployment.clone();
    inconsistent
        .unredacted
        .spec
        .as_container_mut()
        .container
        .runtime
        .default_volume = unredacted::ContainerRuntimeDefaultVolume::NoVolume(NoVolume {});
    assert_eq!(
        LogicalDeployment::try_from(inconsistent.clone()),
        Err(Malformed)
    );
    assert_eq!(Deployment::decode(&inconsistent.encoded()), Err(Malformed));
    let redacted::DeploymentSpec::ContainerSpec(private) =
        redacted::Deployment::decode(&hidden).unwrap().spec;
    assert_eq!(
        private.container.runtime.env_vars,
        deployment
            .redacted
            .spec
            .as_container()
            .container
            .runtime
            .env_vars
    );
    assert_eq!(
        private.container.runtime.override_command,
        ["private-command"]
    );
    let resources = ContainerResources {
        memory_bytes: Some(PositiveU64(1024)),
        cpu_millis: None,
        cpu_limit_millis: None,
        devices: vec![],
    };
    deployment
        .unredacted
        .spec
        .as_container_mut()
        .container
        .runtime
        .resources = Some(resources.clone());
    let (same_private, changed) = round_trip(&deployment);
    assert_eq!(same_private, hidden);
    assert_ne!(changed, visible);
    let unredacted::DeploymentSpec::ContainerSpec(public) =
        unredacted::Deployment::decode(&changed).unwrap().spec;
    assert_eq!(public.container.runtime.resources, Some(resources));
    assert_eq!(public.service_account, Some(10));

    deployment
        .redacted
        .spec
        .as_container_mut()
        .container
        .runtime
        .env_vars
        .clear();
    assert!(!deployment.exact_dependencies());
    let (replaced, same_public) = round_trip(&deployment);
    assert_eq!(same_public, changed);
    assert_ne!(replaced, hidden);
}

#[test]
fn an_optional_branch_must_agree_even_when_one_half_is_empty() {
    let mut agent = AgentSession::from(LogicalAgentSession {
        requested_signing_key: None,
        id: 7,
        session_id: NonEmptyString("session".into()),
        user_id: 4,
        status: AgentSessionStatus::Approved,
        approved_at: Some(2),
        requesting_address: String::new(),
        approval_code: None,
        token: None,
        invite: None,
    });
    let (absent, no_token) = round_trip(&agent);
    assert!(absent.is_empty());
    let (r, u) = datamodel::partitions::split_agent_token(AgentToken {
        hash: None,
        prefix: NonEmptyString("prefix".into()),
        expires_at: 10,
    });
    agent.redacted.token = Some(r);
    agent.unredacted.token = Some(u);
    let (present, with_token) = round_trip(&agent);
    assert_eq!(present, [66, 0]);
    assert_eq!(
        merge(EntityType::AgentSession as u32, &present, &no_token),
        Err(Malformed)
    );
    assert_eq!(
        merge(EntityType::AgentSession as u32, &absent, &with_token),
        Err(Malformed)
    );
}

#[test]
fn a_shared_union_cannot_select_different_arms() {
    let wrapped = AsymmetricWrap {
        encapsulation: NonEmptyBytes(vec![1; 32]),
        nonce: NonEmptyBytes(vec![2; 24]),
        ciphertext: NonEmptyBytes(vec![3; 64]),
    };
    let mut recovery = CustodialKeyRecovery::from(LogicalCustodialKeyRecovery {
        id: 1,
        key_id: 4,
        root_key_id: 5,
        material: CustodialKeyRecoveryMaterial::Standard(Standard {
            wrapped_private_key: wrapped.clone(),
        }),
    });
    let (standard, empty_arm) = round_trip(&recovery);
    (recovery.redacted.material, recovery.unredacted.material) =
        datamodel::partitions::split_custodial_key_recovery_material(
            CustodialKeyRecoveryMaterial::Threshold(Threshold {
                custodian_point: [5; 32],
                primary_point: [6; 32],
                wrapped_custodian_share: wrapped.clone(),
                wrapped_primary_share: wrapped,
            }),
        );
    let (threshold, points) = round_trip(&recovery);
    let ty = EntityType::CustodialKeyRecovery as u32;
    assert_eq!(merge(ty, &standard, &points), Err(Malformed));
    assert_eq!(merge(ty, &threshold, &empty_arm), Err(Malformed));
}

#[test]
fn reported_and_whole_roots_use_the_same_codec() {
    let status =
        NodeObservedStatus::from(datamodel::entities::reported::LogicalNodeObservedStatus {
            node_id: 5,
            updated_at: 2,
            is_connected: true,
            last_connected_at: Some(0),
            remote_address: "private".into(),
        });
    let (_, visible) = round_trip(&status);
    let mut moved = status;
    moved.redacted.remote_address.clear();
    assert_eq!(visible, moved.unredacted.encoded());
    assert_ne!(visible, moved.encoded());

    let space = Space {
        id: SpaceNumber(8),
        name: Label("team".into()),
    };
    assert!(!is_split(EntityType::Space as u32));
    assert_eq!(round_trip(&space), (vec![], space.encoded()));
    assert_eq!(
        merge(EntityType::Space as u32, &[8, 1], &space.encoded()),
        Err(Malformed)
    );
    assert_eq!(split(0, &[]), Err(Malformed));
    assert_eq!(merge(0, &[], &[]), Err(Malformed));
}

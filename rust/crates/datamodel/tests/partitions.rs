mod common;
use datamodel::{
    Record,
    codec::{Malformed, Reader},
    entities::{core::*, reported::*},
    operations::{EntityRecord, EntityType},
    partitions::{is_split, merge, redacted, split, unredacted},
    patch,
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
    let mut deployment = common::deployment();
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

    // Changing one environment variable replaces the complete map under
    // Deployment.spec.ContainerSpec.container.runtime, including PASSWORD.
    let ty = EntityType::Deployment as u32;
    let before = deployment.encoded();
    let runtime = &mut deployment
        .redacted
        .spec
        .as_container_mut()
        .container
        .runtime;
    runtime.env_vars.insert(
        EnvKey("MODE".into()),
        ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv {
            value: "test".into(),
        }),
    );
    let map = runtime.env_vars.encoded();
    let after = deployment.encoded();
    let delta = patch::diff(ty, &before, &after).unwrap();
    assert_eq!(patch::apply(ty, &before, &delta).unwrap(), after);
    let mut outer = Reader::new(&delta);
    let mut nested = outer.len_field(2).unwrap().unwrap();
    assert_eq!(outer.len_field(3).unwrap(), Some(&[][..]));
    for key in [0x26, 0x0e, 0x0e, 0x16] {
        let mut r = Reader::new(nested);
        assert_eq!(r.varint().unwrap(), key);
        nested = r.len_prefixed().unwrap();
        r.finish().unwrap();
    }
    assert_eq!(
        Reader::new(nested).len_field(2).unwrap(),
        Some(map.as_slice())
    );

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
        signing_key_id: None,
        id: 7,
        session_id: NonEmptyString("session".into()),
        user_id: 4,
        status: AgentSessionStatus::Approved,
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
        lifetime: 10,
    });
    agent.unredacted.status = AgentSessionStatus::Active;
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
    let wrapped = SealedCopy {
        encapsulation: NonEmptyBytes(vec![1; 32]),
        nonce: NonEmptyBytes(vec![2; 24]),
        ciphertext: NonEmptyBytes(vec![3; 64]),
    };
    let mut recovery = CustodialKeyRecovery::from(LogicalCustodialKeyRecovery {
        id: 1,
        key_id: 4,
        recipient: WrappingKeyRef {
            recipient_id: 1,
            version: datamodel::control::EntityVersion(5),
        },
        material: CustodialKeyRecoveryMaterial::Standard(Standard {
            wrapped_private_key: wrapped.clone(),
        }),
    });
    let (standard, empty_arm) = round_trip(&recovery);
    let before = recovery.encoded();
    (recovery.redacted.material, recovery.unredacted.material) =
        datamodel::partitions::split_custodial_key_recovery_material(
            CustodialKeyRecoveryMaterial::Threshold(Threshold {
                custodian_point: [5; 32],
                leader_point: [6; 32],
                wrapped_custodian_share: wrapped.clone(),
                wrapped_leader_share: wrapped,
            }),
        );
    let (threshold, points) = round_trip(&recovery);
    let ty = EntityType::CustodialKeyRecovery as u32;
    let delta = patch::diff(ty, &before, &recovery.encoded()).unwrap();
    assert_eq!(
        patch::apply(ty, &before, &delta).unwrap(),
        recovery.encoded()
    );
    let mut mismatched = Vec::new();
    let changed = Reader::new(&delta).len_field(2).unwrap().unwrap();
    datamodel::codec::put_len_field(&mut mismatched, 2, changed);
    datamodel::codec::put_len_field(&mut mismatched, 3, &[]);
    assert_eq!(patch::apply(ty, &before, &mismatched), Err(Malformed));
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

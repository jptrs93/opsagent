use std::collections::BTreeSet;

use clustersim::blocklog::{decode_block, encode_block};
use clustersim::check::Checker;
use clustersim::types::EntityType;
use clustersim::{Config, run};
use datamodel::block::{AuthorKind, Block};

fn blocks(config: &Config) -> Vec<Block> {
    let mut blocks = Vec::new();
    run(config, &mut |block| {
        blocks.push(block);
        Ok(())
    })
    .expect("a run");
    blocks
}

fn checked(blocks: &[Block]) -> Checker {
    let mut checker = Checker::new();
    for block in blocks {
        let mut bytes = Vec::new();
        encode_block(block, &mut bytes);
        assert_eq!(decode_block(&bytes).as_ref(), Ok(block));
        checker
            .block(block, bytes.len() as u64)
            .expect("a log that keeps its rules");
    }
    checker
}

#[test]
fn a_run_is_determined_by_its_config() {
    let config = Config::preset("tiny").expect("a preset");
    let first = blocks(&config);
    assert!(first.len() > 100, "{}", first.len());
    assert_eq!(first, blocks(&config));
    let other = Config { seed: 2, ..config };
    assert_ne!(first, blocks(&other));
}

#[test]
fn file_creations_and_deletions_pair_the_content_and_placement() {
    use datamodel::block::MutationKind;
    let config = Config::preset("tiny").unwrap();
    for write in blocks(&config).iter().flat_map(|block| &block.writes) {
        for (index, mutation) in write.mutations.iter().enumerate() {
            let header = &mutation.header;
            let placement = match EntityType::of(header.entity_type) {
                Some(EntityType::Secret) => EntityType::SecretPlacement,
                Some(EntityType::PlainValue) => EntityType::PlainValuePlacement,
                Some(EntityType::Asset) => EntityType::AssetPlacement,
                _ => continue,
            };
            let (entry, expected_kind) = match header.kind {
                MutationKind::Create | MutationKind::Clone => {
                    (&write.mutations[index + 1], MutationKind::Create)
                }
                MutationKind::Delete => (&write.mutations[index - 1], MutationKind::Delete),
                MutationKind::Update => continue,
            };
            assert_eq!(entry.header.entity_type, placement as u32);
            assert_eq!(entry.header.entity_id, header.entity_id);
            assert_eq!(entry.header.kind, expected_kind);
        }
    }
}

#[test]
fn each_account_starts_with_a_permanent_key() {
    use datamodel::{
        Record,
        block::MutationKind,
        entities::core::{UserKey, UserKeyMaterial, UserKeyStatus},
        operation_id::client,
    };
    let mut config = Config::preset("tiny").unwrap();
    config.leader.event_signature_bytes = 64;
    let mut users = BTreeSet::new();
    let mut credentials = BTreeSet::new();
    for write in blocks(&config).iter().flat_map(|block| &block.writes) {
        for mutation in &write.mutations {
            let id = mutation.header.entity_id;
            let Some(bytes) = &mutation.body.payload else {
                continue;
            };
            match EntityType::of(mutation.header.entity_type) {
                Some(EntityType::User) => {
                    users.insert(id);
                }
                Some(EntityType::UserKey) => {
                    assert!(write.touches_core());
                    assert!(write.signature.is_some());
                    assert!(matches!(
                        write.header.operation_id,
                        client::ADMIT_ADMIN | client::ACCEPT_INVITE
                    ));
                    assert_eq!(mutation.header.kind, MutationKind::Create);
                    let key = UserKey::decode(bytes).unwrap();
                    assert_eq!((key.id, key.user_id), (id, id));
                    assert_eq!(key.status, UserKeyStatus::Active);
                    assert!(matches!(key.material, UserKeyMaterial::WebAuthnKey(_)));
                    assert!(credentials.insert(id));
                }
                _ => {}
            }
        }
    }
    assert!(!users.is_empty());
    assert_eq!(users, credentials);
}

#[test]
fn session_issuance_and_agent_authority_are_separate_writes() {
    use datamodel::{
        Record,
        authority::MAX_USER_SESSION_LIFETIME,
        entities::core::{AgentSigningKey, AgentSigningKeyStatus},
        entities::reported::{AgentSession, AgentSessionStatus, UserSession},
        operation_id::{client, system},
    };
    let mut config = Config::preset("tiny").unwrap();
    config.people.session_days = 7.0;
    config.people.agent_runs_per_day = 4.0;
    config.leader.clock_skew_ms = 0;
    config.leader.event_signature_bytes = 64;
    let blocks = blocks(&config);
    let writes: Vec<_> = blocks.iter().flat_map(|b| &b.writes).collect();
    let mut expires = std::collections::BTreeMap::new();
    let mut sessions = std::collections::BTreeMap::new();
    let mut approvals = 0;
    let mut revocations = 0;
    for (i, write) in writes.iter().enumerate() {
        let h = &write.header;
        assert_eq!(
            h.nonce,
            h.requires_nonce().then(|| (i as u64 + 1).to_be_bytes())
        );
        if matches!(h.author_kind, AuthorKind::User | AuthorKind::Agent) {
            assert_eq!(h.session, None);
        }
        if h.operation_id == client::PASSKEY_LOGIN {
            assert_eq!(h.author_kind, AuthorKind::Node);
            let login =
                UserSession::decode(write.mutations[0].body.payload.as_ref().unwrap()).unwrap();
            let session = login.unredacted;
            assert_eq!(session.user_key_id, Some(session.user_id));
            assert_eq!(session.lifetime, MAX_USER_SESSION_LIFETIME);
            if let Some(deadline) =
                expires.insert(session.user_id, h.author_time + session.lifetime)
            {
                assert!(h.author_time >= deadline);
            }
        }
        if h.operation_id == client::REVOKE_AGENT_SESSION {
            revocations += 1;
            assert_eq!(h.author_kind, AuthorKind::Agent);
            assert!(write.signature.is_none());
            let [update] = write.mutations.as_slice() else {
                panic!("one session revocation")
            };
            assert_eq!(update.header.kind, datamodel::block::MutationKind::Update);
            assert_eq!(update.header.version, 4);
            assert_eq!(update.header.entity_type, EntityType::AgentSession as u32);
            let mut session: AgentSession = sessions.remove(&update.header.entity_id).unwrap();
            session.unredacted.status = AgentSessionStatus::Revoked;
            assert_eq!(update.body.payload.as_ref().unwrap(), &session.encoded());
        }
        if h.operation_id != client::APPROVE_AGENT_KEY {
            continue;
        }
        approvals += 1;
        let change = |at: usize, kind, operation, ty: EntityType| {
            let event = writes[i + at];
            assert_eq!(event.header.author_kind, kind);
            assert_eq!(event.header.operation_id, operation);
            let [mutation] = event.mutations.as_slice() else {
                panic!("one mutation")
            };
            assert_eq!(mutation.header.entity_type, ty as u32);
            mutation.body.payload.as_deref().unwrap()
        };
        use AuthorKind::{Agent, Node, User};
        let signing = EntityType::AgentSigningKey;
        let read = EntityType::AgentSession;
        let pending = change(0, User, client::APPROVE_AGENT_KEY, signing);
        let approved = change(1, Node, system::APPROVE_AGENT_SESSION, read);
        let collected = change(2, Agent, client::COLLECT_AGENT_SESSION, signing);
        let activated = change(3, Node, system::ACTIVATE_AGENT_SESSION, read);
        let mut key = AgentSigningKey::decode(pending).unwrap();
        assert_eq!(key.status, AgentSigningKeyStatus::AwaitingCollection);
        key.status = AgentSigningKeyStatus::Active;
        assert_eq!(collected, key.encoded());
        let mut active = AgentSession::decode(approved).unwrap();
        assert_eq!(active.unredacted.status, AgentSessionStatus::Approved);
        active.unredacted.status = AgentSessionStatus::Active;
        assert_eq!(activated, active.encoded());
        assert_eq!(active.unredacted.signing_key_id, Some(key.id));
        assert_eq!(
            active.unredacted.requested_signing_key,
            Some(key.public_key)
        );
        sessions.insert(active.unredacted.id, active);
    }
    assert!(!expires.is_empty() && approvals > 0 && revocations > 0);
}

#[test]
fn a_small_cluster_over_two_weeks_keeps_the_rules_of_a_log_and_writes_each_kind_of_entity() {
    let config = Config {
        days: 14.0,
        ..Config::preset("small").expect("a preset")
    };
    let blocks = blocks(&config);
    let checker = checked(&blocks);
    let summary = &checker.summary;
    assert_eq!(summary.blocks, blocks.len() as u64);
    assert!(summary.last_time - summary.first_time > 13 * 86_400_000);
    let written: BTreeSet<u32> = summary.types.keys().copied().collect();
    for entity_type in [
        EntityType::Deployment,
        EntityType::Instance,
        EntityType::Node,
        EntityType::Secret,
        EntityType::SecretPlacement,
        EntityType::PlainValue,
        EntityType::PlainValuePlacement,
        EntityType::Asset,
        EntityType::AssetPlacement,
        EntityType::AssetContent,
        EntityType::User,
        EntityType::UserKey,
        EntityType::UserSession,
        EntityType::AgentSession,
        EntityType::InstanceStatus,
        EntityType::NodeObservedStatus,
        EntityType::NodeReportedStatus,
        EntityType::LogChunk,
    ] {
        assert!(
            written.contains(&(entity_type as u32)),
            "{}",
            entity_type.name()
        );
    }
    let instances = &summary.types[&(EntityType::Instance as u32)];
    assert!(instances.updates >= instances.creates, "instances end");
    let statuses = &summary.types[&(EntityType::InstanceStatus as u32)];
    assert!(
        statuses.updates > 3 * statuses.creates,
        "statuses follow their instances"
    );
}

#[test]
fn a_larger_cluster_with_failures_and_growth_keeps_the_rules_of_a_log() {
    let mut config = Config {
        days: 8.0,
        ..Config::preset("medium").expect("a preset")
    };
    config.cluster.nodes = 6;
    config.cluster.deployments = 60;
    config.cluster.new_nodes_per_30_days = 60.0;
    config.cluster.new_people_per_30_days = 30.0;
    config.nodes.failures_per_year = 200.0;
    config.instances.crashes_per_day = 2.0;
    config.leader.max_events_per_block = 2;
    config.leader.event_signature_bytes = 64;
    let blocks = blocks(&config);
    let checker = checked(&blocks);
    let summary = &checker.summary;
    assert!(summary.types[&(EntityType::Node as u32)].creates > 6);
    // This workload shares one registered copy per invitation.
    for (parent, key) in [
        (EntityType::UserInvite, EntityType::UserInviteKey),
        (EntityType::NodeInvite, EntityType::NodeInviteKey),
        (
            EntityType::AgentSessionInvite,
            EntityType::AgentSessionInviteKey,
        ),
    ] {
        assert_eq!(
            summary.types[&(parent as u32)].creates,
            summary.types[&(key as u32)].creates,
        );
    }
    assert!(summary.core.max_mutations > 1);
    assert!(blocks.iter().all(|block| { block.writes.len() <= 2 }));
}

#[test]
fn an_operator_gives_its_deployment_a_long_history_written_in_its_instance_session() {
    let mut config = Config::preset("tiny").expect("a preset");
    config.operators.count = 1;
    config.operators.start_day = 1.0;
    config.operators.updates_per_day_median = 500.0;
    config.operators.updates_per_day_sigma = 0.0;
    config.deployments.replicas = vec![clustersim::config::Replicas {
        count: 1,
        weight: 1.0,
    }];
    let blocks = blocks(&config);
    let checker = checked(&blocks);
    let deployments = &checker.summary.types[&(EntityType::Deployment as u32)];
    assert!(
        deployments.most_versions > 500,
        "{}",
        deployments.most_versions
    );
    let by_service_account = checker.summary.authors[&(
        AuthorKind::SpaceServiceAccount as u32,
        datamodel::operation_id::client::ENTITY_WRITES,
    )];
    assert!(by_service_account > 500, "{by_service_account}");
}

use crate::source::{Kind, Source};
use datamodel::operation_id::client;
use std::{fs, io::Read, path::Path};

// A store the Go primary wrote in format 8, kept with the Go converter.
const FIXTURE: &str = "../../../backend/storage/primarydb2/migrate/testdata/events-format8.db.gz";

pub(crate) fn fixture(dir: &Path) -> std::path::PathBuf {
    let packed = fs::File::open(Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE)).unwrap();
    let mut bytes = vec![];
    flate2::read::GzDecoder::new(packed)
        .read_to_end(&mut bytes)
        .unwrap();
    let path = dir.join("primary.db");
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn the_stored_history_of_a_go_primary_is_read_whole() {
    let dir = tempfile::tempdir().unwrap();
    let source = Source::open(&fixture(dir.path())).unwrap();
    let last = source.last_block().unwrap();
    let (mut blocks, mut mutations, mut deletes) = (0, 0, 0);
    let mut types = std::collections::BTreeSet::new();
    source
        .blocks(last, |block| {
            blocks += 1;
            assert_eq!(block.seq, blocks);
            for event in block.core.iter().chain(&block.reported) {
                assert!(!event.mutations.is_empty());
                for m in &event.mutations {
                    mutations += 1;
                    types.insert(m.entity_type);
                    assert_eq!(m.value.is_none(), m.kind == Kind::Delete);
                    deletes += usize::from(m.kind == Kind::Delete);
                }
            }
            Ok(())
        })
        .unwrap();
    eprintln!("{blocks} blocks, {mutations} mutations, {deletes} deletes, types {types:?}");
    assert_eq!(blocks, last);
    assert!(mutations > 0);
    assert!(source.primary_node().unwrap() > 0);
}

pub(crate) fn founding() -> crate::Founding {
    crate::Founding {
        nonce: [1; 32],
        root_signing_public_key: [3; 32],
        node_signing_public_keys: (1..=8).map(|id| (id, [10 + id as u8; 32])).collect(),
    }
}

#[test]
fn the_conversion_stops_at_the_founding_decision_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let out = dir.path().join("out");
    let stopped = crate::convert(&store.path, &out, &founding(), None).unwrap_err();
    assert_eq!(stopped.to_string(), crate::legacy::NOT_WRITTEN);
    assert!(!out.exists());
}

#[test]
#[ignore = "migration to the control model is planned"]
fn the_fixture_history_converts_and_the_engine_recovers_it() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use prost::Message;
    let dir = tempfile::tempdir().unwrap();
    let source = fixture(dir.path());
    let out = dir.path().join("out");
    let key_of = |key: &str| {
        let db = rusqlite::Connection::open(&source).unwrap();
        let nodes: Vec<(i64, i64, Vec<u8>)> = db
            .prepare("SELECT write_seq, idx, payload FROM core_write_event_mutations WHERE payload IS NOT NULL")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        for (write_seq, idx, payload) in nodes {
            let mut entity = old::CoreEntity::decode(payload.as_slice()).unwrap();
            if let Some(Value::Node(node)) = &mut entity.value {
                node.reported.as_mut().unwrap().wg_public_key = key.into();
                db.execute(
                    "UPDATE core_write_event_mutations SET payload = ?3 WHERE write_seq = ?1 AND idx = ?2",
                    rusqlite::params![write_seq, idx, entity.encode_to_vec()],
                )
                .unwrap();
            }
        }
    };
    let hex = "07".repeat(32);
    let padded = format!(" {}", STANDARD.encode([7; 32]));
    for refused in [
        None,
        Some(STANDARD.encode([7; 31])),
        Some(STANDARD.encode([7; 33])),
        Some(hex),
        Some(padded),
    ] {
        if let Some(key) = &refused {
            key_of(key);
        }
        assert_eq!(
            crate::convert(&source, &out, &founding(), None)
                .unwrap_err()
                .to_string(),
            "source block 1: node 1 has no WireGuard key of 32 bytes"
        );
        fs::remove_dir_all(&out).unwrap();
    }
    key_of(&STANDARD.encode([7; 32]));
    // Block one of this fixture was timestamped at export. Its subsequent
    // blocks use a synthetic clock starting at 1,000. Monotonic acceptance
    // would place session 9 after its deadline of 10,000,000.
    let error = crate::convert(&source, &out, &founding(), None).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("session 9 expired before activation")
    );
    fs::remove_dir_all(&out).unwrap();
    // Keep the clock regression but put the first block in the same time
    // range as the test session.
    rusqlite::Connection::open(&source)
        .unwrap()
        .execute("UPDATE blocks SET time = 100000 WHERE block_seq = 1", [])
        .unwrap();
    let report = crate::convert(&source, &out, &founding(), None).unwrap();
    assert_eq!(
        (report.source_blocks, report.blocks, report.dropped),
        (6, 6, 2)
    );
    crate::check(&out, &report, dir.path()).unwrap();
    let page = matstate::PageSize::new(crate::check::PAGE).unwrap();
    let state = engine::Engine::open(crate::check::state(&out, &report.tenant), page).unwrap();
    let node = state.latest::<Node>(1).unwrap().unwrap().value.unwrap();
    assert_eq!(node.unredacted.reported.wg_public_key, [7; 32]);
    assert_eq!(
        state
            .latest::<datamodel::entities::core::ClusterGrantTemplate>(1)
            .unwrap()
            .unwrap()
            .value,
        Some(engine::builtin::cluster_admin())
    );
    assert_eq!(
        state
            .latest::<datamodel::entities::core::SpaceGrantTemplate>(1)
            .unwrap()
            .unwrap()
            .value,
        Some(engine::builtin::space_admin())
    );
    let session = state
        .latest::<datamodel::entities::reported::UserSession>(9)
        .unwrap()
        .unwrap();
    assert_eq!(session.metadata.acceptance.time, 100_000);
    assert_eq!(session.value.unwrap().unredacted.lifetime, 9_900_000);
    let log = blocklog::Log::open(&out, crate::check::CHUNK).unwrap();
    let mut next = 1;
    for seq in 1..=report.blocks {
        let record = log.reader().get(report.tenant, seq).unwrap();
        assert_eq!(record.version(), engine::BLOCK_VERSION);
        let block = datamodel::block_codec::decode_block(record.payload()).unwrap();
        for (number, write) in block.numbered_writes() {
            assert_eq!(number, next);
            if write.header.requires_nonce() {
                assert_eq!(write.header.nonce, Some(number.to_be_bytes()));
            }
            next += 1;
        }
    }
    assert_eq!(next - 1, report.writes);
    assert_eq!(state.head().unwrap().seal.write_seq, report.writes);
}

use crate::schema::{self as old, core_entity::Value};
use datamodel::entities::core::{
    ContainerRuntimeEnvVars, DeploymentSpec, Ingress, IngressConfig, LogicalDeployment,
    LogicalNode, Node, NodeProfileChoice, UserKey, UserKeyStatus,
};
use store::{Store, create, delete, update};

fn space(name: &str) -> Value {
    Value::Space(old::Space {
        id: 0,
        name: name.into(),
    })
}

fn plain(value: &str) -> Value {
    Value::PlainValue(old::PlainValue {
        fs: Some(old::PlainValueFs {
            key: "setting".into(),
            directory_id: None,
        }),
        space_id: 1,
        value: value.into(),
        ..Default::default()
    })
}

fn env(pin: Option<(u64, u32)>) -> old::EnvVar {
    use old::env_var::Value as Env;
    old::EnvVar {
        value: Some(match pin {
            Some((plain_value_id, version)) => Env::PlainValue(old::PlainValueEnv {
                plain_value: Some(old::PlainValueRef {
                    plain_value_id,
                    version,
                }),
            }),
            None => Env::Literal(old::LiteralEnv { value: "x".into() }),
        }),
    }
}

/// A deployment on node 1 with one environment variable and one HTTPS
/// route for each hostname and path.
fn deployment(variable: old::EnvVar, routes: &[(&str, &str)]) -> Value {
    named("app", variable, routes)
}

fn named(name: &str, variable: old::EnvVar, routes: &[(&str, &str)]) -> Value {
    Value::Deployment(old::Deployment {
        name: name.into(),
        space_id: 1,
        spec: Some(old::DeploymentSpec {
            workload: Some(old::Workload {
                value: Some(old::workload::Value::Container(old::ContainerSpec {
                    source: Some(old::ContainerSource {
                        value: Some(old::container_source::Value::RemoteImage(
                            old::RemoteImage {
                                image: "registry.example/app".into(),
                            },
                        )),
                    }),
                    runtime: Some(old::ContainerRuntime {
                        env_vars: [("SETTING".to_owned(), variable)].into(),
                        ..Default::default()
                    }),
                    version: "1".into(),
                    upgrade_strategy: old::ContainerUpgradeStrategy::Recreate as i32,
                    readiness_signal: None,
                })),
            }),
            networking: Some(old::NetworkingConfig {
                mode: old::NetworkingMode::Virtual as i32,
                port_forwarding: vec![],
                ingress: routes
                    .iter()
                    .map(|(hostname, path)| old::Ingress {
                        hostname: (*hostname).into(),
                        listen: vec![],
                        config: Some(old::IngressConfig {
                            value: Some(old::ingress_config::Value::Https(old::HttpsConfig {
                                container_port: 8080,
                                path_prefix: (*path).into(),
                                backend_protocol: old::HttpBackendProtocol::Http1 as i32,
                                ..Default::default()
                            })),
                        }),
                    })
                    .collect(),
            }),
            service_account: None,
        }),
        scheduling: Some(old::Scheduling {
            running: true,
            placement: Some(old::Placement {
                value: Some(old::placement::Value::DedicatedNodes(
                    old::DedicatedNodesScheduling { nodes: vec![1] },
                )),
            }),
            restart_generation: 0,
        }),
        ..Default::default()
    })
}

fn converted(store: &Store, dir: &Path) -> (crate::Report, engine::Engine) {
    let out = dir.join("out");
    let report = crate::convert(&store.path, &out, &founding(), None).unwrap();
    crate::check(&out, &report, dir).unwrap();
    let page = matstate::PageSize::new(crate::check::PAGE).unwrap();
    let state = engine::Engine::open(crate::check::state(&out, &report.tenant), page).unwrap();
    (report, state)
}

fn last_write(dir: &Path, report: &crate::Report) -> datamodel::block::WriteEvent {
    let log = blocklog::Log::open(&dir.join("out"), crate::check::CHUNK).unwrap();
    let record = log.reader().get(report.tenant, report.blocks).unwrap();
    let mut block = datamodel::block_codec::decode_block(record.payload()).unwrap();
    block.writes.pop().unwrap()
}

fn pinned(state: &engine::Engine, deployment: u64, version: u32) -> LogicalDeployment {
    let stored = state
        .version::<datamodel::entities::core::Deployment>(deployment, version)
        .unwrap()
        .unwrap();
    stored.value.unwrap().try_into().unwrap()
}

#[test]
#[ignore = "migration to the control model is planned"]
fn a_pin_names_a_content_version_even_after_a_repeated_value() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path());
    // An import of the Go primary put a deployment before a value it pins.
    store.block(vec![
        create(1, space("one")),
        create(5, deployment(env(Some((7, 2))), &[])),
    ]);
    store.block(vec![create(7, plain("a"))]);
    store.block(vec![update(7, 2, plain("a")), update(7, 3, plain("b"))]);
    let (report, state) = converted(&store, dir.path());
    assert_eq!(report.blocks, 4);
    let deployment = pinned(&state, 5, 1);
    let pins = &deployment.dependencies.plain_values;
    assert_eq!(
        (pins.len(), pins[0].plain_value_id, pins[0].version.0),
        (1, 7, 2)
    );
    let DeploymentSpec::ContainerSpec(spec) = &deployment.spec;
    assert!(matches!(
        spec.container.runtime.env_vars.values().next(),
        Some(ContainerRuntimeEnvVars::PlainValueEnv(e)) if e.plain_value_index == 0
    ));
}

#[test]
#[ignore = "migration to the control model is planned"]
fn a_hostname_two_deployments_claim_is_held_by_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path());
    store.block(vec![
        create(1, space("one")),
        create(5, deployment(env(None), &[("a.example", "")])),
        create(6, named("api", env(None), &[("A.example", "/api")])),
    ]);
    let (report, state) = converted(&store, dir.path());
    assert_eq!(report.ingresses, 1);
    assert_eq!(
        report.shared,
        [crate::Shared {
            hostname: "a.example".into(),
            holder: 5,
            withheld: vec![6],
        }]
    );
    let held = state.latest::<Ingress>(1).unwrap().unwrap().value.unwrap();
    let IngressConfig::HttpsConfig(config) = &held.config else {
        panic!("an HTTPS route became {held:?}");
    };
    assert_eq!(
        (
            config.routes[0].target.deployment_id,
            config.routes[0].path_prefix.as_str()
        ),
        (5, "/")
    );
    drop(state);

    // The holder lets the hostname go, and the deployment that waited
    // publishes it.
    store.block(vec![update(5, 2, deployment(env(None), &[]))]);
    let next = tempfile::tempdir().unwrap();
    let (report, state) = converted(&store, next.path());
    assert_eq!((report.ingresses, report.shared.len()), (2, 0));
    assert!(state.latest::<Ingress>(1).unwrap().unwrap().value.is_none());
    let held = state.latest::<Ingress>(2).unwrap().unwrap().value.unwrap();
    let IngressConfig::HttpsConfig(config) = &held.config else {
        panic!("an HTTPS route became {held:?}");
    };
    assert_eq!(
        (
            config.routes[0].target.deployment_id,
            config.routes[0].path_prefix.as_str()
        ),
        (6, "/api")
    );
}

#[test]
#[ignore = "migration to the control model is planned"]
fn what_the_source_deleted_is_left_out_of_the_versions_that_named_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path());
    store.block(vec![create(1, space("one")), create(7, plain("a"))]);
    store.block(vec![create(5, deployment(env(Some((7, 1))), &[]))]);
    store.block(vec![update(5, 2, deployment(env(None), &[]))]);
    store.block(vec![delete(5, 7, 2)]);
    let (report, state) = converted(&store, dir.path());
    assert_eq!((report.dropped, report.stripped_references), (2, 1));
    assert!(
        state
            .latest::<datamodel::entities::core::PlainValue>(7)
            .unwrap()
            .is_none()
    );
    let first = pinned(&state, 5, 1);
    let DeploymentSpec::ContainerSpec(spec) = &first.spec;
    assert!(spec.container.runtime.env_vars.is_empty());
    assert!(first.dependencies.plain_values.is_empty());
}

#[test]
#[ignore = "migration to the control model is planned"]
fn a_deleted_entity_the_last_version_of_a_deployment_names_refuses_the_conversion() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path());
    store.block(vec![create(1, space("one")), create(7, plain("a"))]);
    store.block(vec![create(5, deployment(env(Some((7, 1))), &[]))]);
    store.block(vec![delete(5, 7, 2)]);
    let refused =
        crate::convert(&store.path, &dir.path().join("out"), &founding(), None).unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("deployment 5 version 1 is in use"),
        "{refused}"
    );
}

fn passkey(id: &[u8]) -> (old::WebAuthnCredential, Vec<u8>) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use ring::signature::KeyPair;
    use serde_cbor_2::Value as Cbor;
    let random = ring::rand::SystemRandom::new();
    let algorithm = &ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING;
    let document = ring::signature::EcdsaKeyPair::generate_pkcs8(algorithm, &random).unwrap();
    let pair =
        ring::signature::EcdsaKeyPair::from_pkcs8(algorithm, document.as_ref(), &random).unwrap();
    let point = pair.public_key().as_ref().to_vec();
    let key: std::collections::BTreeMap<Cbor, Cbor> = [
        (Cbor::Integer(1), Cbor::Integer(2)),
        (Cbor::Integer(3), Cbor::Integer(-7)),
        (Cbor::Integer(-1), Cbor::Integer(1)),
        (Cbor::Integer(-2), Cbor::Bytes(point[1..33].to_vec())),
        (Cbor::Integer(-3), Cbor::Bytes(point[33..].to_vec())),
    ]
    .into();
    let data = serde_json::json!({
        "id": STANDARD.encode(id),
        "publicKey": STANDARD.encode(serde_cbor_2::to_vec(&Cbor::Map(key)).unwrap()),
    });
    let credential = old::WebAuthnCredential {
        id: id.to_vec(),
        data: serde_json::to_vec(&data).unwrap(),
        label: "key".into(),
        created_at: 1,
        last_used_at: None,
    };
    (credential, point)
}

fn user(credentials: Vec<old::WebAuthnCredential>) -> Value {
    Value::User(old::User {
        name: Some("user".into()),
        authentication: Some(old::UserAuthentication {
            web_authn_id: vec![9; 16],
            credentials,
        }),
        status: old::UserStatus::Active as i32,
        ..Default::default()
    })
}

#[test]
#[ignore = "migration to the control model is planned"]
fn discarded_passwords_leave_only_profile_changes_and_an_account_warning() {
    use datamodel::entities::core::User;
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path());
    let version = |name: &str, hash: Option<&str>| {
        let Value::User(mut user) = user(vec![]) else {
            unreachable!()
        };
        user.name = Some(name.into());
        user.password_hash = hash.map(str::to_owned);
        Value::User(user)
    };
    store.block(vec![create(4, version("Alice", Some("initial")))]);
    store.block(vec![update(4, 2, version("Alice", Some("second")))]);
    store.block(vec![update(4, 3, version("Alice Jones", Some("second")))]);
    store.block(vec![update(4, 4, version("Alice Jones", None))]);
    store.block(vec![update(4, 5, version("Alice Jones", Some("third")))]);
    store.execute(
        "UPDATE core_write_events SET author = 4, operation_group = 0 WHERE write_seq > 1",
        [],
    );
    let (report, state) = converted(&store, dir.path());
    assert_eq!(report.password_hashes, 4);
    assert_eq!(report.users_without_login_key, [4]);
    assert_eq!(report.unchanged, 3);
    assert_eq!((report.source_blocks, report.blocks), (6, 3));
    assert_eq!(state.history::<User>(4).unwrap().len(), 1);
    assert_eq!(
        state
            .history::<datamodel::entities::core::UserProfile>(4)
            .unwrap()
            .len(),
        2
    );
    let last = last_write(dir.path(), &report);
    assert_eq!(last.header.operation_id, client::ENTITY_WRITES);
    assert_eq!(last.mutations[0].header.version, 2);
}

#[test]
#[ignore = "migration to the control model is planned"]
fn invite_acceptance_keeps_the_profile_and_passkey_and_discards_the_password() {
    use datamodel::operations::EntityType;
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path());
    store.block(vec![create(
        7,
        Value::UserInvite(old::UserInvite {
            link_key: "invite".into(),
            expires_at: 10_000,
            max_uses: Some(1),
            ..Default::default()
        }),
    )]);
    let Value::User(mut accepted) = user(vec![passkey(b"new").0]) else {
        unreachable!()
    };
    accepted.status = old::UserStatus::UnapprovedLocked as i32;
    accepted.invite = Some(7);
    accepted.password_hash = Some("initial".into());
    store.block(vec![create(4, Value::User(accepted))]);
    store.execute(
        "UPDATE core_write_events SET author_kind = 4, author = 7 WHERE write_seq = 3",
        [],
    );
    let (report, _) = converted(&store, dir.path());
    let accepted = last_write(dir.path(), &report);
    assert_eq!(accepted.header.operation_id, client::ACCEPT_INVITE);
    assert!(accepted.touches_core() && !accepted.touches_reported());
    assert!(report.users_without_login_key.is_empty());
    let types: Vec<_> = accepted
        .mutations
        .iter()
        .map(|m| EntityType::from_tag(m.header.entity_type).unwrap())
        .collect();
    assert_eq!(
        types,
        [
            EntityType::User,
            EntityType::UserProfile,
            EntityType::UserKey
        ]
    );
}

#[test]
#[ignore = "migration to the control model is planned"]
fn a_passkey_becomes_a_user_key_and_its_removal_revokes_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path());
    let (first, point) = passkey(b"first");
    let (second, _) = passkey(b"second");
    store.block(vec![create(4, user(vec![first.clone()]))]);
    // A use of the passkey writes the user again and leaves the key as it is.
    store.block(vec![update(4, 2, user(vec![first.clone(), second]))]);
    store.block(vec![update(4, 3, user(vec![first]))]);
    let (report, state) = converted(&store, dir.path());
    assert_eq!((report.user_keys, report.revoked_keys), (2, 1));
    let removal = last_write(dir.path(), &report);
    assert_eq!(removal.header.operation_id, client::DELETE_PASSKEY);
    assert_eq!(removal.header.nonce, None);
    assert!(removal.signature.is_none());
    let key = state.latest::<UserKey>(1).unwrap().unwrap().value.unwrap();
    assert_eq!((key.user_id, key.status), (4, UserKeyStatus::Active));
    let datamodel::entities::core::UserKeyMaterial::WebAuthnKey(material) = &key.material else {
        panic!("a passkey became {key:?}");
    };
    assert_eq!(
        (material.credential_id.0.as_slice(), &material.public_key.0),
        (&b"first"[..], &point)
    );
    let revoked = state.latest::<UserKey>(2).unwrap().unwrap();
    assert_eq!(revoked.value.unwrap().status, UserKeyStatus::Revoked);
    assert_eq!(revoked.metadata.acceptance.time, 1004);
}

#[test]
#[ignore = "migration to the control model is planned"]
fn imported_user_sessions_keep_their_deadline_through_revocation() {
    use datamodel::entities::reported::{UserSession, UserSessionStatus};
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path());
    let mut session = old::UserSession {
        session_id: "read".into(),
        user_id: 4,
        expires_at: 2_003,
        token_hash: Some(vec![5; 32]),
        ..Default::default()
    };
    store.block(vec![create(4, user(vec![]))]);
    store.block(vec![create(1, Value::UserSession(session.clone()))]);
    session.revoked_at = Some(1004);
    store.block(vec![update(1, 2, Value::UserSession(session))]);
    // Before operation groups, the importer infers RevokeSession from the update.
    store.execute(
        "UPDATE core_write_events SET author = 4, operation_group = 0 WHERE write_seq = 4",
        [],
    );
    let (report, state) = converted(&store, dir.path());
    let revoke = last_write(dir.path(), &report);
    assert_eq!(revoke.header.operation_id, client::REVOKE_SESSION);
    assert_eq!(revoke.header.nonce, Some(report.writes.to_be_bytes()));
    assert!(revoke.signature.is_none());
    let activated = state.version::<UserSession>(1, 1).unwrap().unwrap();
    let session = activated.value.unwrap();
    assert_eq!(session.unredacted.status, UserSessionStatus::Active);
    assert_eq!(
        activated.metadata.acceptance.time + session.unredacted.lifetime,
        2_003
    );
    assert_eq!(session.redacted.token_hash.unwrap().0, [5; 32]);
    let revoked = state
        .latest::<UserSession>(1)
        .unwrap()
        .unwrap()
        .value
        .unwrap();
    assert_eq!(revoked.unredacted.status, UserSessionStatus::Revoked);
    assert_eq!(revoked.unredacted.lifetime, session.unredacted.lifetime);
}

#[test]
#[ignore = "migration to the control model is planned"]
fn imported_agent_tokens_keep_their_original_deadline_after_activation() {
    use datamodel::entities::reported::{AgentSession, AgentSessionStatus};
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path());
    let mut session = old::AgentSession {
        session_id: "agent".into(),
        user_id: 4,
        status: old::AgentSessionStatus::Approved as i32,
        approved_at: Some(999),
        token: Some(old::AgentToken {
            prefix: "a_agent".into(),
            hash: Some(vec![7; 32]),
            expires_at: 2_003,
        }),
        ..Default::default()
    };
    store.block(vec![create(4, user(vec![]))]);
    store.block(vec![create(1, Value::AgentSession(session.clone()))]);
    session.status = old::AgentSessionStatus::Revoked as i32;
    store.block(vec![update(1, 2, Value::AgentSession(session))]);
    store.execute(
        "UPDATE core_write_events SET author = 4, operation_group = 13 WHERE write_seq = 4",
        [],
    );
    let (report, state) = converted(&store, dir.path());
    let revoke = last_write(dir.path(), &report);
    assert_eq!(revoke.header.operation_id, client::VIEWED_UPDATES);
    assert_eq!(revoke.header.nonce, Some(report.writes.to_be_bytes()));
    assert!(revoke.signature.is_none());
    let activated = state.version::<AgentSession>(1, 1).unwrap().unwrap();
    let session = activated.value.unwrap();
    assert_eq!(session.unredacted.status, AgentSessionStatus::Active);
    assert_eq!(session.unredacted.signing_key_id, None);
    let token = session.unredacted.token.unwrap();
    assert_eq!(activated.metadata.acceptance.time + token.lifetime, 2_003);
    let revoked = state
        .latest::<AgentSession>(1)
        .unwrap()
        .unwrap()
        .value
        .unwrap();
    assert_eq!(revoked.unredacted.status, AgentSessionStatus::Revoked);
    assert_eq!(revoked.unredacted.token.unwrap(), token);
}

fn profile(user: &str) -> Value {
    Value::NodeProfile(old::NodeProfile {
        name: "profile".into(),
        sudo: Some(old::Sudo {
            passwordless_users: vec![user.into()],
        }),
        ..Default::default()
    })
}

#[test]
#[ignore = "migration to the control model is planned"]
fn a_node_is_moved_to_the_version_of_its_profile_at_the_cut() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path());
    store.block(vec![create(3, profile("one"))]);
    store.block(vec![create(2, store::node("worker", Some(3), vec![1]))]);
    let named = |state: &engine::Engine| {
        let stored = state.latest::<Node>(2).unwrap().unwrap();
        let node: LogicalNode = stored.value.unwrap().try_into().unwrap();
        let Some(NodeProfileChoice::NodeProfileReference(r)) = node.profile else {
            panic!("a node of a profile names none");
        };
        assert!(node.capabilities.containers.is_some());
        (
            stored.metadata.acceptance.block_seq,
            r.profile_id,
            r.version.0,
        )
    };
    let (report, state) = converted(&store, dir.path());
    assert_eq!((report.repinned_nodes, named(&state)), (0, (3, 3, 1)));
    drop(state);

    store.block(vec![update(3, 2, profile("two"))]);
    let next = tempfile::tempdir().unwrap();
    let (report, state) = converted(&store, next.path());
    assert_eq!((report.repinned_nodes, report.blocks), (1, 5));
    assert_eq!(named(&state), (5, 3, 2));
}

#[test]
#[ignore = "migration to the control model is planned"]
fn the_founding_values_are_read_from_what_the_go_primary_prepared() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    assert!(crate::prepared(&store.path).is_err());
    let mut founding = founding();
    founding
        .node_signing_public_keys
        .retain(|node, _| *node <= 2);
    let genesis = crate::founding::genesis(&founding, 1).unwrap();
    let tenant = control::genesis(&genesis.changes, &[]).unwrap().cluster_id;
    let record = |tenant: [u8; 32]| {
        serde_json::to_vec(&serde_json::json!({
            "nonce": STANDARD.encode(founding.nonce),
            "root": {
                "id": 1,
                "kdf_salt": STANDARD.encode([4; 16]),
                "recovery_public_key": STANDARD.encode([5; 32]),
                "signing_public_key": STANDARD.encode([3; 32]),
            },
            "root_signing_public_key": STANDARD.encode(founding.root_signing_public_key),
            "leader_node_id": 1,
            "leader_signing_public_key": STANDARD.encode(founding.node_signing_public_keys[&1]),
            "tenant_id": STANDARD.encode(tenant),
            "sealed_master": {"nonce": "", "ciphertext": ""},
        }))
        .unwrap()
    };
    store.execute(
        "INSERT INTO migration_founding VALUES (1, 1, ?1)",
        [record(tenant)],
    );
    store.execute(
        "INSERT INTO migration_node_keys VALUES (2, ?1)",
        [founding.node_signing_public_keys[&2].to_vec()],
    );
    let read = crate::prepared(&store.path).unwrap();
    assert_eq!(
        (
            read.nonce,
            read.root_signing_public_key,
            &read.node_signing_public_keys
        ),
        (
            founding.nonce,
            founding.root_signing_public_key,
            &founding.node_signing_public_keys
        )
    );
    store.execute(
        "UPDATE migration_founding SET data_blob = ?1",
        [record([0; 32])],
    );
    assert!(crate::prepared(&store.path).is_err());
}

fn go_seal(key: &[u8; 32], aad: &[u8], value: &[u8]) -> (Vec<u8>, Vec<u8>) {
    use chacha20poly1305::{
        KeyInit, XChaCha20Poly1305, XNonce,
        aead::{Aead, Payload},
    };
    let mut nonce = [0; 24];
    getrandom::fill(&mut nonce).unwrap();
    let sealed = XChaCha20Poly1305::new_from_slice(key)
        .unwrap()
        .encrypt(XNonce::from_slice(&nonce), Payload { aad, msg: value })
        .unwrap();
    (sealed, nonce.to_vec())
}

fn go_secret(key: &[u8; 32], id: u64, space_id: u64, name: &str, value: &[u8]) -> Value {
    let (ciphertext, nonce) = go_seal(key, format!("opendeploy-secret:s{id}").as_bytes(), value);
    Value::Secret(old::Secret {
        id: 0,
        fs: Some(old::SecretFs {
            key: name.into(),
            directory_id: None,
        }),
        space_id,
        sealed: Some(old::SealedSecret {
            smk_version: 1,
            ciphertext,
            nonce,
        }),
        value: vec![],
    })
}

/// A store whose Go primary prepared the migration: its machine key opens
/// its master key, which opens the master it sealed for the Rust primary.
/// The second value is the master key of the Go primary.
fn prepared_store(dir: &Path) -> (Store, [u8; 32]) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let store = Store::new(dir);
    let random = || {
        let mut key = [0; 32];
        getrandom::fill(&mut key).unwrap();
        key
    };
    let (machine, go_master) = (random(), random());
    fs::write(dir.join("machine.key"), machine).unwrap();
    let (wrapped, nonce) = go_seal(&machine, b"opendeploy-keyslot:machine", &go_master);
    store.execute(
        "INSERT INTO secret_keyslots VALUES (1, 1, 1, 1, ?1, ?2, NULL, x'')",
        (wrapped, nonce),
    );
    let mut raw = [0; 128];
    getrandom::fill(&mut raw).unwrap();
    let founding = crate::Founding {
        nonce: [1; 32],
        root_signing_public_key: random(),
        node_signing_public_keys: [(1, random())].into(),
    };
    let genesis = crate::founding::genesis(&founding, 1).unwrap();
    let tenant = control::genesis(&genesis.changes, &[]).unwrap().cluster_id;
    let (sealed, sealed_nonce) = go_seal(&go_master, b"opendeploy-migration:master", &raw);
    let slot = |purpose: u8| {
        serde_json::json!({
            "purpose": purpose,
            "key_version": 1,
            "nonce": STANDARD.encode([7; 24]),
            "ciphertext": STANDARD.encode([8; 48]),
        })
    };
    let record = serde_json::json!({
        "nonce": STANDARD.encode(founding.nonce),
        "root": {
            "id": 1,
            "kdf_salt": STANDARD.encode(&random()[..16]),
            "recovery_public_key": STANDARD.encode(random()),
            "signing_public_key": STANDARD.encode(founding.root_signing_public_key),
        },
        "root_signing_public_key": STANDARD.encode(founding.root_signing_public_key),
        "leader_node_id": 1,
        "leader_signing_public_key": STANDARD.encode(founding.node_signing_public_keys[&1]),
        "tenant_id": STANDARD.encode(tenant),
        "recovery_slots": [slot(1), slot(2)],
        "sealed_master": {
            "smk_version": 1,
            "nonce": STANDARD.encode(sealed_nonce),
            "ciphertext": STANDARD.encode(sealed),
        },
    });
    store.execute(
        "INSERT INTO migration_founding VALUES (1, 1, ?1)",
        [serde_json::to_vec(&record).unwrap()],
    );
    (store, go_master)
}

#[test]
#[ignore = "migration to the control model is planned"]
fn the_secrets_are_sealed_again_and_the_rust_primary_opens_its_master() {
    use datamodel::{
        control::CustodyScopeIdKind,
        entities::core::{CustodialKey, CustodialKeyState, Secret},
    };
    let dir = tempfile::tempdir().unwrap();
    let (mut store, go_master) = prepared_store(dir.path());
    store.block(vec![create(1, space("one"))]);
    store.block(vec![create(
        1,
        go_secret(&go_master, 1, 1, "token", b"first"),
    )]);
    store.block(vec![create(
        2,
        go_secret(&go_master, 2, 0, "system", b"held by the primary"),
    )]);
    store.block(vec![update(
        1,
        2,
        go_secret(&go_master, 1, 1, "token", b"second"),
    )]);
    store.block(vec![create(
        3,
        go_secret(
            &go_master,
            3,
            0,
            "internal.acme.cert.example",
            b"certificate",
        ),
    )]);

    let founding = crate::prepared(&store.path).unwrap();
    let keys = crate::Keys::open(&store.path, dir.path()).unwrap();
    let out = dir.path().join("out");
    let report = crate::convert(&store.path, &out, &founding, Some(&keys)).unwrap();
    crate::check(&out, &report, dir.path()).unwrap();
    let opened = crate::check_secrets(&store.path, &out, &report, &keys).unwrap();
    assert_eq!(
        opened,
        crate::Opened {
            custodial: 3,
            system: 1
        }
    );

    let page = matstate::PageSize::new(crate::check::PAGE).unwrap();
    let state = engine::Engine::open(crate::check::state(&out, &report.tenant), page).unwrap();
    let custodial = |id| {
        let secret = state.latest::<Secret>(id).unwrap().unwrap().value.unwrap();
        secret.redacted.sealed.unwrap().key_id
    };
    assert_eq!((custodial(1), custodial(3)), (2, 1));
    let keys: Vec<_> = state
        .records::<CustodialKey>()
        .unwrap()
        .into_iter()
        .map(|k| {
            (
                k.id,
                match k.scope.kind {
                    CustodyScopeIdKind::SpaceScope(space) => Some(space.id),
                    _ => None,
                },
                matches!(k.state, CustodialKeyState::Established(_)),
            )
        })
        .collect();
    assert_eq!(keys, [(1, None, true), (2, Some(1), true)]);

    // A verifier takes the founding, the mint of each key and the secrets.
    // The last block is a certificate this store has a user write, which
    // the verifier refuses of a user.
    let mut verifier = engine::verifier::CoreVerifier::default();
    let log = blocklog::Log::open(&out, crate::check::CHUNK).unwrap();
    for seq in 1..report.blocks {
        let record = log.reader().get(report.tenant, seq).unwrap();
        let block = datamodel::block_codec::decode_block(record.payload()).unwrap();
        verifier
            .apply(&datamodel::wire::CoreStreamFrame::from_block(&block))
            .unwrap_or_else(|e| panic!("block {seq}: {e}"));
    }
}

#[test]
#[ignore = "migration to the control model is planned"]
fn a_secret_in_the_block_that_creates_its_space_is_sealed_to_the_key_of_the_space() {
    use datamodel::entities::core::Secret;
    let dir = tempfile::tempdir().unwrap();
    let (mut store, go_master) = prepared_store(dir.path());
    store.first(vec![
        create(1, go_secret(&go_master, 1, 2, "token", b"first")),
        create(1, space("one")),
        create(2, space("two")),
    ]);

    let founding = crate::prepared(&store.path).unwrap();
    let keys = crate::Keys::open(&store.path, dir.path()).unwrap();
    let out = dir.path().join("out");
    let report = crate::convert(&store.path, &out, &founding, Some(&keys)).unwrap();
    crate::check(&out, &report, dir.path()).unwrap();
    let opened = crate::check_secrets(&store.path, &out, &report, &keys).unwrap();
    assert_eq!(
        opened,
        crate::Opened {
            custodial: 1,
            system: 0
        }
    );
    let page = matstate::PageSize::new(crate::check::PAGE).unwrap();
    let state = engine::Engine::open(crate::check::state(&out, &report.tenant), page).unwrap();
    let secret = state.latest::<Secret>(1).unwrap().unwrap().value.unwrap();
    assert_eq!(secret.redacted.sealed.unwrap().key_id, 3);
}

fn literal(value: &str) -> Option<old::StringSetting> {
    Some(old::StringSetting {
        value: Some(old::StringSettingValue {
            value: Some(old::string_setting_value::Value::Literal(value.into())),
        }),
    })
}

fn on() -> Option<old::BoolSetting> {
    Some(old::BoolSetting {
        value: Some(old::BoolSettingValue {
            value: Some(old::bool_setting_value::Value::Literal(true)),
        }),
    })
}

/// Settings that name one secret as the repository token and one as the
/// key of the bucket of the assets.
fn settings(token: u64, bucket: u64) -> Value {
    let named = |secret_id| {
        Some(old::SecretRef {
            secret_id,
            version: 1,
        })
    };
    Value::SystemConfig(old::SystemConfig {
        id: 1,
        settings: Some(old::ClusterSettings {
            http_web: Some(old::HttpWebSettings {
                enabled: on(),
                listen: literal(":80"),
            }),
            cluster: Some(old::ClusterListenSettings {
                listen: literal(":9443"),
            }),
            repo: Some(old::RepoSettings {
                github_token: named(token),
            }),
            large_assets: Some(old::LargeAssetsSettings {
                use_separate_s3: on(),
                s3_secret_access_key: named(bucket),
                ..Default::default()
            }),
            ..Default::default()
        }),
        network_ula_prefix: vec![0xfd; 6],
    })
}

#[test]
#[ignore = "migration to the control model is planned"]
fn a_secret_of_a_space_the_settings_name_is_a_system_secret_or_copied_to_one() {
    use datamodel::entities::core::{Secret, SystemConfig};
    let dir = tempfile::tempdir().unwrap();
    let (mut store, go_master) = prepared_store(dir.path());
    store.block(vec![create(1, space("one"))]);
    store.block(vec![create(
        1,
        go_secret(&go_master, 1, 1, "token", b"repository token"),
    )]);
    store.block(vec![create(
        2,
        go_secret(&go_master, 2, 1, "bucket", b"bucket key"),
    )]);
    let variable = old::EnvVar {
        value: Some(old::env_var::Value::Secret(old::SecretEnv {
            secret: Some(old::SecretRef {
                secret_id: 2,
                version: 1,
            }),
        })),
    };
    store.block(vec![create(5, deployment(variable, &[]))]);
    store.block(vec![create(1, settings(1, 2))]);

    let founding = crate::prepared(&store.path).unwrap();
    let keys = crate::Keys::open(&store.path, dir.path()).unwrap();
    let out = dir.path().join("out");
    let report = crate::convert(&store.path, &out, &founding, Some(&keys)).unwrap();
    crate::check(&out, &report, dir.path()).unwrap();
    assert_eq!(
        crate::check_secrets(&store.path, &out, &report, &keys).unwrap(),
        crate::Opened {
            custodial: 1,
            system: 2
        }
    );
    assert_eq!(report.system_secrets, 1);
    assert_eq!(
        report.copied_secrets,
        [crate::Copied {
            source: 2,
            source_version: 1,
            copy: 3,
            version: 1
        }]
    );

    let page = matstate::PageSize::new(crate::check::PAGE).unwrap();
    let state = engine::Engine::open(crate::check::state(&out, &report.tenant), page).unwrap();
    let held = |id| {
        let secret = state.latest::<Secret>(id).unwrap().unwrap().value.unwrap();
        (
            state
                .latest::<datamodel::entities::core::SecretPlacement>(id)
                .unwrap()
                .unwrap()
                .value
                .unwrap()
                .redacted
                .key
                .0,
            secret.unredacted.space_id.map(|s| s.0),
        )
    };
    assert_eq!(held(1), ("token".into(), None));
    assert_eq!(held(2), ("bucket".into(), Some(1)));
    assert_eq!(held(3), ("bucket".into(), None));
    let names = |version| {
        let config = state
            .version_view::<SystemConfig>(1, version)
            .unwrap()
            .unwrap();
        let mut pins = vec![];
        engine::settings_pins(&config.value.unwrap(), |_, id, v| pins.push((id, v.0)));
        pins.sort_unstable();
        pins
    };
    assert_eq!(names(1), [(1, 1)]);
    assert_eq!(names(2), [(1, 1), (3, 1)]);
    assert!(state.version::<SystemConfig>(1, 3).unwrap().is_none());
}

mod store {
    use crate::schema::{self as old, core_entity::Value};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use prost::Message;
    use rusqlite::{Connection, params};
    use std::path::{Path, PathBuf};

    const TABLES: [&str; 6] = [
        include_str!("../../../../backend/storage/primarydb/pq/sql/schema_values.sql"),
        include_str!("../../../../backend/storage/primarydb/pq/sql/schema_secrets.sql"),
        include_str!("../../../../backend/storage/primarydb/pq/sql/schema_write_events.sql"),
        include_str!("../../../../backend/storage/primarydb/pq/sql/schema_nodes.sql"),
        include_str!("../../../../backend/storage/primarydb/pq/sql/schema_assets.sql"),
        include_str!("../../../../backend/storage/primarydb/pq/sql/schema_migration.sql"),
    ];

    /// A store as the Go primary writes it, built a block at a time. Node 1
    /// is the primary.
    pub(crate) struct Store {
        db: Connection,
        pub(crate) path: PathBuf,
        blocks: i64,
        events: i64,
    }

    pub(crate) fn create(id: u64, value: Value) -> (u32, u64, u32, i64, Option<Value>) {
        (tag(&value), id, 1, 1, Some(value))
    }

    pub(crate) fn update(
        id: u64,
        version: u32,
        value: Value,
    ) -> (u32, u64, u32, i64, Option<Value>) {
        (tag(&value), id, version, 2, Some(value))
    }

    pub(crate) fn delete(tag: u32, id: u64, version: u32) -> (u32, u64, u32, i64, Option<Value>) {
        (tag, id, version, 3, None)
    }

    fn tag(value: &Value) -> u32 {
        let mut bytes = vec![];
        value.encode(&mut bytes);
        let key = if bytes[0] & 0x80 == 0 {
            u32::from(bytes[0])
        } else {
            u32::from(bytes[0] & 0x7f) | u32::from(bytes[1]) << 7
        };
        key >> 3
    }

    pub(crate) fn node(identifier: &str, profile: Option<u64>, roles: Vec<i32>) -> Value {
        Value::Node(old::Node {
            status: old::NodeLifecycleStatus::MemberNormal as i32,
            operator: Some(old::NodeOperator {
                name: identifier.into(),
                roles,
                enrolled_time: Some(5),
            }),
            reported: Some(old::NodeReported {
                identifier: identifier.into(),
                underlay_address: Some(old::IpAddress {
                    value: Some(old::ip_address::Value::Ipv4(old::IPv4Address {
                        octets: vec![10, 0, 0, 1],
                    })),
                }),
                wg_public_key: STANDARD.encode([identifier.len() as u8; 32]),
                ..Default::default()
            }),
            profile,
            ..Default::default()
        })
    }

    impl Store {
        pub(crate) fn new(dir: &Path) -> Self {
            let path = dir.join("primary.db");
            let db = Connection::open(&path).unwrap();
            for tables in TABLES {
                db.execute_batch(tables).unwrap();
            }
            db.execute("INSERT INTO format_version VALUES (1, 8)", [])
                .unwrap();
            db.execute(
                "INSERT INTO nodes (id, name, identifier, status, roles, enrolled_time, \
                 underlay_address, wg_public_key, host_addresses, metadata) \
                 VALUES (1, 'primary', 'primary', 4, '[0]', 0, '', '', '[]', x'')",
                [],
            )
            .unwrap();
            let mut store = Self {
                db,
                path,
                blocks: 0,
                events: 0,
            };
            store.block(vec![create(1, node("primary", None, vec![0]))]);
            store
        }

        /// One block of one event of the core stream, written by user 1.
        pub(crate) fn block(&mut self, mutations: Vec<(u32, u64, u32, i64, Option<Value>)>) {
            self.blocks += 1;
            self.events += 1;
            self.db
                .execute(
                    "INSERT INTO blocks VALUES (?1, 1, ?2, ?3, x'', 0, x'')",
                    params![self.blocks, 1000 + self.blocks, self.events],
                )
                .unwrap();
            self.db
                .execute(
                    "INSERT INTO core_write_events VALUES (?1, ?2, 1, 1, 0, 0, ?3, 1)",
                    params![self.events, self.blocks, 1000 + self.blocks],
                )
                .unwrap();
            self.mutations(self.events, 0, mutations);
        }

        /// More mutations of the first block, after the node of the primary.
        /// The block is then the state an old store was restated as, which
        /// the primary node wrote in no operation.
        pub(crate) fn first(&mut self, mutations: Vec<(u32, u64, u32, i64, Option<Value>)>) {
            self.execute(
                "UPDATE core_write_events SET author_kind = 2, operation_group = 0 WHERE write_seq = 1",
                [],
            );
            self.mutations(1, 1, mutations);
        }

        fn mutations(
            &mut self,
            event: i64,
            from: i64,
            mutations: Vec<(u32, u64, u32, i64, Option<Value>)>,
        ) {
            for (idx, (tag, id, version, kind, value)) in mutations.into_iter().enumerate() {
                let payload =
                    value.map(|value| old::CoreEntity { value: Some(value) }.encode_to_vec());
                self.db
                    .execute(
                        "INSERT INTO core_write_event_mutations VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)",
                        params![event, from + idx as i64, tag, id as i64, kind, version, payload],
                    )
                    .unwrap();
            }
        }

        pub(crate) fn execute(&self, sql: &str, params: impl rusqlite::Params) {
            self.db.execute(sql, params).unwrap();
        }
    }
}

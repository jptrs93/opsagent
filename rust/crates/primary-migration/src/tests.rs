use crate::source::{Kind, Source};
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
        root_commitment: [2; 32],
        root_signing_public_key: [3; 32],
        node_signing_public_keys: (1..=8).map(|id| (id, [10 + id as u8; 32])).collect(),
    }
}

#[test]
fn the_fixture_history_converts_and_the_engine_recovers_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = fixture(dir.path());
    let out = dir.path().join("out");
    let report = crate::convert(&source, &out, &founding(), None).unwrap();
    assert_eq!(
        (report.source_blocks, report.blocks, report.dropped),
        (6, 6, 2)
    );
    crate::check(&out, &report, dir.path()).unwrap();
}

use crate::schema::{self as old, core_entity::Value};
use datamodel::entities::core::{
    ContainerRuntimeEnvVars, DeploymentSpec, Ingress, IngressConfig, LogicalDeployment,
    LogicalNode, Node, NodeProfileChoice, UserKey,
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

fn pinned(state: &engine::Engine, deployment: u64, version: u32) -> LogicalDeployment {
    let stored = state
        .version::<datamodel::entities::core::Deployment>(deployment, version)
        .unwrap()
        .unwrap();
    stored.value.unwrap().try_into().unwrap()
}

#[test]
fn a_pin_names_the_version_that_first_held_the_content() {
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
        (1, 7, 3)
    );
    let DeploymentSpec::ContainerSpec(spec) = &deployment.spec;
    assert!(matches!(
        spec.container.runtime.env_vars.values().next(),
        Some(ContainerRuntimeEnvVars::PlainValueEnv(e)) if e.plain_value_index == 0
    ));
}

#[test]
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
    let key = state.latest::<UserKey>(1).unwrap().unwrap().value.unwrap();
    assert_eq!((key.user_id, key.revoked_at), (4, None));
    let datamodel::entities::core::UserKeyMaterial::WebAuthnKey(material) = &key.material else {
        panic!("a passkey became {key:?}");
    };
    assert_eq!(
        (material.credential_id.0.as_slice(), &material.public_key.0),
        (&b"first"[..], &point)
    );
    let revoked = state.latest::<UserKey>(2).unwrap().unwrap().value.unwrap();
    assert_eq!(revoked.revoked_at, Some(1004));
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
fn the_founding_values_are_read_from_what_the_go_primary_prepared() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use datamodel::entities::core::{NonEmptyBytes, RecoveryScheme, RootKey, SmkRecovery, WrapKey};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    assert!(crate::prepared(&store.path).is_err());
    let root = RootKey {
        id: 1,
        kdf_salt: NonEmptyBytes(vec![4; 16]),
        recovery_public_key: WrapKey {
            scheme: RecoveryScheme::HpkeX25519,
            public_key: NonEmptyBytes(vec![5; 32]),
        },
        smk_recovery: SmkRecovery::Symmetric,
        revoked_at: None,
        signing_public_key: [3; 32],
    };
    let mut founding = founding();
    founding.root_commitment = root.initial_commitment();
    founding
        .node_signing_public_keys
        .retain(|node, _| *node <= 2);
    let tenant = crate::founding::genesis(&founding, 1)
        .unwrap()
        .statement
        .digest();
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
            read.root_commitment,
            read.root_signing_public_key,
            &read.node_signing_public_keys
        ),
        (
            founding.nonce,
            founding.root_commitment,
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
    use auth::vault::Master;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use datamodel::entities::core::CustodySuite;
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
    let master = Master::from_migration(CustodySuite::Standard, &raw);
    let root = Master::derive_root(1, &Master::generate_code().unwrap())
        .unwrap()
        .root;
    let founding = crate::Founding {
        nonce: [1; 32],
        root_commitment: root.initial_commitment(),
        root_signing_public_key: root.signing_public_key,
        node_signing_public_keys: [(1, master.signing_public_key().0.try_into().unwrap())].into(),
    };
    let tenant = crate::founding::genesis(&founding, 1)
        .unwrap()
        .statement
        .digest();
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
            "kdf_salt": STANDARD.encode(&root.kdf_salt.0),
            "recovery_public_key": STANDARD.encode(&root.recovery_public_key.public_key.0),
            "signing_public_key": STANDARD.encode(root.signing_public_key),
        },
        "root_signing_public_key": STANDARD.encode(root.signing_public_key),
        "leader_node_id": 1,
        "leader_signing_public_key": STANDARD.encode(master.signing_public_key().0),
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
fn the_secrets_are_sealed_again_and_the_rust_primary_opens_its_master() {
    use auth::{credentials::Credential, vault::Master};
    use datamodel::entities::core::{
        ControlRecord, CustodialKey, CustodialKeyState, CustodySuite, Secret, SecretKeyslot,
        SecretSealed,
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
    let keys =
        crate::Keys::open(&store.path, dir.path(), crate::root(&store.path).unwrap()).unwrap();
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
        match secret.redacted.sealed.unwrap() {
            SecretSealed::CustodialSealed(c) => Some(c.key_id),
            SecretSealed::PrimarySealed(_) => None,
        }
    };
    assert_eq!(
        (custodial(1), custodial(2), custodial(3)),
        (Some(2), None, Some(1))
    );
    let keys: Vec<_> = state
        .records::<CustodialKey>()
        .unwrap()
        .into_iter()
        .map(|k| {
            (
                k.id,
                k.space_id.map(|s| s.0),
                matches!(k.state, CustodialKeyState::Established(_)),
            )
        })
        .collect();
    assert_eq!(keys, [(1, None, true), (2, Some(1), true)]);

    // What the Rust primary does with the directory at its start.
    let machine = Credential(fs::read(out.join("master.key")).unwrap());
    let control = state.records::<ControlRecord>().unwrap().remove(0);
    let started = Master::from_machine(
        report.tenant,
        CustodySuite::Standard,
        control.statement.leader.node_id,
        &machine,
        &state.records::<SecretKeyslot>().unwrap(),
    )
    .unwrap();
    assert_eq!(
        control.statement.leader.signing_public_key,
        started.signing_public_key()
    );
    started.attach_store(&out.join("custody")).unwrap();
    let system = state.latest::<Secret>(2).unwrap().unwrap().value.unwrap();
    assert_eq!(
        started.unseal(2, &system.redacted.sealed.unwrap()).unwrap(),
        b"held by the primary"
    );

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
fn a_secret_in_the_block_that_creates_its_space_is_sealed_to_the_key_of_the_space() {
    use datamodel::entities::core::{Secret, SecretSealed};
    let dir = tempfile::tempdir().unwrap();
    let (mut store, go_master) = prepared_store(dir.path());
    store.first(vec![
        create(1, go_secret(&go_master, 1, 2, "token", b"first")),
        create(1, space("one")),
        create(2, space("two")),
    ]);

    let founding = crate::prepared(&store.path).unwrap();
    let keys =
        crate::Keys::open(&store.path, dir.path(), crate::root(&store.path).unwrap()).unwrap();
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
    let SecretSealed::CustodialSealed(sealed) = secret.redacted.sealed.unwrap() else {
        panic!("expected a secret sealed to the key of its space");
    };
    assert_eq!(sealed.key_id, 3);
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
        ..Default::default()
    })
}

#[test]
fn a_secret_of_a_space_the_settings_name_is_a_system_secret_or_copied_to_one() {
    use datamodel::entities::core::{Secret, SecretSealed, SystemConfig};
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
    let keys =
        crate::Keys::open(&store.path, dir.path(), crate::root(&store.path).unwrap()).unwrap();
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
            secret.unredacted.key.0.clone(),
            secret.unredacted.space_id.map(|s| s.0),
            matches!(secret.redacted.sealed, Some(SecretSealed::PrimarySealed(_))),
        )
    };
    assert_eq!(held(1), ("token".into(), None, true));
    assert_eq!(held(2), ("bucket".into(), Some(1), false));
    assert_eq!(held(3), ("bucket".into(), None, true));
    let names = |version| {
        let config = state.version::<SystemConfig>(1, version).unwrap().unwrap();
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

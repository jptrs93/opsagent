//! Recover a converted log as the Rust primary does at its start, unlock the
//! vault with the machine key and open the secrets the migration sealed.
use auth::{credentials::Credential, vault::Master};
use custody::Recipient;
use datamodel::{
    block_codec::{decode_block, encode_block},
    control::ControlVerification,
    entities::core::*,
    protocols::*,
};
use std::{collections::BTreeSet, path::PathBuf};

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let data = PathBuf::from(args.next().unwrap());
    let mat = PathBuf::from(args.next().unwrap());
    let code = Credential(args.next().unwrap().into_bytes());
    let log = blocklog::Log::open(&data, 128 << 20).unwrap();
    let reader = log.reader();
    let tenants = reader.tenants();
    assert_eq!(tenants.len(), 1);
    let id = tenants[0];
    let page = matstate::PageSize::new(16384).unwrap();
    let mut engine = engine::Engine::create(&mat, page).unwrap();
    engine
        .recover_history(&reader, id, ControlVerification::Required)
        .unwrap();
    engine.sync().unwrap();
    for seq in 1..=reader.head(&id) {
        let record = reader.get(id, seq).unwrap();
        let mut encoded = vec![];
        encode_block(&decode_block(record.payload()).unwrap(), &mut encoded);
        assert!(encoded == record.payload(), "block {seq} is not in the form of encode_block");
    }
    let control = engine.control().unwrap().unwrap().statement;
    let node = control.leader.node_id;

    // attach of rust/crates/primary/src/storage.rs, for a log that is not new.
    let suite = engine
        .latest::<SystemConfig>(1)
        .unwrap()
        .and_then(|v| v.value)
        .expect("missing cluster settings")
        .unredacted
        .custody_suite;
    let machine = Credential(std::fs::read(data.join("master.key")).unwrap());
    let slots = engine.records::<SecretKeyslot>().unwrap();
    let master = Master::from_machine(id, suite, node, &machine, &slots).expect("invalid master.key");
    master.attach_store(&data.join("custody")).unwrap();
    assert!(
        control.leader.signing_public_key == master.signing_public_key(),
        "local machine is not the authorised leader"
    );
    let keys = engine.records::<CustodialKey>().unwrap();
    let live: BTreeSet<[u8; 32]> = keys
        .iter()
        .map(|k| k.public_key().expect("a key the migration left pending"))
        .collect();
    assert!(
        live.iter().all(|&p| master.share(p).is_some()),
        "missing primary custody material, recover with --root-key-file"
    );
    let files = || std::fs::read_dir(data.join("custody")).unwrap().count();
    let before = files();
    master.sweep(&live).unwrap();
    let assignment = engine
        .assignment(node)
        .unwrap()
        .expect("missing primary assignment");

    // The same attach with --root-key-file.
    let root = engine
        .root_records()
        .unwrap()
        .pop()
        .expect("missing recovery root");
    let copies = engine.recovery_copies(root).unwrap();
    let (restored, pairs) = Master::restore(id, suite, &copies, &code, &keys, &assignment)
        .expect("root key refused");
    assert!(pairs.is_empty());
    assert!(restored.signing_public_key() == master.signing_public_key());
    for &p in &live {
        assert!(
            restored.share(p).unwrap().material() == master.share(p).unwrap().material(),
            "the root recovers another share"
        );
    }

    let now = engine.head().unwrap().time;
    let mut opened = vec![];
    for arg in args {
        let (secret_id, want) = arg.split_once('=').unwrap();
        let secret_id: u64 = secret_id.parse().unwrap();
        let row = engine.latest::<Secret>(secret_id).unwrap().unwrap();
        let version = row.metadata.authorship.version;
        let secret = row.value.unwrap();
        let space = secret.unredacted.space_id;
        let sealed = secret.redacted.sealed.unwrap();
        let value = match &sealed {
            SecretSealed::PrimarySealed(_) => {
                opened.push(format!("{secret_id} under the master key"));
                master
                    .unseal(secret_id, &sealed)
                    .expect("the master key does not open the secret")
            }
            // key, load_parts, Holder::local and bootstrap of
            // rust/crates/runtime/src/secrets.rs, and the recipient of a release.
            SecretSealed::CustodialSealed(c) => {
                let key = engine
                    .latest::<CustodialKey>(c.key_id)
                    .unwrap()
                    .and_then(|k| k.value)
                    .unwrap();
                assert!(key == engine.current_key(space).unwrap());
                assert!(assignment.covers(key.space_id));
                let public = key.public_key().unwrap();
                opened.push(format!("{secret_id} under key {} of space {space:?}", key.id));
                let custody = CustodyKeyContext {
                    cluster: id,
                    suite,
                    key,
                };
                let parts = master
                    .unwrap_key(secret_id, custody, c)
                    .expect("the keeper key does not open the wrap");
                assert!(custody::valid(&parts));
                let context = ReleaseContext {
                    cluster: id,
                    custodial: true,
                    issued_at: now,
                    requester: Requester::Node,
                    requester_id: node,
                    reference: SecretRef {
                        secret_id,
                        version,
                    },
                    content_hash: custody::content_hash(
                        c.key_id,
                        &c.encrypted_value.0,
                        c.wrap_hash,
                    ),
                    expires_at: now + 30_000,
                    observed_core_head: engine.head().unwrap().seal.core.hash,
                    purpose: if space.is_some() {
                        ReleasePurpose::RuntimeInput
                    } else {
                        ReleasePurpose::IngressCertificate
                    },
                };
                let recipient = Recipient::new().unwrap();
                let custodian = master
                    .share(public)
                    .unwrap()
                    .contribute(
                        ShareRole::Custodian,
                        CustodySource::CustodyAssignmentId(assignment.id),
                        &recipient.request(context.clone()),
                        &parts,
                    )
                    .expect("invalid release request");
                let release = CustodialRelease {
                    parts,
                    primary: None,
                    custodian,
                };
                recipient
                    .decrypt(context, release)
                    .expect("the release does not open")
            }
        };
        assert!(value == hex(want), "secret {secret_id} holds another value");
    }
    println!(
        "Rust recovered {} blocks, unlocked the vault of node {node} with {} keys ({} share files, {} after the sweep), recovered them with the root code and opened secrets {}",
        engine.head().unwrap().block_seq.0,
        live.len(),
        before,
        files(),
        opened.join(", ")
    );
}

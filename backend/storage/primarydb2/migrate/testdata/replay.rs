//! Compare Go's unsigned import with the current Rust materialisation.
use datamodel::{
    block_codec::{decode_block, encode_block},
    entities::core::{UserKeyMaterial, UserStatus},
    operations::Entity,
};
use std::io::{self, BufRead, Read};

fn main() {
    let mut input = io::stdin().lock();
    let page = matstate::PageSize::new(16384).unwrap();
    let mut engine = engine::Engine::create("replay.mat", page).unwrap();
    let mut tenant = [0; 32];
    input.read_exact(&mut tenant).unwrap();
    let mut keys = std::collections::BTreeMap::new();
    let mut users = std::collections::BTreeMap::new();
    let mut count = 0;
    let mut records = 0;
    while !input.fill_buf().unwrap().is_empty() {
        let mut len = [0; 8];
        input.read_exact(&mut len).unwrap();
        let mut bytes = vec![0; u64::from_le_bytes(len) as usize];
        input.read_exact(&mut bytes).unwrap();
        let block = decode_block(&bytes).unwrap();
        let mut check = vec![];
        encode_block(&block, &mut check);
        assert!(check == bytes);
        for stream in [&block.core, &block.reported].into_iter().flatten() {
            for event in &stream.events {
                for m in &event.mutations {
                    let Some(data) = &m.body.payload else {
                        continue;
                    };
                    let v = Entity::decode(m.header.entity_type, data).unwrap();
                    assert!(v.encoded() == *data);
                    if let Entity::UserKey(k) = &v {
                        keys.insert(k.id, k.clone());
                    }
                    if let Entity::User(u) = &v {
                        assert!(u.redacted.authentication.credentials.is_empty());
                        users.insert(u.unredacted.id, u.unredacted.status);
                    }
                    if let Entity::Deployment(d) = v {
                        assert!(d.exact_dependencies());
                    }
                    records += 1;
                }
            }
        }
        assert!(block.seal.signature.is_empty());
        engine.authenticate(&tenant, &block).unwrap();
        engine.replay(&block).unwrap();
        count += 1;
    }
    assert!(count > 0);
    engine.sync().unwrap();
    engine.close().unwrap();
    let reopened = engine::Engine::open("replay.mat", page).unwrap();
    assert_eq!(reopened.head().unwrap().block_seq.0, count);
    let mut active = 0;
    for k in keys.values() {
        let UserKeyMaterial::WebAuthnKey(w) = &k.material else {
            panic!()
        };
        let record = reopened.passkey_record(w.credential_id.0.clone());
        if k.revoked_at.is_some() || users[&k.user_id] != UserStatus::Active {
            assert!(record.is_err());
        } else {
            let permanent = record.unwrap().permanent.unwrap();
            assert!(permanent == **k);
            let context = reopened
                .signing_context(k.user_id, 0, "example.org", [1; 32])
                .unwrap()
                .unwrap();
            assert!(context.credentials.contains(&permanent));
            active += 1;
        }
    }
    if std::path::Path::new("assertion").exists() {
        let bytes = std::fs::read("assertion").unwrap();
        let (signature, data) = bytes[1..].split_at(bytes[0] as usize);
        let key = reopened
            .passkey_record(b"credential-id".to_vec())
            .unwrap()
            .permanent
            .unwrap();
        let policy = engine::verifier::AuthorityPolicy {
            tenant,
            origin: "https://example.org".into(),
            rp_id: "example.org".into(),
            allow_external_keys: false,
            verify_invites: true,
        };
        let assertion = datamodel::authority::WebAuthnAssertion {
            authenticator_data: data[..37].to_vec(),
            client_data_json: data[37..].to_vec(),
        };
        policy
            .verify_login(&key, [0; 32], signature.to_vec(), assertion.clone())
            .unwrap();
        assert!(
            policy
                .verify_login(&key, [1; 32], signature.to_vec(), assertion)
                .is_err()
        );
    }
    println!("Rust resolved {active} active permanent credentials");
    println!("Rust replayed {count} blocks and {records} records");
}

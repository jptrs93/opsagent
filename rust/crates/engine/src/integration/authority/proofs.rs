//! Exercise each signature scheme through authenticated redacted replay.
use super::*;
use base64ct::{Base64UrlUnpadded, Encoding};
use datamodel::{
    authority::{ProofScheme, WebAuthnAssertion, WriteProof, passkey_challenge},
    block_codec::{self, CORE_TAG},
};
use ring::{rand::SystemRandom, signature};
use sha2::{Digest, Sha256};

const ORIGIN: &str = "https://example.org";
const PREFIX: [u8; 16] = [9; 16];

fn enable() -> WriteEvent {
    let mut key = issuer_key();
    key.id = 2;
    key.user_key_id = 2;
    key.public_key = pk(11);
    let mut enable = event(ENABLE_WRITES, Kind::User, 1, vec![create(key)]);
    enable.header.nonce = Some(ProposedWrite::fresh_nonce());
    enable
}

pub(super) fn native_key(id: u64) -> (signature::EcdsaKeyPair, UserKey) {
    let rng = SystemRandom::new();
    let algorithm = &signature::ECDSA_P256_SHA256_FIXED_SIGNING;
    let private = signature::EcdsaKeyPair::generate_pkcs8(algorithm, &rng).unwrap();
    let pair = signature::EcdsaKeyPair::from_pkcs8(algorithm, private.as_ref(), &rng).unwrap();
    let user = UserKey {
        id,
        user_id: 1,
        status: UserKeyStatus::Active,
        label: String::new(),
        material: UserKeyMaterial::P256SigningKey(P256SigningKey {
            public_key: pair.public_key().as_ref().try_into().unwrap(),
        }),
    };
    (pair, user)
}

#[test]
fn native_p256_delegates_without_an_origin_or_a_browser_challenge() -> Result<()> {
    let mut chain = start()?;
    let (pair, user) = native_key(2);
    let rng = SystemRandom::new();
    chain.push(&[chain.signed(REGISTER_USER_KEY, vec![create(user)], 4)])?;
    let mut event = enable();
    auth::authority::sign_p256(&chain.tenant, &mut event, 2, None, |input| {
        pair.sign(&rng, input).ok()?.as_ref().try_into().ok()
    })
    .unwrap();
    let op = submit(event.clone());
    assert!(op.supports_user_key());
    assert!(!op.needs_challenge());
    let mut altered = event.clone();
    altered.header.nonce = Some([4; 8]);
    assert!(chain.push(&[altered]).is_err());
    let mut wrong = event.clone();
    let mut proof = WriteProof::decode(&wrong.signature.as_ref().unwrap().0)?;
    proof.scheme = ProofScheme::Ed25519;
    wrong.signature = Some(NonEmptyBytes(proof.encoded()));
    assert!(chain.push(&[wrong]).is_err());
    chain.push(&[event])
}

fn assertion(key: &signature::EcdsaKeyPair, json: String) -> WriteProof {
    let mut data = Sha256::digest(b"example.org").to_vec();
    data.extend_from_slice(&[5, 0, 0, 0, 1]);
    let message = [data.as_slice(), &Sha256::digest(json.as_bytes())].concat();
    WriteProof {
        key_id: 2,
        signature: key
            .sign(&SystemRandom::new(), &message)
            .unwrap()
            .as_ref()
            .to_vec(),
        scheme: ProofScheme::WebAuthn(WebAuthnAssertion {
            authenticator_data: data.try_into().unwrap(),
            client_data_json: json.into_bytes(),
        }),
    }
}

fn browser() -> Result<(Chain, signature::EcdsaKeyPair, UserKey)> {
    let mut settings = config();
    settings.unredacted.settings.auth.public_origin = Some(ORIGIN.into());
    let mut c = start_configured(Some(settings), WriteTrust::VerifiedWrites)?;
    let (key, mut credential) = test_passkey();
    credential.id = 2;
    c.push(&[c.signed(REGISTER_USER_KEY, vec![create(credential.clone())], 4)])?;
    Ok((c, key, credential))
}

#[test]
fn complete_and_compact_assertions_share_one_seal_and_verify_exact_bytes() -> Result<()> {
    for suffix in ["", r#","additional":{"field":"value"}"#] {
        let (mut chain, key, _) = browser()?;
        let mut event = enable();
        let digest = auth::authority::unsigned(2).challenge(
            &chain.tenant,
            &CoreEvent::from_full(&event),
            None,
        )?;
        let challenge = passkey_challenge(&PREFIX, &digest);
        let encoded = Base64UrlUnpadded::encode_string(&challenge);
        let json = format!(
            r#"{{"type":"webauthn.get","challenge":"{encoded}","origin":"{ORIGIN}","crossOrigin":false{suffix}}}"#
        );
        let full = assertion(&key, json);
        let mut compact = full.clone();
        compact.compress_passkey(ORIGIN, &challenge);
        assert!(matches!(
            compact.scheme,
            ProofScheme::WebAuthnCompactV1 { .. }
        ));
        assert!(compact.encoded().len() < full.encoded().len());
        assert_eq!(compact.canonical_bytes(), full.canonical_bytes());
        event.signature = Some(NonEmptyBytes(full.encoded()));
        let before = chain.head.hash;
        let frame = chain.frame(std::slice::from_ref(&event));
        let stream = |write: &WriteEvent| {
            block_codec::history_hash(
                &before,
                CORE_TAG,
                frame.block_seq,
                frame.time,
                frame.write_seq,
                std::slice::from_ref(write),
            )
        };
        assert_eq!(frame.history_hash(&before), stream(&event));
        event.signature = Some(NonEmptyBytes(compact.encoded()));
        assert_eq!(frame.history_hash(&before), stream(&event));
        // Even with an unchanged commitment and a valid leader seal, a
        // verifier checks that the stored evidence reconstructs exactly.
        for i in 0..4 {
            let mut changed = compact.clone();
            let ProofScheme::WebAuthnCompactV1 {
                random,
                suffix,
                client_data_hash,
                ..
            } = &mut changed.scheme
            else {
                unreachable!()
            };
            match i {
                0 => random[0] ^= 1,
                1 => suffix.extend_from_slice(br#","extra":true"#),
                2 => client_data_hash[0] ^= 1,
                _ => changed.signature[0] ^= 1,
            }
            let mut tampered = event.clone();
            tampered.signature = Some(NonEmptyBytes(changed.encoded()));
            assert_eq!(stream(&tampered) == stream(&event), i < 2);
            assert!(chain.push(&[tampered]).is_err());
        }
        chain.push(&[event])?;
    }
    Ok(())
}

#[test]
fn alternative_json_stays_complete_and_login_cannot_be_reused_as_a_write() -> Result<()> {
    let (mut chain, key, credential) = browser()?;
    let mut event = enable();
    let digest = auth::authority::unsigned(2).challenge(
        &chain.tenant,
        &CoreEvent::from_full(&event),
        None,
    )?;
    let challenge = passkey_challenge(&PREFIX, &digest);
    let proof = |bytes: &[u8]| {
        let encoded = Base64UrlUnpadded::encode_string(bytes);
        assertion(
            &key,
            format!(r#"{{"origin":"{ORIGIN}", "type":"webauthn.get", "challenge":"{encoded}"}}"#),
        )
    };
    let login = proof(&digest);
    let ProofScheme::WebAuthn(a) = &login.scheme else {
        unreachable!()
    };
    let policy = AuthorityPolicy {
        tenant: chain.tenant,
        origin: ORIGIN.into(),
        rp_id: "example.org".into(),
    };
    policy.verify_login(&credential, digest, login.signature.clone(), a.clone())?;
    event.signature = Some(NonEmptyBytes(login.encoded()));
    assert!(chain.push(&[event.clone()]).is_err());
    let mut write = proof(&challenge);
    write.compress_passkey(ORIGIN, &challenge);
    assert!(matches!(write.scheme, ProofScheme::WebAuthn(_)));
    event.signature = Some(NonEmptyBytes(write.encoded()));
    chain.push(&[event])
}

pub(super) fn live_native(
    engine: &mut Engine,
    passkey: &signature::EcdsaKeyPair,
    policy: &AuthorityPolicy,
) -> Result<()> {
    let (key, user) = native_key(0);
    let owner = Caller::UserSession(1);
    let mut register = event(REGISTER_USER_KEY, Kind::User, 1, vec![create(user)]);
    let context = scope_context(engine, 0);
    let prefix = webauthn_proof(
        passkey,
        &policy.tenant,
        &mut register,
        &policy.origin,
        context,
    );
    let mut tampered = register.clone();
    let mut proof = WriteProof::decode(&register.signature.as_ref().unwrap().0)?;
    let ProofScheme::WebAuthnCompactV1 {
        client_data_hash, ..
    } = &mut proof.scheme
    else {
        panic!("expected compact proof");
    };
    client_data_hash[0] ^= 1;
    tampered.signature = Some(NonEmptyBytes(proof.encoded()));
    assert!(
        engine
            .credential_write(23, owner, policy, prefix, submit(tampered))
            .is_err()
    );
    assert!(!engine.has_pending_writes());
    // Renew the assertion for the same unaccepted proposal.
    let prefix = webauthn_proof(
        passkey,
        &policy.tenant,
        &mut register,
        &policy.origin,
        context,
    );
    let assigned = engine.credential_write(23, owner, policy, prefix, submit(register))?;
    let account = SpaceServiceAccount {
        space_id: SpaceNumber(1),
        id: 0,
        name: Label("native".into()),
    };
    let mut create = event(ENTITY_WRITES, Kind::User, 1, vec![create(account)]);
    let context = scope_context(engine, 1);
    auth::authority::sign_p256(
        &policy.tenant,
        &mut create,
        assigned[0].entity_id,
        context,
        |input| {
            key.sign(&SystemRandom::new(), input)
                .ok()?
                .as_ref()
                .try_into()
                .ok()
        },
    )
    .unwrap();
    engine.credential_write(23, owner, policy, None, submit(create))?;
    Ok(())
}

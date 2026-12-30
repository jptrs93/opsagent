//! The vectors under `vectors/`. `UPDATE_CONTROL_VECTORS=1 cargo test -p
//! control vectors` writes them again.
use super::*;
use datamodel::Record;
use ring::rand::SystemRandom;
use ring::signature::{
    ECDSA_P256_SHA256_FIXED, ECDSA_P256_SHA256_FIXED_SIGNING, ED25519, EcdsaKeyPair,
    Ed25519KeyPair, KeyPair, UnparsedPublicKey, VerificationAlgorithm,
};
use std::fmt::Write;
use std::path::PathBuf;

fn verify(key: &SigningKey, head: &[u8; 32], signature: &[u8]) -> bool {
    let algorithm: &dyn VerificationAlgorithm = match key.scheme {
        SignatureScheme::Ed25519 => &ED25519,
        SignatureScheme::EcdsaP256 => &ECDSA_P256_SHA256_FIXED,
    };
    UnparsedPublicKey::new(algorithm, &key.public_key)
        .verify(head, signature)
        .is_ok()
}

fn pair(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

fn public(seed: u8) -> SigningKey {
    SigningKey {
        scheme: SignatureScheme::Ed25519,
        public_key: pair(seed).public_key().as_ref().to_vec(),
    }
}

struct Vector {
    name: &'static str,
    previous: [u8; 32],
    changes: ControlChanges,
    signatures: Vec<ControlSignature>,
    position: Verified,
}

/// Root signers 1, 2 and 3 with the seeds 1, 2 and 3 and threshold 2, the
/// leader with seed 10 and one standby with seed 11.
fn vectors() -> Vec<Vector> {
    let mut founding = founding();
    for (signer, seed) in founding.bundle.signers.iter_mut().zip(1..) {
        signer.keys.signing_key = public(seed);
    }
    founding.leader.signing_key = public(10);
    founding.standbys = vec![datamodel::control::ParticipantKeys::member(
        public(11),
        [11; 32],
    )];
    let changes = founding.changes();
    let position = genesis(&changes, &[]).unwrap();
    let mut vectors = vec![Vector {
        name: "genesis",
        previous: [0; 32],
        changes,
        signatures: Vec::new(),
        position,
    }];
    let mut decide = |name, signers: [u8; 2], build: &dyn Fn(&mut Decision<'_>)| {
        let previous = &vectors.last().unwrap().position;
        let changes = super::changes(previous, build);
        let head = prepare(previous, &changes).unwrap().control_head;
        let signatures: Vec<_> = signers
            .iter()
            .map(|seed| ControlSignature {
                principal_id: *seed as u32,
                role: Role::Root,
                signature: pair(*seed).sign(&head).as_ref().try_into().unwrap(),
            })
            .collect();
        let control_seq = previous.control_seq + 1;
        let position = accept(previous, control_seq, &changes, &signatures, verify).unwrap();
        vectors.push(Vector {
            name,
            previous: previous.control_head,
            changes,
            signatures,
            position,
        });
    };
    decide("policy", [1, 2], &|d| {
        d.set_verification_policy(VerificationPolicy {
            write_trust: WriteTrust::VerifiedWrites,
            leader_projections: true,
            worker_minimum: VerificationLevel::Entities,
        })
    });
    decide("leadership", [2, 3], &|d| d.promote(STANDBY, block(3)));
    vectors
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

fn render(vector: &Vector) -> String {
    let position = &vector.position;
    let mut text = String::new();
    writeln!(text, "control_seq {}", position.control_seq).unwrap();
    writeln!(text, "previous {}", hex(&vector.previous)).unwrap();
    writeln!(text, "changes {}", hex(&vector.changes.encoded())).unwrap();
    writeln!(text, "state {}", hex(&position.state.encoded())).unwrap();
    writeln!(text, "state_hash {}", hex(&state_hash(&position.state))).unwrap();
    writeln!(text, "control_head {}", hex(&position.control_head)).unwrap();
    for signature in &vector.signatures {
        let key = pair(signature.principal_id as u8);
        writeln!(
            text,
            "signature {} Root {} {}",
            signature.principal_id,
            hex(key.public_key().as_ref()),
            hex(&signature.signature)
        )
        .unwrap();
    }
    text
}

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("vectors")
        .join(format!("{name}.txt"))
}

#[test]
fn the_vectors_are_those_of_the_files_and_the_files_replay() {
    for vector in vectors() {
        let path = path(vector.name);
        let text = render(&vector);
        if std::env::var_os("UPDATE_CONTROL_VECTORS").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{path:?}");
    }
    replay_files();
}

/// Reads nothing but the files: every value in them is checked against a
/// replay of the changes and the signatures they hold.
fn replay_files() {
    let mut position: Option<Verified> = None;
    for name in ["genesis", "policy", "leadership"] {
        let text = std::fs::read_to_string(path(name)).unwrap();
        let lines: Vec<Vec<&str>> = text.lines().map(|line| line.split(' ').collect()).collect();
        let field = |name: &str| {
            let line = lines.iter().find(|line| line[0] == name).unwrap();
            unhex(line[1])
        };
        let changes = ControlChanges::decode(&field("changes")).unwrap();
        let signatures: Vec<ControlSignature> = lines
            .iter()
            .filter(|line| line[0] == "signature")
            .map(|line| ControlSignature {
                principal_id: line[1].parse().unwrap(),
                role: Role::Root,
                signature: unhex(line[4]).try_into().unwrap(),
            })
            .collect();
        let control_seq: u32 = lines[0][1].parse().unwrap();

        let next = match &position {
            None => genesis(&changes, &signatures).unwrap(),
            Some(previous) => {
                assert_eq!(field("previous"), previous.control_head);
                for line in lines.iter().filter(|line| line[0] == "signature") {
                    let signer = principal(&previous.state, line[1].parse().unwrap()).unwrap();
                    assert_eq!(signer.keys.signing_key.public_key, unhex(line[3]));
                }
                accept(previous, control_seq, &changes, &signatures, verify).unwrap()
            }
        };
        assert_eq!(next.control_seq, control_seq);
        assert_eq!(field("state"), next.state.encoded());
        assert_eq!(field("state_hash"), state_hash(&next.state));
        assert_eq!(field("control_head"), next.control_head);
        assert_eq!(
            next.control_head,
            control_head(
                &field("previous").try_into().unwrap(),
                control_seq,
                &changes,
                &state_hash(&next.state)
            )
        );
        position = Some(next);
    }
    let last = position.unwrap();
    assert_eq!(last.control_seq, 3);
    assert_eq!(leadership_epoch(&last.state), 2);
}

#[test]
fn each_principal_signs_with_its_scheme() {
    let random = SystemRandom::new();
    let scheme = &ECDSA_P256_SHA256_FIXED_SIGNING;
    let document = EcdsaKeyPair::generate_pkcs8(scheme, &random).unwrap();
    let p256 = EcdsaKeyPair::from_pkcs8(scheme, document.as_ref(), &random).unwrap();
    let mut founding = founding();
    founding.bundle.signers[0].keys.signing_key = SigningKey {
        scheme: SignatureScheme::EcdsaP256,
        public_key: p256.public_key().as_ref().to_vec(),
    };
    founding.bundle.signers[1].keys.signing_key = public(2);
    let founded = genesis(&founding.changes(), &[]).unwrap();

    let changes = changes(&founded, |d| d.set_leader_transport([8; 32]));
    let head = prepare(&founded, &changes).unwrap().control_head;
    let mut signatures = vec![
        ControlSignature {
            principal_id: 1,
            role: Role::Root,
            signature: p256
                .sign(&random, &head)
                .unwrap()
                .as_ref()
                .try_into()
                .unwrap(),
        },
        ControlSignature {
            principal_id: 2,
            role: Role::Root,
            signature: pair(2).sign(&head).as_ref().try_into().unwrap(),
        },
    ];
    assert!(accept(&founded, 2, &changes, &signatures, verify).is_ok());

    signatures.swap(0, 1);
    signatures[0].principal_id = 1;
    signatures[1].principal_id = 2;
    denied(
        accept(&founded, 2, &changes, &signatures, verify),
        &law::CONTROL_WRITE_VALID_SIGNATURES,
    );
}

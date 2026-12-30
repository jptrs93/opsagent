mod apply;
mod authority;
mod checkpoint;
mod custody;
mod genesis;
mod leadership;
mod vectors;

use crate::*;
use datamodel::control::{
    AllSpaces, BlockReference, ControlMutationKind as Kind, ControlPermission as Permission,
    ControlPrincipal, CustodyEntitlementSelectors as Selector, CustodyScopeId,
    CustodyScopeIdKind as Scope, ExactScope, IngressScope, LeaderScope, SignatureRole as Role,
    SignatureScheme, SpaceScope, VerificationLevel, VerificationPolicy, WrappingKey,
    WrappingRecipient, WrappingScheme, WriteTrust,
};
use datamodel::entities::core::RootBundle;
use datamodel::laws as l;
use sha2::{Digest, Sha256};

fn participant(seed: u8) -> datamodel::control::ParticipantKeys {
    datamodel::control::ParticipantKeys::member(ed(seed), [seed + 100; 32])
}

fn ed(n: u8) -> SigningKey {
    SigningKey {
        scheme: SignatureScheme::Ed25519,
        public_key: vec![n; 32],
    }
}

fn p256(n: u8) -> SigningKey {
    let mut public_key = vec![n; 65];
    public_key[0] = 4;
    SigningKey {
        scheme: SignatureScheme::EcdsaP256,
        public_key,
    }
}

fn hpke(n: u8) -> WrappingKey {
    WrappingKey {
        scheme: WrappingScheme::HpkeX25519,
        public_key: vec![n; 32],
    }
}

fn mlkem(n: u8) -> WrappingKey {
    WrappingKey {
        scheme: WrappingScheme::MlKem768X25519,
        public_key: vec![n; 1216],
    }
}

/// Stands in for a signature scheme: the test holds every key.
fn sign(key: &SigningKey, head: &[u8; 32]) -> [u8; 64] {
    let digest = Sha256::new()
        .chain_update(&key.public_key)
        .chain_update(head)
        .finalize();
    let mut signature = [0; 64];
    signature[..32].copy_from_slice(&digest);
    signature
}

fn check(key: &SigningKey, head: &[u8; 32], signature: &[u8]) -> bool {
    signature == sign(key, head)
}

fn space(id: u32) -> Scope {
    Scope::SpaceScope(SpaceScope { id })
}

fn ingress() -> Scope {
    Scope::IngressScope(IngressScope {})
}

fn leader_scope() -> Scope {
    Scope::LeaderScope(LeaderScope {})
}

fn exact(kind: Scope) -> Selector {
    Selector::ExactScope(ExactScope {
        scope: CustodyScopeId { kind },
    })
}

fn all_spaces() -> Selector {
    Selector::AllSpaces(AllSpaces {})
}

fn block(n: u8) -> BlockReference {
    BlockReference {
        block_seq: n as u64,
        core_head_hash: [n; 32],
        reported_head_hash: [n + 1; 32],
        write_seq: n as u64 * 10,
    }
}

/// Root signers 1 (P-256), 2 and 3 with threshold 2, the leader as
/// principal 4 and one standby as principal 5.
fn founding() -> Founding {
    let signer = |id, signing_key| ControlPrincipal {
        id,
        keys: datamodel::control::ParticipantKeys::signing(signing_key),
    };
    Founding {
        bundle: RootBundle {
            signers: vec![signer(1, p256(1)), signer(2, ed(2)), signer(3, ed(3))],
            threshold: 2,
            custody: WrappingRecipient {
                id: 1,
                wrapping_key: hpke(1),
            },
            guard: WrappingRecipient {
                id: 2,
                wrapping_key: mlkem(2),
            },
        },
        leader: datamodel::control::ParticipantKeys::member(ed(10), [10; 32]),
        standbys: vec![datamodel::control::ParticipantKeys::member(
            ed(11),
            [11; 32],
        )],
        leader_entitlement: Some(vec![all_spaces(), exact(ingress())]),
        verification: VerificationPolicy {
            write_trust: WriteTrust::TrustedLeader,
            leader_projections: true,
            worker_minimum: VerificationLevel::Projection,
        },
        nonce: [9; 32],
    }
}

const LEADER: u32 = 4;
const STANDBY: u32 = 5;
const ROOT: [(Role, u32); 2] = [(Role::Root, 1), (Role::Root, 2)];

fn start() -> Verified {
    genesis(&founding().changes(), &[]).unwrap()
}

/// The signatures of the given principals over the head of the decision:
/// under the resulting key for `IncomingRoot`, under the preceding key
/// otherwise.
fn signatures(
    previous: &Verified,
    changes: &ControlChanges,
    by: &[(Role, u32)],
) -> Vec<ControlSignature> {
    let candidate = prepare(previous, changes).ok();
    by.iter()
        .map(|&(role, principal_id)| {
            let signature = candidate.as_ref().and_then(|candidate| {
                let state = match role {
                    Role::IncomingRoot => &candidate.state,
                    _ => &previous.state,
                };
                let key = &principal(state, principal_id)?.keys.signing_key;
                Some(sign(key, &candidate.control_head))
            });
            ControlSignature {
                principal_id,
                role,
                signature: signature.unwrap_or([0; 64]),
            }
        })
        .collect()
}

fn decide(
    previous: &Verified,
    changes: &ControlChanges,
    by: &[(Role, u32)],
) -> Result<Verified, Error> {
    let signatures = signatures(previous, changes, by);
    accept(
        previous,
        previous.control_seq + 1,
        changes,
        &signatures,
        check,
    )
}

/// A decision of the root, built against the position.
fn root(previous: &Verified, build: impl FnOnce(&mut Decision<'_>)) -> Result<Verified, Error> {
    decide(previous, &changes(previous, build), &ROOT)
}

fn changes(previous: &Verified, build: impl FnOnce(&mut Decision<'_>)) -> ControlChanges {
    let mut decision = Decision::new(&previous.state);
    build(&mut decision);
    decision.finish()
}

#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T, Error>, law: &'static datamodel::laws::Law) {
    assert_eq!(result.unwrap_err(), Error::Law(law));
}

#[track_caller]
fn denied<T: std::fmt::Debug>(result: Result<T, Error>, law: &'static datamodel::laws::AccessLaw) {
    assert_eq!(result.unwrap_err(), Error::Access(law));
}

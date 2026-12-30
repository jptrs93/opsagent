//! Canonical commitments shared by writers and holders of a scoped view.
use crate::protocols::{AuthorisationAnchor, AuthorisationHead};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type Hash = [u8; 32];
pub type Facts = BTreeMap<(u32, u64), Hash>;

/// Scope 0 is reserved for C. Space IDs are positive.
pub fn predecessors(cluster: &Hash, previous: &BTreeMap<u64, Hash>) -> Option<Hash> {
    if previous.is_empty() {
        return None;
    }
    let mut h = Sha256::new();
    h.update(b"OpenDeploy/predecessors/v1");
    h.update(cluster);
    for (scope, head) in previous {
        h.update(scope.to_be_bytes());
        h.update(head);
    }
    Some(h.finalize().into())
}

/// Both single inputs already have distinct domains. An approval that also
/// changes authority binds both digests, in that order, under a third domain.
pub fn signing_context(previous: Option<Hash>, admission: Option<Hash>) -> Option<Hash> {
    match (previous, admission) {
        (Some(heads), Some(keys)) => Some(
            Sha256::new()
                .chain_update(b"OpenDeploy/signing-context/v1")
                .chain_update(heads)
                .chain_update(keys)
                .finalize()
                .into(),
        ),
        _ => previous.or(admission),
    }
}

pub fn state(scope: u64, facts: &Facts) -> Hash {
    let mut hash = Sha256::new();
    hash.update(b"OpenDeploy/authorisation-state/v1");
    hash.update(scope.to_be_bytes());
    for ((tag, id), fact) in facts {
        hash.update(tag.to_be_bytes());
        hash.update(id.to_be_bytes());
        hash.update(fact);
    }
    hash.finalize().into()
}

pub fn initial(scope: u64) -> AuthorisationHead {
    AuthorisationHead {
        scope,
        seq: 0,
        history: [0; 32],
        state: state(scope, &Facts::new()),
    }
}

pub fn advance(
    cluster: &Hash,
    previous: &AuthorisationHead,
    block: u64,
    write: u64,
    time: i64,
    state: Hash,
) -> AuthorisationHead {
    let mut hash = Sha256::new();
    hash.update(b"OpenDeploy/authorisation-change/v1");
    hash.update(cluster);
    hash.update(previous.scope.to_be_bytes());
    hash.update(previous.history);
    hash.update(block.to_be_bytes());
    hash.update(write.to_be_bytes());
    hash.update(time.to_be_bytes());
    hash.update(state);
    AuthorisationHead {
        scope: previous.scope,
        seq: previous.seq + 1,
        history: hash.finalize().into(),
        state,
    }
}

pub fn commitment(head: &AuthorisationHead) -> Hash {
    let mut hash = Sha256::new();
    hash.update(b"OpenDeploy/authorisation-head/v1");
    hash.update(head.scope.to_be_bytes());
    hash.update(head.seq.to_be_bytes());
    hash.update(head.history);
    hash.update(head.state);
    hash.finalize().into()
}

pub fn core_root(retained: &Hash, directory: &[Hash]) -> Hash {
    let mut hash = Sha256::new();
    hash.update(b"OpenDeploy/core-state/v1");
    hash.update(retained);
    for digest in directory {
        hash.update(digest);
    }
    hash.finalize().into()
}

impl AuthorisationAnchor {
    pub fn stream(&self) -> crate::block::StreamHead {
        crate::block::StreamHead {
            hash: self.core_history,
            state_root: core_root(&self.retained, &self.directory),
        }
    }

    pub fn anchored_at(&self, pin: &crate::control::BlockReference) -> bool {
        self.block_seq == pin.block_seq
            && crate::redacted::head_digest(&self.stream()) == pin.core_head_hash
    }

    pub fn contains(&self, head: &AuthorisationHead) -> bool {
        let digest = commitment(head);
        self.directory.iter().filter(|&&d| d == digest).count() == 1
    }
}

pub fn cluster_root(core: &Hash, reported: &Hash) -> Hash {
    let mut hash = Sha256::new();
    hash.update(b"OpenDeploy/cluster-state/v1");
    hash.update(core);
    hash.update(reported);
    hash.finalize().into()
}

/// A filtered reader starts from an independently authenticated block
/// reference and recomputes the complete set for its scope.
#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    pub anchor: AuthorisationAnchor,
    pub head: AuthorisationHead,
}

impl Evidence {
    pub fn verify(&self, pin: &crate::control::BlockReference, scope: u64, facts: &Facts) -> bool {
        self.head.scope == scope
            && self.head.state == state(scope, facts)
            && self.anchor.contains(&self.head)
            && self.anchor.anchored_at(pin)
    }
}

/// An atomic change to a single filtered snapshot. During catch-up the
/// supplied evidence authenticates the end state. Verifying intermediate
/// decisions still requires the intervening events.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    pub previous: Option<Hash>,
    pub changes: BTreeMap<(u32, u64), Option<Hash>>,
    pub evidence: Evidence,
}

impl Update {
    pub fn install(
        &self,
        pin: &crate::control::BlockReference,
        scope: u64,
        previous: Option<&AuthorisationHead>,
        facts: &mut Facts,
    ) -> bool {
        if self.previous != previous.map(commitment)
            || previous.is_some_and(|p| {
                p.scope != scope
                    || p.seq >= self.evidence.head.seq
                    || p.state != state(scope, facts)
            })
        {
            return false;
        }
        let mut next = if previous.is_some() {
            facts.clone()
        } else {
            Facts::new()
        };
        for (key, value) in &self.changes {
            if let Some(hash) = value {
                next.insert(*key, *hash);
            } else if next.remove(key).is_none() {
                return false;
            }
        }
        if !self.evidence.verify(pin, scope, &next) {
            return false;
        }
        *facts = next;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Record,
        entities::core::{Label, SpaceNumber, SpaceServiceAccount},
    };

    fn hex(value: Hash) -> String {
        value.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn signing_context_inputs() {
        let heads = Some([0x11; 32]);
        let keys = Some([0x22; 32]);
        assert_eq!(signing_context(None, None), None);
        assert_eq!(signing_context(heads, None), heads);
        assert_eq!(signing_context(None, keys), keys);
        assert_eq!(
            hex(signing_context(heads, keys).unwrap()),
            "02c8229524f76d0fbdb138d82fa29bc21ce87871c186eb880fb64fd60dd60992"
        );
    }

    // The independently calculated example in Appendix F.9.
    #[test]
    fn service_account_vector() {
        let cluster = std::array::from_fn(|i| i as u8);
        let account = SpaceServiceAccount {
            id: 1,
            space_id: SpaceNumber(7),
            name: Label("bot".into()),
        };
        let digest = Sha256::new()
            .chain_update(1u32.to_be_bytes())
            .chain_update(account.encoded())
            .finalize()
            .into();
        let facts = Facts::from([((32, 1), digest)]);
        let old = initial(7);
        let proposal = predecessors(&cluster, &BTreeMap::from([(7, old.history)])).unwrap();
        let next = advance(&cluster, &old, 3, 8, 1234, state(7, &facts));
        let entry = commitment(&next);
        let core = core_root(&[0x11; 32], &[commitment(&initial(0)), entry]);
        assert_eq!(
            hex(proposal),
            "875c5cdceb689afcfe24aa0fd8bb342ab38e963d8f23cf7d51493d2a44b3256c"
        );
        assert_eq!(
            hex(next.state),
            "2b356dd2108ce4691ff8a6add778aaee949580bdef960e49234c447e9d3b5815"
        );
        assert_eq!(
            hex(next.history),
            "ecc2e63dcb178781c5c5df96b7d47422361c8bee64d52749c7c6da2a590223cc"
        );
        assert_eq!(
            hex(entry),
            "f68b6977851c061a475e7b09c844b6c59bc817ceffad09341c05d6d86f762023"
        );
        assert_eq!(
            hex(core),
            "4ec940a21751e52069bf933ad2f9227b2113920f98194fa8fe57c15d9e24e6af"
        );
        assert_eq!(
            hex(cluster_root(&core, &[0x22; 32])),
            "80fccc478ead0a951eebf76421dc54801fbb767e4b273813fff5989386548f52"
        );
    }

    #[test]
    fn equal_positions_do_not_make_histories_interchangeable() {
        let cluster = [7; 32];
        let base = initial(3);
        let left = advance(&cluster, &base, 8, 11, 1, [1; 32]);
        let right = advance(&cluster, &base, 8, 11, 1, [2; 32]);
        let last = |head| advance(&cluster, head, 8, 12, 1, [3; 32]);
        let left = last(&left);
        let right = last(&right);
        assert_eq!(left.seq, right.seq);
        assert_eq!(left.state, right.state);
        let bind = |head| predecessors(&cluster, &BTreeMap::from([(3, head)]));
        assert_ne!(bind(left.history), bind(right.history));
        assert_ne!(commitment(&left), commitment(&right));
    }
}

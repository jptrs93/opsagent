//! Recovery copies of scope keys. A holder adds the copy of its share
//! with only the public key of the custody recipient of the control state.
use super::*;
use custody::{RecoverySecret, seal_share_copy};
use datamodel::{
    control::RecipientEntry,
    custody::Holder,
    protocols::{ProposalHeader, ProposedWrite, ShareRole},
};

type Cluster = [u8; 32];

impl NodeKeys {
    pub fn leader_copy(
        &self,
        recipient: &RecipientEntry,
        key: &CustodyKeyContext,
        pair: &CustodianPair,
    ) -> Option<SealedCopy> {
        let role = (ShareRole::Leader, pair.custodian_point, pair.leader_point);
        seal_share_copy(recipient, key, &*self.share(pair.leader_point)?, Some(role))
    }

    /// The copy of an established key for one version of the custody
    /// recipient, from what this node holds: the private key under
    /// Standard, and under TDH2a the custodian share of the pair beside
    /// the leader share of the same pair as `leader_copy` sealed it.
    pub fn recovery(
        &self,
        recipient: &RecipientEntry,
        key: &CustodyKeyContext,
        pair: Option<(&CustodianPair, SealedCopy)>,
    ) -> Option<CustodialKeyRecovery> {
        let point = match &pair {
            Some((pair, _)) => pair.custodian_point,
            None => key.key.public_key()?,
        };
        custody::recovery_copy(recipient, key, &*self.share(point)?, pair)
    }

    /// Take every guard version, every private scope key and the shares of
    /// every live pair from the machine being replaced. None when a guard
    /// version or a share is missing or does not match its record.
    pub fn adopt(
        &self,
        old: &Self,
        guards: &[GuardKey],
        keys: &[CustodialKey],
        pairs: &[CustodianPair],
        entitlement: Option<u32>,
    ) -> Option<()> {
        for guard in guards.iter().filter(|g| g.commitment.is_some()) {
            let held = old.guard(guard.version)?;
            if !self.keep_guard(guard, &held.material.0).ok()? {
                return None;
            }
        }
        let mut points = vec![];
        if self.suite == CustodySuite::Standard {
            points.extend(
                keys.iter()
                    .filter_map(|k| k.public_key())
                    .filter(|&p| old.share(p).is_some()),
            );
        }
        for pair in pairs {
            let own = match pair.holder() {
                Holder::Entitlement(id) => entitlement == Some(id),
                Holder::LeaderAndStandbys => true,
            };
            points.push(pair.leader_point);
            if own {
                points.push(pair.custodian_point);
            }
        }
        for point in points {
            let share = Share::restore(self.suite, &old.share(point)?.material())?;
            self.keep(share).ok()?;
        }
        Some(())
    }
}

/// What the holder of a recovery key opened of the copies for one version
/// of the custody recipient.
#[derive(Debug, Default)]
pub struct Recovered {
    /// Each custodial key whose copy opened, whole, by the ID of the key.
    pub keys: std::collections::BTreeMap<u64, Share>,
    /// The IDs of the copies that did not open, do not match their key or
    /// name a key that is not among the keys given.
    pub unopened: Vec<u64>,
}

/// Every custodial key that has a copy for this version of the custody
/// recipient, as the holder of its recovery key opens it on its own
/// device. A key with no copy for this version has no entry. A copy that
/// does not open leaves the other keys as they are.
pub fn recovered_keys(
    cluster: Cluster,
    suite: CustodySuite,
    copies: &[CustodialKeyRecovery],
    secret: &RecoverySecret,
    recipient: &RecipientEntry,
    keys: &[CustodialKey],
) -> Recovered {
    let reference = WrappingKeyRef::from(recipient);
    let mut recovered = Recovered::default();
    for copy in copies {
        if copy.unredacted.recipient != reference {
            continue;
        }
        let whole = keys
            .iter()
            .find(|k| k.id == copy.unredacted.key_id)
            .and_then(|key| {
                let context = CustodyKeyContext {
                    cluster,
                    suite,
                    key: key.clone(),
                };
                match secret.open_key_copy(recipient, &context, copy)? {
                    (custodian, Some(leader)) => custodian.combine(&leader),
                    (private, None) => Some(private),
                }
            });
        match whole {
            Some(whole) => {
                recovered.keys.insert(copy.unredacted.key_id, whole);
            }
            None => recovered.unopened.push(copy.unredacted.id),
        }
    }
    recovered
}

/// The terms of a mint name the version of the custody recipient that the
/// copy is sealed to.
fn names(terms: &MintTerms, recipient: &RecipientEntry) -> bool {
    use sha2::{Digest, Sha256};
    let key = &recipient.value.wrapping_key.public_key;
    terms.recovery_recipient == WrappingKeyRef::from(recipient)
        && terms.recovery_key_hash == <[u8; 32]>::from(Sha256::digest(key))
}

/// The same participant runs on a remote worker or a colocated custodian.
/// It sees the public key of the custody recipient and the leader point,
/// never the leader share. The holder signs as its control principal.
pub fn accept_mint(
    offer: &MintOffer,
    recipient: &RecipientEntry,
    control_head: [u8; 32],
    principal: u64,
    now: i64,
    signer: &ring::signature::Ed25519KeyPair,
) -> Option<(
    Share,
    CustodyKeyContext,
    datamodel::protocols::MintConfirmation,
)> {
    use sha2::{Digest, Sha256};
    let terms = &offer.terms;
    if !names(terms, recipient) {
        return None;
    }
    let (holder, key, confirmation) = Share::mint(offer, control_head)?;
    let role = terms
        .leader_point
        .map(|leader| (ShareRole::Custodian, holder.public(), leader));
    let copy = seal_share_copy(recipient, &key, &holder, role)?;
    let evidence = CustodianContribution {
        id: 0,
        offer: offer.clone(),
        custodian_point: holder.public(),
        proof: confirmation.custodian.proof,
        recovery_hash: Sha256::digest(copy.encoded()).into(),
    };
    let mut write = ProposedWrite {
        signing_context_hint: None,
        header: ProposalHeader {
            author_kind: datamodel::block::AuthorKind::ControlPrincipal,
            author: principal,
            author_time: now,
            operation_id: datamodel::operation_id::cluster::ACQUIRE_CUSTODY,
            nonce: ProposedWrite::fresh_nonce(),
            session: None,
        },
        mutations: vec![datamodel::operations::Mutation::Create(evidence.into()).into()],
        signature: None,
    };
    write.signature = Some(NonEmptyBytes(
        signer
            .sign(&write.node_digest(&terms.cluster))
            .as_ref()
            .to_vec(),
    ));
    Some((
        holder,
        key,
        datamodel::protocols::MintConfirmation {
            write,
            recovery: copy,
        },
    ))
}

pub fn mint_recovery(
    offer: &MintOffer,
    recipient: &RecipientEntry,
    key: &CustodyKeyContext,
    holder: SealedCopy,
    pair: Option<&CustodianPair>,
    leader: Option<&Share>,
) -> Option<CustodialKeyRecovery> {
    if !names(&offer.terms, recipient) {
        return None;
    }
    let material = match pair {
        None => CustodialKeyRecoveryMaterial::Standard(Standard {
            wrapped_private_key: holder,
        }),
        Some(pair) => {
            let role = (ShareRole::Leader, pair.custodian_point, pair.leader_point);
            CustodialKeyRecoveryMaterial::Threshold(Threshold {
                custodian_point: pair.custodian_point,
                leader_point: pair.leader_point,
                wrapped_custodian_share: holder,
                wrapped_leader_share: seal_share_copy(recipient, key, leader?, Some(role))?,
            })
        }
    };
    Some(CustodialKeyRecovery::from(LogicalCustodialKeyRecovery {
        id: 0,
        key_id: key.key.id,
        recipient: recipient.into(),
        material,
    }))
}

//! The decisions of a custodian, the same on a worker and in the engine of
//! the leader. The host supplies the custody records, the stored shares and
//! the exchange with the coordinator.
use crate::vault::verify_control_key;
use custody::{Receiver, Share};
use datamodel::{
    control::{ControlState, CustodyEntitlement, EntityVersion},
    custody::{Holder, Scope},
    entities::core::*,
    protocols::*,
};
use std::collections::BTreeMap;

type Checked<T> = Result<T, &'static str>;

#[derive(Debug)]
pub struct Wanted {
    pub key: CustodialKey,
    /// None while the key is pending, or under TDH2a while the entitlement
    /// has no pair for it.
    pub share: Option<(CustodySource, [u8; 32])>,
}

fn source(holder: CustodySourceHolder) -> CustodySource {
    CustodySource { holder }
}

/// The keys an entitlement covers, each with the share its principal
/// should hold.
pub fn wanted(
    suite: CustodySuite,
    entitlement: &CustodyEntitlement,
    keys: impl IntoIterator<Item = CustodialKey>,
    pairs: impl IntoIterator<Item = CustodianPair>,
) -> Vec<Wanted> {
    let pairs: BTreeMap<_, _> = pairs
        .into_iter()
        .filter(|p| p.holder() == Holder::Entitlement(entitlement.id))
        .map(|p| (p.key_id, p))
        .collect();
    keys.into_iter()
        .filter(|k| ::control::covers(&entitlement.selectors, &k.scope.kind))
        .map(|key| {
            let share = match suite {
                CustodySuite::Standard => key.public_key().map(|p| {
                    let holder = CustodySourceHolder::CustodyEntitlementId(entitlement.id);
                    (source(holder), p)
                }),
                CustodySuite::Tdh2a => pairs.get(&key.id).map(|p| {
                    let holder = CustodySourceHolder::CustodianPairId(p.id);
                    (source(holder), p.custodian_point)
                }),
            };
            Wanted { key, share }
        })
        .collect()
}

/// A principal acquires one key under a current custody entitlement.
#[derive(Debug)]
pub struct Seat<'a> {
    pub cluster: [u8; 32],
    pub principal: u32,
    pub suite: CustodySuite,
    pub entitlement: u32,
    pub key: &'a CustodialKey,
}

impl Seat<'_> {
    /// The request names the control head that the node holds, and the
    /// principal signs it.
    pub fn request(
        &self,
        receiver: &Receiver,
        control_head: [u8; 32],
        signer: &ring::signature::Ed25519KeyPair,
    ) -> Option<AcquireRequest> {
        let mut join = receiver.join(
            control_head,
            self.principal,
            self.entitlement,
            self.key.id,
            self.suite,
        )?;
        join.request.signature = signer
            .sign(&join.request.digest(&self.cluster))
            .as_ref()
            .try_into()
            .ok()?;
        Some(join)
    }

    /// The offer is for this acquisition, and the leader of the control
    /// state that the node verified signed it for the cluster of the node.
    /// The recovery copy goes to the custody recipient of that state.
    pub fn mint(
        &self,
        offer: &MintOffer,
        control: &::control::Verified,
        now: i64,
        signer: &ring::signature::Ed25519KeyPair,
    ) -> Checked<(Share, CustodyKeyContext, MintConfirmation)> {
        let t = &offer.terms;
        if t.key_id != self.key.id
            || t.suite != self.suite
            || t.holder() != Holder::Entitlement(self.entitlement)
            || t.key_epoch != self.key.epoch
            || t.scope() != self.key.scope()
        {
            return Err("mint offer for another acquisition");
        }
        if !crate::vault::valid_offer(offer, &self.cluster, &control.state) {
            return Err("invalid mint authority");
        }
        let recipient = ::control::custody_recipient(&control.state);
        let head = control.control_head;
        crate::vault::accept_mint(
            offer,
            recipient,
            head,
            u64::from(self.principal),
            now,
            signer,
        )
        .ok_or("invalid custody mint")
    }

    /// The offer is for the key that the node holds as established, under
    /// an entitlement of the control state that the node verified. A
    /// principal that sends may hold the scope of the key in that state and
    /// signed the transfer. A transfer with no sender answers a restore by
    /// the root: its material proves itself against that key.
    pub fn join(
        &self,
        receiver: &Receiver,
        request: &AcquireRequest,
        offer: &JoinOffer,
        state: &ControlState,
    ) -> Checked<(Share, JoinConfirmation)> {
        let key = &offer.custody;
        if key.cluster != self.cluster || key.suite != self.suite {
            return Err("join offer for another acquisition");
        }
        if self.key.public_key().is_none() || key.key != *self.key {
            return Err("join offer for a key that this node does not hold as established");
        }
        let scope = &self.key.scope.kind;
        let entitled = ::control::entitlement(state, self.principal).is_some_and(|e| {
            e.value.id == self.entitlement && ::control::covers(&e.value.selectors, scope)
        });
        if !entitled {
            return Err("no entitlement for the custody key");
        }
        let transfer = &offer.transfer;
        let sent = match (transfer.sender, &transfer.signature) {
            (Some(sender), Some(signature)) => {
                ::control::may_hold(state, sender, scope)
                    && ::control::principal(state, sender).is_some_and(|sender| {
                        verify_control_key(&sender.keys.signing_key, &transfer.digest(), signature)
                    })
            }
            (None, None) => true,
            _ => false,
        };
        if !sent {
            return Err("custody transfer is not signed by a holder of its scope");
        }
        receiver
            .accept(self.principal, request, offer)
            .ok_or("invalid custody offer")
    }
}

/// What a holder checks a request against: the control head and the
/// control state of its own verified position, and the key of the share
/// as the holder stored it.
#[derive(Debug)]
pub struct Admission<'a> {
    pub control_head: [u8; 32],
    pub state: &'a ControlState,
    pub key: &'a CustodyKeyContext,
}

/// A holder gives its share only for the key that it stored, only to the
/// principal of an entitlement that covers that key, and only for a
/// request that this principal signed. The holder names its own principal
/// and signs the transfer.
pub fn transfer(
    share: &Share,
    call: &TransferRequest,
    admission: &Admission<'_>,
    sender: u32,
    signer: &ring::signature::Ed25519KeyPair,
) -> Option<CustodyTransfer> {
    let request = &call.request;
    let state = admission.state;
    let key = admission.key;
    let KeyRequestMaterial::ScopeShare(wanted) = &request.material else {
        return None;
    };
    let recipient = &::control::entitlement(state, request.principal_id)?.value;
    if call.custody != *key
        || request.control_head != admission.control_head
        || request.standby_assignment_id.is_some()
        || wanted.entitlement_id != recipient.id
        || wanted.key_id != key.key.id
        || !::control::covers(&recipient.selectors, &key.key.scope.kind)
        || !verify_control_key(
            &::control::principal(state, request.principal_id)?
                .keys
                .signing_key,
            &request.digest(&key.cluster),
            &request.signature,
        )
    {
        return None;
    }
    let mut result = share.transfer(call)?;
    result.transfer.sender = Some(sender);
    result.transfer.signature = Some(
        signer
            .sign(&result.transfer.digest())
            .as_ref()
            .try_into()
            .ok()?,
    );
    Some(result)
}

/// The principal that a contribution to a release under `key` is by. A
/// Leader contribution is by the leader. A Custodian contribution is by
/// the leader for a key of the leader scope, which the leader and the
/// standbys hold, and for any other key by the principal of the
/// entitlement that the source names, directly or as the holder of its
/// pair, where that entitlement covers the scope of the key. The caller
/// reads the pair that a source names from its own state, and the pair
/// is one of this key.
pub fn contributor(
    state: &ControlState,
    key: &CustodyKeyContext,
    contribution: &ReleaseContribution,
    pair: Option<&CustodianPair>,
) -> Option<u32> {
    let leader = ::control::leader(state).id;
    if contribution.role == ShareRole::Leader {
        return Some(leader);
    }
    let holder = match contribution.source.holder {
        CustodySourceHolder::CustodyEntitlementId(id) => Holder::Entitlement(id),
        CustodySourceHolder::LeaderAndStandbys(_) => Holder::LeaderAndStandbys,
        CustodySourceHolder::CustodianPairId(id) => pair
            .filter(|p| p.id == id && p.key_id == key.key.id)?
            .holder(),
    };
    match holder {
        Holder::LeaderAndStandbys => (key.key.scope() == Scope::Leader).then_some(leader),
        Holder::Entitlement(id) => {
            let entry = state
                .custody_entitlements
                .iter()
                .find(|e| e.value.id == id)?;
            ::control::covers(&entry.value.selectors, &key.key.scope.kind)
                .then_some(entry.value.principal_id)
        }
    }
}

fn signed_by(state: &ControlState, contribution: &ReleaseContribution, digest: &[u8; 32]) -> bool {
    ::control::principal(state, contribution.author).is_some_and(|author| {
        verify_control_key(&author.keys.signing_key, digest, &contribution.signature)
    })
}

/// The check that `custody::Recipient` and `custody::valid_contribution`
/// take: the author of the contribution is the principal that its source
/// and role call for under the key of the release, and the signature
/// verifies under the key of that principal in the control state.
pub fn signed_contribution(
    state: &ControlState,
    key: &CustodyKeyContext,
    contribution: &ReleaseContribution,
    digest: &[u8; 32],
    pair: Option<&CustodianPair>,
) -> bool {
    contributor(state, key, contribution, pair) == Some(contribution.author)
        && signed_by(state, contribution, digest)
}

/// The same check for a requester that reads no pair, a worker with no
/// custody records or a session. A Custodian contribution whose source is
/// a pair is then by a principal that may hold the scope of the key, and
/// by the leader for a key of the leader scope.
pub fn signed_for_scope(
    state: &ControlState,
    key: &CustodyKeyContext,
    contribution: &ReleaseContribution,
    digest: &[u8; 32],
) -> bool {
    let author = contribution.author;
    let named = match (contribution.role, contribution.source.holder) {
        (ShareRole::Custodian, CustodySourceHolder::CustodianPairId(_)) => {
            if key.key.scope() == Scope::Leader {
                ::control::leader(state).id == author
            } else {
                ::control::may_hold(state, author, &key.key.scope.kind)
            }
        }
        _ => contributor(state, key, contribution, None) == Some(author),
    };
    named && signed_by(state, contribution, digest)
}

/// A key of the leader scope as its leader minted it. The leader and the
/// standbys hold the whole key: the private key under Standard, both
/// shares of the one pair under TDH2a.
#[derive(Debug)]
pub struct LeaderMint {
    pub shares: Vec<Share>,
    pub key: CustodyKeyContext,
    pub recovery: CustodialKeyRecovery,
    pub write: ProposedWrite,
    pub pair: Option<CustodianPair>,
}

impl LeaderMint {
    /// The leader makes the offer and takes it as the holder, so the log
    /// holds the same evidence as for a key that a custodian minted. The
    /// leader principal is the author of the write.
    pub fn new(
        pending: CustodyKeyContext,
        control: &::control::Verified,
        now: i64,
        signer: &ring::signature::Ed25519KeyPair,
    ) -> Option<Self> {
        let state = &control.state;
        let head = control.control_head;
        let recipient = ::control::custody_recipient(state);
        let (share, mut offer) = custody::mint_offer(
            pending,
            recipient,
            ::control::leader(state).id,
            EntityVersion(::control::leadership_epoch(state)),
            Holder::LeaderAndStandbys,
        )?;
        offer.signature = signer
            .sign(&offer.terms.digest())
            .as_ref()
            .try_into()
            .ok()?;
        let (holder, _, confirmation) = crate::vault::accept_mint(
            &offer,
            recipient,
            head,
            u64::from(::control::leader(state).id),
            now,
            signer,
        )?;
        let evidence = confirmation.evidence()?;
        let confirmed = evidence.confirmation();
        let (key, pair) = custody::confirm_mint(&offer, share.as_ref(), &confirmed, head)?;
        let copy = crate::vault::mint_recovery(
            &offer,
            recipient,
            &key,
            confirmation.recovery,
            pair.as_ref(),
            share.as_ref(),
        )?;
        Some(Self {
            shares: std::iter::once(holder).chain(share).collect(),
            key,
            recovery: copy,
            write: confirmation.write,
            pair,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::MachineKeys;
    use crate::vault::{
        NodeKeys, Phrase, RootKeys,
        tests::{decided, founded},
    };
    use datamodel::control::{CustodyEntitlementSelectors as Selector, CustodyScopeId, ExactScope};

    fn key(id: u64, space: u64) -> CustodialKey {
        CustodialKey {
            id,
            scope: datamodel::custody::Scope::Space(SpaceNumber(space)).into(),
            epoch: PositiveU64(1),
            state: CustodialKeyState::Pending(Pending {}),
        }
    }

    fn spaces(ids: &[u32]) -> Vec<Selector> {
        ids.iter()
            .map(|&id| {
                Selector::ExactScope(ExactScope {
                    scope: CustodyScopeId {
                        kind: datamodel::custody::Scope::Space(SpaceNumber(id.into())).into(),
                    },
                })
            })
            .collect()
    }

    fn entitlement(state: &ControlState, principal: u32) -> CustodyEntitlement {
        ::control::entitlement(state, principal)
            .unwrap()
            .value
            .clone()
    }

    #[test]
    fn a_seat_takes_only_the_mint_it_asked_for_and_a_holder_gives_only_to_a_covering_entitlement() {
        for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
            let cluster = [11; 32];
            let root = RootKeys::of(&Phrase::generate().unwrap());
            let leader = MachineKeys::generate().unwrap();
            let node_keys = NodeKeys::new(MachineKeys::generate().unwrap(), suite);
            let asking = MachineKeys::generate().unwrap();
            let founded = founded(&root.bundle(), leader.principal_key());
            let signers = [root.signer(&founded.state).unwrap()];
            let (mut holder, mut joiner) = (0, 0);
            let current = decided(&founded, &signers, |d| {
                holder = d.create_principal(node_keys.machine_keys().principal_key());
                joiner = d.create_principal(asking.principal_key());
                d.create_entitlement(holder, spaces(&[11]));
                d.create_entitlement(joiner, spaces(&[11]));
            });
            let state = &current.state;
            let recipient = ::control::custody_recipient(state);
            let held = entitlement(state, holder);
            let asked = entitlement(state, joiner);
            let pending = key(9, 11);
            let context = CustodyKeyContext {
                cluster,
                suite,
                key: pending.clone(),
            };
            let epoch = EntityVersion(::control::leadership_epoch(state));
            let leader_id = ::control::leader(state).id;
            let (_, mut offer) = custody::mint_offer(
                context,
                recipient,
                leader_id,
                epoch,
                Holder::Entitlement(held.id),
            )
            .unwrap();
            let valid = |offer: &MintOffer| crate::vault::valid_offer(offer, &cluster, state);
            let unsigned = offer.clone();
            assert!(!valid(&unsigned));
            let sign = |offer: &mut MintOffer, seed: &MachineKeys| {
                let signature = seed.signer().sign(&offer.terms.digest());
                offer.signature = signature.as_ref().try_into().unwrap();
            };
            sign(&mut offer, &leader);
            assert!(valid(&offer));
            assert!(!crate::vault::valid_offer(&offer, &[12; 32], state));
            let mut renamed = offer.clone();
            renamed.terms.leader = holder;
            sign(&mut renamed, &leader);
            assert!(!valid(&renamed));
            sign(&mut renamed, node_keys.machine_keys());
            assert!(!valid(&renamed));
            let mut later = offer.clone();
            later.terms.leadership_epoch = EntityVersion(epoch.0 + 1);
            sign(&mut later, &leader);
            assert!(!valid(&later));
            let mut foreign = offer.clone();
            foreign.terms.cluster = [12; 32];
            sign(&mut foreign, &leader);
            assert!(!valid(&foreign));
            let seat = |entitlement, key| Seat {
                cluster,
                principal: holder,
                suite,
                entitlement,
                key,
            };
            let signer = node_keys.signer();
            let others = [key(10, 11), key(9, 12)];
            for (other, key) in [
                (asked.id, &pending),
                (held.id, &others[0]),
                (held.id, &others[1]),
            ] {
                assert_eq!(
                    seat(other, key)
                        .mint(&offer, &current, 0, &signer)
                        .unwrap_err(),
                    "mint offer for another acquisition"
                );
            }
            // The seat takes no offer of another cluster, of another
            // leader or leadership epoch, or one that the leader of its
            // control state did not sign.
            for refused in [&foreign, &unsigned, &renamed, &later] {
                assert_eq!(
                    seat(held.id, &pending)
                        .mint(refused, &current, 0, &signer)
                        .unwrap_err(),
                    "invalid mint authority"
                );
            }
            let (share, established, confirmation) = seat(held.id, &pending)
                .mint(&offer, &current, 0, &signer)
                .unwrap();
            assert_eq!(established.cluster, cluster);
            assert_eq!(confirmation.write.header.author, u64::from(holder));

            let listed = wanted(suite, &held, [pending.clone(), key(10, 12)], []);
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].key, pending);
            assert!(listed[0].share.is_none());
            if suite == CustodySuite::Standard {
                let own = source(CustodySourceHolder::CustodyEntitlementId(held.id));
                let listed = wanted(suite, &held, [established.key.clone()], []);
                assert_eq!(listed[0].share, Some((own, share.public())));
                let receiver = Receiver::new().unwrap();
                let joining = Seat {
                    principal: joiner,
                    ..seat(asked.id, &established.key)
                };
                let request = joining
                    .request(&receiver, current.control_head, &asking.signer())
                    .unwrap();
                assert_eq!(request.request.principal_id, joiner);
                let call = custody::transfer_request(established.clone(), joiner, &request, own);
                let give = |call: &TransferRequest, position: &::control::Verified| {
                    let admission = Admission {
                        control_head: position.control_head,
                        state: &position.state,
                        key: &established,
                    };
                    transfer(&share, call, &admission, holder, &signer)
                };
                let given = give(&call, &current).unwrap().transfer;
                assert_eq!(given.sender, Some(holder));
                assert!(crate::vault::valid_signature(
                    &node_keys.signing_key().public_key.0,
                    &given.digest(),
                    &given.signature.unwrap(),
                ));
                // The holder reads another control head, an entitlement
                // that does not cover the key, no entitlement of the
                // principal, or another signing key of it.
                assert!(give(&call, &founded).is_none());
                let narrowed = decided(&current, &signers, |d| {
                    d.update_entitlement(joiner, spaces(&[12]))
                });
                let revoked = decided(&current, &signers, |d| d.delete_entitlement(joiner));
                let rekeyed = decided(&current, &signers, |d| {
                    d.replace_principal_key(
                        joiner,
                        MachineKeys::generate().unwrap().principal_key(),
                    )
                });
                for mut refused in [narrowed, revoked, rekeyed] {
                    refused.control_head = current.control_head;
                    assert!(give(&call, &refused).is_none());
                }
                // A relay that names a key of its own, another principal
                // or another entitlement breaks the request.
                let mut swapped = call.clone();
                swapped.request.recipient = Receiver::new().unwrap().destination;
                assert!(give(&swapped, &current).is_none());
                let mut renamed = call.clone();
                renamed.request.principal_id = holder;
                assert!(give(&renamed, &current).is_none());
                let mut renamed = call.clone();
                renamed.request.material = KeyRequestMaterial::ScopeShare(ScopeShare {
                    entitlement_id: held.id,
                    key_id: established.key.id,
                });
                assert!(give(&renamed, &current).is_none());

                let offer = |transfer| {
                    custody::join_offer(None, established.clone(), joiner, &request, transfer)
                        .unwrap()
                        .1
                };
                let sent = give(&call, &current).unwrap();
                let (taken, _) = joining
                    .join(&receiver, &request, &offer(sent.clone()), state)
                    .unwrap();
                assert_eq!(taken.public(), share.public());
                // The sender is not the principal that the receiver reads
                // in its control state, or the transfer changed after it
                // was signed.
                assert!(
                    joining
                        .join(&receiver, &request, &offer(sent.clone()), &founded.state)
                        .is_err()
                );
                let mut renamed = sent.clone();
                renamed.transfer.sender = Some(joiner);
                assert!(
                    joining
                        .join(&receiver, &request, &offer(renamed), state)
                        .is_err()
                );
                let mut stripped = sent.clone();
                stripped.transfer.signature = None;
                assert!(
                    joining
                        .join(&receiver, &request, &offer(stripped), state)
                        .is_err()
                );
                let mut unnamed = sent;
                unnamed.transfer.sender = None;
                assert!(
                    joining
                        .join(&receiver, &request, &offer(unnamed), state)
                        .is_err()
                );
            }
        }
    }

    /// A cluster whose control state holds a principal for each seed, each
    /// with an entitlement for the spaces given beside it.
    struct Entitled {
        cluster: [u8; 32],
        root: RootKeys,
        leader: MachineKeys,
        position: ::control::Verified,
        principals: Vec<u32>,
    }

    fn entitled(seeds: &[(&MachineKeys, &[u32])]) -> Entitled {
        let root = RootKeys::of(&Phrase::generate().unwrap());
        let leader = MachineKeys::generate().unwrap();
        let founded = founded(&root.bundle(), leader.principal_key());
        let signers = [root.signer(&founded.state).unwrap()];
        let mut principals = vec![];
        let position = decided(&founded, &signers, |d| {
            for (seed, ids) in seeds {
                let principal = d.create_principal(seed.principal_key());
                d.create_entitlement(principal, spaces(ids));
                principals.push(principal);
            }
        });
        Entitled {
            cluster: [11; 32],
            root,
            leader,
            position,
            principals,
        }
    }

    /// The established key 9 of space 11 with its whole private key, as a
    /// holder of the custody recovery key opens it, and under TDH2a the
    /// points of the pair that the copy was made of.
    fn recovered(
        cluster: [u8; 32],
        suite: CustodySuite,
    ) -> (CustodyKeyContext, Share, Option<([u8; 32], [u8; 32])>) {
        let scope = datamodel::custody::Scope::Space(SpaceNumber(11));
        let custodian = Share::generate(suite).unwrap();
        match suite {
            CustodySuite::Standard => {
                let key = custodian.context(None, cluster, 9, scope, 1).unwrap();
                (key, custodian, None)
            }
            CustodySuite::Tdh2a => {
                let leader = Share::generate(suite).unwrap();
                let key = custodian
                    .context(Some(&leader), cluster, 9, scope, 1)
                    .unwrap();
                let points = (custodian.public(), leader.public());
                (key, custodian.combine(&leader).unwrap(), Some(points))
            }
        }
    }

    #[test]
    fn a_transfer_with_no_sender_is_taken_for_material_that_matches_the_key_of_the_node() {
        for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
            let asking = MachineKeys::generate().unwrap();
            let c = entitled(&[(&asking, &[11])]);
            let state = &c.position.state;
            let joiner = c.principals[0];
            let asked = entitlement(state, joiner);
            let (key, whole, retired) = recovered(c.cluster, suite);
            let joining = Seat {
                cluster: c.cluster,
                principal: joiner,
                suite,
                entitlement: asked.id,
                key: &key.key,
            };
            let own = source(CustodySourceHolder::CustodyEntitlementId(asked.id));
            let ask = || {
                let receiver = Receiver::new().unwrap();
                let request = joining
                    .request(&receiver, c.position.control_head, &asking.signer())
                    .unwrap();
                let call = custody::transfer_request(key.clone(), joiner, &request, own);
                (receiver, request, call)
            };
            let answer = |share: &Share, request: &AcquireRequest, call: &TransferRequest| {
                let transfer = share.transfer(call).unwrap();
                assert_eq!(transfer.transfer.sender, None);
                assert_eq!(transfer.transfer.signature, None);
                custody::join_offer(None, key.clone(), joiner, request, transfer).unwrap()
            };

            let (receiver, request, call) = ask();
            let (leader, offer) = answer(&whole, &request, &call);
            let (taken, confirmation) = joining.join(&receiver, &request, &offer, state).unwrap();
            let head = c.position.control_head;
            assert!(custody::accepts(&offer, asked.id, &confirmation, head));
            match (leader, retired) {
                (None, None) => assert_eq!(Some(taken.public()), key.key.public_key()),
                (Some(leader), Some((custodian_point, leader_point))) => {
                    let pair = leader
                        .initial_record(&taken, &key, Holder::Entitlement(asked.id), head)
                        .unwrap();
                    assert_eq!(pair.custodian_point, confirmation.custodian.point);
                    assert_ne!(pair.custodian_point, custodian_point);
                    assert_ne!(pair.leader_point, leader_point);
                }
                _ => panic!("a pair under the threshold suite alone"),
            }

            // The material is not the key that the node holds as
            // established.
            let other = recovered(c.cluster, suite).1;
            let (_, forged) = answer(&other, &request, &call);
            assert_eq!(
                joining
                    .join(&receiver, &request, &forged, state)
                    .unwrap_err(),
                "invalid custody offer"
            );
            // The transfer answers another request of the same principal.
            let (second, later, call) = ask();
            let (_, elsewhere) = answer(&whole, &later, &call);
            assert!(joining.join(&second, &later, &elsewhere, state).is_ok());
            for (receiver, request) in [
                (&receiver, &request),
                (&receiver, &later),
                (&second, &request),
            ] {
                assert_eq!(
                    joining
                        .join(receiver, request, &elsewhere, state)
                        .unwrap_err(),
                    "invalid custody offer"
                );
            }
            // The node reads the key as pending, or as established with
            // another public key than the offer states.
            let mut pending = key.key.clone();
            pending.state = CustodialKeyState::Pending(Pending {});
            let mut restated = key.key.clone();
            restated.state = CustodialKeyState::Established(Established {
                public_key: other.public(),
            });
            for own in [&pending, &restated] {
                let seat = Seat {
                    key: own,
                    ..joining
                };
                assert_eq!(
                    seat.join(&receiver, &request, &offer, state).unwrap_err(),
                    "join offer for a key that this node does not hold as established"
                );
            }
            let foreign = Seat {
                cluster: [12; 32],
                ..joining
            };
            assert_eq!(
                foreign
                    .join(&receiver, &request, &offer, state)
                    .unwrap_err(),
                "join offer for another acquisition"
            );
            // The control state of the node gives its principal no
            // entitlement that covers the key.
            let signers = [c.root.signer(state).unwrap()];
            let narrowed = decided(&c.position, &signers, |d| {
                d.update_entitlement(joiner, spaces(&[12]))
            });
            let revoked = decided(&c.position, &signers, |d| d.delete_entitlement(joiner));
            for refused in [&narrowed, &revoked] {
                assert_eq!(
                    joining
                        .join(&receiver, &request, &offer, &refused.state)
                        .unwrap_err(),
                    "no entitlement for the custody key"
                );
            }
            // A signature with no sender is neither form.
            let mut signed = offer.clone();
            signed.transfer.signature = Some([7; 64]);
            assert_eq!(
                joining
                    .join(&receiver, &request, &signed, state)
                    .unwrap_err(),
                "custody transfer is not signed by a holder of its scope"
            );
        }
    }

    #[test]
    fn a_join_takes_a_signed_transfer_only_from_a_principal_that_may_hold_the_scope() {
        let suite = CustodySuite::Standard;
        let (giving, asking, outside) = (
            MachineKeys::generate().unwrap(),
            MachineKeys::generate().unwrap(),
            MachineKeys::generate().unwrap(),
        );
        let c = entitled(&[(&giving, &[11]), (&asking, &[11]), (&outside, &[12])]);
        let state = &c.position.state;
        let [holder, joiner, stranger] = c.principals[..] else {
            panic!("three principals")
        };
        let asked = entitlement(state, joiner);
        let (key, share, _) = recovered(c.cluster, suite);
        let joining = Seat {
            cluster: c.cluster,
            principal: joiner,
            suite,
            entitlement: asked.id,
            key: &key.key,
        };
        let receiver = Receiver::new().unwrap();
        let request = joining
            .request(&receiver, c.position.control_head, &asking.signer())
            .unwrap();
        let held = entitlement(state, holder).id;
        let own = source(CustodySourceHolder::CustodyEntitlementId(held));
        let call = custody::transfer_request(key.clone(), joiner, &request, own);
        let admission = Admission {
            control_head: c.position.control_head,
            state,
            key: &key,
        };
        let sent = |sender: u32, seed: &MachineKeys| {
            let transfer = transfer(&share, &call, &admission, sender, &seed.signer()).unwrap();
            custody::join_offer(None, key.clone(), joiner, &request, transfer)
                .unwrap()
                .1
        };
        let join = |offer: &JoinOffer, state: &ControlState| {
            joining
                .join(&receiver, &request, offer, state)
                .map(|(share, _)| share.public())
        };
        let unsigned = "custody transfer is not signed by a holder of its scope";

        assert_eq!(join(&sent(holder, &giving), state), Ok(share.public()));
        // A principal whose entitlement covers another scope and the
        // leader, which holds no entitlement, sign a transfer of the right
        // key.
        assert_eq!(join(&sent(stranger, &outside), state), Err(unsigned));
        let leader = ::control::leader(state).id;
        assert_eq!(join(&sent(leader, &c.leader), state), Err(unsigned));
        // The receiver reads a control state in which the sender has lost
        // the scope.
        let signers = [c.root.signer(state).unwrap()];
        let narrowed = decided(&c.position, &signers, |d| {
            d.update_entitlement(holder, spaces(&[12]))
        });
        let revoked = decided(&c.position, &signers, |d| d.delete_entitlement(holder));
        for refused in [&narrowed, &revoked] {
            assert_eq!(join(&sent(holder, &giving), &refused.state), Err(unsigned));
        }
    }

    #[test]
    fn a_holder_gives_its_share_only_for_the_key_as_it_stored_it() {
        let suite = CustodySuite::Standard;
        let (giving, asking) = (
            MachineKeys::generate().unwrap(),
            MachineKeys::generate().unwrap(),
        );
        let c = entitled(&[(&giving, &[11]), (&asking, &[12])]);
        let state = &c.position.state;
        let [holder, joiner] = c.principals[..] else {
            panic!("two principals")
        };
        let asked = entitlement(state, joiner);
        let (key, share, _) = recovered(c.cluster, suite);
        // The leader restates the key of space 11 as a key of space 12,
        // which the entitlement of the principal that asks covers.
        let mut relabelled = key.clone();
        relabelled.key.scope = datamodel::custody::Scope::Space(SpaceNumber(12)).into();
        let seat = Seat {
            cluster: c.cluster,
            principal: joiner,
            suite,
            entitlement: asked.id,
            key: &relabelled.key,
        };
        let receiver = Receiver::new().unwrap();
        let request = seat
            .request(&receiver, c.position.control_head, &asking.signer())
            .unwrap();
        let held = entitlement(state, holder).id;
        let own = source(CustodySourceHolder::CustodyEntitlementId(held));
        let call = custody::transfer_request(relabelled.clone(), joiner, &request, own);
        let give = |stored: &CustodyKeyContext| {
            let admission = Admission {
                control_head: c.position.control_head,
                state,
                key: stored,
            };
            transfer(&share, &call, &admission, holder, &giving.signer())
        };
        assert!(give(&key).is_none());
        assert!(give(&relabelled).is_some());
        let mut elsewhere = key.clone();
        elsewhere.cluster = [12; 32];
        let mut suite_changed = key.clone();
        suite_changed.suite = CustodySuite::Tdh2a;
        let mut rotated = key.clone();
        rotated.key.epoch = PositiveU64(2);
        for restated in [elsewhere, suite_changed, rotated] {
            let call = TransferRequest {
                custody: restated,
                ..call.clone()
            };
            let admission = Admission {
                control_head: c.position.control_head,
                state,
                key: &key,
            };
            assert!(transfer(&share, &call, &admission, holder, &giving.signer()).is_none());
        }
    }

    #[test]
    fn a_contribution_is_by_the_leader_or_by_the_principal_of_its_entitlement() {
        let suite = CustodySuite::Tdh2a;
        let root = RootKeys::of(&Phrase::generate().unwrap());
        let (leader, custodian, other) = (
            MachineKeys::generate().unwrap(),
            MachineKeys::generate().unwrap(),
            MachineKeys::generate().unwrap(),
        );
        let founded = founded(&root.bundle(), leader.principal_key());
        let signers = [root.signer(&founded.state).unwrap()];
        let (mut holder, mut stranger) = (0, 0);
        let current = decided(&founded, &signers, |d| {
            holder = d.create_principal(custodian.principal_key());
            stranger = d.create_principal(other.principal_key());
            d.create_entitlement(holder, spaces(&[3]));
            d.create_entitlement(stranger, spaces(&[4]));
        });
        let state = &current.state;
        let leader_id = ::control::leader(state).id;
        let held = entitlement(state, holder);
        let l = Share::generate(suite).unwrap();
        let c = Share::generate(suite).unwrap();
        let scope = datamodel::custody::Scope::Space(SpaceNumber(3));
        let key = c.context(Some(&l), [4; 32], 1, scope, 1).unwrap();
        let pair = l
            .initial_record(&c, &key, Holder::Entitlement(held.id), current.control_head)
            .unwrap();
        let of_pair = source(CustodySourceHolder::CustodianPairId(pair.id));
        let parts = custody::encrypt(key.clone(), [1; 32], b"opaque").unwrap();
        let recipient = custody::Recipient::new().unwrap();
        let context = ReleaseContext {
            cluster: key.cluster,
            requester: Requester::Node,
            requester_id: 7,
            reference: SecretRef {
                secret_id: 4,
                version: PositiveU32(1),
            },
            expires_at: 100,
            control_head: [4; 32],
            observed_block: 3,
            instance_id: None,
            purpose: ReleasePurpose::RuntimeInput,
        };
        let request = recipient.request(context.clone());
        let sign = |seed: &MachineKeys| {
            let key = seed.signer();
            move |digest: &[u8; 32]| key.sign(digest).as_ref().try_into().unwrap()
        };
        let contribute = |share: &Share, role, author, seed: &MachineKeys| {
            share
                .contribute(role, of_pair, author, &request, &parts, sign(seed))
                .unwrap()
        };
        let by_leader = contribute(&l, ShareRole::Leader, leader_id, &leader);
        let by_holder = contribute(&c, ShareRole::Custodian, holder, &custodian);
        assert_eq!(contributor(state, &key, &by_leader, None), Some(leader_id));
        assert_eq!(
            contributor(state, &key, &by_holder, Some(&pair)),
            Some(holder)
        );
        assert_eq!(contributor(state, &key, &by_holder, None), None);
        let signed = |key: &CustodyKeyContext, c: &ReleaseContribution, digest: &[u8; 32]| {
            signed_contribution(state, key, c, digest, Some(&pair))
        };
        let release = |leader: &ReleaseContribution, custodian: &ReleaseContribution| {
            let release = CustodialRelease {
                parts: parts.clone(),
                leader: Some(leader.clone()),
                custodian: custodian.clone(),
            };
            recipient.decrypt(context.clone(), release, signed)
        };
        assert_eq!(release(&by_leader, &by_holder).unwrap(), b"opaque");
        let forged = contribute(&c, ShareRole::Custodian, stranger, &other);
        assert!(release(&by_leader, &forged).is_none());
        let misnamed = contribute(&c, ShareRole::Custodian, stranger, &custodian);
        assert!(release(&by_leader, &misnamed).is_none());
        let usurped = contribute(&l, ShareRole::Leader, holder, &custodian);
        assert!(release(&usurped, &by_holder).is_none());
        let mut resealed = by_holder.clone();
        resealed.ciphertext[0] ^= 1;
        assert!(release(&by_leader, &resealed).is_none());

        let whole = pair.clone();
        let group = CustodianPair {
            holder: Holder::LeaderAndStandbys.into(),
            ..whole
        };
        // The leader and the standbys hold the keys of the leader scope
        // and no other.
        let mut of_leader = key.clone();
        of_leader.key.scope = Scope::Leader.into();
        let own = contribute(&c, ShareRole::Custodian, leader_id, &leader);
        assert_eq!(
            contributor(state, &of_leader, &own, Some(&group)),
            Some(leader_id)
        );
        assert_eq!(contributor(state, &key, &own, Some(&group)), None);
        let direct = ReleaseContribution {
            source: source(CustodySourceHolder::LeaderAndStandbys(LeaderAndStandbys {})),
            ..own.clone()
        };
        assert_eq!(
            contributor(state, &of_leader, &direct, None),
            Some(leader_id)
        );
        assert_eq!(contributor(state, &key, &direct, None), None);
        let named = ReleaseContribution {
            source: source(CustodySourceHolder::CustodyEntitlementId(held.id)),
            ..own
        };
        assert_eq!(contributor(state, &key, &named, None), Some(holder));
        assert_eq!(contributor(state, &of_leader, &named, None), None);
        // An entitlement answers for the scopes that it covers, and a pair
        // for its own key.
        let mut elsewhere = key.clone();
        elsewhere.key.scope = Scope::Space(SpaceNumber(4)).into();
        assert_eq!(contributor(state, &elsewhere, &named, None), None);
        assert_eq!(
            contributor(state, &elsewhere, &by_holder, Some(&pair)),
            None
        );
        let mut another = key.clone();
        another.key.id += 1;
        assert_eq!(contributor(state, &another, &by_holder, Some(&pair)), None);
    }

    #[test]
    fn a_contribution_answers_only_for_a_key_that_its_author_may_hold() {
        let cluster = [4; 32];
        let root = RootKeys::of(&Phrase::generate().unwrap());
        let (leader, custodian, other) = (
            MachineKeys::generate().unwrap(),
            MachineKeys::generate().unwrap(),
            MachineKeys::generate().unwrap(),
        );
        let founded = founded(&root.bundle(), leader.principal_key());
        let signers = [root.signer(&founded.state).unwrap()];
        let (mut holder, mut stranger) = (0, 0);
        let current = decided(&founded, &signers, |d| {
            holder = d.create_principal(custodian.principal_key());
            stranger = d.create_principal(other.principal_key());
            d.create_entitlement(holder, spaces(&[3]));
            d.create_entitlement(stranger, spaces(&[4]));
        });
        let narrowed = decided(&current, &signers, |d| {
            d.update_entitlement(holder, spaces(&[5]))
        });
        let state = &current.state;
        let leader_id = ::control::leader(state).id;
        let held = entitlement(state, holder);
        let space = Scope::Space(SpaceNumber(3));
        let recipient = custody::Recipient::new().unwrap();
        let context = ReleaseContext {
            cluster,
            requester: Requester::UserSigningKey,
            requester_id: 7,
            reference: SecretRef {
                secret_id: 4,
                version: PositiveU32(1),
            },
            expires_at: 100,
            control_head: [4; 32],
            observed_block: 3,
            instance_id: None,
            purpose: ReleasePurpose::SessionReveal,
        };
        let request = recipient.request(context.clone());
        let sign = |seed: &MachineKeys| {
            let key = seed.signer();
            move |digest: &[u8; 32]| key.sign(digest).as_ref().try_into().unwrap()
        };
        let group = source(CustodySourceHolder::LeaderAndStandbys(LeaderAndStandbys {}));
        let own = source(CustodySourceHolder::CustodyEntitlementId(held.id));

        // Standard: the answer of a contribution is the value.
        let private = Share::generate(CustodySuite::Standard).unwrap();
        let of_space = private.context(None, cluster, 1, space, 1).unwrap();
        let of_leader = private.context(None, cluster, 2, Scope::Leader, 1).unwrap();
        let reveal =
            |key: &CustodyKeyContext, by, author, seed: &MachineKeys, state: &ControlState| {
                let parts = custody::encrypt(key.clone(), [1; 32], b"forged").unwrap();
                let custodian = private
                    .contribute(
                        ShareRole::Custodian,
                        by,
                        author,
                        &request,
                        &parts,
                        sign(seed),
                    )
                    .unwrap();
                let release = CustodialRelease {
                    parts,
                    leader: None,
                    custodian,
                };
                recipient.decrypt(context.clone(), release, |key, c, digest| {
                    signed_contribution(state, key, c, digest, None)
                })
            };
        // The leader answers for a key of a space as the leader and the
        // standbys, or under the entitlement of another principal.
        assert!(reveal(&of_space, group, leader_id, &leader, state).is_none());
        assert!(reveal(&of_space, own, leader_id, &leader, state).is_none());
        assert!(reveal(&of_leader, group, leader_id, &leader, state).is_some());
        assert!(reveal(&of_leader, own, holder, &custodian, state).is_none());
        // The principal of the entitlement answers while it covers the scope.
        assert!(reveal(&of_space, own, holder, &custodian, state).is_some());
        assert!(reveal(&of_space, own, holder, &custodian, &narrowed.state).is_none());
        let theirs = source(CustodySourceHolder::CustodyEntitlementId(
            entitlement(state, stranger).id,
        ));
        assert!(reveal(&of_space, theirs, stranger, &other, state).is_none());

        // TDH2a: the leader makes the parts and names the pair of the
        // leader scope, which it holds whole.
        let suite = CustodySuite::Tdh2a;
        let (l, c) = (
            Share::generate(suite).unwrap(),
            Share::generate(suite).unwrap(),
        );
        let of_space = c.context(Some(&l), cluster, 1, space, 1).unwrap();
        let of_leader = c.context(Some(&l), cluster, 2, Scope::Leader, 1).unwrap();
        let pair = |id, key: &CustodyKeyContext, holder| CustodianPair {
            id,
            ..l.initial_record(&c, key, holder, current.control_head)
                .unwrap()
        };
        let whole = pair(9, &of_leader, Holder::LeaderAndStandbys);
        let shared = pair(8, &of_space, Holder::Entitlement(held.id));
        let contributions =
            |key: &CustodyKeyContext, by: &CustodianPair, author, seed: &MachineKeys| {
                let parts = custody::encrypt(key.clone(), [1; 32], b"forged").unwrap();
                let by = source(CustodySourceHolder::CustodianPairId(by.id));
                let leader_share = l
                    .contribute(
                        ShareRole::Leader,
                        by,
                        leader_id,
                        &request,
                        &parts,
                        sign(&leader),
                    )
                    .unwrap();
                let custodian = c
                    .contribute(
                        ShareRole::Custodian,
                        by,
                        author,
                        &request,
                        &parts,
                        sign(seed),
                    )
                    .unwrap();
                CustodialRelease {
                    parts,
                    leader: Some(leader_share),
                    custodian,
                }
            };
        let paired = |release: CustodialRelease, read: &CustodianPair| {
            recipient.decrypt(context.clone(), release, |key, c, digest| {
                signed_contribution(state, key, c, digest, Some(read))
            })
        };
        let forged = contributions(&of_space, &whole, leader_id, &leader);
        assert!(paired(forged.clone(), &whole).is_none());
        let honest = contributions(&of_leader, &whole, leader_id, &leader);
        assert!(paired(honest.clone(), &whole).is_some());
        let served = contributions(&of_space, &shared, holder, &custodian);
        assert!(paired(served.clone(), &shared).is_some());

        // A requester that reads no pair holds the author to the scope.
        let unpaired = |release: &CustodialRelease, state: &ControlState| {
            recipient.decrypt(context.clone(), release.clone(), |key, c, digest| {
                signed_for_scope(state, key, c, digest)
            })
        };
        assert!(unpaired(&forged, state).is_none());
        assert!(unpaired(&honest, state).is_some());
        assert!(unpaired(&served, state).is_some());
        assert!(unpaired(&served, &narrowed.state).is_none());
        let entitled_elsewhere = contributions(&of_space, &shared, stranger, &other);
        assert!(unpaired(&entitled_elsewhere, state).is_none());
        // Where the source is no pair, the check is the one with a pair.
        let private = Share::generate(CustodySuite::Standard).unwrap();
        let of_space = private.context(None, cluster, 1, space, 1).unwrap();
        let parts = custody::encrypt(of_space, [1; 32], b"forged").unwrap();
        let direct = |by, author, seed: &MachineKeys| CustodialRelease {
            parts: parts.clone(),
            leader: None,
            custodian: private
                .contribute(
                    ShareRole::Custodian,
                    by,
                    author,
                    &request,
                    &parts,
                    sign(seed),
                )
                .unwrap(),
        };
        assert!(unpaired(&direct(group, leader_id, &leader), state).is_none());
        assert!(unpaired(&direct(own, holder, &custodian), state).is_some());
    }
}

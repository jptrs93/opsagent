//! The driver of the key reconciler. The engine derives the work from the
//! control state, the reported holdings and the recovery copies. The leader
//! makes the copies of what its own principal holds and asks a connected
//! holder for the copy of a share. A principal acquires in its own loop,
//! and what needs an operator stays in the status.
use super::*;
use crate::ExchangeId;
use datamodel::{block::AuthorKind, operation_id::cluster, operations::Mutation, wire};
use std::collections::VecDeque;

/// The receipt or the refusal of the write that a member sent on a reverse
/// exchange.
#[derive(Debug)]
pub(crate) struct Answer {
    pub(crate) member: ConnectionId,
    pub(crate) exchange: ExchangeId,
    pub(crate) result: std::result::Result<NodeReceipt, wire::OperationError>,
}

/// One outstanding request per key. A refusal or timeout lets the next
/// eligible holder take a turn at the deadline.
#[derive(Debug)]
struct Asked {
    node: u64,
    member: ConnectionId,
    deadline: i64,
    /// The leader share as the leader sealed it for this request. The
    /// engine compares the write of the holder with it.
    leader_share: Option<SealedCopy>,
}

#[derive(Debug)]
struct Arrived {
    node: u64,
    key: u64,
    exchange: ExchangeId,
    write: ProposedWrite,
}

/// What the leader does about one item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    /// The copy of a key that its own principal holds.
    Rewrap {
        principal: u32,
        key: u64,
    },
    RewrapGuard {
        guard_key: u64,
    },
    /// The copy of a key that another principal holds, asked of its node.
    Ask {
        principal: u32,
        node: u64,
        member: ConnectionId,
        key: u64,
    },
}

#[derive(Default, Debug)]
pub(crate) struct Reconciler {
    /// The copies of the last list that no turn has looked at yet.
    work: VecDeque<KeyWork>,
    /// The copies of the last list that another principal makes. A turn
    /// looks at them again when a member comes or leaves or has a place
    /// again, and after the deadline of a request.
    parked: Vec<KeyWork>,
    sources: BTreeMap<u64, Vec<u32>>,
    /// Keep the rotation across inventory refreshes while a copy is missing.
    last: BTreeMap<u64, u32>,
    /// A single outstanding request per custodial key.
    asked: BTreeMap<u64, Asked>,
    arrived: VecDeque<Arrived>,
}

impl Reconciler {
    pub(crate) fn resume(&mut self, engine: &Engine) -> Result<()> {
        let plan = engine.reconciliation()?;
        self.sources = plan.sources;
        self.last.retain(|key, _| self.sources.contains_key(key));
        self.asked.retain(|key, asked| {
            self.sources.get(key).is_some_and(|ids| {
                ids.iter()
                    .any(|&id| engine.participant_route(id) == asked.node)
            })
        });
        self.list(plan.work);
        Ok(())
    }

    pub(crate) fn published(
        &mut self,
        engine: &Engine,
        changes: &crate::EntityChanges,
    ) -> Result<()> {
        use engine::series::*;
        let read = [
            CONTROL_WRITE,
            NODE,
            PRINCIPAL_INVENTORY,
            SPACE,
            CUSTODIAL_KEY,
            CUSTODIAN_PAIR,
            CUSTODIAL_KEY_RECOVERY,
            GUARD_KEY,
            GUARD_KEY_RECOVERY,
        ];
        if read.iter().any(|series| changes.contains_key(series)) {
            self.resume(engine)?;
        }
        Ok(())
    }

    /// A member came or left, or has a place for a request again.
    pub(crate) fn wake(&mut self) {
        self.work.extend(self.parked.drain(..));
    }

    pub(crate) fn ready(&mut self, now: i64) -> bool {
        let open = self.asked.len();
        self.asked.retain(|_, asked| asked.deadline > now);
        if self.asked.len() != open {
            self.work.extend(self.parked.drain(..));
        }
        !self.work.is_empty() || !self.arrived.is_empty()
    }

    pub(crate) fn deadline(&self) -> Option<i64> {
        self.asked.values().map(|asked| asked.deadline).min()
    }

    pub(crate) fn rewrapped(
        &mut self,
        node: u64,
        key: u64,
        exchange: ExchangeId,
        write: ProposedWrite,
    ) {
        self.arrived.push_back(Arrived {
            node,
            key,
            exchange,
            write,
        });
    }

    /// One item per turn. A failed source sits out the rest of this list.
    pub(crate) fn run(
        &mut self,
        engine: &mut Engine,
        context: &Context<'_, impl Host>,
        members: &BTreeMap<u64, ConnectionId>,
        requests: &mut Requests,
        asks: &mut VecDeque<Ask>,
        answers: &mut VecDeque<Answer>,
    ) -> Result<()> {
        if let Some(arrived) = self.arrived.pop_front() {
            return self.accept(engine, context, members, arrived, answers);
        }
        let leader = control::leader(&verified(engine).state).id;
        let bound = |principal| Some(engine.participant_route(principal));
        let Some(step) = self.step(leader, bound, members, requests) else {
            return Ok(());
        };
        let Ok(vault) = node_keys(context.host, context.tenant) else {
            // A leader with locked keys seals no copy and no leader share.
            self.work.clear();
            self.parked.clear();
            return Ok(());
        };
        match self.carry_out(engine, context, &vault, step, requests, asks) {
            Err(error) if crate::dispatch::refusal(&error) => {
                // A stale local report or a missing leader share should not
                // prevent a different pair from supplying the same copy.
                if let Step::Ask { key, principal, .. } | Step::Rewrap { key, principal } = step {
                    self.failed(key, principal);
                }
                log::warn!(target: "opendeploy",
                    "Refused key work of the leader: tenant {}, {step:?}: {error}",
                    hex::encode(context.tenant)
                );
                Ok(())
            }
            result => result,
        }
    }

    fn failed(&mut self, key: u64, principal: u32) {
        let holders = self.sources.get_mut(&key).unwrap();
        holders.retain(|&id| id != principal);
        let material = KeyWorkMaterial::CustodialKeyId(key);
        self.parked.retain(|item| item.material != material);
        if let Some(&first) = holders.first() {
            self.work.push_back(KeyWork {
                kind: KeyWorkKind::RewrapCustody,
                principal_id: Some(first),
                material,
            });
        }
    }

    /// Only a copy is work of the leader as the reconciler.
    fn list(&mut self, work: Vec<KeyWork>) {
        self.parked.clear();
        self.work = work
            .into_iter()
            .filter(|item| {
                matches!(
                    item.kind,
                    KeyWorkKind::RewrapCustody | KeyWorkKind::RewrapGuard
                )
            })
            .collect();
    }

    /// The next item that the leader can act on now. A request ends with
    /// the connection it was sent on. A holder is passed over while it is
    /// not connected, was asked for this copy or has no place for a request.
    fn step(
        &mut self,
        leader: u32,
        bound: impl Fn(u32) -> Option<u64>,
        members: &BTreeMap<u64, ConnectionId>,
        requests: &Requests,
    ) -> Option<Step> {
        self.asked
            .retain(|_, asked| members.get(&asked.node) == Some(&asked.member));
        while let Some(item) = self.work.pop_front() {
            let step = match (item.kind, &item.material) {
                (KeyWorkKind::RewrapGuard, &KeyWorkMaterial::GuardKeyId(guard_key)) => {
                    Some(Step::RewrapGuard { guard_key })
                }
                (KeyWorkKind::RewrapCustody, &KeyWorkMaterial::CustodialKeyId(key)) => {
                    if self.asked.contains_key(&key) {
                        self.parked.push(item);
                        continue;
                    }
                    let holders = &self.sources[&key];
                    let start = self
                        .last
                        .get(&key)
                        .map_or(0, |last| holders.partition_point(|id| id <= last));
                    let mut selected = None;
                    for &principal in holders[start..].iter().chain(&holders[..start]) {
                        if principal == leader {
                            selected = Some(Step::Rewrap { principal, key });
                        } else if let Some(node) = bound(principal)
                            && let Some(&member) = members.get(&node)
                            && requests.place(member)
                        {
                            selected = Some(Step::Ask {
                                principal,
                                node,
                                member,
                                key,
                            });
                        } else {
                            continue;
                        }
                        self.last.insert(key, principal);
                        break;
                    }
                    if !matches!(selected, Some(Step::Rewrap { .. })) {
                        self.parked.push(item);
                    }
                    selected
                }
                _ => None,
            };
            if step.is_some() {
                return step;
            }
        }
        None
    }

    fn carry_out(
        &mut self,
        engine: &mut Engine,
        context: &Context<'_, impl Host>,
        vault: &NodeKeys,
        step: Step,
        requests: &mut Requests,
        asks: &mut VecDeque<Ask>,
    ) -> Result<()> {
        let (tenant, now) = (context.tenant, context.now);
        match step {
            Step::RewrapGuard { guard_key } => {
                let version = engine
                    .latest::<GuardKey>(guard_key)?
                    .and_then(|v| v.value)
                    .ok_or(Error::Unavailable)?
                    .version;
                let recipient = control::guard_recipient(&verified(engine).state);
                let copy = vault
                    .guard_copy(&tenant, version, recipient)
                    .ok_or(Error::Unavailable)?;
                engine.rewrap_guard_key(now, guard_key, copy)
            }
            Step::Rewrap { principal, key } => {
                let (custody, pair) = sealed(engine, vault, tenant, principal, key)?;
                let leader_share = pair.as_ref().map(|(_, share)| share.clone());
                let recipient = control::custody_recipient(&verified(engine).state);
                let pair = pair.as_ref().map(|(pair, share)| (pair, share.clone()));
                let copy = vault
                    .recovery(recipient, &custody, pair)
                    .ok_or(Error::Unavailable)?;
                let node = engine.leader();
                let mut write = ProposedWrite {
                    signing_context_hint: None,
                    header: ProposalHeader {
                        author_kind: AuthorKind::ControlPrincipal,
                        author: u64::from(principal),
                        session: None,
                        author_time: now,
                        operation_id: cluster::REWRAP_CUSTODY,
                        nonce: ProposedWrite::fresh_nonce(),
                    },
                    mutations: vec![Mutation::Create(copy.into()).into()],
                    signature: None,
                };
                crate::NodeSigner::local(tenant, vault)
                    .sign(&mut write, None)
                    .ok_or(Error::Unavailable)?;
                engine.rewrap_custody(now, node, write, leader_share.as_ref())?;
                Ok(())
            }
            Step::Ask {
                principal,
                node,
                member,
                key,
            } => {
                let (custody, pair) = sealed(engine, vault, tenant, principal, key)?;
                let leader_share = pair.as_ref().map(|(_, share)| share.clone());
                let recipient = control::custody_recipient(&verified(engine).state);
                let request = RewrapRequest {
                    custody,
                    recipient: recipient.into(),
                    pair: pair.map(|(pair, wrapped_leader_share)| RewrapPair {
                        pair_id: pair.id,
                        wrapped_leader_share,
                    }),
                };
                let deadline = now + TIMEOUT;
                self.asked.insert(
                    key,
                    Asked {
                        node,
                        member,
                        deadline,
                        leader_share,
                    },
                );
                let purpose = Purpose::Copy(key);
                requests.open(member, purpose, now);
                asks.push_back(Ask {
                    member,
                    node,
                    purpose,
                    query: NodeQuery::Rewrap(Box::new(request)),
                });
                Ok(())
            }
        }
    }

    /// The write of a holder. Its exchange is open until it has an answer.
    fn accept(
        &mut self,
        engine: &mut Engine,
        context: &Context<'_, impl Host>,
        members: &BTreeMap<u64, ConnectionId>,
        arrived: Arrived,
        answers: &mut VecDeque<Answer>,
    ) -> Result<()> {
        let Arrived {
            node,
            key,
            exchange,
            write,
        } = arrived;
        let Some(&member) = members.get(&node) else {
            return Ok(());
        };
        let asked = self
            .asked
            .get(&key)
            .filter(|asked| asked.node == node && asked.member == member);
        let written = match asked {
            Some(asked) => {
                engine.rewrap_custody(context.now, node, write, asked.leader_share.as_ref())
            }
            // The request ended at its deadline. The leader share of the
            // next one is sealed again.
            None => Err(Error::Stale),
        };
        let result = match written {
            Ok(id) => {
                self.asked.remove(&key);
                Ok(NodeReceipt {
                    entity_ids: vec![id],
                })
            }
            Err(error) if crate::dispatch::refusal(&error) || matches!(error, Error::Malformed) => {
                log::warn!(target: "opendeploy",
                    "Refused recovery copy of node {node}: tenant {}, key {key}: {error}",
                    hex::encode(context.tenant)
                );
                Err(rejection(&error))
            }
            Err(error) => return Err(error),
        };
        answers.push_back(Answer {
            member,
            exchange,
            result,
        });
        Ok(())
    }
}

/// A key, with the pair that a principal holds of it and the leader share
/// of that pair sealed to the custody recipient. A key has a pair under
/// TDH2a alone.
fn sealed(
    engine: &Engine,
    vault: &NodeKeys,
    tenant: TenantId,
    principal: u32,
    key: u64,
) -> Result<(CustodyKeyContext, Option<(CustodianPair, SealedCopy)>)> {
    let state = &verified(engine).state;
    let custody = super::key(engine, tenant, key, vault)?;
    let holder = match custody.key.scope() {
        Scope::Leader => Held::LeaderAndStandbys,
        _ => {
            let entitlement = control::entitlement(state, principal).ok_or(Error::Unavailable)?;
            Held::Entitlement(entitlement.value.id)
        }
    };
    let pair = match engine.custody_pair(key, holder)? {
        Some(pair) => {
            let share = vault
                .leader_copy(control::custody_recipient(state), &custody, &pair)
                .ok_or(Error::Unavailable)?;
            Some((pair, share))
        }
        None => None,
    };
    Ok((custody, pair))
}

/// The refusal as the author of the write reads it. The engine stops at
/// the first law and does not state the mutation.
fn rejection(error: &Error) -> wire::OperationError {
    use wire::OperationErrorRejection as R;
    let rejection = match error {
        Error::Law(law) => R::LawViolations(wire::LawViolations {
            mutations: vec![wire::MutationViolations {
                violations: vec![wire::Violation {
                    law: law.identity.clone(),
                    paths: vec![],
                }],
            }],
            truncated: true,
        }),
        Error::Stale | Error::Version { .. } => R::Stale(wire::Stale { mutations: vec![] }),
        Error::Malformed => R::Malformed(wire::Malformed {
            reason: wire::MalformedReason::Body,
            at: vec![],
        }),
        Error::Form(reason) => R::Malformed(wire::Malformed {
            reason: *reason,
            at: vec![],
        }),
        Error::Rule(rule) => R::RuleRejection(wire::RuleRejection {
            operation_id: cluster::REWRAP_CUSTODY,
            rule: *rule,
            mutations: vec![],
            entities: vec![],
        }),
        Error::Denied | Error::Access(_) => {
            R::AccessRejection(wire::AccessRejection { items: vec![] })
        }
        _ => R::LawViolations(wire::LawViolations {
            mutations: vec![],
            truncated: true,
        }),
    };
    wire::OperationError { rejection }
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyWorkKind::*;
    use KeyWorkMaterial::*;

    const LEADER: u32 = 1;
    const HOLDER: u32 = 2;
    const NODE: u64 = 12;

    fn item(kind: KeyWorkKind, principal: u32, material: KeyWorkMaterial) -> KeyWork {
        KeyWork {
            kind,
            principal_id: Some(principal),
            material,
        }
    }

    fn bound(principal: u32) -> Option<u64> {
        (principal == HOLDER).then_some(NODE)
    }

    fn connection(id: u64) -> ConnectionId {
        ConnectionId { application: 0, id }
    }

    fn asked(node: u64, member: ConnectionId, now: i64) -> Asked {
        Asked {
            node,
            member,
            deadline: now + TIMEOUT,
            leader_share: None,
        }
    }

    fn step(keys: &mut Reconciler, members: &BTreeMap<u64, ConnectionId>) -> Option<Step> {
        keys.step(LEADER, bound, members, &Requests::default())
    }

    #[test]
    fn the_work_of_another_principal_waits_for_its_holder() {
        let listed = || {
            vec![
                item(Acquire, HOLDER, CustodialKeyId(7)),
                item(ProvisionStandby, 3, GuardKeyId(1)),
                item(RewrapCustody, HOLDER, CustodialKeyId(8)),
                KeyWork {
                    kind: NeedsOperator,
                    principal_id: None,
                    material: CustodialKeyId(9),
                },
            ]
        };
        let mut keys = Reconciler::default();
        let mut members = BTreeMap::new();
        keys.sources.insert(8, vec![HOLDER]);
        keys.list(listed());
        assert!(keys.ready(0));
        assert_eq!(step(&mut keys, &members), None);
        assert!(!keys.ready(0));
        assert_eq!(keys.deadline(), None);

        // The holder connects, and the copy is asked of it once.
        let member = connection(1);
        members.insert(NODE, member);
        keys.wake();
        assert!(keys.ready(0));
        let ask = Step::Ask {
            principal: HOLDER,
            node: NODE,
            member,
            key: 8,
        };
        assert_eq!(step(&mut keys, &members), Some(ask));
        keys.asked.insert(8, asked(NODE, member, 0));
        assert_eq!(step(&mut keys, &members), None);
        assert!(!keys.ready(0));
        members.insert(NODE + 1, connection(2));
        keys.wake();
        assert!(keys.ready(0));
        assert_eq!(step(&mut keys, &members), None);
        assert!(!keys.ready(0));

        // The copies of the leader wait for no member, and a member that
        // connects while no copy waits for a holder starts no turn.
        let own = vec![
            item(Acquire, HOLDER, CustodialKeyId(7)),
            item(RewrapCustody, LEADER, CustodialKeyId(3)),
            item(RewrapGuard, LEADER, GuardKeyId(1)),
        ];
        keys.sources.insert(3, vec![LEADER]);
        keys.list(own);
        let rewrap = Step::Rewrap {
            principal: LEADER,
            key: 3,
        };
        assert_eq!(step(&mut keys, &BTreeMap::new()), Some(rewrap));
        let guard = Step::RewrapGuard { guard_key: 1 };
        assert_eq!(step(&mut keys, &BTreeMap::new()), Some(guard));
        assert_eq!(step(&mut keys, &BTreeMap::new()), None);
        keys.wake();
        assert!(!keys.ready(0));
    }

    #[test]
    fn an_unanswered_rewrap_is_asked_again_after_its_deadline() {
        let listed = || vec![item(RewrapCustody, HOLDER, CustodialKeyId(8))];
        let member = connection(1);
        let members = BTreeMap::from([(NODE, member)]);
        let ask = Step::Ask {
            principal: HOLDER,
            node: NODE,
            member,
            key: 8,
        };
        let mut keys = Reconciler::default();
        keys.sources.insert(8, vec![HOLDER]);
        keys.list(listed());
        assert_eq!(step(&mut keys, &members), Some(ask));
        keys.asked.insert(8, asked(NODE, member, 1_000));
        assert_eq!(keys.deadline(), Some(1_000 + TIMEOUT));

        // A report of any node lists the copy again while the request is open.
        keys.list(listed());
        assert!(keys.ready(2_000));
        assert_eq!(step(&mut keys, &members), None);
        assert!(!keys.ready(1_000 + TIMEOUT - 1));
        assert_eq!(keys.deadline(), Some(1_000 + TIMEOUT));

        assert!(keys.ready(1_000 + TIMEOUT));
        assert_eq!(keys.deadline(), None);
        assert_eq!(step(&mut keys, &members), Some(ask));
        keys.asked.insert(8, asked(NODE, member, 1_000 + TIMEOUT));

        // The holder connects again: its request went with the connection.
        let again = connection(2);
        let members = BTreeMap::from([(NODE, again)]);
        keys.wake();
        assert!(keys.ready(1_000 + TIMEOUT));
        let ask = Step::Ask {
            principal: HOLDER,
            node: NODE,
            member: again,
            key: 8,
        };
        assert_eq!(step(&mut keys, &members), Some(ask));
    }

    #[test]
    fn a_copy_uses_one_available_holder_and_rotates_after_timeout() {
        let mut keys = Reconciler::default();
        let other = HOLDER + 1;
        let bound = |id| Some(NODE + u64::from(id - HOLDER));
        let mut members = BTreeMap::from([(NODE + 1, connection(2))]);
        let listed = || vec![item(RewrapCustody, HOLDER, CustodialKeyId(8))];
        keys.sources.insert(8, vec![HOLDER, other]);
        keys.list(listed());
        let next = |keys: &mut Reconciler, members: &BTreeMap<u64, ConnectionId>| {
            keys.step(LEADER, bound, members, &Requests::default())
        };
        assert!(
            matches!(next(&mut keys, &members), Some(Step::Ask { principal, .. }) if principal == other)
        );
        keys.asked.insert(8, asked(NODE + 1, connection(2), 0));
        members.insert(NODE, connection(1));
        keys.list(listed());
        assert_eq!(next(&mut keys, &members), None);
        assert!(keys.ready(TIMEOUT));
        assert!(matches!(
            next(&mut keys, &members),
            Some(Step::Ask {
                principal: HOLDER,
                ..
            })
        ));
        keys.asked.insert(8, asked(NODE, connection(1), TIMEOUT));
        assert!(keys.ready(2 * TIMEOUT));
        assert!(
            matches!(next(&mut keys, &members), Some(Step::Ask { principal, .. }) if principal == other)
        );
        keys.failed(8, other);
        assert!(matches!(
            next(&mut keys, &members),
            Some(Step::Ask {
                principal: HOLDER,
                ..
            })
        ));
        keys.failed(8, HOLDER);
        assert!(!keys.ready(3 * TIMEOUT));
    }

    #[test]
    fn a_missing_local_share_leaves_the_remote_holder_available() {
        let mut keys = Reconciler::default();
        let members = BTreeMap::from([(NODE, connection(1))]);
        keys.sources.insert(8, vec![LEADER, HOLDER]);
        keys.list(vec![item(RewrapCustody, LEADER, CustodialKeyId(8))]);
        assert!(matches!(
            step(&mut keys, &members),
            Some(Step::Rewrap { .. })
        ));
        keys.failed(8, LEADER);
        assert!(matches!(
            step(&mut keys, &members),
            Some(Step::Ask {
                principal: HOLDER,
                ..
            })
        ));
    }

    #[test]
    fn a_member_has_a_fixed_number_of_requests_to_answer() {
        const OTHER: u32 = 3;
        let count = super::requests::PLACES as u64;
        let bound = |principal| match principal {
            HOLDER => Some(NODE),
            OTHER => Some(NODE + 1),
            _ => None,
        };
        let (first, second) = (connection(1), connection(2));
        let members = BTreeMap::from([(NODE, first), (NODE + 1, second)]);
        let mut keys = Reconciler::default();
        keys.sources = (1..=count + 3).map(|key| (key, vec![HOLDER])).collect();
        keys.sources.insert(count + 4, vec![HOLDER, OTHER]);
        let mut listed: Vec<_> = (1..=count + 3)
            .map(|key| item(RewrapCustody, HOLDER, CustodialKeyId(key)))
            .collect();
        listed.push(item(RewrapCustody, HOLDER, CustodialKeyId(count + 4)));
        keys.list(listed.clone());
        let mut requests = Requests::default();
        let next = |keys: &mut Reconciler, requests: &mut Requests, now| {
            let step = keys.step(LEADER, bound, &members, requests)?;
            let Step::Ask { node, key, .. } = step else {
                panic!("expected a request")
            };
            keys.asked.insert(key, asked(node, members[&node], now));
            requests.open(members[&node], Purpose::Copy(key), now);
            Some((node, key))
        };
        for key in 1..=count {
            assert_eq!(next(&mut keys, &mut requests, 0), Some((NODE, key)));
        }
        // The preferred holder is full. The other holder has a place.
        assert_eq!(
            next(&mut keys, &mut requests, 0),
            Some((NODE + 1, count + 4))
        );
        assert_eq!(next(&mut keys, &mut requests, 0), None);
        assert!(!keys.ready(0));

        // An answer with no copy makes room for the next key. The same key
        // waits for its deadline, also after a new list.
        requests.close(first, Purpose::Copy(2));
        keys.wake();
        assert!(keys.ready(1));
        assert_eq!(next(&mut keys, &mut requests, 1), Some((NODE, count + 1)));
        assert_eq!(next(&mut keys, &mut requests, 1), None);
        requests.close(first, Purpose::Copy(1));
        keys.wake();
        keys.list(listed.clone());
        assert_eq!(next(&mut keys, &mut requests, 1), Some((NODE, count + 2)));
        assert_eq!(next(&mut keys, &mut requests, 1), None);

        // A copy that was made ends its request.
        keys.asked.remove(&3);
        requests.close(first, Purpose::Copy(3));
        listed.remove(2);
        keys.list(listed);
        assert_eq!(next(&mut keys, &mut requests, 1), Some((NODE, count + 3)));
        assert_eq!(next(&mut keys, &mut requests, 1), None);
        assert!(requests.expire(TIMEOUT));
        assert!(keys.ready(TIMEOUT));
        assert_eq!(next(&mut keys, &mut requests, TIMEOUT), Some((NODE, 1)));
        assert_eq!(next(&mut keys, &mut requests, TIMEOUT), Some((NODE, 2)));
    }
}

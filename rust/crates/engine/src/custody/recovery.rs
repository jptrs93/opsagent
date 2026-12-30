//! A recovery copy seals one key to one version of a wrapping recipient.
//! A holder seals a copy for the current recipient, and the root removes
//! the copies of an earlier reference once those exist.
use super::*;
use crate::{Change, EntityView, Operation, delta::Delta};
use datamodel::{
    laws::Law, protocols::RecoveryCopyList,
    views::unredacted::CustodialKeyRecoveryMaterialView as Points,
};

const COPIES: [u32; 2] = [CUSTODIAL_KEY_RECOVERY, GUARD_KEY_RECOVERY];

#[derive(Clone)]
struct RecoveryCopy {
    id: u64,
    material: u64,
    recipient: WrappingKeyRef,
}

fn check_copies(
    live: Vec<RecoveryCopy>,
    created: &[RecoveryCopy],
    delta: &Delta,
    series: u32,
    current: &WrappingKeyRef,
    unique: &'static Law,
    retained: &'static Law,
) -> Result<()> {
    let (deleted, mut live): (Vec<_>, Vec<_>) = live.into_iter().partition(|copy| {
        delta
            .last
            .get(&(series, copy.id))
            .is_some_and(|&at| delta.items[at].value.is_none())
    });
    for copy in created {
        let same = |other: &RecoveryCopy| {
            other.material == copy.material && other.recipient == copy.recipient
        };
        hold(!live.iter().any(same), unique)?;
        live.push(copy.clone());
    }
    for copy in &deleted {
        let covers =
            |other: &RecoveryCopy| other.material == copy.material && other.recipient == *current;
        hold(
            copy.recipient != *current && live.iter().any(covers),
            retained,
        )?;
    }
    Ok(())
}

impl Engine {
    /// The node signs the write as a member signs any write, before the
    /// leader names the ID of the copy, which is returned for the receipt
    /// of the node. `leader_share` is the
    /// leader share that the leader sealed for this request under TDH2a.
    /// The request is in no block, so only the leader that made it can hold
    /// the copy to it.
    pub fn rewrap_custody(
        &mut self,
        now: i64,
        node: u64,
        write: ProposedWrite,
        leader_share: Option<&SealedCopy>,
    ) -> Result<u64> {
        self.write(now, |w| {
            require(w.member_principal(node).map(u64::from) == Some(write.header.author))?;
            w.check_rewrap(&write)?;
            let payload = write.mutations[0].body.payload.as_deref();
            let copy = CustodialKeyRecovery::decode(payload.ok_or(Error::Malformed)?)?;
            let stated = match &copy.redacted.material {
                private::CustodialKeyRecoveryMaterial::Threshold(shares) => {
                    Some(&shares.wrapped_leader_share)
                }
                private::CustodialKeyRecoveryMaterial::Standard(_) => None,
            };
            require(stated == leader_share)?;
            let id = w.next_id(CUSTODIAL_KEY_RECOVERY);
            w.record_copies(Operation::try_from(write)?)?;
            Ok(id)
        })
    }

    pub fn rewrap_guard_key(
        &mut self,
        now: i64,
        guard_key_id: u64,
        copy: SealedCopy,
    ) -> Result<()> {
        self.write(now, |w| {
            let copy = LogicalGuardKeyRecovery {
                id: 0,
                guard_key_id,
                recipient: ::control::guard_recipient(&w.verified().state).into(),
                wrap: copy,
            };
            let change = Mutation::Create(GuardKeyRecovery::from(copy).into());
            w.record_copies(Operation {
                signing_context_hint: None,
                header: w.leader_header(system::REWRAP_GUARD_KEY),
                changes: vec![change.into()],
                signature: None,
            })
        })
    }

    pub fn recovery_copies(
        &self,
        recipient: &WrappingKeyRef,
        keys: &[u64],
        guard_keys: &[u64],
    ) -> Result<RecoveryCopyList> {
        let mut list = RecoveryCopyList {
            keys: self.records()?,
            guard_keys: self.records()?,
        };
        list.keys.retain(|copy| {
            copy.unredacted.recipient == *recipient && keys.contains(&copy.unredacted.key_id)
        });
        list.guard_keys.retain(|copy| {
            copy.unredacted.recipient == *recipient
                && guard_keys.contains(&copy.unredacted.guard_key_id)
        });
        Ok(list)
    }

    pub fn rewrap_recovery(&mut self, now: i64, write: ProposedWrite) -> Result<()> {
        self.write(now, |w| {
            let op = Operation::try_from(write.clone())?;
            require(
                op.header.operation_id == client::REWRAP_RECOVERY
                    && op
                        .changes
                        .iter()
                        .all(|change| matches!(change, Change::Create(copy) if copy.id() == 0)),
            )?;
            w.verify_root_proposal(&op, write)?;
            w.record_copies(op)
        })
    }

    pub fn retire_recovery_copies(&mut self, now: i64, write: ProposedWrite) -> Result<()> {
        self.write(now, |w| {
            let op = Operation::try_from(write.clone())?;
            require(op.header.operation_id == client::RETIRE_RECOVERY_COPIES)?;
            w.verify_root_proposal(&op, write)?;
            w.record_copies(op)
        })
    }
}

impl WriteContext<'_> {
    fn record_copies(&mut self, mut op: Operation) -> Result<()> {
        let mut next = COPIES.map(|series| self.next_id(series));
        for change in &mut op.changes {
            if let Change::Create(copy) = change
                && let Some(at) = COPIES.iter().position(|&series| series == copy.series())
            {
                copy.assign(next[at])?;
                next[at] += 1;
            }
        }
        let delta = self.prepare_changes(op.changes)?;
        self.check_guard_records(&delta)?;
        self.check_recovery_write(op.header.operation_id, &delta)?;
        self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
        Ok(())
    }

    /// The write is as its holder signed it, with no ID for the copy. The
    /// proof of the node is checked with the write, as for any write of a
    /// member.
    fn check_rewrap(&self, write: &ProposedWrite) -> Result<()> {
        let h = &write.header;
        let [m] = write.mutations.as_slice() else {
            return Err(Error::Denied);
        };
        require(
            h.operation_id == cluster::REWRAP_CUSTODY
                && h.author_kind == AuthorKind::ControlPrincipal
                && h.session.is_none()
                && write.signature.is_some()
                && m.header.kind == MutationKind::Create
                && m.header.entity_type == CUSTODIAL_KEY_RECOVERY
                && m.header.entity_id == 0,
        )?;
        let copy =
            CustodialKeyRecoveryView::validate(m.body.payload.as_deref().ok_or(Error::Malformed)?)?;
        let copy = copy.unredacted();
        let view = self.view();
        let control = self.verified();
        let state = &control.state;
        let principal =
            ::control::principal(state, u32::try_from(h.author).map_err(|_| Error::Denied)?)
                .ok_or(Error::Denied)?;
        let key = view.require_view::<CustodialKey>(copy.key_id())?;
        let scope = Scope::from(key.as_ref().scope());
        let holder = match scope {
            Scope::Leader => Holder::LeaderAndStandbys,
            _ => Holder::Entitlement(
                ::control::entitlement(state, principal.id)
                    .ok_or(Error::Denied)?
                    .value
                    .id,
            ),
        };
        require(may_act(state, principal.id, holder, scope))?;
        if let Points::Threshold(points) = copy.material() {
            let mut held = false;
            for id in self.live_ids(CUSTODIAN_PAIR) {
                let pair = view.require_view::<CustodianPair>(id)?;
                held |= pair.key_id() == copy.key_id()
                    && Holder::from(pair.holder()) == holder
                    && pair.custodian_point() == points.custodian_point()
                    && pair.leader_point() == points.leader_point();
            }
            hold(held, &law::CUSTODIAL_KEY_RECOVERY_REWRAP_PAIR)?;
        }
        Ok(())
    }

    fn check_recovery_write(&self, op: u32, delta: &Delta) -> Result<()> {
        use MutationKind::{Create, Delete};
        let only = |kind, series: &[u32]| {
            delta
                .items
                .iter()
                .all(|i| i.header.kind == kind && series.contains(&i.header.entity_type))
        };
        require(match op {
            cluster::REWRAP_CUSTODY => {
                delta.items.len() == 1 && only(Create, &[CUSTODIAL_KEY_RECOVERY])
            }
            system::REWRAP_GUARD_KEY => {
                delta.items.len() == 1 && only(Create, &[GUARD_KEY_RECOVERY])
            }
            client::REWRAP_RECOVERY => only(Create, &COPIES),
            client::RETIRE_RECOVERY_COPIES => only(Delete, &COPIES),
            _ => true,
        })?;
        if !delta.affects(&COPIES) {
            return Ok(());
        }
        let view = self.view_of(delta);
        let state = &self.verified().state;
        let custody = WrappingKeyRef::from(::control::custody_recipient(state));
        let guard = WrappingKeyRef::from(::control::guard_recipient(state));
        let mut keys = vec![];
        let mut versions = vec![];
        for item in &delta.items {
            match &item.value {
                Some(EntityView::CustodialKeyRecovery(copy)) => {
                    let copy = copy.unredacted();
                    let key = view.require_view::<CustodialKey>(copy.key_id())?;
                    hold(
                        key.as_ref().public_key().is_some(),
                        &law::CUSTODIAL_KEY_RECOVERY_ACTIVE_RECIPIENT,
                    )?;
                    let settings = view.require_view::<SystemConfig>(1)?;
                    hold(
                        matches!(copy.material(), Points::Standard(_))
                            == (settings.unredacted().custody_suite() == CustodySuite::Standard),
                        &law::CUSTODIAL_KEY_RECOVERY_SUITE,
                    )?;
                    if let Points::Threshold(points) = copy.material() {
                        hold(
                            key.as_ref().public_key().is_some_and(|public| {
                                sums(points.custodian_point(), points.leader_point(), public)
                            }),
                            &law::CUSTODIAL_KEY_RECOVERY_BINDING,
                        )?;
                    }
                    let recipient = copy.recipient().owned();
                    hold(
                        recipient == custody,
                        &law::RECOVERY_COVERAGE_CURRENT_RECIPIENT,
                    )?;
                    keys.push(RecoveryCopy {
                        id: copy.id(),
                        material: copy.key_id(),
                        recipient,
                    });
                }
                Some(EntityView::GuardKeyRecovery(copy)) => {
                    let copy = copy.unredacted();
                    versions.push(RecoveryCopy {
                        id: copy.id(),
                        material: copy.guard_key_id(),
                        recipient: copy.recipient().owned(),
                    });
                }
                _ => {}
            }
        }
        let mut live = vec![];
        for id in self.live_ids(CUSTODIAL_KEY_RECOVERY) {
            let copy = self.view().require_view::<CustodialKeyRecovery>(id)?;
            let copy = copy.unredacted();
            live.push(RecoveryCopy {
                id,
                material: copy.key_id(),
                recipient: copy.recipient().owned(),
            });
        }
        check_copies(
            live,
            &keys,
            delta,
            CUSTODIAL_KEY_RECOVERY,
            &custody,
            &law::CUSTODIAL_KEY_RECOVERY_ONE_PER_KEY,
            &law::CUSTODIAL_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY,
        )?;
        let mut live = vec![];
        for id in self.live_ids(GUARD_KEY_RECOVERY) {
            let copy = self.view().require_view::<GuardKeyRecovery>(id)?;
            let copy = copy.unredacted();
            live.push(RecoveryCopy {
                id,
                material: copy.guard_key_id(),
                recipient: copy.recipient().owned(),
            });
        }
        check_copies(
            live,
            &versions,
            delta,
            GUARD_KEY_RECOVERY,
            &guard,
            &law::GUARD_KEY_RECOVERY_ONE_PER_KEY,
            &law::GUARD_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY,
        )
    }

    /// The root proof of the two root operations is checked beside this.
    pub(crate) fn replay_recovery_copies(&self, event: &WriteEvent, delta: &Delta) -> Result<()> {
        let h = &event.header;
        self.check_recovery_write(h.operation_id, delta)?;
        match h.operation_id {
            cluster::REWRAP_CUSTODY => {
                let m = &event.mutations[0];
                let mut copy = CustodialKeyRecovery::decode(
                    m.body.payload.as_deref().ok_or(Error::Malformed)?,
                )?;
                require(copy.unredacted.id == self.next_id(CUSTODIAL_KEY_RECOVERY))?;
                copy.unredacted.id = 0;
                self.check_rewrap(&ProposedWrite {
                    signing_context_hint: None,
                    header: ProposalHeader {
                        author_kind: h.author_kind,
                        author: h.author,
                        session: h.session.clone(),
                        author_time: h.author_time,
                        operation_id: h.operation_id,
                        nonce: h.nonce.ok_or(Error::Denied)?,
                    },
                    mutations: vec![Mutation::Create(copy.into()).into()],
                    signature: event.signature.clone(),
                })?;
                self.check_write_signature(h, event.signature.as_ref(), delta, None)
            }
            system::REWRAP_GUARD_KEY => self.require_leader_statement(h, event.signature.is_some()),
            _ => Ok(()),
        }
    }
}

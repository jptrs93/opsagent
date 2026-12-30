use super::custody::{Custody, SUITES, all_spaces, exact, space_scope};
use super::*;
use crate::custody::{KeyInventory, reconcile};
use ::control::Decision;
use datamodel::{
    control::{ControlState, EntityVersion, WrappingKey, WrappingScheme, WriteTrust},
    custody::{Holder, Scope},
    protocols::{
        GuardCoverage, KeyCoverage, KeyWork, KeyWorkKind, KeyWorkMaterial, RecoveryCoverage,
    },
};
use std::collections::BTreeMap;

use KeyWorkKind::{Acquire, NeedsOperator, ProvisionStandby, RewrapCustody, RewrapGuard};
use KeyWorkMaterial::{CustodialKeyId, CustodianPairId, GuardKeyId};

fn work(kind: KeyWorkKind, principal: u32, material: KeyWorkMaterial) -> KeyWork {
    KeyWork {
        kind,
        principal_id: Some(principal),
        material,
    }
}

fn operator(material: KeyWorkMaterial) -> KeyWork {
    KeyWork {
        kind: NeedsOperator,
        principal_id: None,
        material,
    }
}

fn status_report(suite: CustodySuite) -> Result<()> {
    let mut c = Custody::found("status", suite);
    c.report_leader(1)?;
    let leader_key = c.key(Scope::Leader);
    let ingress = c.key(Scope::Ingress);
    let leader = c.leader();
    let custody = WrappingKeyRef::from(&c.custody_recipient());
    let guard = WrappingKeyRef::from(&c.guard_recipient());
    let covered = |key: &CustodialKey, copies: &[&WrappingKeyRef], current| KeyCoverage {
        key_id: key.id,
        copies: copies.iter().copied().cloned().collect(),
        current,
    };
    let status = |c: &Custody| {
        let status = c.cluster.engine.control_status().unwrap();
        let control = c.control();
        assert_eq!(status.control_seq, EntityVersion(control.control_seq));
        assert_eq!(status.control_head, control.control_head);
        assert_eq!(status.state, control.state);
        let (work, coverage) = c.cluster.engine.key_work().unwrap();
        assert_eq!((&work, &coverage), (&status.work, &status.coverage));
        status
    };

    let founded = status(&c);
    assert_eq!(founded.control_seq, EntityVersion(1));
    assert_eq!(
        founded.coverage,
        RecoveryCoverage {
            custody: custody.clone(),
            guard: guard.clone(),
            keys: vec![covered(&leader_key, &[&custody], true)],
            guard_keys: vec![GuardCoverage {
                guard_key_id: 1,
                copies: vec![guard.clone()],
                current: true,
            }],
        }
    );
    let unminted = operator(CustodialKeyId(ingress.id));
    assert_eq!(founded.work, vec![unminted.clone()]);

    let pending = c.space(10, "first");
    assert_eq!(
        status(&c).work,
        vec![unminted.clone(), operator(CustodialKeyId(pending.id))]
    );

    let one = c.custodian(11, 2, vec![all_spaces()]);
    let entitled = status(&c);
    assert_eq!(entitled.control_seq, EntityVersion(2));
    assert_ne!(entitled.control_head, founded.control_head);
    assert_eq!(entitled.coverage, founded.coverage);
    assert_eq!(
        entitled.work,
        vec![
            work(Acquire, one.principal, CustodialKeyId(pending.id)),
            unminted.clone()
        ]
    );

    let key = c.mint(12, &one, &pending)?.key.key;
    let minted = status(&c);
    assert_eq!(
        minted.coverage.keys,
        vec![
            covered(&leader_key, &[&custody], true),
            covered(&key, &[&custody], true)
        ]
    );
    assert_eq!(minted.work, vec![unminted]);

    let two = c.custodian(13, 3, vec![exact(space_scope(1)), exact(Scope::Ingress)]);
    let mints = work(Acquire, two.principal, CustodialKeyId(ingress.id));
    assert_eq!(status(&c).work, vec![mints.clone()]);
    c.report(14, &two)?;
    assert_eq!(status(&c).work, vec![mints.clone()]);
    c.report(15, &one)?;
    let lacks = work(Acquire, two.principal, CustodialKeyId(key.id));
    assert_eq!(status(&c).work, vec![mints.clone(), lacks.clone()]);
    c.report_leader(16)?;
    assert_eq!(status(&c).work, vec![mints.clone(), lacks.clone()]);

    c.replace_recipients(17)?;
    let replaced = status(&c);
    let now = WrappingKeyRef::from(&c.custody_recipient());
    let guard_now = WrappingKeyRef::from(&c.guard_recipient());
    assert_eq!(replaced.control_seq, EntityVersion(4));
    assert_eq!(
        replaced.coverage,
        RecoveryCoverage {
            custody: now.clone(),
            guard: guard_now.clone(),
            keys: vec![
                covered(&leader_key, &[&custody], false),
                covered(&key, &[&custody], false)
            ],
            guard_keys: vec![GuardCoverage {
                guard_key_id: 1,
                copies: vec![guard.clone()],
                current: false,
            }],
        }
    );
    let rewraps = work(RewrapCustody, leader, CustodialKeyId(leader_key.id));
    let rewraps_guard = work(RewrapGuard, leader, GuardKeyId(1));
    assert_eq!(
        replaced.work,
        vec![
            mints.clone(),
            lacks.clone(),
            rewraps.clone(),
            work(RewrapCustody, one.principal, CustodialKeyId(key.id)),
            rewraps_guard.clone(),
        ]
    );

    let (copy, share) = c.copy(&one.keys, &key, one.holder(), &c.custody_recipient());
    let write = c.rewrap(18, one.node, &one.keys.signer(), copy);
    c.cluster
        .engine
        .rewrap_custody(18, one.node, write, share.as_ref())?;
    c.commit();
    let rewrapped = status(&c);
    assert_eq!(
        rewrapped.coverage.keys,
        vec![
            covered(&leader_key, &[&custody], false),
            covered(&key, &[&custody, &now], true)
        ]
    );
    assert_eq!(rewrapped.work, vec![mints, lacks, rewraps, rewraps_guard]);
    c.replays()
}

#[test]
fn the_coverage_report_lists_every_established_key() -> Result<()> {
    SUITES.into_iter().try_for_each(status_report)
}

fn deleted_space(suite: CustodySuite) -> Result<()> {
    let mut c = Custody::found("deleted-space", suite);
    let kept = c.space(10, "first");
    let dropped = c.space(11, "second");
    let unminted = c.space(12, "third");
    let who = c.custodian(13, 2, vec![all_spaces()]);
    let peer = c.custodian(14, 3, vec![all_spaces()]);
    let kept = c.mint(15, &who, &kept)?.key.key;
    let dropped = c.mint(16, &who, &dropped)?.key.key;
    c.report(17, &who)?;
    c.report(18, &peer)?;
    c.report_leader(19)?;
    c.replace_recipients(20)?;
    let lacks = |key: &CustodialKey| work(Acquire, peer.principal, CustodialKeyId(key.id));
    let rewraps =
        |principal, key: &CustodialKey| work(RewrapCustody, principal, CustodialKeyId(key.id));
    let leader_key = c.key(Scope::Leader);
    let rest = [
        rewraps(c.leader(), &leader_key),
        rewraps(who.principal, &kept),
        rewraps(who.principal, &dropped),
        work(RewrapGuard, c.leader(), GuardKeyId(1)),
        operator(CustodialKeyId(c.key(Scope::Ingress).id)),
    ];
    let mut before = vec![
        lacks(&kept),
        lacks(&dropped),
        work(Acquire, who.principal, CustodialKeyId(unminted.id)),
    ];
    before.extend(rest.iter().cloned());
    let (found, coverage) = c.cluster.engine.key_work()?;
    assert_eq!(found, before);

    for space in [2, 3] {
        let delete = Mutation::Delete {
            entity_type: EntityType::Space,
            id: space,
            version: 2,
        };
        c.cluster
            .engine
            .submit_fixture(21, op(vec![delete]).at(21), |_, _| Ok(()))?;
    }
    c.commit();
    let e = &c.cluster.engine;
    assert_eq!(e.key_inventory()?.spaces, [1].into());
    let keys = e.records::<CustodialKey>()?;
    assert!(keys.contains(&dropped));
    assert!(!keys.iter().any(|key| key.id == unminted.id));
    let (found, after) = e.key_work()?;
    let mut expected = vec![lacks(&kept)];
    expected.extend(rest);
    assert!(!e.live_scope(dropped.scope()));
    assert!(e.live_scope(kept.scope()));
    assert_eq!(found, expected);
    assert_eq!(after, coverage);
    let listed = after.keys.iter().find(|k| k.key_id == dropped.id).unwrap();
    assert!(!listed.current && listed.copies.len() == 1);

    let (copy, share) = c.copy(&who.keys, &dropped, who.holder(), &c.custody_recipient());
    let write = c.rewrap(22, who.node, &who.keys.signer(), copy);
    c.cluster
        .engine
        .rewrap_custody(22, who.node, write, share.as_ref())?;
    c.commit();
    let plan = c.cluster.engine.reconciliation()?;
    assert!(
        plan.coverage
            .keys
            .iter()
            .any(|k| k.key_id == dropped.id && k.current)
    );
    assert!(
        !plan
            .work
            .iter()
            .any(|w| w.material == CustodialKeyId(dropped.id))
    );
    c.replays()
}

#[test]
fn deleted_spaces_keep_recovery_work_but_stop_acquisition() -> Result<()> {
    SUITES.into_iter().try_for_each(deleted_space)
}

const LEADER: u32 = 2;

struct Control {
    state: ControlState,
    first: (u32, u32),
    second: (u32, u32),
    standbys: [u32; 2],
    custody: WrappingKeyRef,
    guard: WrappingKeyRef,
    former: (WrappingKeyRef, WrappingKeyRef),
}

fn control() -> Control {
    let bundle = cluster::bundle(&[&cluster::pair(200)], 1);
    let founding = cluster::founding(bundle, &cluster::pair(1), WriteTrust::TrustedLeader);
    let founded = ::control::genesis(&founding.changes(), &[]).unwrap();
    assert_eq!(::control::leader(&founded.state).id, LEADER);
    let mut decision = Decision::new(&founded.state);
    let mut principal = |seed| decision.create_participant(cluster::participant(seed));
    let principals = [2, 3, 4, 5].map(&mut principal);
    let first = vec![exact(space_scope(1)), exact(Scope::Ingress)];
    let first = (
        principals[0],
        decision.create_entitlement(principals[0], first),
    );
    let second = decision.create_entitlement(principals[1], vec![all_spaces()]);
    let second = (principals[1], second);
    decision.create_standby(principals[2]);
    decision.create_standby(principals[3]);
    let former = (
        ::control::custody_recipient(&founded.state),
        ::control::guard_recipient(&founded.state),
    );
    let key = |scheme, length| WrappingKey {
        scheme,
        public_key: vec![9; length],
    };
    decision.replace_recipient_key(former.0.value.id, key(WrappingScheme::HpkeX25519, 32));
    decision.replace_recipient_key(former.1.value.id, key(WrappingScheme::MlKem768X25519, 1216));
    let state = ::control::prepare(&founded, &decision.finish())
        .unwrap()
        .state;
    Control {
        custody: ::control::custody_recipient(&state).into(),
        guard: ::control::guard_recipient(&state).into(),
        former: (former.0.into(), former.1.into()),
        state,
        first,
        second,
        standbys: [principals[2], principals[3]],
    }
}

fn scope_key(id: u64, scope: Scope) -> CustodialKey {
    CustodialKey {
        id,
        scope: scope.into(),
        epoch: PositiveU64(1),
        state: CustodialKeyState::Established(Established {
            public_key: [id as u8; 32],
        }),
    }
}

fn pending(key: &mut CustodialKey) {
    key.state = CustodialKeyState::Pending(Pending {});
}

fn pair_of(id: u64, key_id: u64, holder: Holder) -> CustodianPair {
    let proof = ShareProof {
        challenge: [1; 32],
        response: [2; 32],
        second_response: Some([3; 32]),
    };
    CustodianPair {
        id,
        key_id,
        holder: holder.into(),
        custodian_point: [id as u8; 32],
        leader_point: [id as u8 + 100; 32],
        custodian_proof: proof.clone(),
        leader_proof: proof,
    }
}

fn holds(
    guard_keys: &[u64],
    private_keys: &[u64],
    leader: &[u64],
    custodian: &[u64],
) -> Option<KeyMaterialStatus> {
    Some(KeyMaterialStatus {
        guard_keys: guard_keys.to_vec(),
        private_keys: private_keys.to_vec(),
        leader_shares: leader.to_vec(),
        custodian_shares: custodian.to_vec(),
    })
}

const INGRESS: u64 = 1;
const LEADER_KEY: u64 = 2;
const FIRST: u64 = 3;
const SECOND: u64 = 4;

fn inventory(control: &Control, suite: CustodySuite) -> KeyInventory {
    let keys = vec![
        scope_key(INGRESS, Scope::Ingress),
        scope_key(LEADER_KEY, Scope::Leader),
        scope_key(FIRST, space_scope(1)),
        scope_key(SECOND, space_scope(2)),
    ];
    let first = Holder::Entitlement(control.first.1);
    let second = Holder::Entitlement(control.second.1);
    let threshold = suite == CustodySuite::Tdh2a;
    let pairs = if threshold {
        vec![
            pair_of(1, LEADER_KEY, Holder::LeaderAndStandbys),
            pair_of(2, INGRESS, first),
            pair_of(3, FIRST, first),
            pair_of(4, FIRST, second),
            pair_of(5, SECOND, second),
        ]
    } else {
        vec![]
    };
    let all: Vec<u64> = pairs.iter().map(|pair| pair.id).collect();
    let report = |guards: &[u64], keys: &[u64], shares: &[u64]| match threshold {
        true => holds(
            guards,
            &[],
            if guards.is_empty() { &[] } else { &all },
            shares,
        ),
        false => holds(guards, keys, &[], &[]),
    };
    let member = report(&[1], &[LEADER_KEY], &[1]);
    KeyInventory {
        suite,
        spaces: [1, 2].into(),
        copies: keys
            .iter()
            .map(|key| (key.id, control.custody.clone()))
            .collect(),
        keys,
        guard_keys: vec![GuardKey {
            id: 1,
            version: PositiveU32(1),
            commitment: Some([6; 32]),
        }],
        pairs,
        guard_copies: vec![(1, control.guard.clone())],
        holdings: BTreeMap::from([
            (LEADER, member.clone()),
            (control.first.0, report(&[], &[INGRESS, FIRST], &[2, 3])),
            (control.second.0, report(&[], &[FIRST, SECOND], &[4, 5])),
            (control.standbys[0], member.clone()),
            (control.standbys[1], member),
        ]),
    }
}

fn report(inventory: &mut KeyInventory, principal: u32) -> &mut KeyMaterialStatus {
    let report = inventory.holdings.get_mut(&principal).unwrap();
    report.as_mut().unwrap()
}

type Edit<'a> = &'a dyn Fn(&mut KeyInventory);

#[test]
fn the_reconciler_names_the_work_and_who_does_it() {
    let control = control();
    let (first, second) = (control.first.0, control.second.0);
    let [standby, spare] = control.standbys;
    let (former, former_guard) = control.former.clone();
    assert_ne!(former, control.custody);
    assert_ne!(former_guard, control.guard);
    let drop_copy = |i: &mut KeyInventory, key: u64| i.copies.retain(|(id, _)| *id != key);
    let key = CustodialKeyId;
    let no_work = vec![];

    let both: [(&str, Edit, Vec<KeyWork>); 18] = [
        ("every holder reports its keys", &|_| {}, no_work.clone()),
        (
            "a pending key goes to the lowest principal that may hold it",
            &|i| pending(&mut i.keys[2]),
            vec![work(Acquire, first, key(FIRST))],
        ),
        (
            "a pending key goes to a principal that is bound to a node",
            &|i| {
                pending(&mut i.keys[2]);
                i.holdings.remove(&first);
                pending(&mut i.keys[0]);
            },
            vec![work(Acquire, second, key(FIRST)), operator(key(INGRESS))],
        ),
        (
            "a principal that has not reported may still mint",
            &|i| {
                pending(&mut i.keys[3]);
                i.holdings.insert(second, None);
            },
            vec![work(Acquire, second, key(SECOND))],
        ),
        (
            "a principal that has not reported lacks nothing",
            &|i| {
                i.holdings.insert(second, None);
                i.copies.clear();
                i.copies.push((LEADER_KEY, control.custody.clone()));
            },
            vec![
                work(RewrapCustody, first, key(INGRESS)),
                work(RewrapCustody, first, key(FIRST)),
            ],
        ),
        (
            "an established key that every holder has reported and none holds",
            &|i| {
                *report(i, first) = holds(&[], &[], &[], &[]).unwrap();
                drop_copy(i, INGRESS);
            },
            vec![work(Acquire, first, key(FIRST)), operator(key(INGRESS))],
        ),
        (
            "an established key that no bound principal may hold",
            &|i| {
                i.holdings.remove(&first);
            },
            vec![operator(key(INGRESS))],
        ),
        (
            "a standby that lacks a guard version",
            &|i| report(i, standby).guard_keys.clear(),
            vec![work(ProvisionStandby, standby, GuardKeyId(1))],
        ),
        (
            "a standby that has not reported is asked for nothing",
            &|i| {
                i.holdings.insert(standby, None);
                i.holdings.remove(&spare);
            },
            no_work.clone(),
        ),
        (
            "a key with no copy for the current custody recipient",
            &|i| {
                i.copies = i
                    .copies
                    .iter()
                    .map(|(id, _)| (*id, former.clone()))
                    .collect();
            },
            vec![
                work(RewrapCustody, first, key(INGRESS)),
                work(RewrapCustody, LEADER, key(LEADER_KEY)),
                work(RewrapCustody, first, key(FIRST)),
                work(RewrapCustody, second, key(SECOND)),
            ],
        ),
        (
            "a recovery copy alone cannot open secrets for the restored leader",
            &|i| report(i, LEADER).guard_keys.clear(),
            vec![operator(GuardKeyId(1))],
        ),
        (
            "a guard version with no copy for the current guard recipient",
            &|i| i.guard_copies[0].1 = former_guard.clone(),
            vec![work(RewrapGuard, LEADER, GuardKeyId(1))],
        ),
        (
            "a guard version with no copy while the leader has not reported",
            &|i| {
                i.guard_copies.clear();
                i.holdings.insert(LEADER, None);
            },
            no_work.clone(),
        ),
        (
            "a guard version with no copy that the leader does not report",
            &|i| {
                i.guard_copies.clear();
                report(i, LEADER).guard_keys.clear();
            },
            vec![operator(GuardKeyId(1))],
        ),
        (
            "a pending guard version",
            &|i| {
                i.guard_keys.push(GuardKey {
                    id: 2,
                    version: PositiveU32(2),
                    commitment: None,
                });
                i.guard_copies.clear();
                i.guard_copies.push((1, control.guard.clone()));
            },
            no_work.clone(),
        ),
        (
            "a covered key of a deleted space needs no acquisition",
            &|i| {
                i.spaces = [1].into();
                i.holdings.insert(second, holds(&[], &[], &[], &[]));
            },
            vec![work(Acquire, second, key(FIRST))],
        ),
        (
            "a retained key without a holder needs operator recovery",
            &|i| {
                i.spaces = [1].into();
                drop_copy(i, SECOND);
                i.holdings.insert(second, holds(&[], &[], &[], &[]));
            },
            vec![work(Acquire, second, key(FIRST)), operator(key(SECOND))],
        ),
        (
            "by kind, then material, then principal",
            &|i| {
                pending(&mut i.keys[3]);
                i.copies.clear();
                i.guard_copies.clear();
                i.holdings.remove(&first);
                for standby in control.standbys {
                    report(i, standby).guard_keys.clear();
                }
            },
            vec![
                work(Acquire, second, key(SECOND)),
                work(ProvisionStandby, standby, GuardKeyId(1)),
                work(ProvisionStandby, spare, GuardKeyId(1)),
                work(RewrapCustody, LEADER, key(LEADER_KEY)),
                work(RewrapCustody, second, key(FIRST)),
                work(RewrapGuard, LEADER, GuardKeyId(1)),
                operator(key(INGRESS)),
            ],
        ),
    ];
    for suite in SUITES {
        for (name, edit, expected) in &both {
            let mut inventory = inventory(&control, suite);
            edit(&mut inventory);
            let (found, _) = reconcile(&control.state, &inventory);
            assert_eq!(&found, expected, "{name} under {suite:?}");
        }
    }

    let standard: [(&str, Edit, Vec<KeyWork>); 3] = [
        (
            "a holder whose report lacks an established key",
            &|i| report(i, second).private_keys.retain(|id| *id != FIRST),
            vec![work(Acquire, second, key(FIRST))],
        ),
        (
            "a standby that lacks the key of the leader scope",
            &|i| report(i, spare).private_keys.clear(),
            vec![work(ProvisionStandby, spare, key(LEADER_KEY))],
        ),
        (
            "a standby that holds nothing",
            &|i| {
                for standby in control.standbys {
                    *report(i, standby) = holds(&[], &[], &[], &[]).unwrap();
                }
            },
            vec![
                work(ProvisionStandby, standby, GuardKeyId(1)),
                work(ProvisionStandby, spare, GuardKeyId(1)),
                work(ProvisionStandby, standby, key(LEADER_KEY)),
                work(ProvisionStandby, spare, key(LEADER_KEY)),
            ],
        ),
    ];
    let threshold: [(&str, Edit, Vec<KeyWork>); 6] = [
        (
            "an entitlement that has no pair for a key it covers",
            &|i| i.pairs.retain(|pair| pair.id != 4),
            vec![work(Acquire, second, key(FIRST))],
        ),
        (
            "a holder whose report lacks the custodian share of its pair",
            &|i| report(i, second).custodian_shares.retain(|id| *id != 4),
            vec![work(Acquire, second, key(FIRST))],
        ),
        (
            "the share of the pair of another entitlement is not the holder's",
            &|i| report(i, second).custodian_shares = vec![3, 5],
            vec![work(Acquire, second, key(FIRST))],
        ),
        (
            "a standby that lacks the leader share of a pair",
            &|i| report(i, standby).leader_shares.retain(|id| *id != 4),
            vec![work(ProvisionStandby, standby, CustodianPairId(4))],
        ),
        (
            "a standby that lacks the custodian share of the pair of the leader scope",
            &|i| report(i, spare).custodian_shares.clear(),
            vec![work(ProvisionStandby, spare, key(LEADER_KEY))],
        ),
        (
            "a standby that holds nothing",
            &|i| *report(i, standby) = holds(&[], &[], &[], &[]).unwrap(),
            vec![
                work(ProvisionStandby, standby, GuardKeyId(1)),
                work(ProvisionStandby, standby, CustodianPairId(1)),
                work(ProvisionStandby, standby, key(LEADER_KEY)),
                work(ProvisionStandby, standby, CustodianPairId(2)),
                work(ProvisionStandby, standby, CustodianPairId(3)),
                work(ProvisionStandby, standby, CustodianPairId(4)),
                work(ProvisionStandby, standby, CustodianPairId(5)),
            ],
        ),
    ];
    let suites = [
        (CustodySuite::Standard, standard.as_slice()),
        (CustodySuite::Tdh2a, threshold.as_slice()),
    ];
    for (suite, cases) in suites {
        let mut shared = inventory(&control, suite);
        drop_copy(&mut shared, FIRST);
        let plan = crate::custody::reconcile::plan(&control.state, &shared);
        assert_eq!(plan.sources[&FIRST], [first, second]);
        for (name, edit, expected) in cases {
            let mut inventory = inventory(&control, suite);
            edit(&mut inventory);
            let (found, _) = reconcile(&control.state, &inventory);
            assert_eq!(&found, expected, "{name} under {suite:?}");
        }
    }

    let mut inventory = inventory(&control, CustodySuite::Standard);
    pending(&mut inventory.keys[0]);
    inventory.spaces = [1].into();
    inventory.copies[2].1 = former.clone();
    inventory.copies.push((FIRST, control.custody.clone()));
    inventory.copies.push((SECOND, former.clone()));
    inventory.guard_copies.insert(0, (1, former_guard.clone()));
    inventory.guard_keys.push(GuardKey {
        id: 2,
        version: PositiveU32(2),
        commitment: None,
    });
    let (_, coverage) = reconcile(&control.state, &inventory);
    let covered = |key_id, copies: &[&WrappingKeyRef], current| KeyCoverage {
        key_id,
        copies: copies.iter().copied().cloned().collect(),
        current,
    };
    let current = &control.custody;
    assert_eq!(
        coverage,
        RecoveryCoverage {
            custody: control.custody.clone(),
            guard: control.guard.clone(),
            keys: vec![
                covered(LEADER_KEY, &[current], true),
                covered(FIRST, &[&former, current], true),
                covered(SECOND, &[&former, current], true),
            ],
            guard_keys: vec![GuardCoverage {
                guard_key_id: 1,
                copies: vec![former_guard.clone(), control.guard.clone()],
                current: true,
            }],
        }
    );
    inventory
        .copies
        .retain(|(_, recipient)| *recipient == former);
    inventory.guard_copies.truncate(1);
    let (_, coverage) = reconcile(&control.state, &inventory);
    assert_eq!(
        coverage.keys,
        vec![
            covered(LEADER_KEY, &[], false),
            covered(FIRST, &[&former], false),
            covered(SECOND, &[&former], false),
        ]
    );
    assert_eq!(coverage.guard_keys[0].copies, vec![former_guard]);
    assert!(!coverage.guard_keys[0].current);
}

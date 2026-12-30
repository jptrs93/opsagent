use super::custody::{Custody, SUITES, all_spaces, breaks, denied, exact, space_scope, stale};
use super::*;
use datamodel::{
    control::RecipientEntry,
    custody::{Holder, Scope},
    operation_id::client::{RETIRE_RECOVERY_COPIES, REWRAP_RECOVERY},
    protocols::{KeyWork, KeyWorkKind, KeyWorkMaterial},
};

fn reference(recipient: &RecipientEntry) -> WrappingKeyRef {
    recipient.into()
}

fn retire<T: EntityRecord>(id: u64) -> Mutation {
    Mutation::Delete {
        entity_type: T::TYPE,
        id,
        version: 2,
    }
}

fn unnumbered(mut copy: CustodialKeyRecovery) -> Mutation {
    copy.unredacted.id = 0;
    Mutation::Create(copy.into())
}

fn unnumbered_guard(mut copy: GuardKeyRecovery) -> Mutation {
    copy.unredacted.id = 0;
    Mutation::Create(copy.into())
}

fn recipient_change(suite: CustodySuite) -> Result<()> {
    let mut c = Custody::found("recipient", suite);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![all_spaces()]);
    let key = c.mint(12, &who, &pending)?.key.key;
    c.report(13, &who)?;
    c.report_leader(14)?;
    let leader_key = c.key(Scope::Leader);
    let ingress = c.key(Scope::Ingress);
    let unminted = KeyWork {
        kind: KeyWorkKind::NeedsOperator,
        principal_id: None,
        material: KeyWorkMaterial::CustodialKeyId(ingress.id),
    };
    let old = (c.custody_recipient(), c.guard_recipient());
    let status = c.cluster.engine.control_status()?;
    assert!(status.coverage.keys.iter().all(|k| k.current));
    assert!(status.coverage.guard_keys.iter().all(|k| k.current));
    assert_eq!(status.work, vec![unminted.clone()]);
    let copies = c.cluster.engine.records::<CustodialKeyRecovery>()?;
    let guard_copies = c.cluster.engine.records::<GuardKeyRecovery>()?;
    assert_eq!((copies.len(), guard_copies.len()), (2, 1));

    c.replace_recipients(15)?;
    let new = (c.custody_recipient(), c.guard_recipient());
    assert_eq!(new.0.value.id, old.0.value.id);
    assert_eq!(new.0.version.0, old.0.version.0 + 1);
    assert_eq!(new.1.version.0, old.1.version.0 + 1);
    let e = &c.cluster.engine;
    assert_eq!(e.records::<CustodialKeyRecovery>()?, copies);
    assert_eq!(e.records::<GuardKeyRecovery>()?, guard_copies);
    assert_eq!(e.custody_recipient().0, reference(&new.0));
    assert_eq!(e.guard_recipient().0, reference(&new.1));

    let status = e.control_status()?;
    let coverage = &status.coverage;
    assert_eq!(coverage.custody, reference(&new.0));
    assert_eq!(coverage.guard, reference(&new.1));
    assert_eq!(coverage.keys.len(), 2);
    for covered in &coverage.keys {
        assert_eq!(covered.copies, vec![reference(&old.0)]);
        assert!(!covered.current);
    }
    assert_eq!(coverage.guard_keys.len(), 1);
    assert_eq!(coverage.guard_keys[0].copies, vec![reference(&old.1)]);
    assert!(!coverage.guard_keys[0].current);
    let work = |kind, principal, material| KeyWork {
        kind,
        principal_id: Some(principal),
        material,
    };
    assert_eq!(
        status.work,
        vec![
            work(
                KeyWorkKind::RewrapCustody,
                c.leader(),
                KeyWorkMaterial::CustodialKeyId(leader_key.id)
            ),
            work(
                KeyWorkKind::RewrapCustody,
                who.principal,
                KeyWorkMaterial::CustodialKeyId(key.id)
            ),
            work(
                KeyWorkKind::RewrapGuard,
                c.leader(),
                KeyWorkMaterial::GuardKeyId(1)
            ),
            unminted,
        ]
    );

    let current = &law::RECOVERY_COVERAGE_CURRENT_RECIPIENT;
    let (copy, share) = c.copy(&who.keys, &key, who.holder(), &old.0);
    let write = c.rewrap(16, who.node, &who.keys.signer(), copy);
    let e = &mut c.cluster.engine;
    breaks(
        e.rewrap_custody(16, who.node, write, share.as_ref()),
        current,
    );
    for former in [
        unnumbered(copies[0].clone()),
        unnumbered_guard(guard_copies[0].clone()),
    ] {
        let write = c.root_write(16, REWRAP_RECOVERY, vec![former]);
        breaks(c.cluster.engine.rewrap_recovery(16, write), current);
    }
    assert!(!c.cluster.engine.has_pending_writes());

    let second = c.space(17, "second");
    let minted = c.mint(18, &who, &second)?.key.key;
    let coverage = c.cluster.engine.control_status()?.coverage;
    let covered = coverage.keys.iter().find(|k| k.key_id == minted.id);
    let covered = covered.unwrap();
    assert_eq!(covered.copies, vec![reference(&new.0)]);
    assert!(covered.current);
    c.replays()
}

#[test]
fn a_new_recovery_recipient_is_in_force_at_once() -> Result<()> {
    SUITES.into_iter().try_for_each(recipient_change)
}

fn holder_rewrap(suite: CustodySuite) -> Result<()> {
    let mut c = Custody::found("rewrap", suite);
    let threshold = suite == CustodySuite::Tdh2a;
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![exact(space_scope(1))]);
    let idle = c.principal(12, 3);
    let key = c.mint(13, &who, &pending)?.key.key;
    let leader_key = c.key(Scope::Leader);
    let group = Holder::LeaderAndStandbys;
    let (custody, guard) = c.replace_recipients(14)?;
    let recipient = c.custody_recipient();
    let guard_recipient = c.guard_recipient();
    let signer = who.keys.signer();
    let leader = c.leader_keys.signer();
    let (copy, share) = c.copy(&who.keys, &key, who.holder(), &recipient);
    let (leader_copy, leader_share) = c.copy(&c.leader_keys, &leader_key, group, &recipient);
    assert_eq!(share.is_some(), threshold);
    let version = crate::custody::FIRST_GUARD_VERSION;
    let wrap = |c: &Custody| {
        c.leader_keys
            .guard_copy(&c.tenant, version, &guard_recipient)
            .unwrap()
    };

    let refused = |c: &mut Custody, node: u64, write, share: Option<&SealedCopy>| {
        denied(c.cluster.engine.rewrap_custody(15, node, write, share));
    };
    let stranger = idle.keys.signer();
    let write = c.rewrap(15, idle.node, &stranger, copy.clone());
    refused(&mut c, idle.node, write, share.as_ref());
    let write = c.rewrap(15, who.node, &signer, leader_copy.clone());
    refused(&mut c, who.node, write, leader_share.as_ref());
    let write = c.rewrap(15, 1, &leader, copy.clone());
    refused(&mut c, 1, write, share.as_ref());
    let write = c.rewrap(15, who.node, &stranger, copy.clone());
    refused(&mut c, who.node, write, share.as_ref());
    let write = c.rewrap(15, who.node, &signer, copy.clone());
    refused(&mut c, idle.node, write, share.as_ref());
    let mut unsigned = c.rewrap(15, who.node, &signer, copy.clone());
    unsigned.signature = None;
    refused(&mut c, who.node, unsigned, share.as_ref());
    let mut numbered = copy.clone();
    numbered.unredacted.id = 9;
    let write = c.rewrap(15, who.node, &signer, numbered);
    refused(&mut c, who.node, write, share.as_ref());

    let unasked = wrap(&c);
    let write = c.rewrap(15, who.node, &signer, copy.clone());
    refused(&mut c, who.node, write, (!threshold).then_some(&unasked));
    if threshold {
        let write = c.rewrap(15, who.node, &signer, copy.clone());
        refused(&mut c, who.node, write, leader_share.as_ref());
        let (again, resealed) = c.copy(&who.keys, &key, who.holder(), &recipient);
        let write = c.rewrap(15, who.node, &signer, again);
        refused(&mut c, who.node, write, share.as_ref());
        assert_ne!(resealed, share);

        let mut moved = copy.clone();
        moved.unredacted.material = leader_copy.unredacted.material.clone();
        let write = c.rewrap(15, who.node, &signer, moved);
        breaks(
            c.cluster
                .engine
                .rewrap_custody(15, who.node, write, share.as_ref()),
            &law::CUSTODIAL_KEY_RECOVERY_REWRAP_PAIR,
        );
    }
    assert!(!c.cluster.engine.has_pending_writes());

    let write = c.rewrap(16, who.node, &signer, copy.clone());
    let holder_copy = c
        .cluster
        .engine
        .rewrap_custody(16, who.node, write, share.as_ref())?;
    let write = c.rewrap(16, 1, &leader, leader_copy.clone());
    let leader_copy_id = c
        .cluster
        .engine
        .rewrap_custody(16, 1, write, leader_share.as_ref())?;
    let sealed = wrap(&c);
    c.cluster.engine.rewrap_guard_key(16, 1, sealed.clone())?;
    let block = c.commit();
    assert_eq!(
        block
            .writes
            .iter()
            .map(|w| (w.header.operation_id, w.header.author))
            .collect::<Vec<_>>(),
        vec![
            (
                datamodel::operation_id::cluster::REWRAP_CUSTODY,
                u64::from(who.principal)
            ),
            (
                datamodel::operation_id::cluster::REWRAP_CUSTODY,
                u64::from(c.leader())
            ),
            (
                crate::operations::system::REWRAP_GUARD_KEY,
                u64::from(c.leader())
            ),
        ]
    );

    let e = &c.cluster.engine;
    let current = WrappingKeyRef::from(&recipient);
    let stored = e.recovery_copies(&current, &[key.id, leader_key.id], &[])?;
    let [of_holder, of_leader] = stored.keys.as_slice() else {
        panic!("one copy of each key for the current recipient");
    };
    assert_eq!(of_holder.unredacted.key_id, key.id);
    assert_eq!(of_holder.unredacted.id, holder_copy);
    assert_eq!(of_holder.redacted, copy.redacted);
    assert_eq!(of_leader.unredacted.key_id, leader_key.id);
    assert_eq!(of_leader.unredacted.id, leader_copy_id);
    assert_eq!(of_leader.redacted, leader_copy.redacted);
    let keys = [key.clone(), leader_key.clone()];
    let opened =
        auth::vault::recovered_keys(c.tenant, suite, &stored.keys, &custody, &recipient, &keys)
            .keys;
    assert_eq!(opened[&key.id].public(), key.public_key().unwrap());
    assert_eq!(
        opened[&leader_key.id].public(),
        leader_key.public_key().unwrap()
    );
    let guards = e.recovery_copies(&reference(&guard_recipient), &[], &[1])?;
    let [of_guard] = guards.guard_keys.as_slice() else {
        panic!("one copy of the guard version for the current recipient");
    };
    assert_eq!(of_guard.redacted.wrap, sealed);
    let guard_key = e.guard_key()?;
    assert!(
        guard
            .open_guard_copy(&guard_recipient, &c.tenant, &guard_key, of_guard)
            .is_some()
    );
    let coverage = e.control_status()?.coverage;
    assert!(
        coverage
            .keys
            .iter()
            .all(|k| k.current && k.copies.len() == 2)
    );
    assert!(coverage.guard_keys.iter().all(|k| k.current));

    let (again, share) = c.copy(&who.keys, &key, who.holder(), &recipient);
    let write = c.rewrap(17, who.node, &signer, again);
    breaks(
        c.cluster
            .engine
            .rewrap_custody(17, who.node, write, share.as_ref()),
        &law::CUSTODIAL_KEY_RECOVERY_ONE_PER_KEY,
    );
    let sealed = wrap(&c);
    breaks(
        c.cluster.engine.rewrap_guard_key(17, 1, sealed.clone()),
        &law::GUARD_KEY_RECOVERY_ONE_PER_KEY,
    );
    assert!(matches!(
        c.cluster.engine.rewrap_guard_key(17, 2, sealed),
        Err(Error::Missing {
            series: GUARD_KEY,
            id: 2
        })
    ));
    assert!(!c.cluster.engine.has_pending_writes());
    c.replays()
}

#[test]
fn a_holder_rewraps_its_key_for_the_current_recipient() -> Result<()> {
    SUITES.into_iter().try_for_each(holder_rewrap)
}

fn root_copies(suite: CustodySuite) -> Result<()> {
    let mut c = Custody::found("root-copies", suite);
    let pending = c.space(10, "first");
    let who = c.custodian(11, 2, vec![all_spaces()]);
    let key = c.mint(12, &who, &pending)?.key.key;
    let leader_key = c.key(Scope::Leader);
    let keys = [leader_key.clone(), key.clone()];
    let ids = [leader_key.id, key.id];
    let guard_key = c.cluster.engine.guard_key()?;
    let from = (c.custody_recipient(), c.guard_recipient());
    let old = (reference(&from.0), reference(&from.1));

    let e = &c.cluster.engine;
    let list = e.recovery_copies(&old.0, &ids, &[1])?;
    assert_eq!(
        list.keys
            .iter()
            .map(|copy| copy.unredacted.key_id)
            .collect::<Vec<_>>(),
        ids
    );
    assert!(list.guard_keys.is_empty());
    let guards = e.recovery_copies(&old.1, &ids, &[1])?;
    assert!(guards.keys.is_empty());
    let [guard_copy] = guards.guard_keys.as_slice() else {
        panic!("one copy of the first guard version");
    };
    assert_eq!(guard_copy.unredacted.guard_key_id, 1);
    assert_eq!(e.recovery_copies(&old.0, &[key.id], &[])?.keys.len(), 1);
    assert!(e.recovery_copies(&old.0, &[99], &[])?.keys.is_empty());
    assert!(e.recovery_copies(&old.1, &[], &[2])?.guard_keys.is_empty());
    let later = WrappingKeyRef {
        recipient_id: old.0.recipient_id,
        version: datamodel::control::EntityVersion(2),
    };
    assert!(e.recovery_copies(&later, &ids, &[1])?.keys.is_empty());

    let retained = &law::CUSTODIAL_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY;
    let retained_guard = &law::GUARD_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY;
    let old_copy = retire::<CustodialKeyRecovery>(list.keys[1].unredacted.id);
    let old_guard = retire::<GuardKeyRecovery>(guard_copy.unredacted.id);
    let retiring = |c: &mut Custody, now: i64, change: &Mutation| {
        let write = c.root_write(now, RETIRE_RECOVERY_COPIES, vec![change.clone()]);
        c.cluster.engine.retire_recovery_copies(now, write)
    };
    breaks(retiring(&mut c, 13, &old_copy), retained);
    breaks(retiring(&mut c, 13, &old_guard), retained_guard);
    let before = c.root_write(13, RETIRE_RECOVERY_COPIES, vec![old_copy.clone()]);

    // No holder rewraps to the intermediate recipients. An interrupted
    // request for them must be refreshed before using the original copies.
    c.replace_recipients(13)?;
    let middle = c.custody_recipient();
    let abandoned = c
        .root
        .rewrap_key_copy(&from.0, &middle, &c.context(&key), &list.keys[1])
        .unwrap();
    let stale_write = c.root_write(13, REWRAP_RECOVERY, vec![unnumbered(abandoned)]);
    let (custody, guard) = c.replace_recipients(14)?;
    stale(c.cluster.engine.rewrap_recovery(15, stale_write));
    assert!(
        c.cluster
            .engine
            .recovery_copies(&reference(&middle), &ids, &[])?
            .keys
            .is_empty()
    );
    let to = (c.custody_recipient(), c.guard_recipient());
    let new = (reference(&to.0), reference(&to.1));
    breaks(retiring(&mut c, 15, &old_copy), retained);
    breaks(retiring(&mut c, 15, &old_guard), retained_guard);
    stale(c.cluster.engine.retire_recovery_copies(15, before));

    let mut fresh: Vec<Mutation> = list
        .keys
        .iter()
        .zip(&keys)
        .map(|(copy, key)| {
            let copy = c
                .root
                .rewrap_key_copy(&from.0, &to.0, &c.context(key), copy);
            unnumbered(copy.unwrap())
        })
        .collect();
    let copy = c
        .root
        .rewrap_guard_copy(&from.1, &to.1, &c.tenant, &guard_key, guard_copy);
    fresh.push(unnumbered_guard(copy.unwrap()));

    let refused = |c: &mut Custody, write| {
        denied(c.cluster.engine.rewrap_recovery(15, write));
    };
    let mut unsigned = c.root_write(15, REWRAP_RECOVERY, fresh.clone());
    unsigned.signature = None;
    refused(&mut c, unsigned);
    let mut altered = c.root_write(15, REWRAP_RECOVERY, fresh.clone());
    altered.mutations.pop();
    refused(&mut c, altered);
    let write = c.root_write(15, RETIRE_RECOVERY_COPIES, fresh.clone());
    refused(&mut c, write);
    let mut numbered = list.keys[0].clone();
    numbered.unredacted.recipient = new.0.clone();
    let write = c.root_write(15, REWRAP_RECOVERY, vec![Mutation::Create(numbered.into())]);
    refused(&mut c, write);
    let write = c.root_write(15, REWRAP_RECOVERY, vec![old_copy.clone()]);
    refused(&mut c, write);
    let write = c.root_write(15, REWRAP_RECOVERY, fresh.clone());
    denied(c.cluster.engine.retire_recovery_copies(15, write));
    assert!(!c.cluster.engine.has_pending_writes());

    let write = c.root_write(15, REWRAP_RECOVERY, fresh.clone());
    c.cluster.engine.rewrap_recovery(15, write)?;
    let block = c.commit();
    assert_eq!(block.writes.len(), 1);
    assert_eq!(block.writes[0].header.author_kind, AuthorKind::Root);
    assert_eq!(block.writes[0].mutations.len(), 3);

    let e = &c.cluster.engine;
    let renewed = e.recovery_copies(&new.0, &ids, &[1])?;
    let renewed_guard = e.recovery_copies(&new.1, &ids, &[1])?;
    assert_eq!(renewed.keys.len(), 2);
    assert_eq!(renewed_guard.guard_keys.len(), 1);
    assert_eq!(e.recovery_copies(&old.0, &ids, &[1])?, list);
    assert_eq!(e.recovery_copies(&old.1, &ids, &[1])?, guards);
    let opened =
        auth::vault::recovered_keys(c.tenant, suite, &renewed.keys, &custody, &to.0, &keys).keys;
    for key in &keys {
        assert_eq!(opened[&key.id].public(), key.public_key().unwrap());
    }
    assert!(
        guard
            .open_guard_copy(&to.1, &c.tenant, &guard_key, &renewed_guard.guard_keys[0])
            .is_some()
    );
    let coverage = e.control_status()?.coverage;
    for covered in &coverage.keys {
        assert_eq!(covered.copies, vec![old.0.clone(), new.0.clone()]);
        assert!(covered.current);
    }
    assert_eq!(
        coverage.guard_keys[0].copies,
        vec![old.1.clone(), new.1.clone()]
    );

    let write = c.root_write(16, REWRAP_RECOVERY, fresh.clone());
    breaks(
        c.cluster.engine.rewrap_recovery(16, write),
        &law::CUSTODIAL_KEY_RECOVERY_ONE_PER_KEY,
    );
    let write = c.root_write(16, REWRAP_RECOVERY, fresh[2..].to_vec());
    breaks(
        c.cluster.engine.rewrap_recovery(16, write),
        &law::GUARD_KEY_RECOVERY_ONE_PER_KEY,
    );
    let current = retire::<CustodialKeyRecovery>(renewed.keys[1].unredacted.id);
    let current_guard = retire::<GuardKeyRecovery>(renewed_guard.guard_keys[0].unredacted.id);
    breaks(retiring(&mut c, 16, &current), retained);
    breaks(retiring(&mut c, 16, &current_guard), retained_guard);
    let both = vec![old_copy.clone(), current.clone()];
    let write = c.root_write(16, RETIRE_RECOVERY_COPIES, both);
    breaks(c.cluster.engine.retire_recovery_copies(16, write), retained);
    let mut unsigned = c.root_write(16, RETIRE_RECOVERY_COPIES, vec![old_copy.clone()]);
    unsigned.signature = None;
    denied(c.cluster.engine.retire_recovery_copies(16, unsigned));
    assert!(!c.cluster.engine.has_pending_writes());

    let retired = vec![
        retire::<CustodialKeyRecovery>(list.keys[0].unredacted.id),
        old_copy,
        old_guard,
    ];
    let write = c.root_write(16, RETIRE_RECOVERY_COPIES, retired);
    c.cluster.engine.retire_recovery_copies(16, write)?;
    c.commit();
    let e = &c.cluster.engine;
    assert!(e.recovery_copies(&old.0, &ids, &[1])?.keys.is_empty());
    assert!(e.recovery_copies(&old.1, &ids, &[1])?.guard_keys.is_empty());
    assert_eq!(e.recovery_copies(&new.0, &ids, &[1])?, renewed);
    assert_eq!(e.records::<CustodialKeyRecovery>()?, renewed.keys);
    assert_eq!(e.records::<GuardKeyRecovery>()?, renewed_guard.guard_keys);
    let coverage = e.control_status()?.coverage;
    for covered in &coverage.keys {
        assert_eq!(covered.copies, vec![new.0.clone()]);
        assert!(covered.current);
    }
    assert_eq!(coverage.guard_keys[0].copies, vec![new.1.clone()]);
    c.replays()
}

#[test]
fn signers_read_rewrap_and_retire_recovery_copies() -> Result<()> {
    SUITES.into_iter().try_for_each(root_copies)
}

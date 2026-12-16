use super::*;

#[test]
fn machine_slots_bind_cluster_recipient_and_purpose() {
    let master = Master::generate(PositiveU32(1), CustodySuite::Standard).unwrap();
    let slots = master.machine_slots([1; 32], 7).unwrap();
    let machine = master.local_file();
    let unlock = |cluster, node, slots: &[SecretKeyslot]| {
        Master::from_machine(cluster, master.suite, node, &machine, slots)
    };
    let opened = unlock([1; 32], 7, &slots).unwrap();
    let secret = master.seal(12, b"primary").unwrap();
    assert_eq!(opened.unseal(12, &secret).unwrap(), b"primary");
    assert!(opened.unseal(13, &secret).is_none());
    assert!(unlock([2; 32], 7, &slots).is_none());
    assert!(unlock([1; 32], 8, &slots).is_none());
    assert!(unlock([1; 32], 7, &slots[..1]).is_none());
    let mut swapped = slots;
    let (first, second) = swapped.split_at_mut(1);
    std::mem::swap(
        &mut first[0].unredacted.purpose,
        &mut second[0].unredacted.purpose,
    );
    assert!(unlock([1; 32], 7, &swapped).is_none());
}

#[test]
fn keeper_seal_authenticates_secret_id_key_and_value_in_both_modes() {
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let master = Master::generate(PositiveU32(1), suite).unwrap();
        let p = (suite == CustodySuite::Tdh2a).then(|| Share::generate(suite).unwrap());
        let c = Share::generate(suite).unwrap();
        let key = c
            .context(p.as_ref(), [2; 32], 7, Some(SpaceNumber(3)), 1)
            .unwrap();
        let parts = custody::encrypt(key.clone(), [1; 32], b"test").unwrap();
        let SecretSealed::CustodialSealed(mut v) = master.protect(6, &parts).unwrap() else {
            panic!()
        };
        assert_eq!(v.key_id, 7);
        assert_eq!(master.unwrap_key(6, key.clone(), &v), Some(parts));
        assert!(master.unwrap_key(7, key.clone(), &v).is_none());
        v.key_id += 1;
        assert!(master.unwrap_key(6, key.clone(), &v).is_none());
        v.key_id -= 1;
        v.encrypted_value.0[0] ^= 1;
        assert!(master.unwrap_key(6, key.clone(), &v).is_none());
        v.encrypted_value.0[0] ^= 1;
        v.wrap_hash[0] ^= 1;
        assert!(master.unwrap_key(6, key, &v).is_none());
    }
}

#[test]
fn recovery_rejects_wrong_code_and_mismatched_points_and_never_reinstalls_old_shares() {
    let suite = CustodySuite::Tdh2a;
    let master = Master::generate(PositiveU32(1), suite).unwrap();
    let c = Share::generate(suite).unwrap();
    let p = Share::generate(suite).unwrap();
    let key = c.context(Some(&p), [1; 32], 1, None, 1).unwrap();
    let assignment = CustodyAssignment {
        id: 1,
        holder: CustodyAssignmentHolder::NodeId(1),
        spaces: CustodyAssignmentSpaces::AllSpaces(AllSpaces {}),
        system: true,
    };
    let old = p.initial_record(&c, &key, assignment.id).unwrap();
    master.keep(p).unwrap();
    master.keep(c).unwrap();
    let (mut copies, code) = master.wrap(key.cluster, 1).unwrap();
    copies
        .custody
        .push(master.recovery(&copies.root, &key, Some(&old)).unwrap());
    let restore = |copies: &datamodel::protocols::PreparedRoot, code: &Credential| {
        Master::restore(
            key.cluster,
            suite,
            copies,
            code,
            std::slice::from_ref(&key.key),
            &assignment,
        )
    };
    assert!(restore(&copies, &Credential(b"wrong".to_vec())).is_none());
    let (fresh, pairs) = restore(&copies, &code).unwrap();
    assert!(fresh.share(old.primary_point).is_none());
    assert!(fresh.share(old.custodian_point).is_none());
    let pair = &pairs[0];
    let c = fresh.share(pair.custodian_point).unwrap();
    let p = fresh.share(pair.primary_point).unwrap();
    assert_eq!(c.context(Some(&p), key.cluster, 1, None, 1).unwrap(), key);
    let datamodel::partitions::unredacted::CustodialKeyRecoveryMaterial::Threshold(t) =
        &mut copies.custody[0].unredacted.material
    else {
        panic!()
    };
    t.primary_point[0] ^= 1;
    assert!(restore(&copies, &code).is_none());
}

#[test]
fn remote_mint_recovers_both_suites_without_the_holder_or_pending_epochs() {
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let cluster = [11; 32];
        let master = Master::generate(PositiveU32(1), suite).unwrap();
        let (mut copies, code) = master.wrap(cluster, 1).unwrap();
        let pending = CustodialKey {
            id: 9,
            space_id: Some(SpaceNumber(11)),
            epoch: PositiveU64(1),
            state: CustodialKeyState::Pending(Pending {}),
        };
        let context = CustodyKeyContext {
            cluster,
            suite,
            key: pending.clone(),
        };
        assert!(custody::encrypt(context.clone(), [0; 32], b"pending").is_none());
        let (primary, offer) = custody::mint_offer(context, &copies.root, 1, 1, 7).unwrap();
        let (holder, expected, proof) =
            accept_mint(&offer, &copies.root, 2, 0, &master.signer()).unwrap();
        let confirmation = proof.evidence().unwrap().confirmation();
        let mut stale = confirmation.clone();
        stale.join_id[0] ^= 1;
        assert!(custody::confirm_mint(&offer, primary.as_ref(), 7, &stale).is_none());
        let (key, pair) =
            custody::confirm_mint(&offer, primary.as_ref(), 7, &confirmation).unwrap();
        assert_eq!(key, expected);
        let recovery = mint_recovery(
            &offer,
            &copies.root,
            &key,
            proof.recovery,
            pair.as_ref(),
            primary.as_ref(),
        )
        .unwrap();
        copies.custody.push(recovery);
        assert!(master.share(holder.public()).is_none());
        drop((holder, primary, master));
        let assignment = CustodyAssignment {
            id: 2,
            holder: CustodyAssignmentHolder::NodeId(1),
            spaces: CustodyAssignmentSpaces::AllSpaces(AllSpaces {}),
            system: true,
        };
        let other = CustodialKey {
            id: 10,
            space_id: Some(SpaceNumber(12)),
            ..pending
        };
        let (restored, pairs) = Master::restore(
            cluster,
            suite,
            &copies,
            &code,
            &[key.key.clone(), other],
            &assignment,
        )
        .unwrap();
        match suite {
            CustodySuite::Standard => {
                assert!(pairs.is_empty());
                assert!(restored.share(key.key.public_key().unwrap()).is_some());
            }
            CustodySuite::Tdh2a => {
                assert_eq!(pairs.len(), 1);
                assert_eq!(pairs[0].key_id, key.key.id);
                assert_ne!(pairs[0].primary_point, pair.unwrap().primary_point);
                let h = restored.share(pairs[0].custodian_point).unwrap();
                let p = restored.share(pairs[0].primary_point).unwrap();
                assert_eq!(
                    h.context(Some(&p), cluster, key.key.id, key.key.space_id, 1)
                        .unwrap(),
                    key
                );
            }
        }
    }
}

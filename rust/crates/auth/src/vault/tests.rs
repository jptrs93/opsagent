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

// backend/lib/founding/founding_test.go holds the same constants: the Go
// release before the migration prepares this material for the Rust primary.
#[test]
fn founding_material_of_the_go_preparation_opens() {
    use ring::signature::KeyPair;
    fn h(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }
    let code =
        Credential(b"AAAAA-BBBBB-CCCCC-DDDDD-EEEEE-FFFFF-GGGGG-HHHHH-IIIII-JJJJJ-KK".to_vec());
    let salt: Vec<u8> = (1..=16).collect();
    let secret = root_secret(&code.0, &salt).unwrap();
    assert_eq!(
        secret.to_vec(),
        h("f08a76657b280d7a93eb1006a7120a421aa00bba5f6e3d38e9f221df228bd2f7")
    );
    let root = RootKey {
        id: 1,
        kdf_salt: NonEmptyBytes(salt),
        recovery_public_key: WrapKey {
            scheme: RecoveryScheme::HpkeX25519,
            public_key: NonEmptyBytes(h(
                "a735fb21b601090034867263fbe027d50df176655930b067e6e73cffd3591038",
            )),
        },
        smk_recovery: SmkRecovery::Symmetric,
        revoked_at: None,
        signing_public_key: h("7e8ec3c54ce04ac0fb8421729caa3eb45f086881311d30c6d35e93b6d89cf4ea")
            .try_into()
            .unwrap(),
    };
    assert!(Master::verifies(&root, &code));
    assert_eq!(
        root.encoded(),
        h(
            "080112100102030405060708090a0b0c0d0e0f101a2408021220a735fb21b601090034867263fbe027d50df176655930b067e6e73cffd3591038200132207e8ec3c54ce04ac0fb8421729caa3eb45f086881311d30c6d35e93b6d89cf4ea"
        )
    );
    assert_eq!(
        root.initial_commitment().to_vec(),
        h("39d5b0bbe354db3b1ec706ad99bd457f533c3a91742ac8eb191887def03c6a9e")
    );
    let founder_key = h("108fdc02578e95e2b21ea3305fab7630d9b79e51ddb860da6d6363c848f3b889");
    assert_eq!(founder(&code).public_key().as_ref(), founder_key);
    assert_eq!(
        node_public_key(&Credential(vec![0x88; 32])).0,
        h("9d5a3b9112312c0b3c0c8188fa560acde63f309b7256d4325df7ebf9fe49661f")
    );
    let leader = h("4d657f4b58b5e220cfa4449355953be6de375987a4d8b6595c7cc232e9caadab");
    let statement = ControlStatement {
        sequence: PositiveU64(1),
        parent: ControlStatementParent::ControlGenesis(ControlGenesis {
            nonce: [0x55; 32],
            root_commitment: root.initial_commitment(),
        }),
        leader: ControlMember {
            node_id: 2,
            signing_public_key: NonEmptyBytes(leader.clone()),
        },
        standbys: vec![],
        policy: ControlPolicy {
            write_trust: WriteTrust::TrustedPrimary,
            root_signing_public_key: NonEmptyBytes(founder_key),
            authorities: vec![],
            promotion_quorum: None,
        },
    };
    let tenant = statement.digest();
    assert_eq!(
        tenant.to_vec(),
        h("2c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a")
    );
    let slot = |purpose, nonce: u8, ciphertext: &str| {
        SecretKeyslot::from(LogicalSecretKeyslot {
            id: 0,
            purpose,
            key_version: PositiveU32(1),
            recipient: SecretKeyslotRecipient::Recovery(Recovery {
                root_key_id: 1,
                wrap: RecoveryWrap::SymmetricWrap(SymmetricWrap {
                    nonce: NonEmptyBytes(vec![nonce; 24]),
                    ciphertext: NonEmptyBytes(h(ciphertext)),
                }),
            }),
        })
    };
    let copies = datamodel::protocols::PreparedRoot {
        root,
        slots: vec![
            slot(
                KeyPurpose::PrimaryMaster,
                0x66,
                "974820ccd2b4d19bdafc3931f320a93b15b52162c5c44c54580b1593721de4547aa5d2da06438e18dff2f40a3e63e7449c7f0ad6616237b89818e1783884de5abb0f5505f384104dfa89fb4b3952f3ba",
            ),
            slot(
                KeyPurpose::Keeper,
                0x77,
                "7b6127d6b9c3d02d882706fcf20ade13b3e8f4a6adba0fe3d605cdfa4e3572bc248bde679698ffe89291f350bf468fca",
            ),
        ],
        custody: vec![],
    };
    let assignment = CustodyAssignment {
        id: 1,
        holder: CustodyAssignmentHolder::NodeId(2),
        spaces: CustodyAssignmentSpaces::AllSpaces(AllSpaces {}),
        system: true,
    };
    let (master, _) = Master::restore(
        tenant,
        CustodySuite::Standard,
        &copies,
        &code,
        &[],
        &assignment,
    )
    .unwrap();
    assert_eq!(master.key.0, vec![0x11; 32]);
    assert_eq!(master.keeper.0, vec![0x22; 32]);
    assert_eq!(master.identity.0, vec![0x44; 32]);
    assert_eq!(master.signing_public_key().0, leader);
}

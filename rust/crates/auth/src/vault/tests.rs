use super::*;
use ::control::{Decision, Error, Founding, Verified};
use custody::RecoverySecret;
use datamodel::{
    control::{
        ControlSignature, EntityVersion, RecipientEntry, RootSigning, SignatureRole,
        SignatureScheme, SigningKey, VerificationLevel, VerificationPolicy, WrappingRecipient,
        WrappingScheme, WriteTrust,
    },
    custody::{Holder, Scope},
    laws,
    protocols::ControlSubmission,
};

const V1: PositiveU32 = PositiveU32(1);
const LEADER: u32 = 1;
const HEAD: [u8; 32] = [9; 32];

fn node_keys(suite: CustodySuite) -> (NodeKeys, GuardKey) {
    let node_keys = NodeKeys::new(Seed::generate().unwrap(), suite);
    let guard = GuardKey {
        id: 1,
        version: V1,
        commitment: Some(node_keys.generate_guard(V1).unwrap()),
    };
    (node_keys, guard)
}

fn root() -> RootKeys {
    RootKeys::of(&Phrase::generate().unwrap())
}

fn recipient(secret: &RecoverySecret, id: u32, version: u32) -> RecipientEntry {
    RecipientEntry {
        version: EntityVersion(version),
        value: WrappingRecipient {
            id,
            wrapping_key: secret.wrapping_key(),
        },
    }
}

pub(crate) fn founded(bundle: &RootBundle, leader: SigningKey) -> Verified {
    let founding = Founding {
        bundle: bundle.clone(),
        leader,
        standbys: vec![],
        leader_entitlement: None,
        verification: VerificationPolicy {
            write_trust: WriteTrust::VerifiedWrites,
            worker_minimum: VerificationLevel::Projection,
            custodian_minimum: VerificationLevel::Entities,
        },
        cluster_ca_fingerprint: [3; 32],
        nonce: [1; 32],
    };
    ::control::genesis(&founding.changes(), &[]).unwrap()
}

fn decision(previous: &Verified, build: impl FnOnce(&mut Decision<'_>)) -> ControlSubmission {
    let mut decision = Decision::new(&previous.state);
    build(&mut decision);
    propose(previous, decision.finish()).unwrap()
}

pub(crate) fn decided(
    previous: &Verified,
    signers: &[RootSigner],
    build: impl FnOnce(&mut Decision<'_>),
) -> Verified {
    let mut submission = decision(previous, build);
    for signer in signers {
        countersign(previous, &mut submission, signer, SignatureRole::Root).unwrap();
    }
    check_submission(previous, &submission)
        .unwrap()
        .accepted
        .unwrap()
}

#[test]
fn guard_seal_authenticates_secret_id_key_and_value_in_both_modes() {
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let (node_keys, _) = node_keys(suite);
        let l = (suite == CustodySuite::Tdh2a).then(|| Share::generate(suite).unwrap());
        let c = Share::generate(suite).unwrap();
        let key = c
            .context(l.as_ref(), [2; 32], 7, Scope::Space(SpaceNumber(3)), 1)
            .unwrap();
        let parts = custody::encrypt(key.clone(), [1; 32], b"test").unwrap();
        assert!(node_keys.protect(6, PositiveU32(2), &parts).is_none());
        let mut v = node_keys.protect(6, V1, &parts).unwrap();
        assert_eq!(v.key_id, 7);
        assert_eq!(v.sealed_dek_wrap.guard_key_version, V1);
        assert_eq!(node_keys.unwrap_key(6, key.clone(), &v), Some(parts));
        assert!(node_keys.unwrap_key(7, key.clone(), &v).is_none());
        v.key_id += 1;
        assert!(node_keys.unwrap_key(6, key.clone(), &v).is_none());
        v.key_id -= 1;
        v.encrypted_value.0[0] ^= 1;
        assert!(node_keys.unwrap_key(6, key.clone(), &v).is_none());
        v.encrypted_value.0[0] ^= 1;
        v.wrap_hash[0] ^= 1;
        assert!(node_keys.unwrap_key(6, key, &v).is_none());
    }
}

#[test]
fn a_node_keeps_only_the_guard_key_its_record_commits_to() {
    let suite = CustodySuite::Standard;
    let cluster = [4; 32];
    let (holder, guard) = node_keys(suite);
    let share = Share::generate(suite).unwrap();
    let key = share.context(None, cluster, 9, Scope::Leader, 1).unwrap();
    let parts = custody::encrypt(key.clone(), [0; 32], b"leader").unwrap();
    let sealed = holder.protect(12, V1, &parts).unwrap();
    let material = holder.guard(V1).unwrap().material.0.clone();

    let other = NodeKeys::new(Seed::generate().unwrap(), suite);
    assert!(!other.holds_guard(&guard));
    assert!(other.unwrap_key(12, key.clone(), &sealed).is_none());
    assert!(!other.keep_guard(&guard, &[7; 32]).unwrap());
    assert!(!other.keep_guard(&guard, &material[..31]).unwrap());
    let unestablished = GuardKey {
        commitment: None,
        ..guard.clone()
    };
    assert!(!other.keep_guard(&unestablished, &material).unwrap());
    assert!(!other.holds_guard(&guard));
    assert!(other.keep_guard(&guard, &material).unwrap());
    assert!(other.holds_guard(&guard));
    assert_eq!(other.unwrap_key(12, key, &sealed), Some(parts));
    let status = other.inventory(&[], &[], std::slice::from_ref(&guard));
    assert_eq!(status.guard_keys, vec![1]);

    let (stranger, _) = node_keys(suite);
    assert!(!stranger.holds_guard(&guard));
    assert!(stranger.inventory(&[], &[], &[guard]).guard_keys.is_empty());
}

fn guard_copy(guard: &GuardKey, to: &RecipientEntry, wrap: SealedCopy) -> GuardKeyRecovery {
    GuardKeyRecovery::from(LogicalGuardKeyRecovery {
        id: 0,
        guard_key_id: guard.id,
        recipient: to.into(),
        wrap,
    })
}

#[test]
fn the_copy_of_a_guard_key_opens_only_under_the_guard_recipient_of_its_cluster() {
    let cluster = [5; 32];
    let (node_keys, guard) = node_keys(CustodySuite::Standard);
    let root = root();
    let to = recipient(&root.guard, 2, 1);
    assert!(
        node_keys
            .guard_copy(&cluster, PositiveU32(2), &to)
            .is_none()
    );
    let copy = guard_copy(
        &guard,
        &to,
        node_keys.guard_copy(&cluster, V1, &to).unwrap(),
    );
    let secret = root.recovery(&to).unwrap();
    assert_eq!(secret.scheme(), WrappingScheme::MlKem768X25519);
    let opened = secret
        .open_guard_copy(&to, &cluster, &guard, &copy)
        .unwrap();
    assert_eq!(guard.commitment, Some(custody::guard_commitment(&opened)));
    assert!(
        secret
            .open_guard_copy(&to, &[6; 32], &guard, &copy)
            .is_none()
    );
    let later = GuardKey {
        version: PositiveU32(2),
        ..guard.clone()
    };
    assert!(
        secret
            .open_guard_copy(&to, &cluster, &later, &copy)
            .is_none()
    );
    for other in [recipient(&root.guard, 3, 1), recipient(&root.guard, 2, 2)] {
        assert!(
            secret
                .open_guard_copy(&other, &cluster, &guard, &copy)
                .is_none()
        );
    }
    assert!(
        root.custody
            .open_guard_copy(&to, &cluster, &guard, &copy)
            .is_none()
    );
    let stranger = self::root();
    assert!(stranger.recovery(&to).is_none());
    assert!(
        stranger
            .guard
            .open_guard_copy(&to, &cluster, &guard, &copy)
            .is_none()
    );
    let own = recipient(&stranger.guard, 2, 1);
    assert!(
        stranger
            .guard
            .open_guard_copy(&own, &cluster, &guard, &copy)
            .is_none()
    );
}

#[test]
fn recovery_copies_open_only_under_their_key_their_recipient_version_and_their_points() {
    let suite = CustodySuite::Tdh2a;
    let (node_keys, _) = node_keys(suite);
    let (leader_keys, _) = self::node_keys(suite);
    let root = root();
    let to = recipient(&root.custody, 1, 1);
    let c = Share::generate(suite).unwrap();
    let l = Share::generate(suite).unwrap();
    let key = c.context(Some(&l), [1; 32], 1, Scope::Ingress, 1).unwrap();
    let pair = l
        .initial_record(&c, &key, Holder::Entitlement(1), HEAD)
        .unwrap();
    assert!(leader_keys.leader_copy(&to, &key, &pair).is_none());
    leader_keys.keep(l).unwrap();
    let supplied = leader_keys.leader_copy(&to, &key, &pair).unwrap();
    let copy = |keys: &NodeKeys| keys.recovery(&to, &key, Some((&pair, supplied.clone())));
    assert!(copy(&node_keys).is_none());
    assert!(copy(&leader_keys).is_none());
    node_keys.keep(c).unwrap();
    assert!(node_keys.recovery(&to, &key, None).is_none());
    let mut copies = vec![copy(&node_keys).unwrap()];
    assert_eq!(copies[0].unredacted.recipient, (&to).into());
    assert_eq!(copies[0].unredacted.id, 0);
    let keys = std::slice::from_ref(&key.key);
    let open = |copies: &[CustodialKeyRecovery], secret: &RecoverySecret, to: &RecipientEntry| {
        recovered_keys(key.cluster, suite, copies, secret, to, keys)
    };
    let unopened = |recovered: Recovered| {
        assert!(recovered.keys.is_empty());
        assert_eq!(recovered.unopened, [0]);
    };
    let stranger = RecoverySecret::generate(WrappingScheme::HpkeX25519).unwrap();
    unopened(open(&copies, &stranger, &to));
    unopened(open(&copies, &stranger, &recipient(&stranger, 1, 1)));
    for other in [
        recipient(&root.custody, 1, 2),
        recipient(&root.custody, 3, 1),
    ] {
        let none = open(&copies, &root.custody, &other);
        assert!(none.keys.is_empty() && none.unopened.is_empty());
    }
    let none = open(&[], &root.custody, &to);
    assert!(none.keys.is_empty() && none.unopened.is_empty());
    let recovered = open(&copies, &root.custody, &to);
    assert!(recovered.unopened.is_empty());
    let shares = recovered.keys;
    assert_eq!(shares.len(), 1);
    assert_eq!(Some(shares[&1].public()), key.key.public_key());
    unopened(recovered_keys(
        [2; 32],
        suite,
        &copies,
        &root.custody,
        &to,
        keys,
    ));
    unopened(recovered_keys(
        key.cluster,
        suite,
        &copies,
        &root.custody,
        &to,
        &[],
    ));
    let datamodel::partitions::unredacted::CustodialKeyRecoveryMaterial::Threshold(t) =
        &mut copies[0].unredacted.material
    else {
        panic!()
    };
    t.leader_point[0] ^= 1;
    unopened(open(&copies, &root.custody, &to));
}

#[test]
fn a_copy_that_does_not_open_leaves_the_other_keys_recovered() {
    let cluster = [5; 32];
    let root = root();
    let to = recipient(&root.custody, 1, 1);
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let (node_keys, _) = node_keys(suite);
        let mut keys = vec![];
        let mut copies = vec![];
        for id in 1..=3 {
            let c = Share::generate(suite).unwrap();
            let l = (suite == CustodySuite::Tdh2a).then(|| Share::generate(suite).unwrap());
            let scope = Scope::Space(SpaceNumber(id));
            let key = c.context(l.as_ref(), cluster, id, scope, 1).unwrap();
            let pair = l.as_ref().map(|l| {
                l.initial_record(&c, &key, Holder::Entitlement(1), HEAD)
                    .unwrap()
            });
            node_keys.keep(c).unwrap();
            if let Some(l) = l {
                node_keys.keep(l).unwrap();
            }
            let supplied = pair
                .as_ref()
                .map(|pair| (pair, node_keys.leader_copy(&to, &key, pair).unwrap()));
            let mut copy = node_keys.recovery(&to, &key, supplied).unwrap();
            copy.unredacted.id = 10 + id;
            copies.push(copy);
            keys.push(key.key);
        }
        // The copy of key 2 is the copy of key 1 under its name, a fourth
        // names a key that the holder was not given, and a fifth is for
        // another version of the recipient.
        copies[1] = copies[0].clone();
        copies[1].unredacted.id = 12;
        copies[1].unredacted.key_id = 2;
        let mut stray = copies[2].clone();
        stray.unredacted.id = 14;
        stray.unredacted.key_id = 9;
        let mut older = copies[2].clone();
        older.unredacted.id = 15;
        older.unredacted.recipient.version.0 = 2;
        copies.extend([stray, older]);
        let recovered = recovered_keys(cluster, suite, &copies, &root.custody, &to, &keys);
        assert_eq!(recovered.unopened, [12, 14]);
        assert_eq!(recovered.keys.keys().copied().collect::<Vec<_>>(), [1, 3]);
        for key in [&keys[0], &keys[2]] {
            assert_eq!(Some(recovered.keys[&key.id].public()), key.public_key());
        }
    }
}

#[test]
fn the_holder_of_an_old_phrase_seals_its_copies_to_the_recipient_of_a_new_one() {
    let cluster = [21; 32];
    let (old, new) = (root(), root());
    let from = recipient(&old.custody, 1, 1);
    let to = recipient(&new.custody, 1, 2);
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let (node_keys, _) = node_keys(suite);
        let c = Share::generate(suite).unwrap();
        let l = (suite == CustodySuite::Tdh2a).then(|| Share::generate(suite).unwrap());
        let scope = Scope::Space(SpaceNumber(4));
        let key = c.context(l.as_ref(), cluster, 6, scope, 2).unwrap();
        let pair = l.as_ref().map(|l| {
            l.initial_record(&c, &key, Holder::Entitlement(1), HEAD)
                .unwrap()
        });
        node_keys.keep(c).unwrap();
        if let Some(l) = l {
            node_keys.keep(l).unwrap();
        }
        let supplied = |to| {
            let pair = pair.as_ref()?;
            Some((pair, node_keys.leader_copy(to, &key, pair).unwrap()))
        };
        let copy = node_keys.recovery(&from, &key, supplied(&from)).unwrap();
        let open = |keys: &RootKeys, at: &RecipientEntry, copy: &CustodialKeyRecovery| {
            keys.recovery(at)?.open_key_copy(at, &key, copy)
        };
        assert!(open(&new, &to, &copy).is_none());
        assert!(new.rewrap_key_copy(&from, &to, &key, &copy).is_none());
        assert!(old.rewrap_key_copy(&to, &to, &key, &copy).is_none());
        let rewrapped = old.rewrap_key_copy(&from, &to, &key, &copy).unwrap();
        assert_eq!(rewrapped.unredacted.recipient, (&to).into());
        assert_eq!(rewrapped.unredacted.id, 0);
        assert!(open(&old, &from, &rewrapped).is_none());
        let (custodian, leader) = open(&new, &to, &rewrapped).unwrap();
        let (was, was_leader) = open(&old, &from, &copy).unwrap();
        assert_eq!(custodian.public(), was.public());
        assert_eq!(leader.map(|l| l.public()), was_leader.map(|l| l.public()));
        let keys = std::slice::from_ref(&key.key);
        let both = [copy, rewrapped];
        for (keys_of, at) in [(&old, &from), (&new, &to)] {
            let whole = recovered_keys(cluster, suite, &both, &keys_of.custody, at, keys);
            assert!(whole.unopened.is_empty());
            assert_eq!(Some(whole.keys[&6].public()), key.key.public_key());
        }
        let direct = node_keys.recovery(&to, &key, supplied(&to)).unwrap();
        assert!(open(&new, &to, &direct).is_some());
    }

    let (node_keys, guard) = node_keys(CustodySuite::Standard);
    let from = recipient(&old.guard, 2, 1);
    let to = recipient(&new.guard, 2, 2);
    let wrap = node_keys.guard_copy(&cluster, V1, &from).unwrap();
    let copy = guard_copy(&guard, &from, wrap);
    assert!(
        new.rewrap_guard_copy(&from, &to, &cluster, &guard, &copy)
            .is_none()
    );
    let rewrapped = old
        .rewrap_guard_copy(&from, &to, &cluster, &guard, &copy)
        .unwrap();
    assert_eq!(rewrapped.unredacted.recipient, (&to).into());
    assert!(
        old.guard
            .open_guard_copy(&from, &cluster, &guard, &rewrapped)
            .is_none()
    );
    let opened = new
        .recovery(&to)
        .unwrap()
        .open_guard_copy(&to, &cluster, &guard, &rewrapped)
        .unwrap();
    assert_eq!(guard.commitment, Some(custody::guard_commitment(&opened)));
}

fn pending(cluster: [u8; 32], suite: CustodySuite, id: u64, space: u64) -> CustodyKeyContext {
    CustodyKeyContext {
        cluster,
        suite,
        key: CustodialKey {
            id,
            scope: Scope::Space(SpaceNumber(space)).into(),
            epoch: PositiveU64(1),
            state: CustodialKeyState::Pending(Pending {}),
        },
    }
}

#[test]
fn remote_mint_recovers_both_suites_without_the_holder_or_pending_epochs() {
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let cluster = [11; 32];
        let (node_keys, _) = node_keys(suite);
        let root = root();
        let to = recipient(&root.custody, 1, 1);
        let context = pending(cluster, suite, 9, 11);
        assert!(custody::encrypt(context.clone(), [0; 32], b"pending").is_none());
        let (leader, offer) = custody::mint_offer(
            context,
            &to,
            LEADER,
            EntityVersion(1),
            Holder::Entitlement(7),
        )
        .unwrap();
        let (holder, expected, proof) =
            accept_mint(&offer, &to, HEAD, 2, 0, &node_keys.signer()).unwrap();
        let confirmation = proof.evidence().unwrap().confirmation();
        let mut stale = confirmation.clone();
        stale.join_id[0] ^= 1;
        let confirm = |c| custody::confirm_mint(&offer, leader.as_ref(), c, HEAD);
        assert!(confirm(&stale).is_none());
        let (key, pair) = confirm(&confirmation).unwrap();
        assert_eq!(key, expected);
        let copy = mint_recovery(
            &offer,
            &to,
            &key,
            proof.recovery,
            pair.as_ref(),
            leader.as_ref(),
        )
        .unwrap();
        assert!(node_keys.share(holder.public()).is_none());
        drop((holder, leader, node_keys));
        let other = pending(cluster, suite, 10, 12).key;
        let shares = recovered_keys(
            cluster,
            suite,
            &[copy],
            &root.custody,
            &to,
            &[key.key.clone(), other],
        )
        .keys;
        assert_eq!(shares.len(), 1);
        let whole = &shares[&key.key.id];
        assert_eq!(Some(whole.public()), key.key.public_key());
        assert_eq!(pair.is_some(), suite == CustodySuite::Tdh2a);
    }
}

#[test]
fn a_mint_offer_that_names_another_recipient_or_another_version_of_it_is_refused() {
    use sha2::{Digest, Sha256};
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let cluster = [12; 32];
        let (node_keys, _) = node_keys(suite);
        let signer = node_keys.signer();
        let root = root();
        let to = recipient(&root.custody, 1, 1);
        let later = recipient(&root.custody, 1, 2);
        let another = recipient(&root.custody, 3, 1);
        let stranger = recipient(
            &RecoverySecret::generate(WrappingScheme::HpkeX25519).unwrap(),
            1,
            1,
        );
        let (leader, offer) = custody::mint_offer(
            pending(cluster, suite, 9, 11),
            &to,
            LEADER,
            EntityVersion(1),
            Holder::Entitlement(7),
        )
        .unwrap();
        assert_eq!(offer.terms.recovery_recipient, (&to).into());
        assert_eq!(
            offer.terms.recovery_key_hash,
            <[u8; 32]>::from(Sha256::digest(&to.value.wrapping_key.public_key))
        );
        for other in [&later, &another, &stranger] {
            assert!(accept_mint(&offer, other, HEAD, 2, 0, &signer).is_none());
        }
        let mut version = offer.clone();
        version.terms.recovery_recipient = (&later).into();
        let mut id = offer.clone();
        id.terms.recovery_recipient = (&another).into();
        let mut hash = offer.clone();
        hash.terms.recovery_key_hash[0] ^= 1;
        for changed in [&version, &id, &hash] {
            assert!(accept_mint(changed, &to, HEAD, 2, 0, &signer).is_none());
        }
        let (_, _, proof) = accept_mint(&offer, &to, HEAD, 2, 0, &signer).unwrap();
        let (key, pair) = custody::confirm_mint(
            &offer,
            leader.as_ref(),
            &proof.evidence().unwrap().confirmation(),
            HEAD,
        )
        .unwrap();
        let copy = |offer, to| {
            mint_recovery(
                offer,
                to,
                &key,
                proof.recovery.clone(),
                pair.as_ref(),
                leader.as_ref(),
            )
        };
        assert!(copy(&offer, &later).is_none());
        assert!(copy(&offer, &another).is_none());
        assert!(copy(&offer, &stranger).is_none());
        assert!(copy(&version, &to).is_none());
        assert!(copy(&id, &to).is_none());
        assert!(copy(&hash, &to).is_none());
        assert!(copy(&offer, &to).is_some());
    }
}

#[test]
fn a_replacement_seed_adopts_the_guard_versions_and_shares_of_the_old_one() {
    let cluster = [13; 32];
    let entitlement = 3;
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let (old, guard) = node_keys(suite);
        let c = Share::generate(suite).unwrap();
        let l = (suite == CustodySuite::Tdh2a).then(|| Share::generate(suite).unwrap());
        let key = c
            .context(l.as_ref(), cluster, 9, Scope::Ingress, 1)
            .unwrap();
        let pairs: Vec<_> = l
            .iter()
            .map(|l| {
                l.initial_record(&c, &key, Holder::Entitlement(entitlement), HEAD)
                    .unwrap()
            })
            .collect();
        let point = c.public();
        let parts = custody::encrypt(key.clone(), [1; 32], b"kept").unwrap();
        let sealed = old.protect(4, V1, &parts).unwrap();
        let keys = std::slice::from_ref(&key.key);
        let guards = std::slice::from_ref(&guard);
        let adopt = |new: &NodeKeys, guards: &[GuardKey], entitlement| {
            new.adopt(&old, guards, keys, &pairs, entitlement)
        };

        let early = NodeKeys::new(Seed::generate().unwrap(), suite);
        if suite == CustodySuite::Tdh2a {
            assert!(adopt(&early, guards, Some(entitlement)).is_none());
        }
        old.keep(c).unwrap();
        if let Some(l) = l {
            old.keep(l).unwrap();
        }
        let wrong = GuardKey {
            commitment: Some([8; 32]),
            ..guard.clone()
        };
        let missing = GuardKey {
            id: 2,
            version: PositiveU32(2),
            commitment: Some([8; 32]),
        };
        for refused in [wrong, missing] {
            let new = NodeKeys::new(Seed::generate().unwrap(), suite);
            let guards = [guard.clone(), refused];
            assert!(adopt(&new, &guards, Some(entitlement)).is_none());
        }
        let new = NodeKeys::new(Seed::generate().unwrap(), suite);
        assert!(!new.holds_guard(&guard));
        adopt(&new, guards, Some(entitlement)).unwrap();
        assert_ne!(new.signing_key(), old.signing_key());
        assert!(new.holds_guard(&guard));
        assert!(new.share(point).is_some());
        for pair in &pairs {
            assert!(new.share(pair.leader_point).is_some());
        }
        assert_eq!(new.unwrap_key(4, key.clone(), &sealed), Some(parts));
        assert_eq!(
            new.inventory(keys, &pairs, guards),
            old.inventory(keys, &pairs, guards)
        );
        if suite == CustodySuite::Tdh2a {
            let other = NodeKeys::new(Seed::generate().unwrap(), suite);
            adopt(&other, guards, Some(entitlement + 1)).unwrap();
            assert!(other.share(pairs[0].leader_point).is_some());
            assert!(other.share(point).is_none());
        }
    }
}

fn leader_key() -> SigningKey {
    Seed::generate().unwrap().principal_key()
}

fn roots() -> ([RootKeys; 3], RootBundle) {
    let keys = [root(), root(), root()];
    let bundle = root_bundle(
        keys.iter().map(RootKeys::signing_key).collect(),
        2,
        keys[0].custody.wrapping_key(),
        keys[0].guard.wrapping_key(),
    );
    (keys, bundle)
}

fn signed(bundle: &RootBundle, signers: &[&RootSigner]) -> RootBundleFile {
    let mut file = RootBundleFile {
        bundle: bundle.clone(),
        signatures: vec![],
    };
    for signer in signers {
        signer.sign_bundle(&mut file).unwrap();
    }
    file
}

#[test]
fn a_founding_decision_is_unsigned_and_a_successor_is_signed_by_the_root() {
    let root = root();
    let current = founded(&root.bundle(), leader_key());
    assert_eq!(current.cluster_id, current.control_head);
    let signer = root.signer(&current.state).unwrap();
    assert_eq!(signer.id, 1);
    assert_eq!(
        ::control::root_signers(&current.state).collect::<Vec<_>>(),
        vec![&signer.public()]
    );

    let unchanged = Decision::new(&current.state).finish();
    assert!(propose(&current, unchanged).is_err());
    let mut submission = decision(&current, |d| d.set_ca_fingerprint([4; 32]));
    assert_eq!(submission.control_seq, EntityVersion(2));
    let waiting = check_submission(&current, &submission).unwrap();
    assert!(waiting.accepted.is_none());
    let head = waiting.candidate.control_head;
    assert_ne!(head, current.control_head);

    let stranger = self::root();
    assert!(stranger.signer(&current.state).is_none());
    let outside = RootSigner::new(1, stranger.signing.clone());
    let unnamed = RootSigner::new(9, root.signing.clone());
    for (signer, role, refused) in [
        (
            &outside,
            SignatureRole::Root,
            Error::Access(&laws::CONTROL_WRITE_VALID_SIGNATURES),
        ),
        (
            &unnamed,
            SignatureRole::Root,
            Error::Access(&laws::CONTROL_WRITE_ROOT_SIGNATURE_NEEDS_SIGNER),
        ),
        (
            &signer,
            SignatureRole::IncomingRoot,
            Error::Law(&laws::CONTROL_WRITE_AUTHORISING_SIGNATURE),
        ),
        (
            &signer,
            SignatureRole::Grantee,
            Error::Law(&laws::CONTROL_WRITE_DELEGATED_CHANGES),
        ),
    ] {
        assert_eq!(
            countersign(&current, &mut submission, signer, role),
            Err(refused)
        );
    }
    assert!(submission.write.signatures.is_empty());
    let mut forged = submission.clone();
    forged
        .write
        .signatures
        .push(outside.sign_head(&head, SignatureRole::Root));
    assert_eq!(
        check_submission(&current, &forged),
        Err(Error::Access(&laws::CONTROL_WRITE_VALID_SIGNATURES))
    );
    let mut elsewhere = submission.clone();
    elsewhere
        .write
        .signatures
        .push(signer.sign_head(&current.control_head, SignatureRole::Root));
    assert_eq!(
        check_submission(&current, &elsewhere),
        Err(Error::Access(&laws::CONTROL_WRITE_VALID_SIGNATURES))
    );

    let signed = countersign(&current, &mut submission, &signer, SignatureRole::Root).unwrap();
    assert_eq!(
        submission.write.signatures,
        vec![ControlSignature {
            principal_id: 1,
            role: SignatureRole::Root,
            signature: signer.sign(&head),
        }]
    );
    assert_eq!(check_submission(&current, &submission), Ok(signed.clone()));
    let next = signed.accepted.unwrap();
    assert_eq!((next.control_seq, next.control_head), (2, head));
    assert_eq!(next.cluster_id, current.cluster_id);
    assert_eq!(
        next.state.cluster_identity.value.cluster_ca_fingerprint,
        [4; 32]
    );
    assert_eq!(check_submission(&next, &submission), Err(Error::Stale));
    assert_eq!(
        countersign(&next, &mut submission, &signer, SignatureRole::Root),
        Err(Error::Stale)
    );
}

#[test]
fn a_decision_of_a_threshold_root_collects_the_signature_of_each_signer_once() {
    let (keys, bundle) = roots();
    let current = founded(&bundle, leader_key());
    let [a, b, c] = keys.each_ref().map(|k| k.signer(&current.state).unwrap());
    assert_eq!([a.id, b.id, c.id], [1, 2, 3]);
    let mut submission = decision(&current, |d| d.set_ca_fingerprint([4; 32]));
    let mut sign = |signer: &RootSigner, role| {
        countersign(&current, &mut submission, signer, role).map(|checked| checked.accepted)
    };

    assert_eq!(sign(&c, SignatureRole::Root), Ok(None));
    assert_eq!(
        sign(&c, SignatureRole::Root),
        Err(Error::Law(&laws::CONTROL_WRITE_DISTINCT_SIGNERS))
    );
    let misnamed = RootSigner::new(2, root().signing.clone());
    assert_eq!(
        sign(&misnamed, SignatureRole::Root),
        Err(Error::Access(&laws::CONTROL_WRITE_VALID_SIGNATURES))
    );
    assert_eq!(
        sign(&a, SignatureRole::IncomingRoot),
        Err(Error::Access(
            &laws::CONTROL_WRITE_INCOMING_NEEDS_ROOT_CHANGE
        ))
    );
    let next = sign(&a, SignatureRole::Root).unwrap().unwrap();
    assert_eq!(sign(&b, SignatureRole::Root), Ok(Some(next)));
    assert_eq!(
        submission
            .write
            .signatures
            .iter()
            .map(|s| s.principal_id)
            .collect::<Vec<_>>(),
        vec![3, 1, 2]
    );
}

#[test]
fn a_change_of_the_root_takes_the_signatures_of_the_incoming_root() {
    let (keys, bundle) = roots();
    let current = founded(&bundle, leader_key());
    let [a, b, c] = keys.each_ref().map(|k| k.signer(&current.state).unwrap());
    let fresh = root();
    let mut submission = decision(&current, |d| {
        let id = d.create_principal(fresh.signing_key());
        d.set_root_signing(RootSigning {
            signers: vec![a.id, id],
            threshold: 2,
        });
    });
    let incoming = check_submission(&current, &submission)
        .unwrap()
        .candidate
        .state;
    let d = fresh.signer(&incoming).unwrap();
    assert_eq!(d.id, 5);
    assert!(fresh.signer(&current.state).is_none());
    let sign = |s: &mut ControlSubmission, signer: &RootSigner, role| {
        countersign(&current, s, signer, role).map(|checked| checked.accepted)
    };

    assert_eq!(
        sign(&mut submission, &d, SignatureRole::IncomingRoot),
        Err(Error::Law(&laws::CONTROL_WRITE_AUTHORISING_SIGNATURE))
    );
    assert_eq!(sign(&mut submission, &b, SignatureRole::Root), Ok(None));
    assert_eq!(
        sign(&mut submission, &d, SignatureRole::Root),
        Err(Error::Access(
            &laws::CONTROL_WRITE_ROOT_SIGNATURE_NEEDS_SIGNER
        ))
    );
    assert_eq!(
        sign(&mut submission, &b, SignatureRole::IncomingRoot),
        Err(Error::Access(&laws::CONTROL_WRITE_INCOMING_NEEDS_SIGNER))
    );
    assert_eq!(
        sign(&mut submission, &d, SignatureRole::IncomingRoot),
        Ok(None)
    );
    let mut forged = submission.clone();
    forged.write.signatures[1].signature[0] ^= 1;
    assert_eq!(
        check_submission(&current, &forged),
        Err(Error::Access(&laws::CONTROL_WRITE_VALID_SIGNATURES))
    );
    assert_eq!(
        sign(&mut forged, &c, SignatureRole::Root),
        Err(Error::Access(&laws::CONTROL_WRITE_VALID_SIGNATURES))
    );
    assert_eq!(sign(&mut submission, &c, SignatureRole::Root), Ok(None));
    let next = sign(&mut submission, &a, SignatureRole::IncomingRoot)
        .unwrap()
        .unwrap();
    assert_eq!(
        ::control::root_signers(&next.state)
            .map(|s| s.id)
            .collect::<Vec<_>>(),
        vec![a.id, d.id]
    );
    assert!(keys[1].signer(&next.state).is_none());
    assert_eq!(fresh.signer(&next.state).unwrap().id, d.id);
}

#[test]
fn a_bundle_file_holds_one_signature_of_every_signer() {
    let (keys, bundle) = roots();
    let signers = [1, 2, 3].map(|id| RootSigner::new(id, keys[id as usize - 1].signing.clone()));
    let [a, b, c] = &signers;
    assert_eq!(
        bundle.signers,
        signers.each_ref().map(RootSigner::public).to_vec()
    );
    assert_eq!((bundle.custody.id, bundle.guard.id), (1, 2));
    assert_eq!(bundle.threshold, 2);

    let file = signed(&bundle, &[c, a, b]);
    assert_eq!(
        file.signatures
            .iter()
            .map(|s| s.signer_id)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert_eq!(verify_bundle_file(&file), Ok(&bundle));
    let proof = Err(&laws::ROOT_BUNDLE_FILE_PROOF_OF_SIGNING_KEYS);
    let mut partial = signed(&bundle, &[a, b]);
    assert_eq!(verify_bundle_file(&partial), proof);
    assert!(a.sign_bundle(&mut partial).is_none());
    let stranger = RootSigner::new(3, root().signing.clone());
    assert!(stranger.sign_bundle(&mut partial).is_none());
    assert!(
        RootSigner::new(4, keys[2].signing.clone())
            .sign_bundle(&mut partial)
            .is_none()
    );
    let mut repeated = partial.clone();
    repeated.signatures.push(partial.signatures[0].clone());
    assert_eq!(verify_bundle_file(&repeated), proof);
    let mut renamed = repeated.clone();
    renamed.signatures[2].signer_id = 3;
    assert_eq!(verify_bundle_file(&renamed), proof);
    let mut unsigned = file.clone();
    unsigned.signatures.clear();
    assert_eq!(verify_bundle_file(&unsigned), proof);
    let mut other = file.clone();
    other.bundle.signers[0].signing_key = root().signing_key();
    assert_eq!(verify_bundle_file(&other), proof);
    let mut retargeted = file.clone();
    retargeted.bundle.custody.wrapping_key = root().custody.wrapping_key();
    assert_eq!(verify_bundle_file(&retargeted), proof);

    let refused = |change: &dyn Fn(&mut RootBundle)| {
        let mut bundle = bundle.clone();
        change(&mut bundle);
        verify_bundle_file(&signed(&bundle, &[])).unwrap_err()
    };
    assert_eq!(refused(&|b| b.threshold = 4), &laws::ROOT_BUNDLE_REACHABLE);
    assert_eq!(refused(&|b| b.threshold = 0), &laws::ROOT_BUNDLE_REACHABLE);
    assert_eq!(
        refused(&|b| b.signers[2].signing_key = b.signers[0].signing_key.clone()),
        &laws::ROOT_BUNDLE_DISTINCT_SIGNERS
    );
    assert_eq!(
        refused(&|b| std::mem::swap(&mut b.custody.wrapping_key, &mut b.guard.wrapping_key)),
        &laws::ROOT_BUNDLE_RECIPIENT_SCHEMES
    );
    for change in [
        (&|b: &mut RootBundle| b.signers[1].id = 4) as &dyn Fn(&mut RootBundle),
        &|b| b.signers.swap(0, 1),
        &|b| b.custody.id = 2,
        &|b| b.guard.id = 3,
    ] {
        assert_eq!(refused(change), &laws::ROOT_BUNDLE_FOUNDING_IDS);
    }

    let founded = founded(&bundle, leader_key());
    assert_eq!(
        ::control::root_signers(&founded.state)
            .cloned()
            .collect::<Vec<_>>(),
        bundle.signers
    );
    assert_eq!(founded.state.root_signing.value.threshold, 2);
    let custody = ::control::custody_recipient(&founded.state);
    let guard = ::control::guard_recipient(&founded.state);
    assert_eq!(
        (&custody.value, &guard.value),
        (&bundle.custody, &bundle.guard)
    );
    assert_eq!(
        (custody.version, guard.version),
        (EntityVersion(1), EntityVersion(1))
    );
    assert_eq!(
        keys[0].recovery(custody).unwrap().scheme(),
        WrappingScheme::HpkeX25519
    );
    assert_eq!(
        keys[0].recovery(guard).unwrap().scheme(),
        WrappingScheme::MlKem768X25519
    );
    assert!(keys[1].recovery(custody).is_none());

    let sole = keys[0].bundle_file();
    assert_eq!(verify_bundle_file(&sole), Ok(&keys[0].bundle()));
    assert_eq!(sole.bundle.signers, vec![a.public()]);
    assert_eq!(sole.bundle.threshold, 1);
}

#[test]
fn one_phrase_gives_the_same_signer_and_recipient_keys_each_time() {
    let phrase = Phrase::generate().unwrap();
    let again = Phrase::parse(&phrase.words()).unwrap();
    let (first, second) = (RootKeys::of(&phrase), RootKeys::of(&again));
    assert_eq!(first.signing_key(), second.signing_key());
    assert_eq!(first.signing_key().scheme, SignatureScheme::Ed25519);
    assert_eq!(first.custody.wrapping_key(), second.custody.wrapping_key());
    assert_eq!(first.guard.wrapping_key(), second.guard.wrapping_key());
    assert_eq!(first.bundle(), second.bundle());
    assert_eq!(
        ::control::root_bundle_digest(&first.bundle()),
        ::control::root_bundle_digest(&second.bundle())
    );
    let state = founded(&first.bundle(), leader_key()).state;
    assert_eq!(second.signer(&state).unwrap().id, 1);
    let to = ::control::custody_recipient(&state);
    assert_eq!(
        second.recovery(to).unwrap().wrapping_key(),
        to.value.wrapping_key
    );
    let other = root();
    assert_ne!(other.signing_key(), first.signing_key());
    assert_ne!(other.custody.wrapping_key(), first.custody.wrapping_key());
    assert_ne!(other.guard.wrapping_key(), first.guard.wrapping_key());
}

#[test]
fn a_decision_gives_a_recipient_its_next_key_and_the_old_copies_keep_their_version() {
    let cluster = [31; 32];
    let root = root();
    let current = founded(&root.bundle(), leader_key());
    let signers = [root.signer(&current.state).unwrap()];
    let from = ::control::custody_recipient(&current.state).clone();
    let (secret, next_key) = generate_wrapping_key(WrappingScheme::HpkeX25519).unwrap();
    let held = RecoverySecret::new(WrappingScheme::HpkeX25519, secret);
    assert_eq!(held.wrapping_key(), next_key);
    assert!(custody::valid_key(&next_key));
    let next = decided(&current, &signers, |d| {
        d.replace_recipient_key(from.value.id, next_key.clone())
    });
    let to = ::control::custody_recipient(&next.state).clone();
    assert_eq!((to.value.id, to.version), (from.value.id, EntityVersion(2)));
    assert_eq!(to.value.wrapping_key, next_key);
    assert!(root.recovery(&to).is_none());
    assert!(root.recovery(&from).is_some());

    let suite = CustodySuite::Standard;
    let (node_keys, _) = node_keys(suite);
    let share = Share::generate(suite).unwrap();
    let key = share.context(None, cluster, 2, Scope::Ingress, 1).unwrap();
    node_keys.keep(share).unwrap();
    let copy = node_keys.recovery(&from, &key, None).unwrap();
    assert!(held.open_key_copy(&to, &key, &copy).is_none());
    assert!(root.custody.open_key_copy(&to, &key, &copy).is_none());
    let rewrapped = root.rewrap_key_copy(&from, &to, &key, &copy).unwrap();
    assert!(held.open_key_copy(&to, &key, &rewrapped).is_some());
    assert!(root.custody.open_key_copy(&from, &key, &copy).is_some());
}

#[test]
fn a_request_of_a_signer_of_the_root_verifies_under_its_principal() {
    use datamodel::{
        authority::{recovery_copies_digest, root_admins_digest, root_recovery_digest},
        protocols::{ClusterCaOffer, ClusterCaRequest, CustodyRestoreRequest, KeyChallenge},
    };
    let (keys, bundle) = roots();
    let leader = Seed::generate().unwrap();
    let current = founded(&bundle, leader.principal_key());
    let state = &current.state;
    let cluster = current.cluster_id;
    let signer = keys[1].signer(state).unwrap();
    let verifies = |id: u32, digest: &[u8; 32], signature: &[u8; 64]| {
        ::control::root_signers(state)
            .find(|s| s.id == id)
            .is_some_and(|s| verify_control_key(&s.signing_key, digest, signature))
    };

    let challenge = KeyChallenge {
        tenant: cluster,
        challenge: [6; 32],
    };
    let digests = [
        root_admins_digest(&challenge),
        root_recovery_digest(&challenge),
        recovery_copies_digest(&challenge),
    ];
    for digest in &digests {
        let answer = signer.answer(digest, None);
        assert_eq!(answer.signer_id, 2);
        assert!(verifies(answer.signer_id, digest, &answer.signature));
        assert!(!verifies(1, digest, &answer.signature));
        for other in digests.iter().filter(|other| *other != digest) {
            assert!(!verifies(answer.signer_id, other, &answer.signature));
        }
    }

    let mut request = ClusterCaRequest {
        control_head: current.control_head,
        nonce: [7; 32],
        signer_id: signer.id,
        signature: [0; 64],
    };
    let asked = request.digest(&cluster);
    request.signature = signer.sign(&asked);
    assert!(verifies(request.signer_id, &asked, &request.signature));
    let mut elsewhere = request.clone();
    elsewhere.control_head = [8; 32];
    assert!(!verifies(
        2,
        &elsewhere.digest(&cluster),
        &request.signature
    ));
    let mut offer = ClusterCaOffer {
        fingerprint: [9; 32],
        signature: [0; 64],
    };
    let digest = offer.digest(&asked);
    offer.signature = leader.signer().sign(&digest).as_ref().try_into().unwrap();
    let leader = ::control::leader(state);
    assert!(valid_ca_offer(&offer, &asked, leader));
    assert!(!valid_ca_offer(&offer, &[1; 32], leader));
    assert!(!valid_ca_offer(&offer, &asked, &signer.public()));
    offer.fingerprint[0] ^= 1;
    assert!(!valid_ca_offer(&offer, &asked, leader));

    let mut restore = CustodyRestoreRequest {
        control_head: current.control_head,
        principal_id: leader.id,
        transfers: vec![],
        nonce: [7; 32],
        signer_id: signer.id,
        signature: [0; 64],
    };
    restore.signature = signer.sign(&restore.digest(&cluster));
    assert!(verifies(
        restore.signer_id,
        &restore.digest(&cluster),
        &restore.signature
    ));
    restore.principal_id += 1;
    assert!(!verifies(
        restore.signer_id,
        &restore.digest(&cluster),
        &restore.signature
    ));
}

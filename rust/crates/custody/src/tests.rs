use super::*;
use datamodel::{
    control::{EntityVersion, RecipientEntry, WrappingRecipient, WrappingScheme},
    custody::{Holder, Scope},
    entities::core::{CustodianPair, PositiveU32, SecretRef, SpaceNumber},
};
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};

const LEADER: u32 = 1;
const CUSTODIAN: u32 = 7;
const ENTITLEMENT: u32 = 3;
const HEAD: Hash = [9; 32];
const LATER: Hash = [10; 32];

fn fixture() -> (Share, Share, CustodyKeyContext) {
    let space = Scope::Space(SpaceNumber(1));
    let l = Share::generate(Tdh2a).unwrap();
    let c = Share::generate(Tdh2a).unwrap();
    let key = c.context(Some(&l), [4; 32], 1, space, 1).unwrap();
    (l, c, key)
}

fn pair(id: u64) -> CustodySource {
    CustodySource {
        holder: CustodySourceHolder::CustodianPairId(id),
    }
}

fn signer(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

fn sign(key: &Ed25519KeyPair) -> impl Fn(&Hash) -> [u8; 64] {
    |digest| key.sign(digest).as_ref().try_into().unwrap()
}

fn verifies(key: &Ed25519KeyPair, c: &ReleaseContribution, digest: &Hash) -> bool {
    UnparsedPublicKey::new(&ED25519, key.public_key())
        .verify(digest, &c.signature)
        .is_ok()
}

fn signed(
    leader: &Ed25519KeyPair,
    custodian: &Ed25519KeyPair,
) -> impl Fn(&CustodyKeyContext, &ReleaseContribution, &Hash) -> bool {
    move |_, c, digest| match c.role {
        ShareRole::Leader => c.author == LEADER && verifies(leader, c, digest),
        ShareRole::Custodian => c.author == CUSTODIAN && verifies(custodian, c, digest),
    }
}

#[test]
fn suites_reject_each_others_material_wraps_and_join_proofs() {
    let (leader, holder, threshold) = fixture();
    let standard = Share::generate(Standard).unwrap();
    let standalone = standard
        .context(None, threshold.cluster, 1, Scope::Space(SpaceNumber(1)), 1)
        .unwrap();
    assert!(Share::restore(Tdh2a, &standard.material()).is_none());
    assert!(Share::restore(Standard, &holder.material()).is_none());
    assert!(
        standard
            .context(Some(&leader), threshold.cluster, 1, Scope::Ingress, 1)
            .is_none()
    );
    assert!(
        holder
            .context(None, threshold.cluster, 1, Scope::Ingress, 1)
            .is_none()
    );

    for (key, other, share) in [(threshold, Standard, holder), (standalone, Tdh2a, standard)] {
        let mut parts = encrypt(key.clone(), [1; 32], b"value").unwrap();
        assert!(valid(&parts));
        assert_eq!(parts.wrap.second.is_some(), key.suite == Tdh2a);
        parts.custody.suite = other;
        assert!(!valid(&parts));

        let context = [4; 32];
        let proof = proof::possession(&share, context).unwrap();
        assert!(proof::check_possession(key.suite, &proof, context).is_some());
        assert!(proof::check_possession(other, &proof, context).is_none());
    }
}

#[test]
fn join_establishes_distinct_matching_pairs() {
    let (l, c, key) = fixture();
    let node = Receiver::new().unwrap();
    let join = node
        .join(HEAD, CUSTODIAN, ENTITLEMENT, key.key.id, key.suite)
        .unwrap();
    assert_eq!(join.request.principal_id, CUSTODIAN);
    assert_eq!(join.scope_share().unwrap().entitlement_id, ENTITLEMENT);
    let (next, offer) = join_offer(
        Some(&l),
        key.clone(),
        CUSTODIAN,
        &join,
        c.transfer(&transfer_request(key.clone(), CUSTODIAN, &join, pair(1)))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(offer.principal_id, CUSTODIAN);
    assert!(node.accept(9, &join, &offer).is_none());
    assert!(
        Receiver::new()
            .unwrap()
            .accept(CUSTODIAN, &join, &offer)
            .is_none()
    );
    let (holder, mut confirmation) = node.accept(CUSTODIAN, &join, &offer).unwrap();
    assert_ne!(holder.public(), c.public());
    let next = next.unwrap();
    assert_ne!(next.public(), l.public());
    assert_eq!(
        holder
            .context(Some(&next), key.cluster, 1, key.key.scope(), 1)
            .unwrap(),
        key
    );
    assert!(accepts(&offer, ENTITLEMENT, &confirmation, HEAD));
    assert!(!accepts(&offer, ENTITLEMENT + 1, &confirmation, HEAD));
    assert!(!accepts(&offer, CUSTODIAN, &confirmation, HEAD));
    assert!(!accepts(&offer, ENTITLEMENT, &confirmation, LATER));
    // The pair that the leader records of the join verifies from its
    // record and the key alone.
    let witness = offer.leader.clone().unwrap();
    let joined = CustodianPair {
        id: 0,
        key_id: key.key.id,
        holder: Holder::Entitlement(ENTITLEMENT).into(),
        leader_point: witness.point,
        custodian_point: confirmation.custodian.point,
        leader_proof: witness.proof,
        custodian_proof: confirmation.custodian.proof.clone(),
    };
    assert!(valid_pair(&key, &joined, HEAD));
    assert!(!valid_pair(&key, &joined, LATER));
    confirmation.custodian.proof.response[0] ^= 1;
    assert!(!accepts(&offer, ENTITLEMENT, &confirmation, HEAD));
}

#[test]
fn a_pair_verifies_only_with_the_proofs_of_its_own_points_key_holder_and_head() {
    let (l, c, key) = fixture();
    let of = Holder::Entitlement(ENTITLEMENT);
    let pair = l.initial_record(&c, &key, of, HEAD).unwrap();
    assert!(valid_pair(&key, &pair, HEAD));
    assert!(!valid_pair(&key, &pair, LATER));
    let changes: [&dyn Fn(&mut CustodianPair); 8] = [
        &|p| p.holder = Holder::Entitlement(ENTITLEMENT + 1).into(),
        &|p| p.holder = Holder::LeaderAndStandbys.into(),
        &|p| p.key_id += 1,
        &|p| std::mem::swap(&mut p.leader_proof, &mut p.custodian_proof),
        &|p| std::mem::swap(&mut p.leader_point, &mut p.custodian_point),
        &|p| p.leader_proof.response[0] ^= 1,
        &|p| p.custodian_proof.challenge[0] ^= 1,
        &|p| p.custodian_proof.second_response = None,
    ];
    for change in changes {
        let mut changed = pair.clone();
        change(&mut changed);
        assert!(!valid_pair(&key, &changed, HEAD));
    }
    let contexts: [&dyn Fn(&mut CustodyKeyContext); 4] = [
        &|k| k.cluster[0] ^= 1,
        &|k| k.suite = Standard,
        &|k| k.key.epoch = PositiveU64(2),
        &|k| k.key.scope = Scope::Ingress.into(),
    ];
    for change in contexts {
        let mut changed = key.clone();
        change(&mut changed);
        assert!(!valid_pair(&changed, &pair, HEAD));
    }
    // A leader that holds one share of its own states the point that makes
    // the sum the public key. Its proofs are of another pair.
    let (own, other) = (
        Share::generate(Tdh2a).unwrap(),
        Share::generate(Tdh2a).unwrap(),
    );
    let made = other
        .context(Some(&own), key.cluster, key.key.id, key.key.scope(), 1)
        .unwrap();
    let mut forged = own.initial_record(&other, &made, of, HEAD).unwrap();
    assert!(valid_pair(&made, &forged, HEAD));
    let public = point(key.key.public_key().unwrap()).unwrap();
    forged.custodian_point = encode(public - point(own.public()).unwrap());
    assert!(!valid_pair(&key, &forged, HEAD));
}

#[test]
fn a_share_proof_is_for_one_entitlement_or_for_the_leader_and_the_standbys() {
    let recipient = RecipientEntry {
        version: EntityVersion(2),
        value: WrappingRecipient {
            id: 1,
            wrapping_key: RecoverySecret::generate(WrappingScheme::HpkeX25519)
                .unwrap()
                .wrapping_key(),
        },
    };
    let holders = [
        Holder::Entitlement(ENTITLEMENT),
        Holder::Entitlement(ENTITLEMENT + 1),
        Holder::LeaderAndStandbys,
    ];
    for of in holders {
        let pending = CustodyKeyContext {
            cluster: [4; 32],
            suite: Tdh2a,
            key: CustodialKey {
                id: 1,
                scope: Scope::Ingress.into(),
                epoch: PositiveU64(1),
                state: datamodel::entities::core::CustodialKeyState::Pending(
                    datamodel::entities::core::Pending {},
                ),
            },
        };
        let (leader, offer) =
            mint_offer(pending, &recipient, LEADER, EntityVersion(5), of).unwrap();
        assert_eq!(offer.terms.leader, LEADER);
        assert_eq!(offer.terms.leadership_epoch, EntityVersion(5));
        assert_eq!(offer.terms.recovery_recipient, (&recipient).into());
        assert_eq!(
            offer.terms.recovery_key_hash,
            <Hash>::from(Sha256::digest(&recipient.value.wrapping_key.public_key))
        );
        let (_, key, confirmation) = Share::mint(&offer, HEAD).unwrap();
        let confirm = |offer: &datamodel::entities::core::MintOffer, head| {
            confirm_mint(offer, leader.as_ref(), &confirmation, head)
        };
        let (confirmed, pair) = confirm(&offer, HEAD).unwrap();
        assert_eq!(confirmed, key);
        assert_eq!(minted(&offer, &confirmation, HEAD), Some(key.clone()));
        assert!(confirm(&offer, LATER).is_none());
        assert!(minted(&offer, &confirmation, LATER).is_none());
        let pair = pair.unwrap();
        assert_eq!(pair.holder(), of);
        assert!(valid_pair(&key, &pair, HEAD));
        for other in holders.into_iter().filter(|other| *other != of) {
            let mut renamed = offer.clone();
            renamed.terms.holder = other.into();
            assert!(confirm(&renamed, HEAD).is_none());
            assert!(minted(&renamed, &confirmation, HEAD).is_none());
            let renamed = CustodianPair {
                holder: other.into(),
                ..pair.clone()
            };
            assert!(!valid_pair(&key, &renamed, HEAD));
        }
    }
}

#[test]
fn a_standard_mint_proves_possession_of_its_key_over_the_attempt() {
    let recipient = RecipientEntry {
        version: EntityVersion(1),
        value: WrappingRecipient {
            id: 1,
            wrapping_key: RecoverySecret::generate(WrappingScheme::HpkeX25519)
                .unwrap()
                .wrapping_key(),
        },
    };
    let pending = CustodyKeyContext {
        cluster: [4; 32],
        suite: Standard,
        key: CustodialKey {
            id: 1,
            scope: Scope::Ingress.into(),
            epoch: PositiveU64(1),
            state: datamodel::entities::core::CustodialKeyState::Pending(
                datamodel::entities::core::Pending {},
            ),
        },
    };
    let of = Holder::Entitlement(ENTITLEMENT);
    let (_, offer) = mint_offer(pending, &recipient, LEADER, EntityVersion(1), of).unwrap();
    let (share, key, confirmation) = Share::mint(&offer, HEAD).unwrap();
    assert_eq!(key.key.public_key(), Some(share.public()));
    for head in [HEAD, LATER] {
        assert_eq!(minted(&offer, &confirmation, head), Some(key.clone()));
    }
    let mut again = offer.clone();
    again.terms.attempt[0] ^= 1;
    assert!(minted(&again, &confirmation, HEAD).is_none());
    // A point with the proof of another key.
    let (other, _, _) = Share::mint(&offer, HEAD).unwrap();
    let mut claimed = confirmation.clone();
    claimed.custodian.point = other.public();
    assert!(minted(&offer, &claimed, HEAD).is_none());
    let mut altered = confirmation;
    altered.custodian.proof.response[0] ^= 1;
    assert!(minted(&offer, &altered, HEAD).is_none());
}

#[test]
fn release_binds_wrap_ciphertext_request_role_and_pair() {
    let (l, c, key) = fixture();
    let (leader_key, custodian_key) = (signer(1), signer(2));
    let signed = signed(&leader_key, &custodian_key);
    let recipient = Recipient::new().unwrap();
    let parts = encrypt(key.clone(), [1; 32], b"opaque").unwrap();
    let context = ReleaseContext {
        cluster: key.cluster,
        requester: Requester::UserSigningKey,
        requester_id: 12,
        reference: SecretRef {
            secret_id: 9,
            version: PositiveU32(2),
        },
        expires_at: 100,
        control_head: [4; 32],
        observed_block: 3,
        instance_id: None,
        purpose: ReleasePurpose::SessionReveal,
    };
    let request = recipient.request(context.clone());
    let leader = l
        .contribute(
            ShareRole::Leader,
            pair(7),
            LEADER,
            &request,
            &parts,
            sign(&leader_key),
        )
        .unwrap();
    let custodian = c
        .contribute(
            ShareRole::Custodian,
            pair(7),
            CUSTODIAN,
            &request,
            &parts,
            sign(&custodian_key),
        )
        .unwrap();
    assert_eq!((leader.author, custodian.author), (LEADER, CUSTODIAN));
    let result = CustodialRelease {
        parts,
        leader: Some(leader),
        custodian,
    };
    let decrypt = |context: &ReleaseContext, result: &CustodialRelease| {
        recipient.decrypt(context.clone(), result.clone(), &signed)
    };
    assert_eq!(decrypt(&context, &result).unwrap(), b"opaque");
    // The check of a contribution is given the key that the release is under.
    let under = |of: CustodyKeyContext| {
        let signed = &signed;
        move |key: &CustodyKeyContext, c: &ReleaseContribution, digest: &Hash| {
            key == &of && signed(key, c, digest)
        }
    };
    let release = |check| recipient.decrypt(context.clone(), result.clone(), check);
    assert_eq!(release(under(key.clone())).unwrap(), b"opaque");
    let mut elsewhere = key.clone();
    elsewhere.key.scope = Scope::Ingress.into();
    assert!(release(under(elsewhere)).is_none());
    assert!(
        Recipient::new()
            .unwrap()
            .decrypt(context.clone(), result.clone(), &signed)
            .is_none()
    );
    let mut other = context.clone();
    other.reference.version = PositiveU32(1);
    assert!(decrypt(&other, &result).is_none());
    let mut bad = result.clone();
    bad.custodian = bad.leader.clone().unwrap();
    assert!(decrypt(&context, &bad).is_none());
    let mut bad = result.clone();
    bad.leader.as_mut().unwrap().source = pair(8);
    assert!(decrypt(&context, &bad).is_none());
    let mut bad = result.clone();
    bad.leader.as_mut().unwrap().ciphertext.truncate(2);
    assert!(decrypt(&context, &bad).is_none());
    let swapped = self::signed(&custodian_key, &leader_key);
    assert!(
        recipient
            .decrypt(context.clone(), result.clone(), swapped)
            .is_none()
    );
    let original = result.parts;
    for change in [
        |p: &mut CustodialWriteParts| p.wrap.point = [0; 32],
        |p: &mut CustodialWriteParts| p.wrap.second = None,
        |p: &mut CustodialWriteParts| p.wrap.second = Some(p.wrap.point),
        |p: &mut CustodialWriteParts| p.wrap.origin[0] ^= 1,
        |p: &mut CustodialWriteParts| p.wrap.challenge[0] ^= 1,
        |p: &mut CustodialWriteParts| p.custody.suite = Standard,
        |p: &mut CustodialWriteParts| p.wrap.ciphertext[9] ^= 1,
        |p: &mut CustodialWriteParts| p.wrap.response = [255; 32],
        |p: &mut CustodialWriteParts| p.encrypted_value.0[9] ^= 1,
        |p: &mut CustodialWriteParts| p.custody.key.scope = Scope::Ingress.into(),
        |p: &mut CustodialWriteParts| p.custody.key.epoch.0 += 1,
    ] {
        let mut bad = original.clone();
        change(&mut bad);
        assert!(!valid(&bad));
        assert!(
            c.contribute(
                ShareRole::Custodian,
                pair(7),
                CUSTODIAN,
                &request,
                &bad,
                sign(&custodian_key)
            )
            .is_none()
        );
    }
}

#[test]
fn the_signature_of_a_contribution_covers_its_author_its_source_and_the_sealed_result() {
    let (l, c, key) = fixture();
    let (leader_key, custodian_key) = (signer(1), signer(2));
    let recipient = Recipient::new().unwrap();
    let parts = encrypt(key.clone(), [1; 32], b"opaque").unwrap();
    let context = ReleaseContext {
        cluster: key.cluster,
        requester: Requester::UserSigningKey,
        requester_id: 12,
        reference: SecretRef {
            secret_id: 9,
            version: PositiveU32(2),
        },
        expires_at: 100,
        control_head: [4; 32],
        observed_block: 3,
        instance_id: None,
        purpose: ReleasePurpose::SessionReveal,
    };
    let request = recipient.request(context.clone());
    let contribute = |share: &Share, role, author, key| {
        share
            .contribute(role, pair(7), author, &request, &parts, sign(key))
            .unwrap()
    };
    let leader = contribute(&l, ShareRole::Leader, LEADER, &leader_key);
    let custodian = contribute(&c, ShareRole::Custodian, CUSTODIAN, &custodian_key);
    let of_release = &parts.custody;
    let by = |key| {
        move |under: &CustodyKeyContext, c: &ReleaseContribution, digest: &Hash| {
            under == of_release && verifies(key, c, digest)
        }
    };
    let valid = |c: &ReleaseContribution, key| {
        valid_contribution(c, &request, &parts.custody, c.source, c.role, by(key))
    };
    assert!(valid(&custodian, &custodian_key));
    assert!(valid(&leader, &leader_key));
    assert!(!valid(&custodian, &leader_key));
    assert!(!valid_contribution(
        &custodian,
        &request,
        &parts.custody,
        pair(8),
        ShareRole::Custodian,
        by(&custodian_key)
    ));
    assert!(!valid_contribution(
        &custodian,
        &request,
        &parts.custody,
        pair(7),
        ShareRole::Leader,
        by(&custodian_key)
    ));
    let mut later = context.clone();
    later.expires_at += 1;
    assert!(!valid_contribution(
        &custodian,
        &recipient.request(later),
        &parts.custody,
        pair(7),
        ShareRole::Custodian,
        by(&custodian_key)
    ));
    let entitlement = CustodySource {
        holder: CustodySourceHolder::CustodyEntitlementId(7),
    };
    let group = CustodySource {
        holder: CustodySourceHolder::LeaderAndStandbys(
            datamodel::entities::core::LeaderAndStandbys {},
        ),
    };
    let changes: [&dyn Fn(&mut ReleaseContribution); 9] = [
        &|c| c.author = LEADER,
        &|c| c.source = pair(8),
        &|c| c.source = entitlement,
        &|c| c.source = group,
        &|c| c.role = ShareRole::Leader,
        &|c| c.ephemeral[0] ^= 1,
        &|c| c.verification[0] ^= 1,
        &|c| c.ciphertext[30] ^= 1,
        &|c| c.request_hash[0] ^= 1,
    ];
    for change in changes {
        let mut changed = custodian.clone();
        change(&mut changed);
        assert_ne!(
            contribution_digest(&changed),
            contribution_digest(&custodian)
        );
        assert!(!by(&custodian_key)(
            &parts.custody,
            &changed,
            &contribution_digest(&changed)
        ));
        let release = CustodialRelease {
            parts: parts.clone(),
            leader: Some(leader.clone()),
            custodian: changed,
        };
        let any_author =
            |_: &CustodyKeyContext, c: &ReleaseContribution, digest: &Hash| match c.role {
                ShareRole::Leader => verifies(&leader_key, c, digest),
                ShareRole::Custodian => verifies(&custodian_key, c, digest),
            };
        assert!(
            recipient
                .decrypt(context.clone(), release, any_author)
                .is_none()
        );
    }
    let release = CustodialRelease {
        parts: parts.clone(),
        leader: Some(leader),
        custodian,
    };
    let unsigned = |_: &CustodyKeyContext, _: &ReleaseContribution, _: &Hash| false;
    assert!(
        recipient
            .decrypt(context.clone(), release.clone(), unsigned)
            .is_none()
    );
    let signed = signed(&leader_key, &custodian_key);
    assert_eq!(
        recipient.decrypt(context, release, signed).unwrap(),
        b"opaque"
    );
}

#[test]
fn write_digest_excludes_assigned_id_and_guard_seal_only() {
    use datamodel::{
        block::{EventHeader, WriteEvent},
        entities::core::*,
        operation_id::client,
        operations::Mutation,
    };
    let (_, _, key) = fixture();
    let mut secret = Secret::from(LogicalSecret {
        id: 0,
        purpose: None,
        space_id: Some(SpaceNumber(1)),
        ingress_hostname: None,
        sealed: None,
    });
    let identity = SessionInfo {
        cluster: [0; 32],
        write_trust: datamodel::control::WriteTrust::TrustedLeader,
        observed_block: 0,
        kind: SessionKind::User,
        principal_id: 1,
        session_id: 2,
        expires_at: 90,
    };
    let mut placement = SecretPlacement::from(LogicalSecretPlacement {
        secret_id: 0,
        space_id: Some(SpaceNumber(1)),
        key: FileName("sample".into()),
        directory_id: None,
    });
    let write = identity.write(
        client::SECRET_VALUE,
        30,
        [
            Mutation::Create(secret.clone().into()),
            Mutation::Create(placement.clone().into()),
        ],
    );
    let origin = write.custody_origin().unwrap();
    let parts = encrypt(key.clone(), origin, b"test value").unwrap();
    let proof = datamodel::authority::WriteProof {
        key_id: 9,
        scheme: datamodel::authority::ProofScheme::Ed25519,
        signature: vec![],
    };
    let challenge =
        |e: &datamodel::wire::CoreEvent| proof.challenge(&identity.cluster, e, None).unwrap();
    let digest = challenge(&write.signing_event(Some(&parts)).unwrap());
    let replay = |e: &WriteEvent| challenge(&datamodel::wire::CoreEvent::from_full(e));
    let mut other = write.clone();
    other.header.operation_id = client::SECRET_MOVE;
    assert_ne!(other.custody_origin(), Some(origin));
    assert!(other.signing_event(Some(&parts)).is_err());
    let mut renamed = placement.clone();
    renamed.redacted.key = FileName("renamed".into());
    let mut other = write.clone();
    other.mutations[1] = Mutation::Create(renamed.into()).into();
    assert_ne!(other.custody_origin(), Some(origin));
    assert!(other.signing_event(Some(&parts)).is_err());
    let header = EventHeader::from(write.header);
    placement.unredacted.secret_id = 77;
    secret.unredacted.id = 77;
    secret.redacted.sealed = Some(CustodialSealed {
        key_id: key.key.id,
        encrypted_value: parts.encrypted_value.clone(),
        wrap_hash: wrap_hash(&parts),
        sealed_dek_wrap: GuardSeal {
            guard_key_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(vec![3; 90]),
            nonce: NonEmptyBytes(vec![4; 24]),
        },
    });
    let event = |s: Secret| WriteEvent {
        header: header.clone(),
        mutations: vec![
            Mutation::Create(s.into()).into(),
            Mutation::Create(placement.clone().into()).into(),
        ],
        signature: None,
    };
    let stored = event(secret.clone());
    assert_eq!(replay(&stored), digest);
    let Some(c) = &mut secret.redacted.sealed else {
        panic!()
    };
    c.sealed_dek_wrap.ciphertext.0[0] ^= 1;
    let resealed = event(secret.clone());
    assert_eq!(replay(&resealed), digest);
    assert_ne!(
        datamodel::block_codec::event_hash(&stored),
        datamodel::block_codec::event_hash(&resealed)
    );
    secret.unredacted.space_id = Some(SpaceNumber(2));
    assert_ne!(replay(&event(secret)), digest);
}

// Two independently chosen degree-one polynomials. Check ordinary
// interpolation first, then the pre-weighted shares used on the wire.
#[test]
fn tdh2a_additive_coordinates_match_two_of_two_interpolation() {
    let s = |n: u64| Scalar::from(n);
    let f = |i: u64| [s(37) + s(11) * s(i), s(73) + s(13) * s(i)];
    let v = proof::ephemeral(Tdh2a, &s(123));
    let u = proof::verification(&f(0), Tdh2a);
    let interpolation = s(2) * proof::dot(&f(1), &v) - proof::dot(&f(2), &v);
    assert_eq!(interpolation, s(123) * u);
    let a = f(1).map(|x| s(2) * x);
    let b = f(2).map(|x| -x);
    assert_eq!(
        proof::verification(&a, Tdh2a) + proof::verification(&b, Tdh2a),
        u
    );
    assert_eq!(proof::dot(&a, &v) + proof::dot(&b, &v), interpolation);
    let share = Share {
        suite: Tdh2a,
        secret: Zeroizing::new(a),
    };
    let public = point(share.public()).unwrap();
    let answer = proof::partial(&share, &v, &[4; 32]).unwrap();
    assert_eq!(
        proof::check_partial(&v, public, &[4; 32], &answer),
        Some(proof::dot(&a, &v))
    );
    for i in [0, 32, 64, 96] {
        let mut corrupt = answer.clone();
        corrupt[i] ^= 1;
        assert!(proof::check_partial(&v, public, &[4; 32], &corrupt).is_none());
    }
    assert!(proof::check_partial(&v, public, &[5; 32], &answer).is_none());
    assert!(proof::check_partial(&v, u, &[4; 32], &answer).is_none());
}

#[test]
fn local_workload_uses_the_joined_holder_and_rejects_the_wrong_key() {
    let (leader_key, custodian_key) = (signer(1), signer(2));
    let signed = signed(&leader_key, &custodian_key);
    for suite in [Standard, Tdh2a] {
        let l = Share::generate(suite).unwrap();
        let c = Share::generate(suite).unwrap();
        let key = c
            .context(
                (suite == Tdh2a).then_some(&l),
                [4; 32],
                1,
                Scope::Ingress,
                1,
            )
            .unwrap();
        let parts = encrypt(key.clone(), [7; 32], b"ingress key").unwrap();
        let node = Receiver::new().unwrap();
        let join = node
            .join(HEAD, CUSTODIAN, ENTITLEMENT, key.key.id, key.suite)
            .unwrap();
        let (leader, offer) = join_offer(
            (key.suite == Tdh2a).then_some(&l),
            key.clone(),
            CUSTODIAN,
            &join,
            c.transfer(&transfer_request(key.clone(), CUSTODIAN, &join, pair(1)))
                .unwrap(),
        )
        .unwrap();
        let (holder, confirmation) = node.accept(CUSTODIAN, &join, &offer).unwrap();
        assert!(accepts(&offer, ENTITLEMENT, &confirmation, HEAD));
        assert_eq!(holder.public() == c.public(), suite == Standard);
        let recipient = Recipient::new().unwrap();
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
        let source = if suite == Standard {
            CustodySource {
                holder: CustodySourceHolder::CustodyEntitlementId(ENTITLEMENT),
            }
        } else {
            pair(9)
        };
        let leader = leader.and_then(|l| {
            l.contribute(
                ShareRole::Leader,
                source,
                LEADER,
                &recipient.request(context.clone()),
                &parts,
                sign(&leader_key),
            )
        });
        assert_eq!(leader.is_none(), suite == Standard);
        let input = LocalInput {
            parts,
            leader,
            source,
        };
        assert_eq!(
            recipient
                .open_input(context.clone(), input.clone(), &holder, &signed)
                .unwrap(),
            b"ingress key"
        );
        assert!(
            recipient
                .open_input(context.clone(), input.clone(), &l, &signed)
                .is_none()
        );
        if suite == Tdh2a {
            let other = self::signed(&custodian_key, &leader_key);
            assert!(
                recipient
                    .open_input(context.clone(), input.clone(), &holder, other)
                    .is_none()
            );
            let under = |of: &CustodyKeyContext| {
                let (of, signed) = (of.clone(), &signed);
                move |key: &CustodyKeyContext, c: &ReleaseContribution, digest: &Hash| {
                    key == &of && signed(key, c, digest)
                }
            };
            let open = |check| recipient.open_input(context.clone(), input.clone(), &holder, check);
            assert_eq!(open(under(&key)).unwrap(), b"ingress key");
            let mut elsewhere = key.clone();
            elsewhere.key.id += 1;
            assert!(open(under(&elsewhere)).is_none());
        }
    }
}

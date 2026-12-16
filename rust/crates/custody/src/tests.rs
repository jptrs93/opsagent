use super::*;
use datamodel::entities::core::{PositiveU32, SecretRef};

fn fixture() -> (Share, Share, CustodyKeyContext) {
    let space = Some(SpaceNumber(1));
    let p = Share::generate(Tdh2a).unwrap();
    let c = Share::generate(Tdh2a).unwrap();
    let key = c.context(Some(&p), [4; 32], 1, space, 1).unwrap();
    (p, c, key)
}

#[test]
fn suites_reject_each_others_material_wraps_and_join_proofs() {
    let (primary, holder, threshold) = fixture();
    let standard = Share::generate(Standard).unwrap();
    let standalone = standard
        .context(None, threshold.cluster, 1, Some(SpaceNumber(1)), 1)
        .unwrap();
    assert!(Share::restore(Tdh2a, &standard.material()).is_none());
    assert!(Share::restore(Standard, &holder.material()).is_none());
    assert!(
        standard
            .context(Some(&primary), threshold.cluster, 1, None, 1)
            .is_none()
    );
    assert!(
        holder
            .context(None, threshold.cluster, 1, None, 1)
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
    let (p, c, key) = fixture();
    let node = Recipient::new().unwrap();
    let join = node.join(7, key.key.id, key.suite).unwrap();
    let (next, offer) = join_offer(
        Some(&p),
        key.clone(),
        7,
        &join,
        c.transfer(&transfer_request(
            key.clone(),
            7,
            &join,
            CustodySource::CustodianPairId(1),
        ))
        .unwrap(),
    )
    .unwrap();
    assert!(node.accept(9, &join, &offer).is_none());
    assert!(Recipient::new().unwrap().accept(7, &join, &offer).is_none());
    let (holder, mut confirmation) = node.accept(7, &join, &offer).unwrap();
    assert_ne!(holder.public(), c.public());
    let next = next.unwrap();
    assert_ne!(next.public(), p.public());
    assert_eq!(
        holder
            .context(Some(&next), key.cluster, 1, key.key.space_id, 1)
            .unwrap(),
        key
    );
    assert!(accepts(&offer, 7, &confirmation));
    assert!(!accepts(&offer, 8, &confirmation));
    confirmation.custodian.proof.response[0] ^= 1;
    assert!(!accepts(&offer, 7, &confirmation));
}

#[test]
fn release_binds_wrap_ciphertext_request_role_and_pair() {
    let (p, c, key) = fixture();
    let recipient = Recipient::new().unwrap();
    let parts = encrypt(key.clone(), [1; 32], b"opaque").unwrap();
    let context = ReleaseContext {
        custodial: true,
        issued_at: 10,
        cluster: key.cluster,
        requester: Requester::UserSession,
        requester_id: 12,
        reference: SecretRef {
            secret_id: 9,
            version: PositiveU32(2),
        },
        content_hash: content_hash(
            parts.custody.key.id,
            &parts.encrypted_value.0,
            wrap_hash(&parts),
        ),
        expires_at: 100,
        observed_core_head: [3; 32],
        purpose: ReleasePurpose::SessionReveal,
    };
    let request = recipient.request(context.clone());
    let pair = CustodySource::CustodianPairId(7);
    let primary = p
        .contribute(ShareRole::Primary, pair, &request, &parts)
        .unwrap();
    let custodian = c
        .contribute(ShareRole::Custodian, pair, &request, &parts)
        .unwrap();
    let result = CustodialRelease {
        parts,
        primary: Some(primary),
        custodian,
    };
    assert_eq!(
        recipient.decrypt(context.clone(), result.clone()).unwrap(),
        b"opaque"
    );
    assert!(
        Recipient::new()
            .unwrap()
            .decrypt(context.clone(), result.clone())
            .is_none()
    );
    let mut other = context.clone();
    other.reference.version = PositiveU32(1);
    assert!(recipient.decrypt(other, result.clone()).is_none());
    let mut bad = result.clone();
    bad.custodian = bad.primary.clone().unwrap();
    assert!(recipient.decrypt(context.clone(), bad).is_none());
    let mut bad = result.clone();
    bad.primary.as_mut().unwrap().source = CustodySource::CustodianPairId(8);
    assert!(recipient.decrypt(context.clone(), bad).is_none());
    let mut bad = result.clone();
    bad.primary.as_mut().unwrap().ciphertext.truncate(2);
    assert!(recipient.decrypt(context.clone(), bad).is_none());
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
        |p: &mut CustodialWriteParts| p.custody.key.space_id = None,
        |p: &mut CustodialWriteParts| p.custody.key.epoch.0 += 1,
    ] {
        let mut bad = original.clone();
        change(&mut bad);
        assert!(!valid(&bad));
        assert!(
            c.contribute(ShareRole::Custodian, pair, &request, &bad)
                .is_none()
        );
    }
}

#[test]
fn write_digest_excludes_assigned_id_and_keeper_seal_only() {
    use datamodel::{
        block::{EventHeader, WriteEvent},
        entities::core::*,
        operation_id::client,
        operations::Mutation,
    };
    let (_, _, key) = fixture();
    let parts = encrypt(key.clone(), [1; 32], b"test value").unwrap();
    let mut secret = Secret::from(LogicalSecret {
        id: 0,
        key: FileName("sample".into()),
        space_id: key.key.space_id,
        directory_id: None,
        sealed: None,
        value: None,
    });
    let identity = SessionInfo {
        kind: SessionKind::User,
        principal_id: 1,
        session_id: 2,
        expires_at: 90,
    };
    let write = identity.write(30, [Mutation::Create(secret.clone().into())]);
    let digest = write
        .custodial_digest(client::SECRET_VALUE, &parts)
        .unwrap();
    let header = EventHeader {
        author_kind: write.author_kind,
        author: 1,
        session: write.session,
        author_time: 30,
        operation_id: client::SECRET_VALUE,
    };
    secret.unredacted.id = 77;
    secret.redacted.sealed = Some(SecretSealed::CustodialSealed(CustodialSealed {
        key_id: key.key.id,
        encrypted_value: parts.encrypted_value.clone(),
        wrap_hash: wrap_hash(&parts),
        sealed_dek_wrap: KeeperSeal {
            keeper_key_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(vec![3; 90]),
            nonce: NonEmptyBytes(vec![4; 24]),
        },
    }));
    let event = |s: Secret| WriteEvent {
        header: header.clone(),
        mutations: vec![Mutation::Create(s.into()).into()],
        signature: None,
    };
    let stored = event(secret.clone());
    assert_eq!(stored.custodial_digest(), Some(digest));
    let Some(SecretSealed::CustodialSealed(c)) = &mut secret.redacted.sealed else {
        panic!()
    };
    c.sealed_dek_wrap.ciphertext.0[0] ^= 1;
    let resealed = event(secret.clone());
    assert_eq!(resealed.custodial_digest(), Some(digest));
    assert_ne!(
        datamodel::block_codec::event_hash(&stored),
        datamodel::block_codec::event_hash(&resealed)
    );
    secret.unredacted.key = FileName("renamed".into());
    assert_ne!(event(secret).custodial_digest(), Some(digest));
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
    for suite in [Standard, Tdh2a] {
        let p = Share::generate(suite).unwrap();
        let c = Share::generate(suite).unwrap();
        let key = c
            .context((suite == Tdh2a).then_some(&p), [4; 32], 1, None, 1)
            .unwrap();
        let parts = encrypt(key.clone(), [7; 32], b"ingress key").unwrap();
        let node = Recipient::new().unwrap();
        let join = node.join(7, key.key.id, key.suite).unwrap();
        let (primary, offer) = join_offer(
            (key.suite == Tdh2a).then_some(&p),
            key.clone(),
            7,
            &join,
            c.transfer(&transfer_request(
                key.clone(),
                7,
                &join,
                CustodySource::CustodianPairId(1),
            ))
            .unwrap(),
        )
        .unwrap();
        let (holder, confirmation) = node.accept(7, &join, &offer).unwrap();
        assert!(accepts(&offer, 7, &confirmation));
        assert_eq!(holder.public() == c.public(), suite == Standard);
        let recipient = Recipient::new().unwrap();
        let context = ReleaseContext {
            custodial: true,
            issued_at: 10,
            cluster: key.cluster,
            requester: Requester::Node,
            requester_id: 7,
            reference: SecretRef {
                secret_id: 4,
                version: PositiveU32(1),
            },
            content_hash: content_hash(
                parts.custody.key.id,
                &parts.encrypted_value.0,
                wrap_hash(&parts),
            ),
            expires_at: 100,
            observed_core_head: [0; 32],
            purpose: ReleasePurpose::IngressCertificate,
        };
        let source = if suite == Standard {
            CustodySource::CustodyAssignmentId(7)
        } else {
            CustodySource::CustodianPairId(9)
        };
        let primary = primary.and_then(|p| {
            p.contribute(
                ShareRole::Primary,
                source,
                &recipient.request(context.clone()),
                &parts,
            )
        });
        assert_eq!(primary.is_none(), suite == Standard);
        let input = LocalInput {
            parts,
            primary,
            source,
        };
        assert_eq!(
            recipient
                .open_input(context.clone(), input.clone(), &holder)
                .unwrap(),
            b"ingress key"
        );
        assert!(recipient.open_input(context, input, &p).is_none());
    }
}

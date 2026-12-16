use hpke::aead::ChaCha20Poly1305 as HpkeChaCha;
use hpke::kdf::HkdfSha256;
use hpke::kem::DhP256HkdfSha256;
use hpke::{Deserializable, Kem, OpModeR};
use keyshares::nist::{self, Rotation};
use keyshares::nist_hpke::{self, Wrap};
use keyshares::sym::{self, Dek, OuterKey};
use keyshares::{Refused, rng};
use p256::{ProjectivePoint, Scalar};

const CONTEXT: &[u8] = b"secret 7 version 3";
const VALUE: &[u8] = b"postgres://user:hunter2@db";

struct Space {
    a: Scalar,
    b: Scalar,
    public: ProjectivePoint,
}

fn space() -> Space {
    let a = nist::random_scalar(&mut rng());
    let b = nist::random_scalar(&mut rng());
    Space {
        a,
        b,
        public: nist::space_public(&nist::public(&a), &nist::public(&b)),
    }
}

fn write(public: &ProjectivePoint) -> (Wrap, Vec<u8>) {
    let dek = Dek(sym::random_key(&mut rng()));
    let sealed = sym::seal_value(&dek, VALUE, CONTEXT);
    (
        nist_hpke::wrap_dek(public, &dek, CONTEXT, &mut rng()),
        sealed,
    )
}

fn read(
    a: &Scalar,
    b: &Scalar,
    public: &ProjectivePoint,
    wrap: &Wrap,
    sealed: &[u8],
) -> Result<Vec<u8>, Refused> {
    let partial = nist_hpke::primary_partial(b, &wrap.enc)?;
    let by_hand = nist_hpke::open_by_hand(a, public, wrap, &partial, CONTEXT);
    let with_crate = nist_hpke::open_with_crate(a, public, wrap, &partial, CONTEXT);
    assert_eq!(
        by_hand.as_ref().map(|d| d.0),
        with_crate.as_ref().map(|d| d.0)
    );
    sym::open_value(&by_hand?, sealed, CONTEXT)
}

#[test]
fn round_trip_through_the_outer_layer() {
    let space = space();
    let (wrap, sealed) = write(&space.public);
    let outer = OuterKey(sym::random_key(&mut rng()));
    let stored = sym::outer_seal(
        &outer,
        b"space-1",
        &[wrap.enc.as_slice(), &wrap.ct].concat(),
        &mut rng(),
    );

    let opened = sym::outer_open(&outer, b"space-1", &stored).unwrap();
    let wrap = Wrap {
        enc: opened[..65].try_into().unwrap(),
        ct: opened[65..].to_vec(),
    };
    assert_eq!(
        read(&space.a, &space.b, &space.public, &wrap, &sealed).unwrap(),
        VALUE
    );
}

#[test]
fn the_wrap_is_standard_hpke() {
    let space = space();
    let (wrap, sealed) = write(&space.public);
    let whole =
        <DhP256HkdfSha256 as Kem>::PrivateKey::from_bytes(&(space.a + space.b).to_bytes()).unwrap();
    let enc = <DhP256HkdfSha256 as Kem>::EncappedKey::from_bytes(&wrap.enc).unwrap();
    let dek = hpke::single_shot_open::<HpkeChaCha, HkdfSha256, DhP256HkdfSha256>(
        &OpModeR::Base,
        &whole,
        &enc,
        nist_hpke::INFO,
        &wrap.ct,
        CONTEXT,
    )
    .unwrap();
    assert_eq!(
        sym::open_value(&Dek(dek.try_into().unwrap()), &sealed, CONTEXT).unwrap(),
        VALUE
    );
}

#[test]
fn a_tampered_wrap_or_context_does_not_open() {
    let space = space();
    let (mut wrap, sealed) = write(&space.public);
    let partial = nist_hpke::primary_partial(&space.b, &wrap.enc).unwrap();
    assert_eq!(
        nist_hpke::open_by_hand(&space.a, &space.public, &wrap, &partial, b"other").err(),
        Some(Refused::DoesNotOpen)
    );
    assert_eq!(
        nist_hpke::open_with_crate(&space.a, &space.public, &wrap, &partial, b"other").err(),
        Some(Refused::DoesNotOpen)
    );
    wrap.ct[0] ^= 1;
    assert_eq!(
        read(&space.a, &space.b, &space.public, &wrap, &sealed),
        Err(Refused::DoesNotOpen)
    );
}

#[test]
fn a_rotation_keeps_old_wraps_and_retires_the_old_member_share() {
    let space = space();
    let (wrap, sealed) = write(&space.public);
    let Rotation { delta, commitment } = nist::rotation(&mut rng());
    let a = nist::rotate_member(&space.a, &delta, &commitment).unwrap();
    let b = nist::rotate_primary(&space.b, &delta, &commitment).unwrap();

    assert!(nist::pair_matches(
        &nist::public(&a),
        &nist::public(&b),
        &space.public
    ));
    assert_eq!(read(&a, &b, &space.public, &wrap, &sealed).unwrap(), VALUE);
    assert_eq!(
        read(&space.a, &b, &space.public, &wrap, &sealed),
        Err(Refused::DoesNotOpen)
    );
    assert_eq!(
        read(&a, &space.b, &space.public, &wrap, &sealed),
        Err(Refused::DoesNotOpen)
    );
}

#[test]
fn a_wrong_delta_is_detected() {
    let space = space();
    let rotation = nist::rotation(&mut rng());
    let other = nist::rotation(&mut rng());
    assert_eq!(
        nist::rotate_member(&space.a, &other.delta, &rotation.commitment).err(),
        Some(Refused::WrongDelta)
    );
    assert_eq!(
        nist::rotate_primary(&space.b, &other.delta, &rotation.commitment).err(),
        Some(Refused::WrongDelta)
    );
    assert_eq!(
        nist::rotate_member(
            &space.a,
            &(rotation.delta + Scalar::ONE),
            &rotation.commitment
        )
        .err(),
        Some(Refused::WrongDelta)
    );
}

#[test]
fn a_join_makes_a_working_pair_that_the_inviter_cannot_combine() {
    let space = space();
    let (wrap, sealed) = write(&space.public);

    let offer = nist::join_offer(&space.a, &mut rng());
    let accept = nist::join_accept(&offer.to_new_member, &mut rng());
    let b_j = nist::join_primary(&space.b, &offer.to_primary, &accept.to_primary);
    let a_j = accept.share;

    assert!(nist::pair_matches(
        &nist::public(&a_j),
        &nist::public(&b_j),
        &space.public
    ));
    assert_eq!(
        read(&a_j, &b_j, &space.public, &wrap, &sealed).unwrap(),
        VALUE
    );

    let w = offer.to_primary;
    let s = space.a + space.b;
    let inviter_knows = [space.a, w, offer.to_new_member];
    for x in inviter_knows {
        assert_ne!(x + b_j, s);
        assert_ne!(b_j - x, s);
        assert_eq!(
            read(&x, &b_j, &space.public, &wrap, &sealed),
            Err(Refused::DoesNotOpen)
        );
    }
    assert_eq!(offer.to_new_member + b_j - s, accept.to_primary);
    assert_eq!(space.a + b_j - s, w + accept.to_primary);
}

#[test]
fn rotating_one_group_leaves_another_working() {
    let space = space();
    let (wrap, sealed) = write(&space.public);
    let offer = nist::join_offer(&space.a, &mut rng());
    let accept = nist::join_accept(&offer.to_new_member, &mut rng());
    let (a2, b2) = (
        accept.share,
        nist::join_primary(&space.b, &offer.to_primary, &accept.to_primary),
    );

    let Rotation { delta, commitment } = nist::rotation(&mut rng());
    let a1 = nist::rotate_member(&space.a, &delta, &commitment).unwrap();
    let b1 = nist::rotate_primary(&space.b, &delta, &commitment).unwrap();

    assert_eq!(
        read(&a1, &b1, &space.public, &wrap, &sealed).unwrap(),
        VALUE
    );
    assert_eq!(
        read(&a2, &b2, &space.public, &wrap, &sealed).unwrap(),
        VALUE
    );
    assert_eq!(
        read(&space.a, &b1, &space.public, &wrap, &sealed),
        Err(Refused::DoesNotOpen)
    );
    assert_eq!(
        read(&space.a, &b2, &space.public, &wrap, &sealed),
        Err(Refused::DoesNotOpen)
    );
}

#[test]
fn the_outer_seal_is_bound_to_the_space() {
    let outer = OuterKey(sym::random_key(&mut rng()));
    let stored = sym::outer_seal(&outer, b"space-1", b"wrap bytes", &mut rng());
    assert_eq!(
        sym::outer_open(&outer, b"space-1", &stored).unwrap(),
        b"wrap bytes"
    );
    assert_eq!(
        sym::outer_open(&outer, b"space-2", &stored),
        Err(Refused::DoesNotOpen)
    );
}

#[test]
fn the_writer_can_learn_the_ephemeral_scalar_of_a_standard_hpke_wrap() {
    let space = space();
    let dek = Dek(sym::random_key(&mut rng()));
    let sealed = sym::seal_value(&dek, VALUE, CONTEXT);
    let (wrap, r) = nist_hpke::wrap_dek_keeping_ephemeral(&space.public, &dek, CONTEXT, &mut rng());
    assert_eq!(nist::encode_uncompressed(&nist::public(&r)), wrap.enc);
    assert_eq!(
        read(&space.a, &space.b, &space.public, &wrap, &sealed).unwrap(),
        VALUE
    );
}

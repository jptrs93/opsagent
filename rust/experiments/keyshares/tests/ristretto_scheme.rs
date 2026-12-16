use curve25519_dalek::{RistrettoPoint, Scalar};
use keyshares::ristretto::{self, Rotation, Wrap};
use keyshares::sym::{self, Dek};
use keyshares::{Refused, rng};

const CONTEXT: &[u8] = b"secret 7 version 3";
const VALUE: &[u8] = b"postgres://user:hunter2@db";

struct Space {
    a: Scalar,
    b: Scalar,
    public: RistrettoPoint,
}

fn space() -> Space {
    let a = ristretto::random_scalar(&mut rng());
    let b = ristretto::random_scalar(&mut rng());
    Space {
        a,
        b,
        public: ristretto::public(&a) + ristretto::public(&b),
    }
}

fn write(public: &RistrettoPoint) -> (Wrap, Vec<u8>) {
    let dek = Dek(sym::random_key(&mut rng()));
    let sealed = sym::seal_value(&dek, VALUE, CONTEXT);
    (
        ristretto::wrap_dek(public, &dek, CONTEXT, &mut rng()),
        sealed,
    )
}

fn read(
    a: &Scalar,
    b: &Scalar,
    public: &RistrettoPoint,
    wrap: &Wrap,
    sealed: &[u8],
) -> Result<Vec<u8>, Refused> {
    let partial = ristretto::primary_partial(b, &wrap.enc)?;
    sym::open_value(
        &ristretto::open(a, public, wrap, &partial, CONTEXT)?,
        sealed,
        CONTEXT,
    )
}

#[test]
fn round_trip() {
    let space = space();
    let (wrap, sealed) = write(&space.public);
    assert_eq!(
        read(&space.a, &space.b, &space.public, &wrap, &sealed).unwrap(),
        VALUE
    );
    let partial = ristretto::primary_partial(&space.b, &wrap.enc).unwrap();
    assert_eq!(
        ristretto::open(&space.a, &space.public, &wrap, &partial, b"other").err(),
        Some(Refused::DoesNotOpen)
    );
}

#[test]
fn a_rotation_keeps_old_wraps_and_retires_the_old_member_share() {
    let space = space();
    let (wrap, sealed) = write(&space.public);
    let Rotation { delta, commitment } = ristretto::rotation(&mut rng());
    let a = ristretto::rotate_member(&space.a, &delta, &commitment).unwrap();
    let b = ristretto::rotate_primary(&space.b, &delta, &commitment).unwrap();
    assert!(ristretto::pair_matches(
        &ristretto::public(&a),
        &ristretto::public(&b),
        &space.public
    ));
    assert_eq!(read(&a, &b, &space.public, &wrap, &sealed).unwrap(), VALUE);
    assert_eq!(
        read(&space.a, &b, &space.public, &wrap, &sealed),
        Err(Refused::DoesNotOpen)
    );
}

#[test]
fn a_wrong_delta_is_detected() {
    let space = space();
    let rotation = ristretto::rotation(&mut rng());
    let other = ristretto::rotation(&mut rng());
    assert_eq!(
        ristretto::rotate_member(&space.a, &other.delta, &rotation.commitment).err(),
        Some(Refused::WrongDelta)
    );
    assert_eq!(
        ristretto::rotate_primary(&space.b, &other.delta, &rotation.commitment).err(),
        Some(Refused::WrongDelta)
    );
}

#[test]
fn a_join_and_a_rotation_of_another_group() {
    let space = space();
    let (wrap, sealed) = write(&space.public);
    let offer = ristretto::join_offer(&space.a, &mut rng());
    let accept = ristretto::join_accept(&offer.to_new_member, &mut rng());
    let (a2, b2) = (
        accept.share,
        ristretto::join_primary(&space.b, &offer.to_primary, &accept.to_primary),
    );
    assert_eq!(
        read(&a2, &b2, &space.public, &wrap, &sealed).unwrap(),
        VALUE
    );
    for x in [space.a, offer.to_primary, offer.to_new_member] {
        assert_eq!(
            read(&x, &b2, &space.public, &wrap, &sealed),
            Err(Refused::DoesNotOpen)
        );
    }
    assert_eq!(
        offer.to_new_member + b2 - (space.a + space.b),
        accept.to_primary
    );

    let Rotation { delta, commitment } = ristretto::rotation(&mut rng());
    let a1 = ristretto::rotate_member(&space.a, &delta, &commitment).unwrap();
    let b1 = ristretto::rotate_primary(&space.b, &delta, &commitment).unwrap();
    assert_eq!(
        read(&a1, &b1, &space.public, &wrap, &sealed).unwrap(),
        VALUE
    );
    assert_eq!(
        read(&a2, &b2, &space.public, &wrap, &sealed).unwrap(),
        VALUE
    );
}

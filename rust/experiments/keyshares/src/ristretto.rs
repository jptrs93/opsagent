use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, KeyInit, Nonce};
use curve25519_dalek::ristretto::CompressedRistretto;
use curve25519_dalek::traits::IsIdentity;
use curve25519_dalek::{RistrettoPoint, Scalar};
use hkdf::Hkdf;
use rand_core::CryptoRng;
use sha2::Sha256;

use crate::Refused;
use crate::sym::Dek;

pub const INFO: &[u8] = b"opendeploy keyshares spike ristretto255";

pub fn random_scalar(rng: &mut impl CryptoRng) -> Scalar {
    Scalar::random(rng)
}

pub fn public(x: &Scalar) -> RistrettoPoint {
    RistrettoPoint::mul_base(x)
}

pub fn encode(p: &RistrettoPoint) -> [u8; 32] {
    p.compress().to_bytes()
}

pub fn decode(bytes: &[u8]) -> Result<RistrettoPoint, Refused> {
    let point = CompressedRistretto::from_slice(bytes)
        .map_err(|_| Refused::BadPoint)?
        .decompress()
        .ok_or(Refused::BadPoint)?;
    if point.is_identity() {
        return Err(Refused::Identity);
    }
    Ok(point)
}

pub fn decode_scalar(bytes: &[u8; 32]) -> Result<Scalar, Refused> {
    Option::from(Scalar::from_canonical_bytes(*bytes)).ok_or(Refused::BadScalar)
}

pub fn pair_matches(
    member: &RistrettoPoint,
    primary: &RistrettoPoint,
    space: &RistrettoPoint,
) -> bool {
    member + primary == *space
}

pub struct Rotation {
    pub delta: Scalar,
    pub commitment: RistrettoPoint,
}

pub fn rotation(rng: &mut impl CryptoRng) -> Rotation {
    let delta = random_scalar(rng);
    Rotation {
        delta,
        commitment: public(&delta),
    }
}

fn check_delta(delta: &Scalar, commitment: &RistrettoPoint) -> Result<(), Refused> {
    if public(delta) == *commitment {
        Ok(())
    } else {
        Err(Refused::WrongDelta)
    }
}

pub fn rotate_member(
    a: &Scalar,
    delta: &Scalar,
    commitment: &RistrettoPoint,
) -> Result<Scalar, Refused> {
    check_delta(delta, commitment)?;
    Ok(a + delta)
}

pub fn rotate_primary(
    b: &Scalar,
    delta: &Scalar,
    commitment: &RistrettoPoint,
) -> Result<Scalar, Refused> {
    check_delta(delta, commitment)?;
    Ok(b - delta)
}

pub struct JoinOffer {
    pub to_new_member: Scalar,
    pub to_primary: Scalar,
}

pub fn join_offer(a_i: &Scalar, rng: &mut impl CryptoRng) -> JoinOffer {
    let w = random_scalar(rng);
    JoinOffer {
        to_new_member: a_i - w,
        to_primary: w,
    }
}

pub struct JoinAccept {
    pub share: Scalar,
    pub to_primary: Scalar,
}

pub fn join_accept(from_existing: &Scalar, rng: &mut impl CryptoRng) -> JoinAccept {
    let u = random_scalar(rng);
    JoinAccept {
        share: from_existing - u,
        to_primary: u,
    }
}

pub fn join_primary(b_i: &Scalar, w: &Scalar, u: &Scalar) -> Scalar {
    b_i + w + u
}

pub struct Wrap {
    pub enc: [u8; 32],
    pub ct: Vec<u8>,
}

fn wrap_key(dh: &RistrettoPoint, enc: &[u8; 32], space: &RistrettoPoint) -> Key {
    let mut key = Key::default();
    Hkdf::<Sha256>::new(None, dh.compress().as_bytes())
        .expand_multi_info(&[INFO, enc, &encode(space)], &mut key)
        .unwrap();
    key
}

pub fn wrap_dek(
    space: &RistrettoPoint,
    dek: &Dek,
    context: &[u8],
    rng: &mut impl CryptoRng,
) -> Wrap {
    let r = random_scalar(rng);
    let enc = encode(&public(&r));
    let ct = ChaCha20Poly1305::new(&wrap_key(&(space * r), &enc, space))
        .encrypt(
            &Nonce::default(),
            Payload {
                msg: &dek.0,
                aad: context,
            },
        )
        .unwrap();
    Wrap { enc, ct }
}

pub fn primary_partial(b: &Scalar, enc: &[u8]) -> Result<[u8; 32], Refused> {
    Ok(encode(&(decode(enc)? * b)))
}

pub fn open(
    a: &Scalar,
    space: &RistrettoPoint,
    wrap: &Wrap,
    partial: &[u8],
    context: &[u8],
) -> Result<Dek, Refused> {
    let dh = decode(&wrap.enc)? * a + decode(partial)?;
    if dh.is_identity() {
        return Err(Refused::DoesNotOpen);
    }
    ChaCha20Poly1305::new(&wrap_key(&dh, &wrap.enc, space))
        .decrypt(
            &Nonce::default(),
            Payload {
                msg: &wrap.ct,
                aad: context,
            },
        )
        .map(|dek| Dek(dek.try_into().expect("a DEK is 32 bytes")))
        .map_err(|_| Refused::DoesNotOpen)
}

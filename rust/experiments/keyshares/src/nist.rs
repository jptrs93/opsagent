use p256::elliptic_curve::group::GroupEncoding;
use p256::elliptic_curve::sec1::{FromSec1Point, ToSec1Point};
use p256::elliptic_curve::{Field, Group};
use p256::{AffinePoint, CompressedPoint, ProjectivePoint, Scalar, Sec1Point};
use rand_core::CryptoRng;

use crate::Refused;

pub fn random_scalar(rng: &mut impl CryptoRng) -> Scalar {
    Scalar::random(rng)
}

// `GENERATOR * x` ignores the precomputed basepoint table; only `mul_by_generator` uses it.
pub fn public(x: &Scalar) -> ProjectivePoint {
    ProjectivePoint::mul_by_generator(x)
}

pub fn encode(p: &ProjectivePoint) -> [u8; 33] {
    p.to_affine().to_bytes().into()
}

pub fn encode_uncompressed(p: &ProjectivePoint) -> [u8; 65] {
    p.to_affine()
        .to_sec1_point(false)
        .as_bytes()
        .try_into()
        .unwrap()
}

// The library also accepts tag 0x05 (compact) and the all-zero identity in 33 bytes; only 0x02/0x03 is canonical here.
pub fn decode(bytes: &[u8]) -> Result<ProjectivePoint, Refused> {
    if bytes.len() != 33 || !(bytes[0] == 2 || bytes[0] == 3) {
        return Err(Refused::BadPoint);
    }
    let repr = CompressedPoint::try_from(bytes).unwrap();
    Option::<AffinePoint>::from(AffinePoint::from_bytes(&repr))
        .map(ProjectivePoint::from)
        .ok_or(Refused::BadPoint)
}

pub fn decode_uncompressed(bytes: &[u8]) -> Result<ProjectivePoint, Refused> {
    if bytes.len() != 65 || bytes[0] != 4 {
        return Err(Refused::BadPoint);
    }
    let point = Sec1Point::from_bytes(bytes).map_err(|_| Refused::BadPoint)?;
    Option::<AffinePoint>::from(AffinePoint::from_sec1_point(&point))
        .map(ProjectivePoint::from)
        .ok_or(Refused::BadPoint)
}

pub fn decode_scalar(bytes: &[u8; 32]) -> Result<Scalar, Refused> {
    use p256::elliptic_curve::PrimeField;
    Option::from(Scalar::from_repr((*bytes).into())).ok_or(Refused::BadScalar)
}

pub fn space_public(member: &ProjectivePoint, primary: &ProjectivePoint) -> ProjectivePoint {
    member + primary
}

pub fn pair_matches(
    member: &ProjectivePoint,
    primary: &ProjectivePoint,
    space: &ProjectivePoint,
) -> bool {
    member + primary == *space
}

pub struct Rotation {
    pub delta: Scalar,
    pub commitment: ProjectivePoint,
}

pub fn rotation(rng: &mut impl CryptoRng) -> Rotation {
    let delta = random_scalar(rng);
    Rotation {
        delta,
        commitment: public(&delta),
    }
}

fn check_delta(delta: &Scalar, commitment: &ProjectivePoint) -> Result<(), Refused> {
    if public(delta) == *commitment {
        Ok(())
    } else {
        Err(Refused::WrongDelta)
    }
}

pub fn rotate_member(
    a: &Scalar,
    delta: &Scalar,
    commitment: &ProjectivePoint,
) -> Result<Scalar, Refused> {
    check_delta(delta, commitment)?;
    Ok(a + delta)
}

pub fn rotate_primary(
    b: &Scalar,
    delta: &Scalar,
    commitment: &ProjectivePoint,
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
        to_new_member: a_i - &w,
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
        share: from_existing - &u,
        to_primary: u,
    }
}

pub fn join_primary(b_i: &Scalar, w: &Scalar, u: &Scalar) -> Scalar {
    b_i + w + u
}

pub fn partial(b: &Scalar, ephemeral: &ProjectivePoint) -> ProjectivePoint {
    ephemeral * b
}

pub fn complete(
    a: &Scalar,
    ephemeral: &ProjectivePoint,
    partial: &ProjectivePoint,
) -> Result<AffinePoint, Refused> {
    let sum = ephemeral * a + partial;
    if bool::from(sum.is_identity()) {
        return Err(Refused::DoesNotOpen);
    }
    Ok(sum.to_affine())
}

use curve25519_dalek::ristretto::CompressedRistretto;
use curve25519_dalek::traits::IsIdentity;
use hpke::kem::DhP256HkdfSha256;
use hpke::{Deserializable, Kem};
use keyshares::{Refused, nist, nist_hpke, ristretto, rng};
use p256::elliptic_curve::group::GroupEncoding;
use p256::elliptic_curve::sec1::FromSec1Point;
use p256::{AffinePoint, CompressedPoint, ProjectivePoint, PublicKey, Sec1Point};

type Enc = <DhP256HkdfSha256 as Kem>::EncappedKey;

fn library_decodes_compressed(bytes: &[u8]) -> Option<AffinePoint> {
    AffinePoint::from_bytes(&CompressedPoint::try_from(bytes).unwrap()).into()
}

fn library_decodes_sec1(bytes: &[u8]) -> Option<AffinePoint> {
    AffinePoint::from_sec1_point(&Sec1Point::from_bytes(bytes).ok()?).into()
}

fn compressed_x(tag: u8, x: [u8; 32]) -> [u8; 33] {
    let mut bytes = [tag; 33];
    bytes[1..].copy_from_slice(&x);
    bytes
}

fn small_x(n: u8) -> [u8; 32] {
    let mut x = [0u8; 32];
    x[31] = n;
    x
}

const P256_P: [u8; 32] = [
    0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
];

#[test]
fn p256_wrong_lengths_are_refused() {
    let g = ProjectivePoint::GENERATOR;
    let compressed = nist::encode(&g);
    let uncompressed = nist::encode_uncompressed(&g);
    assert_eq!(nist::decode(&compressed[..32]), Err(Refused::BadPoint));
    assert_eq!(
        nist::decode(&[compressed.as_slice(), &[0]].concat()),
        Err(Refused::BadPoint)
    );
    assert_eq!(nist::decode(&uncompressed), Err(Refused::BadPoint));
    assert_eq!(
        nist::decode_uncompressed(&compressed),
        Err(Refused::BadPoint)
    );
    assert_eq!(
        nist::decode_uncompressed(&uncompressed[..64]),
        Err(Refused::BadPoint)
    );
    assert!(Enc::from_bytes(&compressed).is_err());
    assert!(Sec1Point::from_bytes(&compressed[..32]).is_err());
    let b = nist::random_scalar(&mut rng());
    assert_eq!(
        nist_hpke::primary_partial(&b, &uncompressed[..64]),
        Err(Refused::BadPoint)
    );
}

#[test]
fn p256_identity_is_refused_although_the_curve_types_decode_it() {
    let zeros = [0u8; 33];
    assert!(bool::from(
        library_decodes_compressed(&zeros).unwrap().is_identity()
    ));
    assert!(bool::from(
        library_decodes_sec1(&[0]).unwrap().is_identity()
    ));
    assert!(PublicKey::from_sec1_bytes(&[0]).is_err());
    assert!(Enc::from_bytes(&[0u8; 65]).is_err());
    assert_eq!(nist::decode(&zeros), Err(Refused::BadPoint));
    assert_eq!(nist::decode_uncompressed(&[0]), Err(Refused::BadPoint));
    assert_eq!(
        nist::decode_uncompressed(&[0u8; 65]),
        Err(Refused::BadPoint)
    );
}

#[test]
fn p256_points_off_the_curve_are_refused_by_the_library() {
    let mut uncompressed = nist::encode_uncompressed(&ProjectivePoint::GENERATOR);
    uncompressed[64] ^= 1;
    assert!(Sec1Point::from_bytes(uncompressed).is_ok());
    assert!(library_decodes_sec1(&uncompressed).is_none());
    assert!(PublicKey::from_sec1_bytes(&uncompressed).is_err());
    assert!(Enc::from_bytes(&uncompressed).is_err());
    assert_eq!(
        nist::decode_uncompressed(&uncompressed),
        Err(Refused::BadPoint)
    );

    let no_y = (1u8..=64)
        .map(|n| compressed_x(2, small_x(n)))
        .find(|b| library_decodes_compressed(b).is_none())
        .unwrap();
    assert!(PublicKey::from_sec1_bytes(&no_y).is_err());
    assert_eq!(nist::decode(&no_y), Err(Refused::BadPoint));
}

#[test]
fn p256_a_non_canonical_x_is_refused_by_the_library() {
    assert_eq!(
        nist::decode(&compressed_x(2, P256_P)),
        Err(Refused::BadPoint)
    );

    let n = (1u8..=64)
        .find(|n| library_decodes_compressed(&compressed_x(2, small_x(*n))).is_some())
        .unwrap();
    let mut x_plus_p = P256_P;
    let mut carry = n as u16;
    for byte in x_plus_p.iter_mut().rev() {
        let sum = *byte as u16 + carry;
        *byte = sum as u8;
        carry = sum >> 8;
    }
    assert_eq!(carry, 0);
    assert!(library_decodes_compressed(&compressed_x(2, x_plus_p)).is_none());
    assert_eq!(
        nist::decode(&compressed_x(2, x_plus_p)),
        Err(Refused::BadPoint)
    );
}

#[test]
fn p256_the_library_accepts_three_encodings_of_one_point() {
    let g = ProjectivePoint::GENERATOR;
    let compressed = nist::encode(&g);
    let uncompressed = nist::encode_uncompressed(&g);
    let compact = compressed_x(5, compressed[1..].try_into().unwrap());

    let decoded = [&compressed[..], &uncompressed[..], &compact[..]]
        .map(|b| PublicKey::from_sec1_bytes(b).unwrap().to_projective());
    assert_eq!(decoded[0], g);
    assert_eq!(decoded[1], g);
    assert!(decoded[2] == g || decoded[2] == -g);
    assert!(library_decodes_compressed(&compact).is_some());
    assert_eq!(nist::decode(&compact), Err(Refused::BadPoint));
    assert!(Enc::from_bytes(&uncompressed).is_ok());
}

const RISTRETTO_P: [u8; 32] = [
    0xed, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
];

#[test]
fn ristretto_wrong_lengths_are_refused_by_the_library() {
    let g = ristretto::encode(&ristretto::public(&ristretto::random_scalar(&mut rng())));
    assert!(CompressedRistretto::from_slice(&g[..31]).is_err());
    assert_eq!(ristretto::decode(&g[..31]), Err(Refused::BadPoint));
    assert_eq!(
        ristretto::decode(&[g.as_slice(), &[0]].concat()),
        Err(Refused::BadPoint)
    );
}

#[test]
fn ristretto_identity_is_refused_although_the_library_decodes_it() {
    let identity = CompressedRistretto([0u8; 32]).decompress().unwrap();
    assert!(identity.is_identity());
    assert_eq!(ristretto::decode(&[0u8; 32]), Err(Refused::Identity));
    let b = ristretto::random_scalar(&mut rng());
    assert_eq!(
        ristretto::primary_partial(&b, &[0u8; 32]),
        Err(Refused::Identity)
    );
}

#[test]
fn ristretto_non_canonical_encodings_are_refused_by_the_library() {
    let mut negative = [0u8; 32];
    negative[0] = 1;
    let mut high_bit = ristretto::encode(&ristretto::public(&ristretto::random_scalar(&mut rng())));
    high_bit[31] |= 0x80;
    for bytes in [RISTRETTO_P, negative, high_bit] {
        assert!(CompressedRistretto(bytes).decompress().is_none());
        assert_eq!(ristretto::decode(&bytes), Err(Refused::BadPoint));
    }
}

#[test]
fn ristretto_refuses_byte_strings_that_encode_no_point() {
    let refused = (0u8..=255)
        .map(|n| {
            let mut bytes = [0u8; 32];
            bytes[0] = n & 0xfe;
            bytes[1] = n;
            bytes
        })
        .filter(|b| CompressedRistretto(*b).decompress().is_none())
        .count();
    assert!(refused > 0);
}

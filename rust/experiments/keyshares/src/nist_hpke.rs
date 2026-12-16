use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, KeyInit, Nonce};
use core::convert::Infallible;
use hkdf::{Hkdf, HkdfExtract};
use hpke::aead::ChaCha20Poly1305 as HpkeChaCha;
use hpke::hybrid_array::typenum::{U32, U97};
use hpke::kdf::{HkdfSha256, Kdf};
use hpke::kem::{DhP256HkdfSha256, SharedSecret};
use hpke::{Deserializable, HpkeError, Kem, OpModeR, OpModeS, Serializable};
use p256::elliptic_curve::point::AffineCoordinates;
use p256::elliptic_curve::subtle::{Choice, ConstantTimeEq};
use p256::{ProjectivePoint, Scalar};

use rand_core::{CryptoRng, TryCryptoRng, TryRng};
use sha2::Sha256;

use crate::Refused;
use crate::nist;
use crate::sym::{self, Dek};

type StdKem = DhP256HkdfSha256;
pub const INFO: &[u8] = b"opendeploy keyshares spike";

pub struct Wrap {
    pub enc: [u8; 65],
    pub ct: Vec<u8>,
}

pub fn wrap_dek(
    space: &ProjectivePoint,
    dek: &Dek,
    context: &[u8],
    rng: &mut impl CryptoRng,
) -> Wrap {
    let pk = <StdKem as Kem>::PublicKey::from_bytes(&nist::encode_uncompressed(space)).unwrap();
    let (enc, ct) = hpke::single_shot_seal_with_rng::<HpkeChaCha, HkdfSha256, StdKem>(
        &OpModeS::Base,
        &pk,
        INFO,
        &dek.0,
        context,
        rng,
    )
    .unwrap();
    Wrap {
        enc: enc.to_bytes().into(),
        ct,
    }
}

struct Replay(Option<[u8; 32]>);

impl TryRng for Replay {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        unreachable!("HPKE draws its ephemeral key with fill_bytes")
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        unreachable!("HPKE draws its ephemeral key with fill_bytes")
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Infallible> {
        dst.copy_from_slice(&self.0.take().expect("HPKE draws its ephemeral key once"));
        Ok(())
    }
}

impl TryCryptoRng for Replay {}

// hpke 0.15.3 makes the ephemeral key as DeriveKeyPair(32 random bytes). The crate does not promise this; a test pins it.
pub fn wrap_dek_keeping_ephemeral(
    space: &ProjectivePoint,
    dek: &Dek,
    context: &[u8],
    rng: &mut impl CryptoRng,
) -> (Wrap, Scalar) {
    let ikm = sym::random_key(rng);
    let wrap = wrap_dek(space, dek, context, &mut Replay(Some(ikm)));
    let (ephemeral, _) = StdKem::derive_keypair(&ikm);
    (
        wrap,
        nist::decode_scalar(&ephemeral.to_bytes().into()).unwrap(),
    )
}

pub fn primary_partial(b: &Scalar, enc: &[u8]) -> Result<[u8; 33], Refused> {
    let ephemeral = nist::decode_uncompressed(enc)?;
    Ok(nist::encode(&nist::partial(b, &ephemeral)))
}

fn completed_x(a: &Scalar, wrap: &Wrap, partial: &[u8]) -> Result<[u8; 32], Refused> {
    let ephemeral = nist::decode_uncompressed(&wrap.enc)?;
    let partial = nist::decode(partial)?;
    Ok(nist::complete(a, &ephemeral, &partial)?.x().into())
}

fn to_dek(bytes: Vec<u8>) -> Dek {
    Dek(bytes.try_into().expect("a DEK is 32 bytes"))
}

pub fn open_by_hand(
    a: &Scalar,
    space: &ProjectivePoint,
    wrap: &Wrap,
    partial: &[u8],
    context: &[u8],
) -> Result<Dek, Refused> {
    let dh = completed_x(a, wrap, partial)?;
    let kem_suite = *b"KEM\x00\x10";
    let kem_context = [wrap.enc.as_slice(), &nist::encode_uncompressed(space)].concat();
    let (_, eae_prk) = labeled_extract(&kem_suite, &[], b"eae_prk", &dh);
    let mut shared = [0u8; 32];
    labeled_expand(
        &eae_prk,
        &kem_suite,
        b"shared_secret",
        &kem_context,
        &mut shared,
    );

    let suite = *b"HPKE\x00\x10\x00\x01\x00\x03";
    let (psk_id_hash, _) = labeled_extract(&suite, &[], b"psk_id_hash", &[]);
    let (info_hash, _) = labeled_extract(&suite, &[], b"info_hash", INFO);
    let schedule_context = [&[0u8][..], &psk_id_hash, &info_hash].concat();
    let (_, secret) = labeled_extract(&suite, &shared, b"secret", &[]);
    let mut key = [0u8; 32];
    let mut nonce = [0u8; 12];
    labeled_expand(&secret, &suite, b"key", &schedule_context, &mut key);
    labeled_expand(
        &secret,
        &suite,
        b"base_nonce",
        &schedule_context,
        &mut nonce,
    );

    ChaCha20Poly1305::new(&Key::from(key))
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &wrap.ct,
                aad: context,
            },
        )
        .map(to_dek)
        .map_err(|_| Refused::DoesNotOpen)
}

fn labeled_extract(
    suite: &[u8],
    salt: &[u8],
    label: &[u8],
    ikm: &[u8],
) -> ([u8; 32], Hkdf<Sha256>) {
    let mut extract = HkdfExtract::<Sha256>::new(Some(salt));
    for part in [b"HPKE-v1".as_slice(), suite, label, ikm] {
        extract.input_ikm(part);
    }
    let (prk, hkdf) = extract.finalize();
    (prk.into(), hkdf)
}

fn labeled_expand(prk: &Hkdf<Sha256>, suite: &[u8], label: &[u8], info: &[u8], out: &mut [u8]) {
    let length = (out.len() as u16).to_be_bytes();
    prk.expand_multi_info(&[&length, b"HPKE-v1", suite, label, info], out)
        .unwrap();
}

pub struct SplitP256;

#[derive(Clone)]
pub struct Completed {
    dh_x: [u8; 32],
    recipient: [u8; 65],
}

impl ConstantTimeEq for Completed {
    fn ct_eq(&self, other: &Self) -> Choice {
        self.dh_x.ct_eq(&other.dh_x) & self.recipient.ct_eq(&other.recipient)
    }
}

impl Serializable for Completed {
    type OutputSize = U97;

    fn write_exact(&self, buf: &mut [u8]) {
        buf[..32].copy_from_slice(&self.dh_x);
        buf[32..].copy_from_slice(&self.recipient);
    }
}

impl Deserializable for Completed {
    fn from_bytes(encoded: &[u8]) -> Result<Self, HpkeError> {
        Ok(Completed {
            dh_x: encoded[..32].try_into().unwrap(),
            recipient: encoded[32..].try_into().unwrap(),
        })
    }
}

impl Kem for SplitP256 {
    type PublicKey = <StdKem as Kem>::PublicKey;
    type PrivateKey = Completed;
    type EncappedKey = <StdKem as Kem>::EncappedKey;
    type NSecret = U32;
    const KEM_ID: u16 = <StdKem as Kem>::KEM_ID;

    fn sk_to_pk(sk: &Completed) -> Self::PublicKey {
        Self::PublicKey::from_bytes(&sk.recipient).unwrap()
    }

    fn derive_keypair(_ikm: &[u8]) -> (Completed, Self::PublicKey) {
        unreachable!("a split key has no key pair")
    }

    fn decap(
        sk: &Completed,
        pk_sender_id: Option<&Self::PublicKey>,
        encapped_key: &Self::EncappedKey,
    ) -> Result<SharedSecret<Self>, HpkeError> {
        assert!(pk_sender_id.is_none());
        let kem_context = [encapped_key.to_bytes().as_slice(), &sk.recipient].concat();
        let mut shared = SharedSecret::<Self>::default();
        HkdfSha256::extract_and_expand(&sk.dh_x, b"KEM\x00\x10", &kem_context, &mut shared.0)
            .unwrap();
        Ok(shared)
    }

    fn encap_with_rng(
        pk_recip: &Self::PublicKey,
        sender_id_keypair: Option<(&Completed, &Self::PublicKey)>,
        csprng: &mut impl CryptoRng,
    ) -> Result<(SharedSecret<Self>, Self::EncappedKey), HpkeError> {
        assert!(sender_id_keypair.is_none());
        let (shared, enc) = StdKem::encap_with_rng(pk_recip, None, csprng)?;
        Ok((SharedSecret(shared.0), enc))
    }
}

pub fn open_with_crate(
    a: &Scalar,
    space: &ProjectivePoint,
    wrap: &Wrap,
    partial: &[u8],
    context: &[u8],
) -> Result<Dek, Refused> {
    let completed = Completed {
        dh_x: completed_x(a, wrap, partial)?,
        recipient: nist::encode_uncompressed(space),
    };
    let enc = <StdKem as Kem>::EncappedKey::from_bytes(&wrap.enc).map_err(|_| Refused::BadPoint)?;
    hpke::single_shot_open::<HpkeChaCha, HkdfSha256, SplitP256>(
        &OpModeR::Base,
        &completed,
        &enc,
        INFO,
        &wrap.ct,
        context,
    )
    .map(to_dek)
    .map_err(|_| Refused::DoesNotOpen)
}

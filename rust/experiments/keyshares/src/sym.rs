use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, KeyInit, Nonce, XChaCha20Poly1305, XNonce};
use rand_core::CryptoRng;

use crate::Refused;

pub struct Dek(pub [u8; 32]);

pub struct OuterKey(pub [u8; 32]);

pub fn random_key(rng: &mut impl CryptoRng) -> [u8; 32] {
    let mut key = [0u8; 32];
    rng.fill_bytes(&mut key);
    key
}

pub fn seal_value(dek: &Dek, value: &[u8], context: &[u8]) -> Vec<u8> {
    ChaCha20Poly1305::new(&Key::from(dek.0))
        .encrypt(
            &Nonce::default(),
            Payload {
                msg: value,
                aad: context,
            },
        )
        .expect("a value fits the cipher")
}

pub fn open_value(dek: &Dek, sealed: &[u8], context: &[u8]) -> Result<Vec<u8>, Refused> {
    ChaCha20Poly1305::new(&Key::from(dek.0))
        .decrypt(
            &Nonce::default(),
            Payload {
                msg: sealed,
                aad: context,
            },
        )
        .map_err(|_| Refused::DoesNotOpen)
}

pub fn outer_seal(
    key: &OuterKey,
    space_id: &[u8],
    wrap: &[u8],
    rng: &mut impl CryptoRng,
) -> Vec<u8> {
    let mut nonce = XNonce::default();
    rng.fill_bytes(&mut nonce);
    let sealed = XChaCha20Poly1305::new(&Key::from(key.0))
        .encrypt(
            &nonce,
            Payload {
                msg: wrap,
                aad: space_id,
            },
        )
        .expect("a wrap fits the cipher");
    [nonce.as_slice(), &sealed].concat()
}

pub fn outer_open(key: &OuterKey, space_id: &[u8], sealed: &[u8]) -> Result<Vec<u8>, Refused> {
    let (nonce, body) = sealed.split_at(24);
    XChaCha20Poly1305::new(&Key::from(key.0))
        .decrypt(
            &XNonce::try_from(nonce).unwrap(),
            Payload {
                msg: body,
                aad: space_id,
            },
        )
        .map_err(|_| Refused::DoesNotOpen)
}

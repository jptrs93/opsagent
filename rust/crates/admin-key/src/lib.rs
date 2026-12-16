//! Shared administrative root derivation for the vault and browser.
use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroizing;

pub fn root_secret(code: &[u8], salt: &[u8]) -> Option<Zeroizing<[u8; 32]>> {
    let mut normalized = Zeroizing::new(Vec::new());
    for b in std::str::from_utf8(code).ok()?.trim().bytes() {
        if !matches!(b, b'-' | b' ') {
            normalized.push(b.to_ascii_uppercase())
        }
    }
    let params = Params::new(64 * 1024, 3, 4, Some(32)).unwrap();
    let mut key = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(&normalized, salt, key.as_mut())
        .ok()?;
    Some(key)
}

pub fn administrative_key(secret: &[u8; 32]) -> ring::signature::Ed25519KeyPair {
    let mut key = Zeroizing::new([0u8; 32]);
    hkdf::Hkdf::<sha2::Sha256>::new(Some(b"OpenDeploy/vault/v1"), secret)
        .expand(b"administrative signature", &mut *key)
        .unwrap();
    ring::signature::Ed25519KeyPair::from_seed_unchecked(&*key).unwrap()
}

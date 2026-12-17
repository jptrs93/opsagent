//! Tenant key custody. Wrapping and opening a root key belong on the
//! blocking pool. Ordinary records use the resident master key.
use crate::credentials::Credential;
use admin_key::{administrative_key, root_secret};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use custody::Share;
use datamodel::{
    Record,
    entities::core::*,
    protocols::{CustodialWriteParts, CustodyKeyContext, DataKeyWrap},
};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

mod local;
mod recovery;
use local::LocalKeys;
pub use recovery::{UnwrappedRoot, accept_mint, administrator, mint_recovery};

#[derive(Debug, Default)]
pub struct Vault(Mutex<Option<Arc<Master>>>);

#[derive(Debug)]
pub struct Master {
    pub version: PositiveU32,
    pub suite: CustodySuite,
    key: Credential,
    keeper: Credential,
    machine: Credential,
    identity: Credential,
    local: Mutex<LocalKeys>,
}

impl Vault {
    pub fn current(&self) -> Option<Arc<Master>> {
        self.0.lock().unwrap().clone()
    }
    pub fn unlock(&self, key: Master) {
        *self.0.lock().unwrap() = Some(Arc::new(key))
    }
}

fn seal(
    cipher: XChaCha20Poly1305,
    aad: &[u8],
    msg: &[u8],
) -> Option<(NonEmptyBytes, NonEmptyBytes)> {
    let mut nonce = [0; 24];
    getrandom::fill(&mut nonce).ok()?;
    let data = cipher.encrypt((&nonce).into(), Payload { aad, msg }).ok()?;
    Some((NonEmptyBytes(data), NonEmptyBytes(nonce.to_vec())))
}

fn open(cipher: XChaCha20Poly1305, aad: &[u8], nonce: &[u8], msg: &[u8]) -> Option<Vec<u8>> {
    let nonce: &[u8; 24] = nonce.try_into().ok()?;
    cipher
        .decrypt(XNonce::from_slice(nonce), Payload { aad, msg })
        .ok()
}

fn keeper_context(id: u64, key_id: u64, value: &[u8], wrap_hash: [u8; 32]) -> Vec<u8> {
    [
        b"OpenDeploy/keeper/v2".as_slice(),
        &id.to_be_bytes(),
        &custody::content_hash(key_id, value, wrap_hash),
    ]
    .concat()
}
impl Master {
    pub fn generate(version: PositiveU32, suite: CustodySuite) -> Result<Self, getrandom::Error> {
        Ok(Self {
            suite,
            version,
            key: Credential::generate()?,
            keeper: Credential::generate()?,
            machine: Credential::generate()?,
            identity: Credential::generate()?,
            local: Mutex::default(),
        })
    }

    /// The master a Go primary made for its migration and sealed as one
    /// value: the four secrets in the order of that value.
    pub fn from_migration(suite: CustodySuite, sealed: &[u8; 128]) -> Self {
        let part = |i: usize| Credential(sealed[32 * i..32 * (i + 1)].to_vec());
        Self {
            suite,
            version: PositiveU32(1),
            key: part(0),
            keeper: part(1),
            machine: part(2),
            identity: part(3),
            local: Mutex::default(),
        }
    }

    pub fn local_file(&self) -> Credential {
        Credential(self.machine.0.clone())
    }

    pub fn signer(&self) -> ring::signature::Ed25519KeyPair {
        signing_key(&self.identity, b"node signature")
    }

    pub fn member_seed(&self) -> Credential {
        Credential(derive(&self.identity.0, b"self-hosted member identity").to_vec())
    }

    pub fn protect(&self, id: u64, parts: &CustodialWriteParts) -> Option<SecretSealed> {
        if parts.custody.suite != self.suite || !custody::valid(parts) {
            return None;
        }
        let key_id = parts.custody.key.id;
        let wrap_hash = custody::wrap_hash(parts);
        let aad = keeper_context(id, key_id, &parts.encrypted_value.0, wrap_hash);
        let (ciphertext, nonce) = seal(
            XChaCha20Poly1305::new_from_slice(&self.keeper.0).ok()?,
            &aad,
            &parts.wrap.encoded(),
        )?;
        Some(SecretSealed::CustodialSealed(CustodialSealed {
            key_id,
            encrypted_value: parts.encrypted_value.clone(),
            wrap_hash,
            sealed_dek_wrap: KeeperSeal {
                keeper_key_version: self.version,
                ciphertext,
                nonce,
            },
        }))
    }
    pub fn unwrap_key(
        &self,
        id: u64,
        custody: CustodyKeyContext,
        c: &CustodialSealed,
    ) -> Option<CustodialWriteParts> {
        let seal = &c.sealed_dek_wrap;
        if self.version != seal.keeper_key_version
            || custody.key.id != c.key_id
            || self.suite != custody.suite
        {
            return None;
        }
        let aad = keeper_context(id, c.key_id, &c.encrypted_value.0, c.wrap_hash);
        let bytes = Zeroizing::new(open(
            XChaCha20Poly1305::new_from_slice(&self.keeper.0).ok()?,
            &aad,
            &seal.nonce.0,
            &seal.ciphertext.0,
        )?);
        let parts = CustodialWriteParts {
            custody,
            encrypted_value: c.encrypted_value.clone(),
            wrap: DataKeyWrap::decode(&bytes).ok()?,
        };
        (custody::wrap_hash(&parts) == c.wrap_hash).then_some(parts)
    }
    pub fn seal(&self, id: u64, bytes: &[u8]) -> Option<SecretSealed> {
        let (ciphertext, nonce) = seal(
            XChaCha20Poly1305::new_from_slice(&self.key.0).ok()?,
            format!("opendeploy-secret:s{id}").as_bytes(),
            bytes,
        )?;
        Some(SecretSealed::PrimarySealed(PrimarySealed {
            master_key_version: self.version,
            ciphertext,
            nonce,
        }))
    }
    pub fn unseal(&self, id: u64, secret: &SecretSealed) -> Option<Vec<u8>> {
        let SecretSealed::PrimarySealed(s) = secret else {
            return None;
        };
        if s.master_key_version != self.version {
            return None;
        }
        open(
            XChaCha20Poly1305::new_from_slice(&self.key.0).ok()?,
            format!("opendeploy-secret:s{id}").as_bytes(),
            &s.nonce.0,
            &s.ciphertext.0,
        )
    }
}
fn derive(secret: &[u8], info: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0u8; 32]);
    hkdf::Hkdf::<sha2::Sha256>::new(Some(b"OpenDeploy/vault/v1"), secret)
        .expand(info, &mut *key)
        .unwrap();
    key
}

#[cfg(test)]
mod tests;

fn signing_key(secret: &Credential, domain: &[u8]) -> ring::signature::Ed25519KeyPair {
    ring::signature::Ed25519KeyPair::from_seed_unchecked(&*derive(&secret.0, domain)).unwrap()
}

pub fn node_signer(secret: &Credential) -> ring::signature::Ed25519KeyPair {
    signing_key(secret, b"node signature")
}

pub fn node_public_key(secret: &Credential) -> NonEmptyBytes {
    use ring::signature::KeyPair;
    NonEmptyBytes(
        signing_key(secret, b"node signature")
            .public_key()
            .as_ref()
            .to_vec(),
    )
}

pub fn founder(code: &Credential) -> ring::signature::Ed25519KeyPair {
    signing_key(code, b"control founder")
}

impl Master {
    pub fn signing_public_key(&self) -> NonEmptyBytes {
        node_public_key(&self.identity)
    }
}

pub fn valid_signature(key: &NonEmptyBytes, digest: &[u8; 32], signature: &NonEmptyBytes) -> bool {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &key.0)
        .verify(digest, &signature.0)
        .is_ok()
}

pub fn valid_offer(offer: &MintOffer, leader: &ControlMember) -> bool {
    offer
        .signature
        .as_ref()
        .is_some_and(|s| valid_signature(&leader.signing_public_key, &offer.terms.digest(), s))
}
pub mod replication;

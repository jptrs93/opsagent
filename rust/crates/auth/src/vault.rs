//! Tenant key custody. Wrapping and opening a root key belong on the
//! blocking pool. Ordinary records use the resident master key.
use crate::credentials::Credential;
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use datamodel::entities::core::{NonEmptyBytes, PositiveU32, RootKey, SealedSecret};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

const ROOT: &[u8] = b"opendeploy-keyslot:recovery";

#[derive(Debug, Default)]
pub struct Vault(Mutex<Option<Arc<Master>>>);

#[derive(Debug)]
pub struct Master {
    pub version: PositiveU32,
    key: Credential,
}

impl Vault {
    pub fn current(&self) -> Option<Arc<Master>> {
        self.0.lock().unwrap().clone()
    }
    pub fn unlock(&self, key: Master) {
        *self.0.lock().unwrap() = Some(Arc::new(key))
    }
}

fn cipher(code: &[u8], salt: &[u8]) -> Option<XChaCha20Poly1305> {
    let mut normalized = Credential(Vec::new());
    for b in std::str::from_utf8(code).ok()?.trim().bytes() {
        if !matches!(b, b'-' | b' ') {
            normalized.0.push(b.to_ascii_uppercase())
        }
    }
    let params = Params::new(64 * 1024, 3, 4, Some(32)).unwrap();
    let mut key = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(&normalized.0, salt, key.as_mut())
        .ok()?;
    Some(XChaCha20Poly1305::new((&*key).into()))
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

impl Master {
    pub fn generate(version: PositiveU32) -> Result<Self, getrandom::Error> {
        Ok(Self {
            version,
            key: Credential::generate()?,
        })
    }

    /// File format for a self-hosted primary. This is private machine
    /// state and must never be included in a log backup.
    pub fn local_file(&self) -> Credential {
        let mut bytes = self.version.0.to_le_bytes().to_vec();
        bytes.extend_from_slice(&self.key.0);
        Credential(bytes)
    }

    pub fn from_local_file(bytes: Credential) -> Option<Self> {
        if bytes.0.len() != 36 {
            return None;
        }
        let version = PositiveU32(u32::from_le_bytes(bytes.0[..4].try_into().unwrap()));
        Some(Self {
            version,
            key: Credential(bytes.0[4..].to_vec()),
        })
    }

    pub fn recover(root: &RootKey, code: &Credential) -> Option<Self> {
        let cipher = cipher(&code.0, &root.kdf_salt.0)?;
        let key = Credential(open(cipher, ROOT, &root.nonce.0, &root.wrapped_smk.0)?);
        (key.0.len() == 32).then_some(Self {
            version: root.smk_version,
            key,
        })
    }

    pub fn wrap(&self) -> Option<(RootKey, Credential)> {
        let raw = Credential::generate().ok()?;
        let encoded = Zeroizing::new(data_encoding::BASE32_NOPAD.encode(&raw.0));
        let code = Credential(encoded.as_bytes().chunks(5).collect::<Vec<_>>().join(&b'-'));
        let mut salt = vec![0; 16];
        getrandom::fill(&mut salt).ok()?;
        let (wrapped_smk, nonce) = seal(cipher(&code.0, &salt)?, ROOT, &self.key.0)?;
        Some((
            RootKey {
                id: 0,
                smk_version: self.version,
                wrapped_smk,
                nonce,
                kdf_salt: NonEmptyBytes(salt),
                revoked_at: None,
            },
            code,
        ))
    }
    pub fn seal(&self, id: u64, bytes: &[u8]) -> Option<SealedSecret> {
        let (ciphertext, nonce) = seal(
            XChaCha20Poly1305::new_from_slice(&self.key.0).ok()?,
            format!("opendeploy-secret:s{id}").as_bytes(),
            bytes,
        )?;
        Some(SealedSecret {
            smk_version: self.version,
            ciphertext,
            nonce,
        })
    }
    pub fn unseal(&self, id: u64, secret: &SealedSecret) -> Option<Vec<u8>> {
        if self.version != secret.smk_version {
            return None;
        }
        open(
            XChaCha20Poly1305::new_from_slice(&self.key.0).ok()?,
            format!("opendeploy-secret:s{id}").as_bytes(),
            &secret.nonce.0,
            &secret.ciphertext.0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cannot_open_another_record_or_another_tenant() {
        let master = Master::generate(PositiveU32(1)).unwrap();
        let secret = master.seal(7, b"value").unwrap();
        assert_eq!(master.unseal(7, &secret).unwrap(), b"value");
        assert!(master.unseal(8, &secret).is_none());
        assert!(
            Master::generate(PositiveU32(1))
                .unwrap()
                .unseal(7, &secret)
                .is_none()
        );
    }
}

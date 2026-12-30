//! The keys a node holds for its cluster: the versions of the guard key
//! and its shares of scope keys, all in its local store under its local storage key.
use crate::credentials::Credential;
pub use crate::node::MachineKeys;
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

mod control;
mod local;
mod recovery;
mod root;
pub use admin_key::root::Phrase;
pub use control::{
    CheckedSubmission, authority_signer, check_submission, countersign, propose, verify_control_key,
};
use local::LocalKeys;
pub use recovery::{Recovered, accept_mint, mint_recovery, recovered_keys};
pub use root::{RootKeys, RootSigner, generate_wrapping_key, root_bundle, verify_bundle_file};

#[derive(Debug, Default)]
pub struct Vault(Mutex<Option<Arc<NodeKeys>>>);

/// The machine keys of the node and its local store. Every key enters the store
/// before the record that names it is published.
#[derive(Debug)]
pub struct NodeKeys {
    pub suite: CustodySuite,
    machine_keys: Arc<MachineKeys>,
    local: Arc<Mutex<LocalKeys>>,
}

impl Vault {
    pub fn current(&self) -> Option<Arc<NodeKeys>> {
        self.0.lock().unwrap().clone()
    }
    pub fn unlock(&self, key: NodeKeys) {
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

fn guard_context(id: u64, key_id: u64, value: &[u8], wrap_hash: [u8; 32]) -> Vec<u8> {
    // These exact bytes authenticate existing seals, including those in backups.
    [
        b"OpenDeploy/keeper/v2".as_slice(),
        &id.to_be_bytes(),
        &custody::content_hash(key_id, value, wrap_hash),
    ]
    .concat()
}

/// One version of the guard key. It opens the outer seal. The data key
/// inside the wrap still requires the key of the scope.
#[derive(Debug)]
struct Guard {
    material: Credential,
}

impl Guard {
    fn seal_wrap(&self, version: PositiveU32, aad: &[u8], wrap: &DataKeyWrap) -> Option<GuardSeal> {
        let cipher = XChaCha20Poly1305::new_from_slice(&self.material.0).ok()?;
        let (ciphertext, nonce) = seal(cipher, aad, &wrap.encoded())?;
        Some(GuardSeal {
            guard_key_version: version,
            ciphertext,
            nonce,
        })
    }

    fn open_wrap(&self, aad: &[u8], seal: &GuardSeal) -> Option<DataKeyWrap> {
        let cipher = XChaCha20Poly1305::new_from_slice(&self.material.0).ok()?;
        let bytes = Zeroizing::new(open(cipher, aad, &seal.nonce.0, &seal.ciphertext.0)?);
        DataKeyWrap::decode(&bytes).ok()
    }
}

impl NodeKeys {
    pub fn new(machine_keys: impl Into<Arc<MachineKeys>>, suite: CustodySuite) -> Self {
        Self {
            suite,
            machine_keys: machine_keys.into(),
            local: Arc::default(),
        }
    }

    pub fn machine_keys(&self) -> &Arc<MachineKeys> {
        &self.machine_keys
    }

    pub fn signer(&self) -> ring::signature::Ed25519KeyPair {
        self.machine_keys.signer()
    }

    /// Seal under the current guard version, which the caller reads from
    /// the state.
    pub fn protect(
        &self,
        id: u64,
        version: PositiveU32,
        parts: &CustodialWriteParts,
    ) -> Option<CustodialSealed> {
        if parts.custody.suite != self.suite || !custody::valid(parts) {
            return None;
        }
        let key_id = parts.custody.key.id;
        let wrap_hash = custody::wrap_hash(parts);
        let aad = guard_context(id, key_id, &parts.encrypted_value.0, wrap_hash);
        let sealed_dek_wrap = self.guard(version)?.seal_wrap(version, &aad, &parts.wrap)?;
        Some(CustodialSealed {
            key_id,
            encrypted_value: parts.encrypted_value.clone(),
            wrap_hash,
            sealed_dek_wrap,
        })
    }
    pub fn unwrap_key(
        &self,
        id: u64,
        custody: CustodyKeyContext,
        c: &CustodialSealed,
    ) -> Option<CustodialWriteParts> {
        let seal = &c.sealed_dek_wrap;
        if custody.key.id != c.key_id || self.suite != custody.suite {
            return None;
        }
        let aad = guard_context(id, c.key_id, &c.encrypted_value.0, c.wrap_hash);
        let parts = CustodialWriteParts {
            custody,
            encrypted_value: c.encrypted_value.clone(),
            wrap: self.guard(seal.guard_key_version)?.open_wrap(&aad, seal)?,
        };
        (custody::wrap_hash(&parts) == c.wrap_hash).then_some(parts)
    }
}
#[cfg(test)]
pub(crate) mod tests;

impl NodeKeys {
    pub fn signing_key(&self) -> NodeSigningKey {
        self.machine_keys.signing_key()
    }
}

pub fn valid_signature(key: &[u8], digest: &[u8; 32], signature: &[u8]) -> bool {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(digest, signature)
        .is_ok()
}

pub fn valid_offer(
    offer: &MintOffer,
    cluster: &[u8; 32],
    state: &datamodel::control::ControlState,
) -> bool {
    let leader = ::control::leader(state);
    let terms = &offer.terms;
    terms.cluster == *cluster
        && terms.leader == leader.id
        && terms.leadership_epoch.0 == ::control::leadership_epoch(state)
        && verify_control_key(&leader.keys.signing_key, &terms.digest(), &offer.signature)
}
pub mod replication;

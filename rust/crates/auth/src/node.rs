//! Independently generated participant keys, installed as one private file.
use crate::credentials::Credential;
use curve25519_dalek::MontgomeryPoint;
use datamodel::{
    Record,
    control::{SignatureScheme, SigningKey},
    entities::core::{NodeSignatureScheme, NodeSigningKey},
    node::enrollment_digest,
    partitions::unredacted::Node,
};
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use zeroize::Zeroizing;

/// The key pair that signs for a node.
pub type Signer = Ed25519KeyPair;

const P256_ORDER: [u8; 32] = [
    0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xbc, 0xe6, 0xfa, 0xad, 0xa7, 0x17, 0x9e, 0x84, 0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25, 0x51,
];

type Secret = Zeroizing<[u8; 32]>;

pub struct MachineKeys {
    signing: Secret,
    tls: Secret,
    network: Secret,
    local: Secret,
}

impl std::fmt::Debug for MachineKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MachineKeys")
    }
}

fn random() -> Option<Secret> {
    let mut bytes = Zeroizing::new([0; 32]);
    getrandom::fill(&mut *bytes).ok()?;
    Some(bytes)
}

fn valid_scalar(key: &[u8; 32]) -> bool {
    *key != [0; 32] && *key < P256_ORDER
}

fn transport() -> Option<Secret> {
    loop {
        let key = random()?;
        if valid_scalar(&key) {
            return Some(key);
        }
    }
}

impl MachineKeys {
    pub const FILE: &'static str = "node.keys";

    pub fn generate() -> Option<Self> {
        Some(Self {
            signing: random()?,
            tls: transport()?,
            network: random()?,
            local: random()?,
        })
    }

    pub fn read(path: &std::path::Path) -> std::io::Result<Self> {
        let file = Credential(std::fs::read(path)?);
        Self::from_file(&file.0).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid machine keys in {}", path.display()),
            )
        })
    }

    pub fn from_file(content: &[u8]) -> Option<Self> {
        let ([signing, tls, network, local], []) = content.as_chunks::<32>() else {
            return None;
        };
        valid_scalar(tls).then(|| Self {
            signing: Zeroizing::new(*signing),
            tls: Zeroizing::new(*tls),
            network: Zeroizing::new(*network),
            local: Zeroizing::new(*local),
        })
    }

    pub fn file(&self) -> Credential {
        let mut bytes = Vec::with_capacity(128);
        for key in [&self.signing, &self.tls, &self.network, &self.local] {
            bytes.extend_from_slice(&**key);
        }
        Credential(bytes)
    }

    pub fn with_fresh_transport(&self) -> Option<Self> {
        Some(Self {
            signing: self.signing.clone(),
            tls: transport()?,
            network: self.network.clone(),
            local: self.local.clone(),
        })
    }

    /// Preserve local ciphertext and workload networking during a planned
    /// participant identity change. Loss of the whole file needs replacement.
    pub fn with_fresh_identity(&self) -> Option<Self> {
        Some(Self {
            signing: random()?,
            ..self.with_fresh_transport()?
        })
    }

    pub fn signer(&self) -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&*self.signing).unwrap()
    }

    pub fn signing_key(&self) -> NodeSigningKey {
        NodeSigningKey::ed25519(self.signer().public_key().as_ref())
    }

    pub fn principal_key(&self) -> SigningKey {
        SigningKey {
            scheme: SignatureScheme::Ed25519,
            public_key: self.signer().public_key().as_ref().to_vec(),
        }
    }

    pub fn tls_scalar(&self) -> Secret {
        self.tls.clone()
    }

    pub fn wireguard(&self) -> Secret {
        self.network.clone()
    }

    pub fn wireguard_public_key(&self) -> [u8; 32] {
        MontgomeryPoint::mul_base_clamped(*self.wireguard()).to_bytes()
    }

    /// Node.enrollment_signature of the request this machine makes with an
    /// invite. It covers the three public keys of the participant.
    pub fn sign_enrollment(
        &self,
        cluster: &[u8; 32],
        invite: u64,
        tls_key_fingerprint: &[u8; 32],
    ) -> [u8; 64] {
        let digest = enrollment_digest(
            cluster,
            invite,
            &self.signing_key().encoded(),
            tls_key_fingerprint,
            &self.wireguard_public_key(),
        );
        self.signer().sign(&digest).as_ref().try_into().unwrap()
    }

    /// Encrypts what the node holds in its local store. No other machine
    /// has it and it is no part of the identity of the node.
    pub fn machine_key(&self) -> Zeroizing<[u8; 32]> {
        self.local.clone()
    }
}

/// What a client checks before it accepts the request of a node, so that
/// the fingerprint the operator compared vouches for all three keys.
pub fn verify_enrollment(cluster: &[u8; 32], node: &Node) -> bool {
    let NodeSignatureScheme::Ed25519 = node.signing_key.scheme;
    node.enrollment_digest(cluster)
        .zip(node.enrollment_signature)
        .is_some_and(|(digest, signature)| {
            UnparsedPublicKey::new(&ED25519, &node.signing_key.public_key.0)
                .verify(&digest, &signature)
                .is_ok()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_replacement_keeps_the_other_keys() {
        let original = MachineKeys::generate().unwrap();
        let rotated = original.with_fresh_transport().unwrap();
        let loaded = MachineKeys::from_file(&rotated.file().0).unwrap();
        assert_eq!(original.signing_key(), loaded.signing_key());
        assert_eq!(
            original.wireguard_public_key(),
            loaded.wireguard_public_key()
        );
        assert_eq!(original.machine_key(), loaded.machine_key());
        assert_ne!(original.tls_scalar(), loaded.tls_scalar());
        assert_eq!(rotated.tls_scalar(), loaded.tls_scalar());
        let replaced = original.with_fresh_identity().unwrap();
        assert_ne!(original.signing_key(), replaced.signing_key());
        assert_ne!(original.tls_scalar(), replaced.tls_scalar());
        assert_eq!(original.machine_key(), replaced.machine_key());
        assert_eq!(original.wireguard(), replaced.wireguard());
    }

    #[test]
    fn the_file_contains_four_independent_keys() {
        let keys = MachineKeys::generate().unwrap();
        let file = keys.file();
        let loaded = MachineKeys::from_file(&file.0).unwrap();
        assert_eq!(loaded.file().0, file.0);
        assert_eq!(loaded.signing_key(), keys.signing_key());
        assert_ne!(keys.machine_key(), keys.wireguard());
        assert!(MachineKeys::from_file(&file.0[..127]).is_none());
        assert!(MachineKeys::from_file(&[0; 128]).is_none());
        assert!(MachineKeys::from_file(&[255; 128]).is_none());
        assert!(MachineKeys::from_file(&[1; 129]).is_none());
    }
}

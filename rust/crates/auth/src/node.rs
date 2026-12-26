//! The keys of a node. A machine keeps one seed and derives every key it
//! needs from it under a label of its own.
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

const SALT: &[u8] = b"OpenDeploy/node/v1";
const P256_ORDER: [u8; 32] = [
    0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xbc, 0xe6, 0xfa, 0xad, 0xa7, 0x17, 0x9e, 0x84, 0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25, 0x51,
];

pub struct Seed(Zeroizing<[u8; 32]>);

impl std::fmt::Debug for Seed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Seed")
    }
}

impl Seed {
    pub const FILE: &'static str = "node.seed";

    pub fn generate() -> Option<Self> {
        let mut seed = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *seed).ok()?;
        Some(Self(seed))
    }

    pub fn from_file(content: &[u8]) -> Option<Self> {
        Some(Self(Zeroizing::new(content.try_into().ok()?)))
    }

    pub fn file(&self) -> Credential {
        Credential(self.0.to_vec())
    }

    fn expand<const N: usize>(&self, label: &[u8]) -> Zeroizing<[u8; N]> {
        let mut key = Zeroizing::new([0; N]);
        hkdf::Hkdf::<sha2::Sha256>::new(Some(SALT), &*self.0)
            .expand(label, &mut *key)
            .unwrap();
        key
    }

    pub fn signer(&self) -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&*self.expand::<32>(b"signing")).unwrap()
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

    /// The first 32 bytes of the stream that are a scalar of P-256, read
    /// as a big-endian number between one and the order of the group.
    pub fn tls_scalar(&self) -> Zeroizing<[u8; 32]> {
        let stream = self.expand::<256>(b"tls");
        let scalar = stream
            .as_chunks::<32>()
            .0
            .iter()
            .find(|c| c.iter().any(|&b| b != 0) && **c < P256_ORDER)
            .expect("no scalar of P-256 in 256 bytes");
        Zeroizing::new(*scalar)
    }

    pub fn wireguard(&self) -> Zeroizing<[u8; 32]> {
        self.expand(b"wireguard")
    }

    pub fn wireguard_public_key(&self) -> [u8; 32] {
        MontgomeryPoint::mul_base_clamped(*self.wireguard()).to_bytes()
    }

    /// Node.enrollment_signature of the request this machine makes with an
    /// invite. It covers the three public keys of the seed.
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
        self.expand(b"local store")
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

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn a_seed_derives_the_same_keys_each_time() {
        let seed = Seed::from_file(&[0x42; 32]).unwrap();
        assert_eq!(
            hex(&seed.signing_key().public_key.0),
            "1d463b0dbaf4fc708308b2c38217a78df43d86bd33d1a02e9fb7927f11c7010f"
        );
        assert_eq!(
            hex(&*seed.tls_scalar()),
            "51f936b3f169503f60b51dec8ce19257bb97ce06c0d84a1e987288bb9b91b16f"
        );
        assert_eq!(
            hex(&*seed.wireguard()),
            "1414e53242a7fc34eed44ceb8d16a59a2912ef91ec3c55608720422e7319ff62"
        );
        assert_eq!(
            hex(&seed.wireguard_public_key()),
            "18157451fc049d6a215b98cc1a191fb7af6d6d2751bedac70639b4215740f269"
        );
        assert_eq!(
            hex(&*seed.machine_key()),
            "33b21fb7377f17f6e526824929fed0d1ab7e7438cae0f42a452fa50371c171b8"
        );
        assert!(Seed::from_file(&[0x42; 31]).is_none());
        let other = Seed::generate().unwrap();
        assert_ne!(other.file().0, seed.file().0);
        assert_ne!(other.signing_key(), seed.signing_key());
        assert_eq!(
            seed.principal_key().public_key,
            seed.signing_key().public_key.0
        );
    }
}

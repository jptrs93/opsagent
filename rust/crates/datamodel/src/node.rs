//! What a node signs at its enrolment and the fingerprint an operator compares.
use crate::{Record, entities::core::*};
use sha2::{Digest, Sha256};

impl NodeSigningKey {
    pub fn ed25519(public_key: &[u8]) -> Self {
        Self {
            scheme: NodeSignatureScheme::Ed25519,
            public_key: NonEmptyBytes(public_key.to_vec()),
        }
    }

    pub fn well_formed(&self) -> bool {
        match self.scheme {
            NodeSignatureScheme::Ed25519 => self.public_key.0.len() == 32,
        }
    }

    /// Eight groups of four hexadecimal digits, the form the machine and
    /// every client show.
    pub fn fingerprint(&self) -> String {
        fingerprint(&self.encoded())
    }
}

pub fn fingerprint(signing_key: &[u8]) -> String {
    let digest = Sha256::new()
        .chain_update(b"OpenDeploy/node-key-fingerprint/v1")
        .chain_update(signing_key)
        .finalize();
    let mut text = String::with_capacity(39);
    for (i, pair) in digest[..16].chunks(2).enumerate() {
        if i > 0 {
            text.push('-');
        }
        for byte in pair {
            text.push_str(&format!("{byte:02x}"));
        }
    }
    text
}

pub fn enrollment_digest(
    cluster: &[u8; 32],
    invite: u64,
    signing_key: &[u8],
    tls_key_fingerprint: &[u8; 32],
    wg_public_key: &[u8; 32],
) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"OpenDeploy/node-enrolment/v1")
        .chain_update(cluster)
        .chain_update(invite.to_be_bytes())
        .chain_update((signing_key.len() as u64).to_be_bytes())
        .chain_update(signing_key)
        .chain_update(tls_key_fingerprint)
        .chain_update(wg_public_key)
        .finalize()
        .into()
}

impl crate::partitions::unredacted::Node {
    /// The participant identity shared with control. WireGuard is specific
    /// to the node and does not participate in the match.
    pub fn participant_keys(&self) -> crate::control::ParticipantKeys {
        use crate::control::{ParticipantKeys, SignatureScheme, SigningKey};
        ParticipantKeys::member(
            SigningKey {
                scheme: match self.signing_key.scheme {
                    NodeSignatureScheme::Ed25519 => SignatureScheme::Ed25519,
                },
                public_key: self.signing_key.public_key.0.clone(),
            },
            self.reported.tls_key_fingerprint,
        )
    }

    pub fn enrollment_digest(&self, cluster: &[u8; 32]) -> Option<[u8; 32]> {
        Some(enrollment_digest(
            cluster,
            self.invite?,
            &self.signing_key.encoded(),
            &self.reported.tls_key_fingerprint,
            &self.reported.wg_public_key,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn the_fingerprint_and_the_enrolment_digest_are_fixed() {
        let key = NodeSigningKey::ed25519(&[7; 32]);
        assert_eq!(key.fingerprint(), fingerprint(&key.encoded()));
        assert_eq!(key.fingerprint().len(), 39);
        assert_eq!(key.fingerprint(), "b4a3-6bc6-f8de-cc6e-ee4b-47b2-4e6a-894f");
        let digest = enrollment_digest(&[1; 32], 9, &key.encoded(), &[2; 32], &[3; 32]);
        assert_eq!(
            hex(&digest),
            "442c84f62654527c242a7d1065758f858ecdce8bcfc71772687e08edfd753eed"
        );
        for changed in [
            enrollment_digest(&[0; 32], 9, &key.encoded(), &[2; 32], &[3; 32]),
            enrollment_digest(&[1; 32], 8, &key.encoded(), &[2; 32], &[3; 32]),
            enrollment_digest(
                &[1; 32],
                9,
                &NodeSigningKey::ed25519(&[8; 32]).encoded(),
                &[2; 32],
                &[3; 32],
            ),
            enrollment_digest(&[1; 32], 9, &key.encoded(), &[4; 32], &[3; 32]),
            enrollment_digest(&[1; 32], 9, &key.encoded(), &[2; 32], &[4; 32]),
        ] {
            assert_ne!(digest, changed);
        }
    }
}

impl crate::control::ParticipantKeys {
    pub fn signing(signing_key: crate::control::SigningKey) -> Self {
        Self {
            signing_key,
            tls_key_fingerprint: None,
        }
    }

    pub fn member(signing_key: crate::control::SigningKey, fingerprint: [u8; 32]) -> Self {
        Self {
            signing_key,
            tls_key_fingerprint: Some(fingerprint),
        }
    }
}

//! The browser compresses only exact matches. Both forms retain the signed
//! message so stream hashing needs neither settings nor prior state.
use super::{WebAuthnAssertion, WriteProof};
use base64ct::{Base64UrlUnpadded, Encoding};
use sha2::{Digest, Sha256};
use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProofScheme {
    Ed25519,
    P256,
    WebAuthn(WebAuthnAssertion),
    WebAuthnCompactV1 {
        authenticator_data: [u8; 37],
        client_data_hash: [u8; 32],
        random: [u8; 16],
        suffix: Vec<u8>,
    },
}

pub fn passkey_challenge(random: &[u8; 16], digest: &[u8; 32]) -> [u8; 48] {
    let mut challenge = [0; 48];
    challenge[..16].copy_from_slice(random);
    challenge[16..].copy_from_slice(digest);
    challenge
}

fn template(origin: &str, challenge: &[u8; 48]) -> Vec<u8> {
    let challenge = Base64UrlUnpadded::encode_string(challenge);
    format!(
        r#"{{"type":"webauthn.get","challenge":"{challenge}","origin":"{origin}","crossOrigin":false"#
    )
    .into_bytes()
}

impl WriteProof {
    /// The challenge and origin are the expected values, independent of
    /// the assertion. The original byte sequence must survive exactly.
    pub fn compress_passkey(&mut self, origin: &str, challenge: &[u8; 48]) {
        let ProofScheme::WebAuthn(assertion) = &self.scheme else {
            return;
        };
        let prefix = template(origin, challenge);
        let Some(suffix) = assertion
            .client_data_json
            .strip_prefix(prefix.as_slice())
            .and_then(|s| s.strip_suffix(b"}"))
            .filter(|s| s.is_empty() || s.starts_with(b","))
        else {
            return;
        };
        self.scheme = ProofScheme::WebAuthnCompactV1 {
            authenticator_data: assertion.authenticator_data,
            client_data_hash: Sha256::digest(&assertion.client_data_json).into(),
            random: challenge[..16].try_into().unwrap(),
            suffix: suffix.to_vec(),
        };
    }

    /// Callers must perform identical WebAuthn checks on the expanded
    /// assertion, including parsing all client data and verifying the ES256
    /// signature. The cached commitment is never trusted for verification.
    pub fn expand_passkey(
        &self,
        origin: &str,
        digest: &[u8; 32],
    ) -> Option<Cow<'_, WebAuthnAssertion>> {
        match &self.scheme {
            ProofScheme::WebAuthn(a) => Some(Cow::Borrowed(a)),
            ProofScheme::WebAuthnCompactV1 {
                authenticator_data,
                client_data_hash,
                random,
                suffix,
            } => {
                if !suffix.is_empty() && !suffix.starts_with(b",") {
                    return None;
                }
                let mut json = template(origin, &passkey_challenge(random, digest));
                json.extend_from_slice(suffix);
                json.push(b'}');
                if &<[u8; 32]>::from(Sha256::digest(&json)) != client_data_hash {
                    return None;
                }
                Some(Cow::Owned(WebAuthnAssertion {
                    authenticator_data: *authenticator_data,
                    client_data_json: json,
                }))
            }
            _ => None,
        }
    }
}

/// Appendix D uses a synthetic DER pair so it tests the encoding
/// independently of any particular authenticator or signing implementation.
#[test]
fn canonical_proof_vector() {
    use crate::Record;
    let origin = "https://example.org";
    let challenge = passkey_challenge(&std::array::from_fn(|i| i as u8), &[0xab; 32]);
    let mut data = [0; 37];
    data[..32].copy_from_slice(&Sha256::digest(b"example.org"));
    data[32] = 5;
    let json = br#"{"type":"webauthn.get","challenge":"AAECAwQFBgcICQoLDA0OD6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6ur","origin":"https://example.org","crossOrigin":false}"#;
    let mut proof = WriteProof {
        key_id: 5,
        signature: vec![0x30, 6, 2, 1, 1, 2, 1, 2],
        scheme: ProofScheme::WebAuthn(WebAuthnAssertion {
            authenticator_data: data,
            client_data_json: json.to_vec(),
        }),
    };
    let canonical = proof.canonical_bytes();
    assert_eq!(canonical.len(), 89);
    assert_eq!(
        format!("{:x}", Sha256::digest(&canonical)),
        "ba47fef286c9fff48160ae5259325e58be47069ed80980183110478952fa1551"
    );
    assert_eq!(proof.encoded().len(), 213);
    proof.compress_passkey(origin, &challenge);
    assert_eq!(proof.encoded().len(), 107);
    assert_eq!(proof.canonical_bytes(), canonical);
}

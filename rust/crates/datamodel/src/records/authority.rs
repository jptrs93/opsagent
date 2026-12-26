use super::*;
use crate::authority::{ProofScheme, WebAuthnAssertion, WriteProof};
use sha2::{Digest, Sha256};

impl WriteProof {
    fn fields(bytes: &[u8]) -> Result<(u64, u32, Reader<'_>), Malformed> {
        let mut r = Reader::new(bytes);
        let key_id = Value::get(Field(1), &mut r)?;
        let mut union = Reader::new(Field(2).bytes(&mut r)?);
        r.finish()?;
        let tag = union.next_tag()?.ok_or(Malformed)?;
        let fields = Reader::new(Present(tag).bytes(&mut union)?);
        union.finish()?;
        Ok((key_id, tag, fields))
    }

    /// Inspect only the union tag for dispatch. Admission decodes and
    /// verifies the complete proof against the selected credential.
    pub fn uses_passkey(raw: &[u8]) -> bool {
        matches!(Self::fields(raw), Ok((_, 3 | 4, _)))
    }

    pub fn uses_native_p256(raw: &[u8]) -> bool {
        matches!(Self::fields(raw), Ok((_, 2, _)))
    }

    fn encode_proof(&self, out: &mut Vec<u8>, canonical: bool) {
        self.key_id.put(Field(1), out);
        let mut fields = Vec::new();
        self.signature.put(Field(1), &mut fields);
        let tag = match &self.scheme {
            ProofScheme::Ed25519 => 1,
            ProofScheme::P256 => 2,
            ProofScheme::WebAuthn(a) => {
                a.authenticator_data.put(Field(2), &mut fields);
                if canonical {
                    <[u8; 32]>::from(Sha256::digest(&a.client_data_json))
                        .put(Field(3), &mut fields);
                } else {
                    a.client_data_json.put(Field(3), &mut fields);
                }
                3
            }
            ProofScheme::WebAuthnCompactV1 {
                authenticator_data,
                client_data_hash,
                random,
                suffix,
            } => {
                authenticator_data.put(Field(2), &mut fields);
                client_data_hash.put(Field(3), &mut fields);
                if canonical {
                    3
                } else {
                    random.put(Field(4), &mut fields);
                    suffix.put(Field(5), &mut fields);
                    4
                }
            }
        };
        let mut union = Vec::new();
        Present(tag).write_bytes(&mut union, &fields);
        Field(2).write_bytes(out, &union);
    }

    /// Hash the canonical proof independently of the client's choice of
    /// storage. An ordinary Ed25519 or native P-256 proof is already canonical.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode_proof(&mut out, true);
        out
    }
}

impl Record for WriteProof {
    fn encode(&self, out: &mut Vec<u8>) {
        self.encode_proof(out, false);
    }

    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        let (key_id, tag, mut r) = Self::fields(bytes)?;
        let signature = Field(1).bytes(&mut r)?;
        if signature.is_empty() || (matches!(tag, 1 | 2) && signature.len() != 64) {
            return Err(Malformed);
        }
        let scheme = match tag {
            1 => ProofScheme::Ed25519,
            2 => ProofScheme::P256,
            3 => ProofScheme::WebAuthn(WebAuthnAssertion {
                authenticator_data: Value::get(Field(2), &mut r)?,
                client_data_json: Value::get(Field(3), &mut r)?,
            }),
            4 => ProofScheme::WebAuthnCompactV1 {
                authenticator_data: Value::get(Field(2), &mut r)?,
                client_data_hash: Value::get(Field(3), &mut r)?,
                random: Value::get(Field(4), &mut r)?,
                suffix: Value::get(Field(5), &mut r)?,
            },
            _ => return Err(Malformed),
        };
        r.finish()?;
        Ok(Self {
            key_id,
            scheme,
            signature: signature.to_vec(),
        })
    }
}

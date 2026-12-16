//! Public-key verification for redacted replay. The relying party and
//! origin are local pins. Never recover either from the asserted URL.
use super::*;
use base64ct::{Base64UrlUnpadded, Encoding};
use curve25519_dalek::{edwards::CompressedEdwardsY, traits::IsIdentity};
use datamodel::{Record, authority::WriteProof};
use ring::signature::{self, UnparsedPublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct AuthorityPolicy {
    pub tenant: [u8; 32],
    pub rp_id: String,
    pub origin: String,
    /// Require proof even on locked user candidates. Node enrolment,
    /// recovery and creation of a copy key always require proof.
    pub verify_invites: bool,
    pub allow_external_keys: bool,
}

pub(crate) fn require(ok: bool) -> Result<()> {
    if ok { Ok(()) } else { Err(Error::Denied) }
}

pub(crate) fn valid_public(key: &[u8; 32]) -> bool {
    let encoded = CompressedEdwardsY(*key);
    encoded.decompress().is_some_and(|point| {
        point.compress() == encoded && !point.is_identity() && point.is_torsion_free()
    })
}

pub(crate) fn ed(key: &[u8], digest: &[u8; 32], sig: &[u8]) -> Result<()> {
    require(valid_public(key.try_into().map_err(|_| Error::Denied)?))?;
    UnparsedPublicKey::new(&signature::ED25519, key)
        .verify(digest, sig)
        .map_err(|_| Error::Denied)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClientData {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    #[serde(default)]
    cross_origin: bool,
    top_origin: Option<String>,
}

pub(crate) fn decode_proof(event: &CoreEvent, at: i64) -> Result<WriteProof> {
    let raw = event.signature.as_deref().ok_or(Error::Denied)?;
    let proof = WriteProof::decode(raw).map_err(|_| Error::Denied)?;
    require(
        proof.encoded() == raw
            && proof.key_id != 0
            && proof.nonce != [0; 32]
            && (0..=300_000).contains(&at.saturating_sub(event.header.author_time)),
    )?;
    Ok(proof)
}

/// A copied create can be older than a normal proposal. Permanent public-key
/// uniqueness prevents replay even across checkpoints. Only this exact shape
/// has a deferred lifetime. Its issuer must still be authorised at use.
pub(crate) fn verify_key_create(
    tenant: &[u8; 32],
    event: &CoreEvent,
    issuer: &UserSigningKey,
    at: i64,
) -> Result<()> {
    use datamodel::block::{AuthorKind, EventHeaderSession};
    let h = &event.header;
    require(
        super::operation::copy_create(event)
            && h.author_time <= at
            && h.author_kind == AuthorKind::User
            && h.author == issuer.user_id
            && h.session == Some(EventHeaderSession::UserSessionId(issuer.session_id)),
    )?;
    let proof = decode_proof(event, h.author_time)?;
    require(proof.key_id == issuer.id && proof.assertion.is_none())?;
    ed(
        &issuer.public_key,
        &proof.challenge(tenant, event, None)?,
        &proof.signature,
    )
}

impl AuthorityPolicy {
    pub(super) fn proof(&self, event: &CoreEvent, at: i64) -> Result<WriteProof> {
        decode_proof(event, at)
    }
    /// Check a read-only WebAuthn assertion against a fresh login challenge.
    /// The challenge comes from the server-side ceremony, never the wire.
    pub fn verify_login(
        &self,
        key: &UserKey,
        challenge: [u8; 32],
        signature: Vec<u8>,
        assertion: datamodel::authority::WebAuthnAssertion,
    ) -> Result<()> {
        let proof = WriteProof {
            key_id: key.id,
            nonce: challenge,
            signature,
            assertion: Some(assertion),
        };
        self.user_key(key, &proof, &challenge)
    }

    pub(super) fn user_key(
        &self,
        key: &UserKey,
        proof: &WriteProof,
        challenge: &[u8; 32],
    ) -> Result<()> {
        require(proof.key_id == key.id && key.revoked_at.is_none())?;
        match (&key.material, &proof.assertion) {
            (UserKeyMaterial::ExternalSigningKey(k), None) if self.allow_external_keys => {
                ed(&k.public_key, challenge, &proof.signature)
            }
            (UserKeyMaterial::WebAuthnKey(k), Some(a)) => {
                let client: ClientData =
                    serde_json::from_slice(&a.client_data_json).map_err(|_| Error::Denied)?;
                require(
                    !self.rp_id.is_empty()
                        && !self.origin.is_empty()
                        && client.kind == "webauthn.get"
                        && client.origin == self.origin
                        && !client.cross_origin
                        && client.top_origin.is_none()
                        && client.challenge == Base64UrlUnpadded::encode_string(challenge),
                )?;
                let data = &a.authenticator_data;
                // ES256 assertions without extensions. Require presence and
                // user verification. The backup state requires eligibility.
                require(
                    data.len() == 37 && data[..32] == Sha256::digest(self.rp_id.as_bytes())[..],
                )?;
                let flags = data[32];
                require(
                    flags & 0x05 == 0x05
                        && flags & 0xc0 == 0
                        && (flags & 0x10 == 0 || flags & 0x08 != 0),
                )?;
                let mut signed = data.clone();
                signed.extend(Sha256::digest(&a.client_data_json));
                UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1, &k.public_key.0)
                    .verify(&signed, &proof.signature)
                    .map_err(|_| Error::Denied)
            }
            _ => Err(Error::Denied),
        }
    }
}

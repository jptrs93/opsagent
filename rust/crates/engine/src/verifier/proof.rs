//! Public-key verification for redacted replay. The relying party and
//! origin come from pre-write settings, never the asserted URL.
use super::*;
use base64ct::{Base64UrlUnpadded, Encoding};
use curve25519_dalek::{edwards::CompressedEdwardsY, traits::IsIdentity};
use datamodel::{
    Record,
    authority::{ProofScheme, WebAuthnAssertion, WriteProof},
};
use ring::signature::{self, UnparsedPublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct AuthorityPolicy {
    pub tenant: [u8; 32],
    pub rp_id: String,
    pub origin: String,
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

pub(crate) fn validate_credential(material: &UserKeyMaterial) -> Result<()> {
    require(match material {
        UserKeyMaterial::WebAuthnKey(w) => {
            !w.credential_id.0.is_empty() && w.public_key.0.len() == 65 && w.public_key.0[0] == 4
        }
        UserKeyMaterial::P256SigningKey(k) => k.public_key[0] == 4,
        UserKeyMaterial::ExternalSigningKey(k) => valid_public(&k.public_key),
    })
}

pub(crate) fn validate_credential_view(
    material: datamodel::views::core::UserKeyMaterialView<'_>,
) -> Result<()> {
    use datamodel::views::core::UserKeyMaterialView::*;
    require(match material {
        WebAuthnKey(w) => {
            !w.credential_id().is_empty() && w.public_key().len() == 65 && w.public_key()[0] == 4
        }
        P256SigningKey(k) => k.public_key()[0] == 4,
        ExternalSigningKey(k) => valid_public(&k.public_key()),
    })
}

pub(crate) fn ed(key: &[u8], digest: &[u8; 32], sig: &[u8]) -> Result<()> {
    require(valid_public(key.try_into().map_err(|_| Error::Denied)?))?;
    UnparsedPublicKey::new(&signature::ED25519, key)
        .verify(digest, sig)
        .map_err(|_| Error::Denied)
}

/// The node proves its signing key over the keys it asks to enrol with.
pub(crate) fn check_enrollment(
    tenant: &[u8; 32],
    node: &datamodel::views::unredacted::NodeView<&[u8]>,
) -> Result<()> {
    let key = node.signing_key();
    let report = node.reported();
    let proved =
        node.invite()
            .zip(node.enrollment_signature())
            .is_some_and(|(invite, signature)| {
                let digest = datamodel::node::enrollment_digest(
                    tenant,
                    invite,
                    key.as_bytes(),
                    &report.tls_key_fingerprint(),
                    &report.wg_public_key(),
                );
                ed(key.public_key(), &digest, &signature).is_ok()
            });
    crate::hold(proved, &crate::law::NODE_ENROLLMENT_PROOF)
}

enum Ceremony<'a> {
    Login,
    Write(Option<&'a [u8; 16]>),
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
            && event.header.nonce.is_some()
            && (0..=super::admission::REQUEST_WINDOW)
                .contains(&at.saturating_sub(event.header.author_time)),
    )?;
    Ok(proof)
}

/// A write of the root holds the signatures of the threshold of the root
/// signers of the control state whose sequence its author names. The
/// writer and both replays pass the control state in force.
pub(crate) fn verify_root_write(
    control: &::control::Verified,
    event: &CoreEvent,
    at: i64,
) -> Result<()> {
    let h = &event.header;
    let raw = event.signature.as_deref().ok_or(Error::Denied)?;
    let proof = RootWriteProof::decode(raw).map_err(|_| Error::Denied)?;
    require(
        h.author_kind == datamodel::block::AuthorKind::Root
            && h.session.is_none()
            && h.nonce.is_some()
            && proof.encoded() == raw,
    )?;
    if h.author != u64::from(control.control_seq) {
        return Err(Error::Stale);
    }
    crate::hold(
        proof
            .signatures
            .windows(2)
            .all(|w| w[0].signer_id < w[1].signer_id),
        &crate::law::ROOT_WRITE_PROOF_ORDERED_SIGNERS,
    )?;
    let state = &control.state;
    let signing = &state.root_signing.value;
    require(
        proof.signatures.len() as u64 >= signing.threshold
            && (0..=super::admission::ROOT_WINDOW).contains(&at.saturating_sub(h.author_time)),
    )?;
    let challenge = RootWriteProof::challenge(&control.cluster_id, &control.control_head, event)?;
    for s in &proof.signatures {
        require(signing.signers.contains(&s.signer_id))?;
        let signer = ::control::principal(state, s.signer_id)
            .expect("a control state names live principals");
        require(crate::control::verify_signing_key(
            &signer.signing_key,
            &challenge,
            &s.signature,
        ))?;
    }
    Ok(())
}

impl AuthorityPolicy {
    pub(super) fn proof(&self, event: &CoreEvent, at: i64) -> Result<WriteProof> {
        decode_proof(event, at)
    }
    /// The login service verifies the challenge it issued. Neither that
    /// challenge nor the assertion is part of the read session record.
    pub fn verify_login(
        &self,
        key: &UserKey,
        challenge: [u8; 32],
        signature: Vec<u8>,
        assertion: WebAuthnAssertion,
    ) -> Result<()> {
        let UserKeyMaterial::WebAuthnKey(k) = &key.material else {
            return Err(Error::Denied);
        };
        require(key.status == UserKeyStatus::Active)?;
        self.verify_assertion(
            &k.public_key.0,
            &signature,
            &assertion,
            &challenge,
            Ceremony::Login,
        )
    }

    pub(super) fn user_key(
        &self,
        key: datamodel::views::core::UserKeyView<&[u8]>,
        proof: &WriteProof,
        event: &CoreEvent,
        admission: Option<[u8; 32]>,
        prefix: Option<&[u8; 16]>,
    ) -> Result<()> {
        use datamodel::views::core::UserKeyMaterialView;
        require(proof.key_id == key.id() && key.status() == UserKeyStatus::Active)?;
        match (key.material(), &proof.scheme) {
            (UserKeyMaterialView::ExternalSigningKey(k), ProofScheme::Ed25519) => ed(
                &k.public_key(),
                &proof
                    .challenge(&self.tenant, event, admission)
                    .map_err(|_| Error::Denied)?,
                &proof.signature,
            ),
            (UserKeyMaterialView::P256SigningKey(k), ProofScheme::P256) => {
                // ring hashes its input. Supply the preimage so the digest
                // is the same D signed by a native prehashed signing API.
                let input = proof
                    .challenge_input(&self.tenant, event, admission)
                    .map_err(|_| Error::Denied)?;
                UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, k.public_key())
                    .verify(&input, &proof.signature)
                    .map_err(|_| Error::Denied)
            }
            (UserKeyMaterialView::WebAuthnKey(k), _) => {
                let digest = proof
                    .challenge(&self.tenant, event, admission)
                    .map_err(|_| Error::Denied)?;
                let assertion = proof
                    .expand_passkey(&self.origin, &digest)
                    .ok_or(Error::Denied)?;
                self.verify_assertion(
                    k.public_key(),
                    &proof.signature,
                    &assertion,
                    &digest,
                    Ceremony::Write(prefix),
                )
            }
            _ => Err(Error::Denied),
        }
    }

    fn verify_assertion(
        &self,
        public_key: &[u8],
        signature: &[u8],
        assertion: &WebAuthnAssertion,
        digest: &[u8; 32],
        ceremony: Ceremony<'_>,
    ) -> Result<()> {
        let client: ClientData =
            serde_json::from_slice(&assertion.client_data_json).map_err(|_| Error::Denied)?;
        require(
            !self.rp_id.is_empty()
                && !self.origin.is_empty()
                && client.kind == "webauthn.get"
                && client.origin == self.origin
                && !client.cross_origin
                && client.top_origin.is_none(),
        )?;
        if let Ceremony::Write(prefix) = ceremony {
            // Only the live connection knows the issued prefix. Replay
            // independently verifies its signed binding to the proposal.
            let bytes =
                Base64UrlUnpadded::decode_vec(&client.challenge).map_err(|_| Error::Denied)?;
            require(
                bytes.len() == 48
                    && &bytes[16..] == digest
                    && prefix.is_none_or(|expected| &bytes[..16] == expected),
            )?;
        } else {
            require(client.challenge == Base64UrlUnpadded::encode_string(digest))?;
        }
        let data = &assertion.authenticator_data;
        // ES256 assertions without extensions. Require presence and
        // user verification. The backup state requires eligibility.
        require(data[..32] == Sha256::digest(self.rp_id.as_bytes())[..])?;
        let flags = data[32];
        require(
            flags & 0x05 == 0x05 && flags & 0xc0 == 0 && (flags & 0x10 == 0 || flags & 0x08 != 0),
        )?;
        let mut signed = [0; 69];
        signed[..37].copy_from_slice(data);
        signed[37..].copy_from_slice(&Sha256::digest(&assertion.client_data_json));
        UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1, public_key)
            .verify(&signed, signature)
            .map_err(|_| Error::Denied)
    }
}

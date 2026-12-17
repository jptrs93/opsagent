//! One fresh challenge per passkey exchange. The owner keeps it alongside
//! the relying party, expiry and operation until proof or disconnect.
pub fn challenge() -> Result<[u8; 32], getrandom::Error> {
    let mut challenge = [0; 32];
    getrandom::fill(&mut challenge)?;
    Ok(challenge)
}

use std::time::{Duration, Instant};
pub use webauthn_rs::prelude::{
    CreationChallengeResponse, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse, Url, Webauthn, WebauthnBuilder,
};
use datamodel::entities::core::{NonEmptyBytes, WebAuthnKey};
use webauthn_rs::prelude::{
    COSEAlgorithm, COSEKeyType, ECDSACurve, PasskeyRegistration, Uuid,
};

#[derive(Debug)]
pub struct Login {
    challenge: [u8; 32],
    rp_id: String,
    expires: Instant,
}
#[derive(Debug)]
pub struct Register {
    state: PasskeyRegistration,
    expires: Instant,
}

pub fn login(rp: &Webauthn) -> Option<(RequestChallengeResponse, Login)> {
    let (options, _) = rp.start_discoverable_authentication().ok()?;
    let challenge = options.public_key.challenge.as_slice().try_into().ok()?;
    let rp_id = options.public_key.rp_id.clone();
    Some((
        options,
        Login {
            challenge,
            rp_id,
            expires: Instant::now() + Duration::from_secs(300),
        },
    ))
}

pub fn register(
    rp: &Webauthn,
    handle: &[u8],
    name: &str,
    exclude: Vec<Vec<u8>>,
) -> Option<(CreationChallengeResponse, Register)> {
    let ids = exclude.into_iter().map(Into::into).collect();
    // The handle of a user is not always a UUID. The proof of a
    // registration does not state the handle, so the library never reads it.
    let (mut options, state) = rp
        .start_passkey_registration(Uuid::nil(), name, name, Some(ids))
        .ok()?;
    options.public_key.user.id = handle.to_vec().into();
    options
        .public_key
        .pub_key_cred_params
        .retain(|p| p.alg == COSEAlgorithm::ES256 as i64);
    let selection = options.public_key.authenticator_selection.as_mut()?;
    selection.require_resident_key = true;
    selection.resident_key = Some(webauthn_rs_proto::options::ResidentKeyRequirement::Required);
    Some((
        options,
        Register {
            state,
            expires: Instant::now() + Duration::from_secs(300),
        },
    ))
}

impl Login {
    /// Consume the same expiring ceremony for independently admitted keys.
    pub fn into_challenge(self) -> Option<([u8; 32], String)> {
        (Instant::now() < self.expires).then_some((self.challenge, self.rp_id))
    }
}
impl Register {
    pub fn verify(
        self,
        rp: &Webauthn,
        proof: &RegisterPublicKeyCredential,
    ) -> Option<WebAuthnKey> {
        if Instant::now() >= self.expires {
            return None;
        }
        let key = rp.finish_passkey_registration(proof, &self.state).ok()?;
        let COSEKeyType::EC_EC2(point) = &key.get_public_key().key else {
            return None;
        };
        if point.curve != ECDSACurve::SECP256R1 {
            return None;
        }
        let (x, y): (&[u8], &[u8]) = (point.x.as_ref(), point.y.as_ref());
        Some(WebAuthnKey {
            credential_id: NonEmptyBytes(key.cred_id().to_vec()),
            public_key: NonEmptyBytes([&[4], x, y].concat()),
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn invocations_have_independent_challenges() {
        assert_ne!(super::challenge().unwrap(), super::challenge().unwrap());
    }
}

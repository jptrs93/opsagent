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
use webauthn_rs::prelude::{
    DiscoverableAuthentication, DiscoverableKey, Passkey, PasskeyRegistration, Uuid,
};

#[derive(Debug)]
pub struct Login {
    challenge: [u8; 32],
    rp_id: String,
    state: DiscoverableAuthentication,
    expires: Instant,
}
#[derive(Debug)]
pub struct Register {
    state: PasskeyRegistration,
    expires: Instant,
}

pub fn login(rp: &Webauthn) -> Option<(RequestChallengeResponse, Login)> {
    let (options, state) = rp.start_discoverable_authentication().ok()?;
    let challenge = options.public_key.challenge.as_slice().try_into().ok()?;
    let rp_id = options.public_key.rp_id.clone();
    Some((
        options,
        Login {
            challenge,
            rp_id,
            state,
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
    let (mut options, state) = rp
        .start_passkey_registration(Uuid::from_slice(handle).ok()?, name, name, Some(ids))
        .ok()?;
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
    pub fn verify(
        self,
        rp: &Webauthn,
        proof: &PublicKeyCredential,
        handle: &[u8],
        data: &[u8],
    ) -> Option<Vec<u8>> {
        let (user, id) = rp.identify_discoverable_authentication(proof).ok()?;
        if Instant::now() >= self.expires || user.as_bytes() != handle {
            return None;
        }
        let mut key: Passkey = serde_json::from_slice(data).ok()?;
        if key.cred_id().as_slice() != id {
            return None;
        }
        let result = rp
            .finish_discoverable_authentication(proof, self.state, &[DiscoverableKey::from(&key)])
            .ok()?;
        key.update_credential(&result)?;
        serde_json::to_vec(&key).ok()
    }
}
impl Register {
    pub fn verify(
        self,
        rp: &Webauthn,
        proof: &RegisterPublicKeyCredential,
    ) -> Option<(Vec<u8>, Vec<u8>)> {
        if Instant::now() >= self.expires {
            return None;
        }
        let key = rp.finish_passkey_registration(proof, &self.state).ok()?;
        Some((key.cred_id().to_vec(), serde_json::to_vec(&key).ok()?))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn invocations_have_independent_challenges() {
        assert_ne!(super::challenge().unwrap(), super::challenge().unwrap());
    }
}

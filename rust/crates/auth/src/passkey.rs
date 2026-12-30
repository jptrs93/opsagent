//! One fresh challenge per passkey exchange. The owner keeps it alongside
//! the relying party, expiry and operation until proof or disconnect.
use std::time::{Duration, Instant};
pub use webauthn_rs::prelude::{
    PublicKeyCredential, RequestChallengeResponse, Url, Webauthn, WebauthnBuilder,
};

/// WebAuthn writes prepend this connection-bound random prefix to D.
pub fn write_prefix() -> Result<[u8; 16], getrandom::Error> {
    let mut prefix = [0; 16];
    getrandom::fill(&mut prefix)?;
    Ok(prefix)
}

#[derive(Debug)]
pub struct Login {
    challenge: [u8; 32],
    rp_id: String,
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

impl Login {
    /// Consume the same expiring ceremony for independently admitted keys.
    pub fn into_challenge(self) -> Option<([u8; 32], String)> {
        (Instant::now() < self.expires).then_some((self.challenge, self.rp_id))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn invocations_have_independent_write_prefixes() {
        assert_ne!(
            super::write_prefix().unwrap(),
            super::write_prefix().unwrap()
        );
    }
}

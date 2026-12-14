//! The bearer stays opaque to the application. Hash the complete credential
//! for user and agent sessions, or the instance secret for an instance session.
use sha2::{Digest, Sha256};
use std::fmt;
use subtle::ConstantTimeEq;
use zeroize::Zeroize;

pub struct Credential(pub Vec<u8>);

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credential([redacted])")
    }
}

impl Drop for Credential {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Credential {
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut secret = Self(vec![0; 32]);
        getrandom::fill(&mut secret.0)?;
        Ok(secret)
    }

    pub fn digest(&self) -> [u8; 32] {
        Sha256::digest(&self.0).into()
    }

    pub fn matches(&self, stored: &[u8]) -> bool {
        self.digest().ct_eq(stored).into()
    }
}

pub fn equal(a: &[u8], b: &[u8]) -> bool {
    a.ct_eq(b).into()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_original_secret_matches_the_stored_digest() {
        let credential = Credential::generate().unwrap();
        let stored = credential.digest();
        assert!(credential.matches(&stored));
        assert!(!Credential::generate().unwrap().matches(&stored));
        assert!(!credential.matches(&stored[..31]));
        assert_eq!(format!("{credential:?}"), "Credential([redacted])");
    }
}

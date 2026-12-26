//! The root phrase of a small cluster. 24 words of the BIP39 English list
//! encode 32 random bytes, and the signing key of a signer of the root and
//! the keys of both wrapping recipients follow from them on the holder's
//! device. The phrase is always generated, so it needs
//! no salt of its own and no password hashing.
use bip39::{Language, Mnemonic};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::Ed25519KeyPair,
};
use zeroize::Zeroizing;

const SALT: &[u8] = b"OpenDeploy/root/v1";

pub struct Phrase(Zeroizing<[u8; 32]>);

impl std::fmt::Debug for Phrase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Phrase")
    }
}

impl Phrase {
    pub fn generate() -> Option<Self> {
        let mut entropy = Zeroizing::new([0; 32]);
        SystemRandom::new().fill(&mut *entropy).ok()?;
        Some(Self(entropy))
    }

    /// The word list, the length and the checksum must all hold.
    pub fn parse(words: &str) -> Option<Self> {
        let mnemonic = Mnemonic::parse_in_normalized(Language::English, words.trim()).ok()?;
        let (bytes, len) = mnemonic.to_entropy_array();
        let bytes = Zeroizing::new(bytes);
        (len == 32).then(|| Self(Zeroizing::new(bytes[..32].try_into().unwrap())))
    }

    pub fn words(&self) -> Zeroizing<String> {
        Zeroizing::new(Mnemonic::from_entropy(&*self.0).unwrap().to_string())
    }

    fn expand(&self, label: &[u8]) -> Zeroizing<[u8; 32]> {
        let mut out = Zeroizing::new([0; 32]);
        hkdf::Hkdf::<sha2::Sha256>::new(Some(SALT), &*self.0)
            .expand(label, &mut *out)
            .unwrap();
        out
    }

    /// The signing key of one signer of the root.
    pub fn signer(&self) -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&*self.expand(b"signing")).unwrap()
    }

    /// The X25519 private key that opens the recovery copies of scope keys.
    pub fn custody_recovery(&self) -> Zeroizing<[u8; 32]> {
        self.expand(b"custody recovery")
    }

    /// The seed of the ML-KEM-768 with X25519 key that opens the recovery
    /// copies of the guard key.
    pub fn guard_recovery(&self) -> Zeroizing<[u8; 32]> {
        self.expand(b"guard recovery")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn a_phrase_derives_the_same_bundle_each_time() {
        let words = "abandon ".repeat(23) + "art";
        let phrase = Phrase::parse(&words).unwrap();
        assert_eq!(*phrase.words(), words);
        assert_eq!(
            hex(phrase.signer().public_key().as_ref()),
            "e2f4d6f78600eb57d8243489c0f9329d005bbd97a2f5f929071117e6b296a620"
        );
        assert_eq!(
            hex(&*phrase.custody_recovery()),
            "795a545bec26dc56812a18988e8ab1ba80970cf9cc90393afd6c28f7106b5f9d"
        );
        assert_eq!(
            hex(&*phrase.guard_recovery()),
            "596c217314ed0bfd9bcc50b09a4ce0f22b91328eb48bd6534123513fc41f8179"
        );
    }

    #[test]
    fn only_a_checked_phrase_of_24_words_is_accepted() {
        let phrase = Phrase::generate().unwrap();
        let words = phrase.words();
        assert_eq!(words.split_whitespace().count(), 24);
        let again = Phrase::parse(&format!("  {}\n", *words)).unwrap();
        assert_eq!(
            again.signer().public_key().as_ref(),
            phrase.signer().public_key().as_ref()
        );
        assert_ne!(
            Phrase::generate().unwrap().signer().public_key().as_ref(),
            phrase.signer().public_key().as_ref()
        );
        assert!(Phrase::parse(&("abandon ".repeat(11) + "about")).is_none());
        assert!(Phrase::parse(&"abandon ".repeat(24)).is_none());
        assert!(Phrase::parse("arbitrary words").is_none());
    }
}

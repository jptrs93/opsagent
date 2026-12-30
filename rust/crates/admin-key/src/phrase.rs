//! Signing phrases encode random entropy using the English BIP39 word list
//! and checksum. The entropy is the input to the cluster-specific KDF.
use bip39::{Language, Mnemonic};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::Ed25519KeyPair,
};
use zeroize::Zeroizing;

/// Create a new 12-word signing phrase locally. Never send the words to a peer.
pub fn generate() -> Option<Zeroizing<String>> {
    let mut entropy = Zeroizing::new([0; 16]);
    SystemRandom::new().fill(&mut *entropy).ok()?;
    let mnemonic = Mnemonic::from_entropy(&*entropy).ok()?;
    Some(Zeroizing::new(mnemonic.to_string()))
}

/// Check the word list, length and checksum before requesting a challenge.
pub fn valid(phrase: &str) -> bool {
    Mnemonic::parse_in_normalized(Language::English, phrase)
        .is_ok_and(|mnemonic| mnemonic.word_count() == 12)
}

/// Accept only checksummed signing phrases with 128 bits of entropy.
pub fn derive(phrase: &str, cluster: &[u8; 32]) -> Option<Ed25519KeyPair> {
    let mnemonic = Mnemonic::parse_in_normalized(Language::English, phrase).ok()?;
    let (bytes, len) = mnemonic.to_entropy_array();
    let entropy = Zeroizing::new(bytes);
    if len != 16 {
        return None;
    }
    let mut seed = Zeroizing::new([0; 32]);
    hkdf::Hkdf::<sha2::Sha256>::new(Some(cluster), &entropy[..len])
        .expand(b"OpenDeploy/user-signing/v1", &mut *seed)
        .ok()?;
    Ed25519KeyPair::from_seed_unchecked(&*seed).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;

    #[test]
    fn english_entropy_vector() {
        let words = "abandon ".repeat(11) + "about";
        assert!(valid(&words));
        assert!(!valid(&"abandon ".repeat(12)));
        assert!(!valid(&("abandon ".repeat(23) + "art")));
        let pair = derive(&words, &[1; 32]).unwrap();
        assert_eq!(
            pair.public_key().as_ref(),
            &[
                211, 23, 41, 166, 179, 12, 151, 130, 247, 111, 206, 34, 165, 141, 239, 132, 64,
                124, 233, 0, 54, 155, 6, 81, 104, 203, 55, 216, 73, 28, 153, 14
            ]
        );
    }

    #[test]
    fn signing_phrases_are_scoped_to_one_cluster() {
        let phrase = generate().unwrap();
        assert_eq!(phrase.split_whitespace().count(), 12);
        let key = derive(&phrase, &[1; 32]).unwrap();
        assert_eq!(
            key.public_key().as_ref(),
            derive(&phrase, &[1; 32]).unwrap().public_key().as_ref()
        );
        assert_ne!(
            key.public_key().as_ref(),
            derive(&phrase, &[2; 32]).unwrap().public_key().as_ref()
        );
        assert!(derive(&"abandon ".repeat(12), &[1; 32]).is_none());
        assert!(derive("arbitrary words", &[1; 32]).is_none());
    }
}

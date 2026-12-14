//! Go authu format: unpadded standard base64 of a 16-byte salt followed by
//! a 32-byte Argon2id digest. Call these blocking routines off the event loop.
use argon2::{Algorithm, Argon2, Params, Version};
use base64ct::{Base64Unpadded, Encoding};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const SALT: usize = 16;
const HASH: usize = 32;

fn derive(password: &[u8], salt: &[u8], output: &mut [u8]) {
    let params = Params::new(64 * 1024, 3, 1, Some(HASH)).unwrap();
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password, salt, output)
        .expect("fixed salt and digest sizes");
}

pub fn hash(password: &[u8]) -> Result<String, getrandom::Error> {
    let mut record = Zeroizing::new([0; SALT + HASH]);
    let (salt, output) = record.split_at_mut(SALT);
    getrandom::fill(salt)?;
    derive(password, salt, output);
    Ok(Base64Unpadded::encode_string(record.as_slice()))
}

pub fn verify(password: &[u8], stored: &str) -> bool {
    let mut record = Zeroizing::new([0; SALT + HASH]);
    let Ok(decoded) = Base64Unpadded::decode(stored, record.as_mut_slice()) else {
        return false;
    };
    if decoded.len() != SALT + HASH {
        return false;
    }
    let (salt, expected) = decoded.split_at(SALT);
    let mut actual = Zeroizing::new([0; HASH]);
    derive(password, salt, actual.as_mut_slice());
    actual.ct_eq(expected).into()
}

/// Rejection sampling keeps every character equally likely.
pub fn generate(
    length: usize,
    symbols: bool,
) -> Result<crate::credentials::Credential, getrandom::Error> {
    const CHARS: &[u8] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!@#$%^&*-_+=";
    let alphabet = if symbols { CHARS } else { &CHARS[..62] };
    let mut output = crate::credentials::Credential(Vec::with_capacity(length));
    let mut random = Zeroizing::new([0; 128]);
    while output.0.len() < length {
        getrandom::fill(random.as_mut())?;
        for &byte in random.iter() {
            let n = byte as usize;
            if n < 256 - 256 % alphabet.len() {
                output.0.push(alphabet[n % alphabet.len()]);
            }
            if output.0.len() == length {
                break;
            }
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_go_authu_record() {
        let stored = "kpgDQILxdSLhtW1l0eWXm6nWNSCcHGUPQ0Czrzj4UxLo/cGdIrSQXjIz0fnkQ4+O";
        assert!(verify(b"fixture password", stored));
        assert!(!verify(b"wrong", stored));
        assert!(!verify(b"fixture password", &stored[..60]));
        assert!(!verify(b"fixture password", "!"));
    }

    #[test]
    fn fresh_record_round_trips() {
        let stored = hash(b"local").unwrap();
        assert!(verify(b"local", &stored));
    }
}

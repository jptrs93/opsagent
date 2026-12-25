//! Inspect the leaf and key supplied together by a tenant. Trust-chain
//! validation is a separate client responsibility.
use openssl::{asn1::Asn1Time, pkey::PKey, x509::X509};
use rustls_pki_types::{CertificateDer, ServerName};
use webpki::EndEntityCert;

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    InvalidCertificateOrKey,
    HostnameNotCovered,
    Expired,
}
#[derive(Debug)]
pub struct Check {
    pub result: Status,
    pub not_after: Option<i64>,
}

fn inspect(pem: &[u8], hostname: &str, now: i64) -> Option<Check> {
    let leaf = X509::from_pem(pem).ok()?;
    let key = PKey::private_key_from_pem_passphrase(pem, b"").ok()?;
    if !leaf.public_key().ok()?.public_eq(&key) {
        return None;
    }
    inspect_leaf(&leaf, hostname, now)
}

fn inspect_leaf(leaf: &X509, hostname: &str, now: i64) -> Option<Check> {
    let diff = Asn1Time::from_unix(0).ok()?.diff(leaf.not_after()).ok()?;
    let end = (diff.days as i64 * 86400 + diff.secs as i64) * 1000;
    let der = CertificateDer::from(leaf.to_der().ok()?);
    let cert = EndEntityCert::try_from(&der).ok()?;
    let result = if !ServerName::try_from(hostname)
        .is_ok_and(|n| cert.verify_is_valid_for_subject_name(&n).is_ok())
    {
        Status::HostnameNotCovered
    } else if now > end {
        Status::Expired
    } else {
        Status::Ok
    };
    Some(Check {
        result,
        not_after: Some(end),
    })
}

pub fn check(pem: &[u8], hostname: &str, now: i64) -> Check {
    inspect(pem, hostname, now).unwrap_or(Check {
        result: Status::InvalidCertificateOrKey,
        not_after: None,
    })
}

fn canonical_chain(pem: &[u8]) -> Option<Vec<u8>> {
    let mut chain = Vec::new();
    for cert in X509::stack_from_pem(pem).ok()? {
        chain.extend(cert.to_pem().ok()?)
    }
    Some(chain)
}

/// Split the reconciler's PEM at the initiator. Only certificates may be
/// carried in the public part, even if the input contained other PEM blocks.
pub fn split(pem: &[u8]) -> Option<(Vec<u8>, crate::Credential)> {
    let chain = canonical_chain(pem)?;
    let key = PKey::private_key_from_pem_passphrase(pem, b"").ok()?;
    if !X509::from_pem(&chain)
        .ok()?
        .public_key()
        .ok()?
        .public_eq(&key)
    {
        return None;
    }
    Some((
        chain,
        crate::Credential(key.private_key_to_pem_pkcs8().ok()?),
    ))
}

/// The publisher checks the recovered private key against the pinned chain.
/// A certificate migrated from a Go primary pins no chain: its secret holds
/// the chain with the key, and the two are checked against each other.
pub fn bundle(mut chain: Vec<u8>, key: &[u8]) -> Option<Vec<u8>> {
    if chain.is_empty() {
        return split(key).map(|_| key.to_vec());
    }
    let public = X509::from_pem(&chain).ok()?.public_key().ok()?;
    let private = PKey::private_key_from_pem_passphrase(key, b"").ok()?;
    if !public.public_eq(&private) {
        return None;
    }
    chain.extend_from_slice(key);
    Some(chain)
}

/// The primary only sees the public, canonical PEM certificate chain.
pub fn matches_report(pem: &[u8], hostname: &str, start: i64, end: i64, now: i64) -> bool {
    if !(start <= now && now < end) || canonical_chain(pem).as_deref() != Some(pem) {
        return false;
    }
    let Ok(leaf) = X509::from_pem(pem) else {
        return false;
    };
    if !matches!(inspect_leaf(&leaf,hostname,now),Some(Check{result:Status::Ok,not_after:Some(expiry)}) if expiry==end)
    {
        return false;
    }
    let Ok(epoch) = Asn1Time::from_unix(0) else {
        return false;
    };
    epoch
        .diff(leaf.not_before())
        .is_ok_and(|d| (i64::from(d.days) * 86400 + i64::from(d.secs)) * 1000 == start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::{
        bn::BigNum,
        ec::{EcGroup, EcKey},
        hash::MessageDigest,
        nid::Nid,
        pkey::Private,
        x509::{X509Name, extension::SubjectAlternativeName},
    };
    fn sample() -> Result<(X509, EcKey<Private>), openssl::error::ErrorStack> {
        let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1)?;
        let ec = EcKey::generate(&group)?;
        let key = PKey::from_ec_key(ec.clone())?;
        let mut builder = X509::builder()?;
        builder.set_version(2)?;
        let serial = BigNum::from_u32(1)?.to_asn1_integer()?;
        builder.set_serial_number(&serial)?;
        let mut name = X509Name::builder()?;
        name.append_entry_by_text("CN", "sample.example.org")?;
        let name = name.build();
        builder.set_subject_name(&name)?;
        builder.set_issuer_name(&name)?;
        builder.set_pubkey(&key)?;
        let start = Asn1Time::from_unix(1_700_000_000)?;
        let end = Asn1Time::from_unix(1_800_000_000)?;
        builder.set_not_before(&start)?;
        builder.set_not_after(&end)?;
        let san = SubjectAlternativeName::new()
            .dns("sample.example.org")
            .build(&builder.x509v3_context(None, None))?;
        builder.append_extension(san)?;
        builder.sign(&key, MessageDigest::sha256())?;
        Ok((builder.build(), ec))
    }

    #[test]
    fn leaf_pair_hostname_and_expiry() -> Result<(), openssl::error::ErrorStack> {
        let (leaf, ec) = sample()?;
        let key = PKey::from_ec_key(ec)?;
        let mut pem = leaf.to_pem()?;
        let now = 1_750_000_000_000;
        assert_eq!(
            check(&pem, "sample.example.org", now).result,
            Status::InvalidCertificateOrKey
        );
        pem.extend(key.private_key_to_pem_pkcs8()?);
        let (chain, private) = split(&pem).unwrap();
        assert!(!matches_report(
            &pem,
            "sample.example.org",
            1_700_000_000_000,
            1_800_000_000_000,
            now
        ));
        assert!(bundle(chain.clone(), b"unrelated key").is_none());
        assert_eq!(
            check(
                &bundle(chain.clone(), &private.0).unwrap(),
                "sample.example.org",
                now
            )
            .result,
            Status::Ok
        );
        let matches = |start, end| matches_report(&chain, "sample.example.org", start, end, now);
        assert!(matches(1_700_000_000_000, 1_800_000_000_000));
        assert!(!matches(1_700_000_000_001, 1_800_000_000_000));
        assert!(!matches(1_700_000_000_000, 1_800_000_000_001));
        let valid = check(&pem, "sample.example.org", now);
        assert_eq!(valid.result, Status::Ok);
        assert_eq!(valid.not_after, Some(1_800_000_000_000));
        assert_eq!(
            check(&pem, "other.example.org", now).result,
            Status::HostnameNotCovered
        );
        assert_eq!(
            check(&pem, "sample.example.org", 1_800_000_000_001).result,
            Status::Expired
        );
        Ok(())
    }

    /// A Go primary kept the chain and the key in the secret, and the
    /// migration left the chain of the attempt empty.
    #[test]
    fn a_certificate_migrated_from_a_go_primary_is_bundled_from_its_secret()
    -> Result<(), openssl::error::ErrorStack> {
        let (leaf, ec) = sample()?;
        let mut secret = leaf.to_pem()?;
        secret.push(b'\n');
        secret.extend(ec.private_key_to_pem()?);
        assert!(secret.windows(14).any(|w| w == b"EC PRIVATE KEY"));
        let bundled = bundle(vec![], &secret).expect("the secret holds the chain and its key");
        assert_eq!(bundled, secret);
        assert_eq!(
            check(&bundled, "sample.example.org", 1_750_000_000_000).result,
            Status::Ok
        );
        let (_, other) = sample()?;
        let mut mismatched = leaf.to_pem()?;
        mismatched.extend(other.private_key_to_pem()?);
        assert!(bundle(vec![], &mismatched).is_none());
        assert!(bundle(vec![], &ec.private_key_to_pem()?).is_none());
        Ok(())
    }
}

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

/// Validate the exact interval stated in a node's ACME report. The engine
/// checks the attempt identity before it seals the verified PEM bundle.
pub fn matches_report(pem: &[u8], hostname: &str, start: i64, end: i64, now: i64) -> bool {
    if !(start <= now && now < end) {
        return false;
    }
    let Some(Check {
        result: Status::Ok,
        not_after: Some(expiry),
    }) = inspect(pem, hostname, now)
    else {
        return false;
    };
    if expiry != end {
        return false;
    }
    let Ok(leaf) = X509::from_pem(pem) else {
        return false;
    };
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
        x509::{X509Name, extension::SubjectAlternativeName},
    };
    #[test]
    fn leaf_pair_hostname_and_expiry() -> Result<(), openssl::error::ErrorStack> {
        let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1)?;
        let key = PKey::from_ec_key(EcKey::generate(&group)?)?;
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
        let mut pem = builder.build().to_pem()?;
        let now = 1_750_000_000_000;
        assert_eq!(
            check(&pem, "sample.example.org", now).result,
            Status::InvalidCertificateOrKey
        );
        pem.extend(key.private_key_to_pem_pkcs8()?);
        let matches = |start, end| matches_report(&pem, "sample.example.org", start, end, now);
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
}

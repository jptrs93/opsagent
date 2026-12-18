//! Cluster identities. The CA chooses the leaf profile. A request supplies
//! only a verified Ed25519 public key and its SPKI-derived identifier.
use crate::Credential;
use openssl::{
    asn1::Asn1Time,
    nid::Nid,
    pkey::{Id, PKey, Public},
    stack::Stack,
    x509::{
        X509, X509NameRef, X509PurposeId, X509Req, X509StoreContext, store::X509StoreBuilder,
        verify::X509VerifyParam,
    },
};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose, PublicKeyData, SerialNumber, SubjectPublicKeyInfo,
};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};

const YEAR: Duration = Duration::days(365);

#[derive(Debug)]
pub struct Authority {
    pub certificate: Vec<u8>,
    pub key: Credential,
}

#[derive(Debug)]
pub struct Material {
    pub ca: Authority,
    pub primary_certificate: Vec<u8>,
    pub primary_key: Credential,
}

#[derive(Debug)]
pub struct Certificate {
    pub certificate_pem: Vec<u8>,
    pub ca_pem: Vec<u8>,
    pub not_after: i64,
}

#[derive(Debug)]
pub struct NodeKey {
    spki: Vec<u8>,
    identifier: String,
}

fn private_key() -> Option<Credential> {
    Some(Credential(
        PKey::generate_ed25519()
            .ok()?
            .private_key_to_pem_pkcs8()
            .ok()?,
    ))
}

fn key_pair(pem: &Credential) -> Option<KeyPair> {
    let pair = KeyPair::from_pem(std::str::from_utf8(&pem.0).ok()?).ok()?;
    (pair.algorithm() == &rcgen::PKCS_ED25519).then_some(pair)
}

fn name(cn: &str) -> DistinguishedName {
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, cn);
    dn
}

fn profile(cn: &str, now: i64, lifetime: Duration) -> Option<CertificateParams> {
    let at = OffsetDateTime::from_unix_timestamp(now.div_euclid(1000)).ok()?;
    let mut serial = [0; 19];
    openssl::rand::rand_bytes(&mut serial).ok()?;
    let mut params = CertificateParams::default();
    params.serial_number = Some(SerialNumber::from_slice(&serial));
    params.distinguished_name = name(cn);
    params.not_before = at.checked_sub(Duration::minutes(1))?;
    params.not_after = at.checked_add(lifetime)?;
    Some(params)
}

pub fn fingerprint(ca: &[u8]) -> Option<[u8; 32]> {
    let spki = X509::from_pem(ca)
        .ok()?
        .public_key()
        .ok()?
        .public_key_to_der()
        .ok()?;
    Some(Sha256::digest(spki).into())
}

fn verify(ca: &[u8], leaf: &[u8], now: i64, purpose: X509PurposeId) -> Option<X509> {
    let cert = X509::from_pem(leaf).ok()?;
    let mut params = X509VerifyParam::new().ok()?;
    params.set_time(now.div_euclid(1000));
    params.set_purpose(purpose).ok()?;
    if purpose == X509PurposeId::SSL_SERVER {
        params.set_host("primary").ok()?;
    }
    let mut store = X509StoreBuilder::new().ok()?;
    store.add_cert(X509::from_pem(ca).ok()?).ok()?;
    store.set_param(&params).ok()?;
    let chain = Stack::new().ok()?;
    let ok = X509StoreContext::new()
        .ok()?
        .init(&store.build(), &cert, &chain, |ctx| ctx.verify_cert())
        .ok()?;
    ok.then_some(cert)
}

impl Material {
    /// Trusted provisioning, before the tenant begins serving connections.
    pub fn generate(primary_identifier: &str, now: i64) -> Option<Self> {
        let ca = Authority::generate("opendeploy-cluster", now)?;
        let primary_key = private_key()?;
        let primary_certificate = ca.issue_primary(primary_identifier, &primary_key, now)?;
        Some(Self {
            ca,
            primary_certificate,
            primary_key,
        })
    }

    pub fn valid(&self, now: i64) -> bool {
        let Some(cert) = verify(
            &self.ca.certificate,
            &self.primary_certificate,
            now,
            X509PurposeId::SSL_SERVER,
        ) else {
            return false;
        };
        self.ca.issuer(now).is_some()
            && cert.public_key().is_ok_and(|public| {
                PKey::private_key_from_pem_passphrase(&self.primary_key.0, b"")
                    .is_ok_and(|private| public.public_eq(&private))
            })
    }
}

impl NodeKey {
    fn checked(key: PKey<Public>, subject: &X509NameRef) -> Option<Self> {
        if key.id() != Id::ED25519 {
            return None;
        }
        let spki = key.public_key_to_der().ok()?;
        let identifier = hex::encode(Sha256::digest(&spki));
        let mut names = subject.entries_by_nid(Nid::COMMONNAME);
        if names.next()?.data().as_slice() != identifier.as_bytes() || names.next().is_some() {
            return None;
        }
        Some(Self { spki, identifier })
    }

    pub fn identifier(&self) -> &str {
        &self.identifier
    }

    pub fn from_request(pem: &[u8]) -> Option<Self> {
        let request = X509Req::from_pem(pem).ok()?;
        Self::verified_request(&request)
    }

    /// The TLS key signs the worker signing key as part of the CSR subject.
    /// The identifier remains the SHA-256 digest of the TLS SPKI.
    pub fn from_enrollment_request(pem: &[u8], signing_key: &[u8]) -> Option<Self> {
        let request = X509Req::from_pem(pem).ok()?;
        let mut units = request
            .subject_name()
            .entries_by_nid(Nid::ORGANIZATIONALUNITNAME);
        if signing_key.len() != 32
            || units.next()?.data().as_slice() != hex::encode(signing_key).as_bytes()
            || units.next().is_some()
        {
            return None;
        }
        Self::verified_request(&request)
    }

    fn verified_request(request: &X509Req) -> Option<Self> {
        let key = request.public_key().ok()?;
        if key.id() != Id::ED25519 || !request.verify(&key).ok()? {
            return None;
        }
        Self::checked(key, request.subject_name())
    }

    /// The transport separately proves possession during the TLS handshake.
    pub fn from_peer(ca: &[u8], leaf: &[u8], now: i64) -> Option<Self> {
        let cert = verify(ca, leaf, now, X509PurposeId::SSL_CLIENT)?;
        Self::checked(cert.public_key().ok()?, cert.subject_name())
    }

    pub fn from_go_peer(ca: &[u8], leaf: &[u8], now: i64) -> Option<(Self, String)> {
        let cert = verify(ca, leaf, now, X509PurposeId::SSL_CLIENT)?;
        let key = cert.public_key().ok()?;
        if key.id() != Id::ED25519 {
            return None;
        }
        let spki = key.public_key_to_der().ok()?;
        let identifier = hex::encode(Sha256::digest(&spki));
        let mut names = cert.subject_name().entries_by_nid(Nid::COMMONNAME);
        let name = String::from_utf8(names.next()?.data().as_slice().to_vec()).ok()?;
        (names.next().is_none() && name != identifier).then_some((Self { spki, identifier }, name))
    }

    /// The transport verified the chain and possession in its handshake.
    pub fn from_handshake(leaf_der: &[u8]) -> Option<Self> {
        let cert = X509::from_der(leaf_der).ok()?;
        Self::checked(cert.public_key().ok()?, cert.subject_name())
    }
}

pub fn pem(der: &[u8]) -> Option<Vec<u8>> {
    X509::from_der(der).ok()?.to_pem().ok()
}

impl Authority {
    pub fn generate(name: &str, now: i64) -> Option<Self> {
        let key = private_key()?;
        let mut root = profile(name, now, YEAR * 100)?;
        root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        root.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let certificate = root.self_signed(&key_pair(&key)?).ok()?.pem().into_bytes();
        Some(Self { certificate, key })
    }

    fn issuer(&self, now: i64) -> Option<Issuer<'static, KeyPair>> {
        let cert = X509::from_pem(&self.certificate).ok()?;
        let at = Asn1Time::from_unix(now.div_euclid(1000)).ok()?;
        let key = key_pair(&self.key)?;
        if cert.not_before() > at
            || cert.not_after() <= at
            || key.subject_public_key_info() != cert.public_key().ok()?.public_key_to_der().ok()?
        {
            return None;
        }
        Issuer::from_ca_cert_pem(std::str::from_utf8(&self.certificate).ok()?, key).ok()
    }

    pub fn issue_primary(&self, identifier: &str, key: &Credential, now: i64) -> Option<Vec<u8>> {
        let mut server = profile(identifier, now, YEAR)?;
        server.subject_alt_names = vec![rcgen::SanType::DnsName("primary".try_into().ok()?)];
        server.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let leaf = server
            .signed_by(&key_pair(key)?, &self.issuer(now)?)
            .ok()?
            .pem()
            .into_bytes();
        verify(&self.certificate, &leaf, now, X509PurposeId::SSL_SERVER)?;
        Some(leaf)
    }

    /// First collection, recovery and renewal use exactly the same issuer.
    pub fn issue(&self, node: &NodeKey, now: i64) -> Option<Certificate> {
        let mut params = profile(node.identifier(), now, YEAR)?;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let spki = SubjectPublicKeyInfo::from_der(&node.spki).ok()?;
        let leaf = params.signed_by(&spki, &self.issuer(now)?).ok()?;
        let certificate_pem = leaf.pem().into_bytes();
        NodeKey::from_peer(&self.certificate, &certificate_pem, now)?;
        Some(Certificate {
            certificate_pem,
            ca_pem: self.certificate.clone(),
            not_after: params.not_after.unix_timestamp() * 1000,
        })
    }
}

/// Simulated secondary. Retain the private key locally across enrollment retries.
#[derive(Debug)]
pub struct Secondary {
    pub key: Credential,
    pub identifier: String,
    pub request: Vec<u8>,
}

impl Secondary {
    pub fn enrollment_request(&self, signing_key: &[u8]) -> Option<Vec<u8>> {
        let pair = key_pair(&self.key)?;
        let mut params = CertificateParams::default();
        params.distinguished_name = name(&self.identifier);
        params
            .distinguished_name
            .push(DnType::OrganizationalUnitName, hex::encode(signing_key));
        Some(
            params
                .serialize_request(&pair)
                .ok()?
                .pem()
                .ok()?
                .into_bytes(),
        )
    }

    pub fn generate() -> Option<Self> {
        Self::from_key(private_key()?)
    }

    pub fn from_key(key: Credential) -> Option<Self> {
        let pair = key_pair(&key)?;
        let identifier = hex::encode(Sha256::digest(pair.subject_public_key_info()));
        let mut params = CertificateParams::default();
        params.distinguished_name = name(&identifier);
        let request = params
            .serialize_request(&pair)
            .ok()?
            .pem()
            .ok()?
            .into_bytes();
        Some(Self {
            identifier,
            key,
            request,
        })
    }

    pub fn accepts(&self, pin: [u8; 32], certificate: &Certificate, now: i64) -> bool {
        fingerprint(&certificate.ca_pem) == Some(pin)
            && NodeKey::from_peer(&certificate.ca_pem, &certificate.certificate_pem, now)
                .is_some_and(|key| key.identifier == self.identifier)
    }

    pub fn holds_go_certificate(&self, certificate: &Certificate, now: i64) -> bool {
        NodeKey::from_go_peer(&certificate.ca_pem, &certificate.certificate_pem, now)
            .is_some_and(|(key, _)| key.identifier == self.identifier)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn enrollment_binds_signing_key_without_changing_identifier() {
        let machine = Secondary::generate().unwrap();
        let request = machine.enrollment_request(&[7; 32]).unwrap();
        let key = NodeKey::from_enrollment_request(&request, &[7; 32]).unwrap();
        assert_eq!(key.identifier(), machine.identifier);
        assert!(NodeKey::from_enrollment_request(&request, &[8; 32]).is_none());
        assert!(NodeKey::from_enrollment_request(&machine.request, &[7; 32]).is_none());
    }

    #[test]
    fn signed_identity_is_bound_to_the_key_ca_role_and_lifetime() {
        let material = Material::generate("first", NOW).unwrap();
        assert!(material.valid(NOW));
        let ca = material.ca;
        let secondary = Secondary::generate().unwrap();
        let node = NodeKey::from_request(&secondary.request).unwrap();
        let pin = fingerprint(&ca.certificate).unwrap();
        assert_eq!(node.identifier(), secondary.identifier);
        let cert = ca.issue(&node, NOW).unwrap();
        assert!(secondary.accepts(pin, &cert, NOW));
        assert!(!secondary.accepts([0; 32], &cert, NOW));
        assert!(!secondary.accepts(pin, &cert, cert.not_after));
        assert!(NodeKey::from_peer(&ca.certificate, &material.primary_certificate, NOW).is_none());
        let other = Material::generate("other", NOW).unwrap();
        assert!(NodeKey::from_peer(&other.ca.certificate, &cert.certificate_pem, NOW).is_none());
        let secondary = Secondary::from_key(secondary.key).unwrap();
        let key = NodeKey::from_request(&secondary.request).unwrap();
        let renewed = ca.issue(&key, cert.not_after).unwrap();
        assert!(secondary.accepts(pin, &renewed, cert.not_after));
        assert!(
            !Secondary::generate()
                .unwrap()
                .accepts(pin, &renewed, cert.not_after)
        );
    }

    fn go_certificate(ca: &Authority, name: &str, key: &Credential, now: i64) -> Certificate {
        let mut params = profile(name, now, YEAR).unwrap();
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let leaf = params
            .signed_by(&key_pair(key).unwrap(), &ca.issuer(now).unwrap())
            .unwrap();
        Certificate {
            certificate_pem: leaf.pem().into_bytes(),
            ca_pem: ca.certificate.clone(),
            not_after: params.not_after.unix_timestamp() * 1000,
        }
    }

    #[test]
    fn a_certificate_of_a_go_cluster_gives_the_key_and_the_name_it_states() {
        let ca = Material::generate("first", NOW).unwrap().ca;
        let node = Secondary::generate().unwrap();
        let go = go_certificate(&ca, "coflip-prod", &node.key, NOW);
        let (key, name) = NodeKey::from_go_peer(&ca.certificate, &go.certificate_pem, NOW).unwrap();
        assert_eq!(
            (key.identifier(), name.as_str()),
            (node.identifier.as_str(), "coflip-prod")
        );
        assert!(node.holds_go_certificate(&go, NOW));
        assert!(!node.accepts(fingerprint(&ca.certificate).unwrap(), &go, NOW));
        assert!(NodeKey::from_peer(&ca.certificate, &go.certificate_pem, NOW).is_none());
        assert!(
            !Secondary::generate()
                .unwrap()
                .holds_go_certificate(&go, NOW)
        );
        assert!(!node.holds_go_certificate(&go, go.not_after));
        let other = Material::generate("other", NOW).unwrap().ca;
        assert!(NodeKey::from_go_peer(&other.certificate, &go.certificate_pem, NOW).is_none());

        let exchanged = ca.issue(&key, NOW).unwrap();
        assert!(node.accepts(fingerprint(&ca.certificate).unwrap(), &exchanged, NOW));
        assert!(!node.holds_go_certificate(&exchanged, NOW));
        assert!(NodeKey::from_go_peer(&ca.certificate, &exchanged.certificate_pem, NOW).is_none());
    }

    #[test]
    fn a_valid_signature_cannot_claim_a_different_identifier() {
        let pair = key_pair(&private_key().unwrap()).unwrap();
        let mut params = CertificateParams::default();
        params.distinguished_name = name(&"a".repeat(64));
        let bad = params.serialize_request(&pair).unwrap().pem().unwrap();
        assert!(NodeKey::from_request(bad.as_bytes()).is_none());
        let mut der = X509Req::from_pem(&Secondary::generate().unwrap().request)
            .unwrap()
            .to_der()
            .unwrap();
        *der.last_mut().unwrap() ^= 1;
        let invalid = X509Req::from_der(&der).unwrap().to_pem().unwrap();
        assert!(NodeKey::from_request(&invalid).is_none());
    }
}

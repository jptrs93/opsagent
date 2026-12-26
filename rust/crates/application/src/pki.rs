//! Cluster identities. The CA chooses the leaf profile. A request supplies
//! only a verified P-256 public key, named by the fingerprint of its SPKI.
//! The CA and the server certificate of the leader keep Ed25519 keys.
use crate::Credential;
use auth::node::Seed;
use openssl::{
    asn1::Asn1Time,
    bn::{BigNum, BigNumContext},
    ec::{EcGroup, EcKey, EcPoint},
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
    fingerprint: [u8; 32],
}

/// The TLS key of a node, the scalar its seed gives.
fn node_key(seed: &Seed) -> Option<Credential> {
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).ok()?;
    let scalar = BigNum::from_slice(&*seed.tls_scalar()).ok()?;
    let mut public = EcPoint::new(&group).ok()?;
    let mut ctx = BigNumContext::new().ok()?;
    public.mul_generator2(&group, &scalar, &mut ctx).ok()?;
    let key = EcKey::from_private_components(&group, &scalar, &public).ok()?;
    Some(Credential(
        PKey::from_ec_key(key)
            .ok()?
            .private_key_to_pem_pkcs8()
            .ok()?,
    ))
}

fn node_pair(pem: &Credential) -> Option<KeyPair> {
    let pair = KeyPair::from_pem(std::str::from_utf8(&pem.0).ok()?).ok()?;
    (pair.algorithm() == &rcgen::PKCS_ECDSA_P256_SHA256).then_some(pair)
}

fn p256(key: &PKey<Public>) -> bool {
    key.id() == Id::EC
        && key
            .ec_key()
            .is_ok_and(|k| k.group().curve_name() == Some(Nid::X9_62_PRIME256V1))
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
    pub fn generate(primary: &[u8; 32], now: i64) -> Option<Self> {
        Self::with_ca(
            Authority::generate("opendeploy-cluster", now)?,
            primary,
            now,
        )
    }

    /// Issue the first server certificate under the CA committed by genesis.
    pub fn with_ca(ca: Authority, primary: &[u8; 32], now: i64) -> Option<Self> {
        let primary_key = private_key()?;
        let primary_certificate = ca.issue_primary(primary, &primary_key, now)?;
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
        if !p256(&key) {
            return None;
        }
        let spki = key.public_key_to_der().ok()?;
        let fingerprint: [u8; 32] = Sha256::digest(&spki).into();
        let mut names = subject.entries_by_nid(Nid::COMMONNAME);
        if names.next()?.data().as_slice() != hex::encode(fingerprint).as_bytes()
            || names.next().is_some()
        {
            return None;
        }
        Some(Self { spki, fingerprint })
    }

    /// Node.reported.tls_key_fingerprint of the node that holds this key.
    pub fn fingerprint(&self) -> &[u8; 32] {
        &self.fingerprint
    }

    pub fn from_request(pem: &[u8]) -> Option<Self> {
        let request = X509Req::from_pem(pem).ok()?;
        Self::verified_request(&request)
    }

    fn verified_request(request: &X509Req) -> Option<Self> {
        let key = request.public_key().ok()?;
        if !request.verify(&key).ok()? {
            return None;
        }
        Self::checked(key, request.subject_name())
    }

    /// The transport separately proves possession during the TLS handshake.
    pub fn from_peer(ca: &[u8], leaf: &[u8], now: i64) -> Option<Self> {
        let cert = verify(ca, leaf, now, X509PurposeId::SSL_CLIENT)?;
        Self::checked(cert.public_key().ok()?, cert.subject_name())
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

    pub fn issue_primary(&self, primary: &[u8; 32], key: &Credential, now: i64) -> Option<Vec<u8>> {
        let mut server = profile(&hex::encode(primary), now, YEAR)?;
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
        let mut params = profile(&hex::encode(node.fingerprint), now, YEAR)?;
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

/// The TLS identity of a node: the key its seed gives, the fingerprint
/// that names it and a certificate request for it.
#[derive(Debug)]
pub struct Secondary {
    pub key: Credential,
    pub fingerprint: [u8; 32],
    pub request: Vec<u8>,
}

impl Secondary {
    pub fn generate() -> Option<Self> {
        Self::of(&Seed::generate()?)
    }

    pub fn of(seed: &Seed) -> Option<Self> {
        let key = node_key(seed)?;
        let pair = node_pair(&key)?;
        let fingerprint: [u8; 32] = Sha256::digest(pair.subject_public_key_info()).into();
        let mut params = CertificateParams::default();
        params.distinguished_name = name(&hex::encode(fingerprint));
        let request = params
            .serialize_request(&pair)
            .ok()?
            .pem()
            .ok()?
            .into_bytes();
        Some(Self {
            fingerprint,
            key,
            request,
        })
    }

    pub fn accepts(&self, pin: [u8; 32], certificate: &Certificate, now: i64) -> bool {
        fingerprint(&certificate.ca_pem) == Some(pin)
            && NodeKey::from_peer(&certificate.ca_pem, &certificate.certificate_pem, now)
                .is_some_and(|key| key.fingerprint == self.fingerprint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn a_seed_gives_the_same_tls_key_each_time() {
        let seed = Seed::from_file(&[0x42; 32]).unwrap();
        let first = Secondary::of(&seed).unwrap();
        assert_eq!(first.fingerprint, Secondary::of(&seed).unwrap().fingerprint);
        assert_eq!(
            hex::encode(first.fingerprint),
            "6118cd276116d69404f352d7f57e3ae36c67a407614f0bb2af423d17f9bef500"
        );
        let key = NodeKey::from_request(&first.request).unwrap();
        assert_eq!(key.fingerprint(), &first.fingerprint);
    }

    #[test]
    fn signed_identity_is_bound_to_the_key_ca_role_and_lifetime() {
        let material = Material::generate(&[1; 32], NOW).unwrap();
        assert!(material.valid(NOW));
        let ca = material.ca;
        let seed = Seed::generate().unwrap();
        let secondary = Secondary::of(&seed).unwrap();
        let node = NodeKey::from_request(&secondary.request).unwrap();
        let pin = fingerprint(&ca.certificate).unwrap();
        assert_eq!(node.fingerprint(), &secondary.fingerprint);
        let cert = ca.issue(&node, NOW).unwrap();
        assert!(secondary.accepts(pin, &cert, NOW));
        assert!(!secondary.accepts([0; 32], &cert, NOW));
        assert!(!secondary.accepts(pin, &cert, cert.not_after));
        assert!(NodeKey::from_peer(&ca.certificate, &material.primary_certificate, NOW).is_none());
        let other = Material::generate(&[2; 32], NOW).unwrap();
        assert!(NodeKey::from_peer(&other.ca.certificate, &cert.certificate_pem, NOW).is_none());
        let secondary = Secondary::of(&seed).unwrap();
        let key = NodeKey::from_request(&secondary.request).unwrap();
        let renewed = ca.issue(&key, cert.not_after).unwrap();
        assert!(secondary.accepts(pin, &renewed, cert.not_after));
        assert!(
            !Secondary::generate()
                .unwrap()
                .accepts(pin, &renewed, cert.not_after)
        );
    }

    #[test]
    fn a_valid_signature_cannot_claim_a_different_key_or_another_curve() {
        let pair = node_pair(&node_key(&Seed::generate().unwrap()).unwrap()).unwrap();
        let mut params = CertificateParams::default();
        params.distinguished_name = name(&"a".repeat(64));
        let bad = params.serialize_request(&pair).unwrap().pem().unwrap();
        assert!(NodeKey::from_request(bad.as_bytes()).is_none());

        let other = key_pair(&private_key().unwrap()).unwrap();
        let mut params = CertificateParams::default();
        params.distinguished_name = name(&hex::encode(Sha256::digest(
            other.subject_public_key_info(),
        )));
        let ed25519 = params.serialize_request(&other).unwrap().pem().unwrap();
        assert!(NodeKey::from_request(ed25519.as_bytes()).is_none());

        let mut der = X509Req::from_pem(&Secondary::generate().unwrap().request)
            .unwrap()
            .to_der()
            .unwrap();
        *der.last_mut().unwrap() ^= 1;
        let invalid = X509Req::from_der(&der).unwrap().to_pem().unwrap();
        assert!(NodeKey::from_request(&invalid).is_none());
    }
}

//! Participant transport keys and the separate workload CA. The signing
//! request and the local leaf carry the same P-256 public key.
use crate::Credential;
use auth::node::MachineKeys;
use openssl::{
    bn::{BigNum, BigNumContext},
    ec::{EcGroup, EcKey, EcPoint},
    nid::Nid,
    pkey::{Id, PKey, Public},
    x509::{X509, X509NameRef, X509Req},
};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, KeyPair, KeyUsagePurpose,
    PublicKeyData, SerialNumber,
};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};

/// Stable TLS routing hint for a shared member listener. It has no
/// bearing on the public web origin or the transport key check.
pub fn member_name(cluster: &[u8; 32]) -> String {
    format!(
        "{}.{}.member.invalid",
        hex::encode(&cluster[..16]),
        hex::encode(&cluster[16..])
    )
}

pub fn member_cluster(name: &str) -> Option<[u8; 32]> {
    let (high, low) = name.strip_suffix(".member.invalid")?.split_once('.')?;
    let mut cluster = [0; 32];
    hex::decode_to_slice(high, &mut cluster[..16]).ok()?;
    hex::decode_to_slice(low, &mut cluster[16..]).ok()?;
    Some(cluster)
}

const YEAR: Duration = Duration::days(365);

#[derive(Debug)]
pub struct Authority {
    pub certificate: Vec<u8>,
    pub key: Credential,
}

#[derive(Debug)]
pub struct NodeKey {
    fingerprint: [u8; 32],
}

/// The TLS key of a participant.
fn node_key(machine_keys: &MachineKeys) -> Option<Credential> {
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).ok()?;
    let scalar = BigNum::from_slice(&*machine_keys.tls_scalar()).ok()?;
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
        Some(Self { fingerprint })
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

    /// TLS verifies proof of possession separately.
    pub fn from_handshake(leaf_der: &[u8]) -> Option<Self> {
        let cert = X509::from_der(leaf_der).ok()?;
        Self::checked(cert.public_key().ok()?, cert.subject_name())
    }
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
}

/// The TLS identity of a node: its independent private key, the fingerprint
/// that names it and a certificate request for it.
#[derive(Debug)]
pub struct Secondary {
    pub key: Credential,
    pub fingerprint: [u8; 32],
    pub request: Vec<u8>,
}

impl Secondary {
    pub fn generate() -> Option<Self> {
        Self::of(&MachineKeys::generate()?)
    }

    pub fn of(machine_keys: &MachineKeys) -> Option<Self> {
        let key = node_key(machine_keys)?;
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

    /// The leaf carries the participant key. Trust comes from the signed
    /// participant record and proof of possession in the TLS handshake.
    pub fn local_certificate(&self, now: i64) -> Option<Vec<u8>> {
        let pair = node_pair(&self.key)?;
        let params = profile(&hex::encode(self.fingerprint), now, YEAR)?;
        Some(params.self_signed(&pair).ok()?.pem().into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn tenant_routing_survives_a_change_of_address_or_leader() {
        let cluster = [0x5a; 32];
        assert_eq!(member_cluster(&member_name(&cluster)), Some(cluster));
        assert_eq!(member_cluster("cluster.example.org"), None);
        assert_eq!(member_cluster("a.b.member.invalid"), None);
    }

    #[test]
    fn a_seed_gives_the_same_tls_key_each_time() {
        let machine_keys = MachineKeys::from_file(&[0x42; 128]).unwrap();
        let first = Secondary::of(&machine_keys).unwrap();
        assert_eq!(
            first.fingerprint,
            Secondary::of(&machine_keys).unwrap().fingerprint
        );
        let key = NodeKey::from_request(&first.request).unwrap();
        assert_eq!(key.fingerprint(), &first.fingerprint);
    }

    #[test]
    fn renewing_a_leaf_preserves_the_pin_and_rotating_transport_changes_only_tls() {
        let machine_keys = MachineKeys::generate().unwrap();
        let local = Secondary::of(&machine_keys).unwrap();
        for now in [NOW, NOW + 1000] {
            let pem = local.local_certificate(now).unwrap();
            let der = X509::from_pem(&pem).unwrap().to_der().unwrap();
            assert_eq!(
                NodeKey::from_handshake(&der).unwrap().fingerprint,
                local.fingerprint
            );
        }
        let rotated = machine_keys.with_fresh_transport().unwrap();
        assert_ne!(
            Secondary::of(&rotated).unwrap().fingerprint,
            local.fingerprint
        );
        assert_eq!(machine_keys.signing_key(), rotated.signing_key());
        assert_eq!(
            machine_keys.wireguard_public_key(),
            rotated.wireguard_public_key()
        );
    }

    #[test]
    fn a_valid_signature_cannot_claim_a_different_key_or_another_curve() {
        let pair = node_pair(&node_key(&MachineKeys::generate().unwrap()).unwrap()).unwrap();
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

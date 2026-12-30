//! Pinned participant TLS for the leader and projection listeners.
use crate::pki;
use std::sync::Arc;
use tokio_rustls::rustls::{
    self, DigitallySignedStruct, DistinguishedName, ServerConfig, SignatureScheme,
    client::danger::HandshakeSignatureValid,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    server::danger::{ClientCertVerified, ClientCertVerifier},
};
#[derive(Debug)]
struct MemberKeys {
    pins: std::collections::HashSet<[u8; 32]>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ClientCertVerifier for MemberKeys {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        leaf: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        _: rustls::pki_types::UnixTime,
    ) -> std::result::Result<ClientCertVerified, rustls::Error> {
        if chain.is_empty()
            && pki::NodeKey::from_handshake(leaf)
                .is_some_and(|key| self.pins.contains(key.fingerprint()))
        {
            Ok(ClientCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General(
            "member connections require TLS 1.3".into(),
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}

pub fn participant_server(
    identity: &pki::Secondary,
    now: i64,
    pins: impl IntoIterator<Item = [u8; 32]>,
    protocol: &[u8],
) -> Option<Arc<ServerConfig>> {
    #[expect(deprecated, reason = "ring is the provider this workspace links")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = MemberKeys {
        pins: pins.into_iter().collect(),
        provider: provider.clone(),
    };
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .ok()?
        .with_client_cert_verifier(Arc::new(verifier))
        .with_single_cert(
            vec![CertificateDer::from_pem_slice(&identity.local_certificate(now)?).ok()?],
            PrivateKeyDer::from_pem_slice(&identity.key.0).ok()?,
        )
        .ok()?;
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    config.alpn_protocols = vec![protocol.to_vec()];
    Some(Arc::new(config))
}

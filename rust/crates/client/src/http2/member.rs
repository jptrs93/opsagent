use super::{Sender, handshake, open, status_error};
use crate::{ClusterClient, cluster::ReverseRequest, msg, stream::TransportError};
use bytes::Bytes;
use datamodel::entities::core::AssetRef;
use http_body_util::{BodyExt, Empty};
use hyper::{Request, StatusCode, header};
use std::{io, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncWrite, AsyncWriteExt},
    net::{TcpStream, ToSocketAddrs},
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{
        ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme,
        client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        crypto::ring,
        pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem::PemObject},
    },
};

fn fingerprint(leaf: &CertificateDer<'_>) -> Result<[u8; 32], TlsError> {
    let invalid = || TlsError::InvalidCertificate(rustls::CertificateError::BadEncoding);
    let (rest, certificate) =
        x509_parser::parse_x509_certificate(leaf.as_ref()).map_err(|_| invalid())?;
    if !rest.is_empty() {
        return Err(invalid());
    }
    Ok(
        ::ring::digest::digest(&::ring::digest::SHA256, certificate.public_key().raw)
            .as_ref()
            .try_into()
            .unwrap(),
    )
}

#[derive(Debug)]
struct KnownParticipants {
    pins: Vec<[u8; 32]>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for KnownParticipants {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        if !chain.is_empty() || !self.pins.contains(&fingerprint(leaf)?) {
            return Err(TlsError::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(TlsError::General(
            "member connections require TLS 1.3".into(),
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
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

/// Pin one transport identity.
pub fn pinned_identity(pin: [u8; 32], leaf: &[u8], key: &[u8]) -> io::Result<Arc<ClientConfig>> {
    participant_identity(vec![pin], leaf, key)
}

/// Until control synchronises, the authenticated peer is only a candidate.
pub fn participant_identity(
    pins: Vec<[u8; 32]>,
    leaf: &[u8],
    key: &[u8],
) -> io::Result<Arc<ClientConfig>> {
    #[expect(deprecated, reason = "ring is the provider this workspace links")]
    let provider = Arc::new(ring::default_provider());
    let mut tls = ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(KnownParticipants { pins, provider }))
        .with_client_auth_cert(
            vec![CertificateDer::from_pem_slice(leaf).map_err(io::Error::other)?],
            PrivateKeyDer::from_pem_slice(key).map_err(io::Error::other)?,
        )
        .map_err(io::Error::other)?;
    tls.alpn_protocols = vec![b"h2".to_vec()];
    tls.resumption = rustls::client::Resumption::disabled();
    Ok(Arc::new(tls))
}

const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct Member {
    pub client: ClusterClient,
    pub peer: [u8; 32],
    sender: Sender,
    origin: String,
}

async fn dial(
    address: impl ToSocketAddrs,
    name: &str,
    tls: Arc<ClientConfig>,
) -> io::Result<(Sender, String, [u8; 32])> {
    let server = ServerName::try_from(name.to_owned()).map_err(io::Error::other)?;
    let socket = TcpStream::connect(address).await?;
    let port = socket.peer_addr()?.port();
    let stream = TlsConnector::from(tls).connect(server, socket).await?;
    if stream.get_ref().1.alpn_protocol() != Some(b"h2") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "cluster TLS did not negotiate h2",
        ));
    }
    let leaf = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .ok_or(io::ErrorKind::InvalidData)?;
    let peer = fingerprint(leaf).map_err(io::Error::other)?;
    let sender = handshake(stream).await.map_err(io::Error::other)?;
    Ok((sender, format!("https://{name}:{port}"), peer))
}

pub async fn connect<A: ToSocketAddrs, R: FnMut(ReverseRequest)>(
    address: A,
    name: &str,
    tls: Arc<ClientConfig>,
    mut reverse: R,
) -> io::Result<(
    Member,
    impl Future<Output = Result<(), TransportError<io::Error>>> + use<A, R>,
)> {
    timeout(OPEN_TIMEOUT, async move {
        let (mut sender, origin, peer) = dial(address, name, tls).await?;
        let (client, driver) = ClusterClient::pair();
        let replies = client.clone();
        let pump = open(
            &mut sender,
            format!("{origin}/tunnel"),
            driver,
            move |frame| {
                reverse(replies.reverse(frame)?);
                Ok(())
            },
        )
        .await
        .map_err(|e| super::bind_eviction(e, peer))?;
        Ok((
            Member {
                client,
                peer,
                sender,
                origin,
            },
            pump,
        ))
    })
    .await?
}

impl Member {
    /// Consume both the HTTP response and the terminal tunnel message.
    /// The caller publishes the destination only after this returns success.
    pub async fn download(
        &self,
        pin: AssetRef,
        dest: &mut (impl AsyncWrite + Unpin),
    ) -> io::Result<()> {
        let mut exchange = self.client.asset(pin).map_err(io::Error::other)?;
        let ticket = match exchange.next().await.map_err(io::Error::other)? {
            msg::Asset::Ready(t) => t,
            msg::Asset::Failed(e) => return Err(io::Error::other(crate::Error::Refused(e))),
            _ => unreachable!("the opening either supplies a ticket or fails"),
        };
        let req = Request::get(format!("{}/transfer", self.origin))
            .header(header::AUTHORIZATION, format!("Bearer {}", ticket.token))
            .body(Empty::<Bytes>::new().map_err(|e| match e {}).boxed_unsync())
            .map_err(io::Error::other)?;
        let response = self
            .sender
            .clone()
            .send_request(req)
            .await
            .map_err(io::Error::other)?;
        if response.status() != StatusCode::OK {
            return Err(status_error(response.status()));
        }
        let mut body = response.into_body();
        let mut remaining = ticket.size_bytes;
        while let Some(frame) = body.frame().await {
            if let Ok(data) = frame.map_err(io::Error::other)?.into_data() {
                remaining = remaining
                    .checked_sub(data.len() as u64)
                    .ok_or(io::ErrorKind::InvalidData)?;
                dest.write_all(&data).await?;
            }
        }
        if remaining != 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        match exchange.next().await.map_err(io::Error::other)? {
            msg::Asset::Finished(_) => Ok(()),
            msg::Asset::Failed(e) => Err(io::Error::other(crate::Error::Refused(e))),
            _ => unreachable!("the transfer either finishes or fails"),
        }
    }
}

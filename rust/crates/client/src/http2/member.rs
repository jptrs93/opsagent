use super::{Sender, handshake, open, status_error};
use crate::{
    ClusterClient, cluster::ReverseRequest, msg, payload::RenewedCertificate,
    stream::TransportError,
};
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
        ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore, SignatureScheme,
        client::{
            WebPkiServerVerifier,
            danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        },
        crypto::ring,
        pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem::PemObject},
    },
};

/// The server name a worker sends selects its tenant on a shared listener.
/// The certificate is always checked as the primary of the trusted
/// authority, which also issues the certificate of every member.
#[derive(Debug)]
struct Primary(Arc<WebPkiServerVerifier>);

impl ServerCertVerifier for Primary {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let primary = ServerName::try_from("primary").unwrap();
        self.0
            .verify_server_cert(end_entity, intermediates, &primary, ocsp_response, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        self.0.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        self.0.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// Build the TLS configuration from the trusted cluster CA and the node's
/// issued certificate and private key. All three inputs are PEM.
pub fn identity(ca: &[u8], leaf: &[u8], key: &[u8]) -> io::Result<Arc<ClientConfig>> {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(ca).map_err(io::Error::other)?)
        .map_err(io::Error::other)?;
    #[expect(deprecated, reason = "ring is the provider this workspace links")]
    let provider = Arc::new(ring::default_provider());
    let verifier = WebPkiServerVerifier::builder_with_provider(roots.into(), provider.clone())
        .build()
        .map_err(io::Error::other)?;
    let mut tls = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Primary(verifier)))
        .with_client_auth_cert(
            vec![CertificateDer::from_pem_slice(leaf).map_err(io::Error::other)?],
            PrivateKeyDer::from_pem_slice(key).map_err(io::Error::other)?,
        )
        .map_err(io::Error::other)?;
    tls.alpn_protocols = vec![b"h2".to_vec()];
    Ok(Arc::new(tls))
}

/// A tunnel and an HTTP sender for separate transfers on the same TLS connection.
#[derive(Clone, Debug)]
pub struct Member {
    pub client: ClusterClient,
    sender: Sender,
    origin: String,
}

async fn dial(
    address: impl ToSocketAddrs,
    name: &str,
    tls: Arc<ClientConfig>,
) -> io::Result<(Sender, String)> {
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
    let sender = handshake(stream).await.map_err(io::Error::other)?;
    Ok((sender, format!("https://{name}:{port}")))
}

/// Renew using the current certificate. The primary authenticates this
/// request by its TLS leaf on a separate, single-purpose tunnel.
pub async fn renew_certificate(
    address: impl ToSocketAddrs,
    name: &str,
    tls: Arc<ClientConfig>,
) -> io::Result<RenewedCertificate> {
    let (sender, origin) = timeout(OPEN_TIMEOUT, dial(address, name, tls)).await??;
    renew(sender, &origin).await
}

async fn renew(mut sender: Sender, origin: &str) -> io::Result<RenewedCertificate> {
    let (client, driver) = ClusterClient::pair();
    let pump = timeout(
        OPEN_TIMEOUT,
        open(&mut sender, format!("{origin}/renewal"), driver, |_| {
            Err(protocol::Error::WrongInitiator.into())
        }),
    )
    .await??;
    let renew = async {
        let result = client.renew_certificate().await;
        client.close();
        result
    };
    let (result, transport) = futures_util::future::join(renew, pump).await;
    match transport {
        Err(TransportError::Stream(e)) => Err(e),
        Err(TransportError::Client(e)) => Err(io::Error::other(e)),
        Ok(()) => result.map_err(io::Error::other),
    }
}

/// The TCP destination is independent of the TLS name. `name` is the
/// hostname of the cluster. A listener that serves several tenants selects
/// the tenant by it. Drive the future alongside the member.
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
        let (mut sender, origin) = dial(address, name, tls).await?;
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
        .await?;
        Ok((
            Member {
                client,
                sender,
                origin,
            },
            pump,
        ))
    })
    .await?
}

impl Member {
    /// The renewal exchange uses its own HTTP/2 stream on this connection.
    pub async fn renew_certificate(&self) -> io::Result<RenewedCertificate> {
        renew(self.sender.clone(), &self.origin).await
    }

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

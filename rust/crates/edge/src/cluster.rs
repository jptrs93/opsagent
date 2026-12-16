//! The member listener. Each tenant has its own cluster authority, so the
//! server name of the client hello selects the tenant and its TLS
//! configuration.
use crate::{HANDSHAKE, Tenant, h2, names::Names, status, transfer};
use engine::{
    Engine, EntityChanges, Result,
    cluster::Slot,
    hosting::Membership,
    series::{NODE, SECRET},
};
use hyper::{
    Method, Request, StatusCode, body::Incoming, server::conn::http2, service::service_fn,
};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use runtime::{Host, Listener, Peer, enrollment, pki, wire::Gateway};
use std::{
    collections::HashMap,
    convert::Infallible,
    io,
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::{net::TcpListener, sync::Semaphore, time::timeout};
use tokio_rustls::{
    LazyConfigAcceptor,
    rustls::{
        RootCertStore, ServerConfig,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
        server::{Acceptor, WebPkiClientVerifier},
    },
};

const PING: Duration = Duration::from_secs(25);
const PONG: Duration = Duration::from_secs(20);
const STREAMS: u32 = 16;

/// What the listener reads at each handshake and each tunnel. The host
/// replaces an entry when the committed state of a tenant changes.
#[derive(Debug, Default)]
pub struct Directory {
    material: RwLock<HashMap<Tenant, Arc<ServerConfig>>>,
    members: RwLock<HashMap<Tenant, HashMap<String, Membership>>>,
}

impl Directory {
    pub fn set_material(&self, tenant: Tenant, material: &pki::Material) {
        let config = server_config(material).expect("cluster material of a tenant");
        self.material.write().unwrap().insert(tenant, config);
    }

    pub fn set_members(&self, tenant: Tenant, members: HashMap<String, Membership>) {
        self.members.write().unwrap().insert(tenant, members);
    }

    /// Call at host startup without changes, and from `Host::published`
    /// with the changes of the block.
    pub fn refresh(
        &self,
        tenant: Tenant,
        engine: &Engine,
        changes: Option<&EntityChanges>,
        host: &impl Host,
    ) -> Result<()> {
        if changes.is_none_or(|c| c.contains_key(&NODE)) {
            self.set_members(tenant, engine.members()?);
        }
        let certificate = engine.cluster_secret(Slot::PrimaryCert)?.0;
        if changes.is_none_or(|c| c.get(&SECRET).is_some_and(|s| s.contains_key(&certificate))) {
            self.set_material(tenant, &enrollment::load(engine, tenant, host)?);
        }
        Ok(())
    }

    fn member(&self, tenant: Tenant, leaf: &CertificateDer<'_>) -> Option<Membership> {
        let key = pki::NodeKey::from_handshake(leaf)?;
        self.members
            .read()
            .unwrap()
            .get(&tenant)?
            .get(key.identifier())
            .copied()
    }
}

/// Requires a client certificate of the tenant's cluster authority.
fn server_config(material: &pki::Material) -> Option<Arc<ServerConfig>> {
    #[expect(deprecated, reason = "ring is the provider this workspace links")]
    let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(&material.ca.certificate).ok()?)
        .ok()?;
    let verifier = WebPkiClientVerifier::builder_with_provider(roots.into(), provider.clone())
        .build()
        .ok()?;
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .ok()?
        .with_client_cert_verifier(verifier)
        .with_single_cert(
            vec![CertificateDer::from_pem_slice(&material.primary_certificate).ok()?],
            PrivateKeyDer::from_pem_slice(&material.primary_key.0).ok()?,
        )
        .ok()?;
    config.alpn_protocols = vec![b"h2".to_vec()];
    Some(Arc::new(config))
}

/// `/tunnel` is the tunnel of a member. `/renewal` is the tunnel on which
/// a node renews its certificate. Transfers use `/transfer` on the same
/// connection. A connection for a name without a tenant is dropped before
/// the handshake.
pub async fn serve(
    listener: TcpListener,
    names: Arc<Names>,
    directory: Arc<Directory>,
    gateway: Gateway,
) -> io::Result<()> {
    let permits = Arc::new(Semaphore::new(256));
    loop {
        let permit = permits.clone().acquire_owned().await.unwrap();
        let (socket, remote) = listener.accept().await?;
        let Some(accepted) = gateway.accept(Listener::Member, remote.ip()) else {
            continue;
        };
        let (names, directory, gateway) = (names.clone(), directory.clone(), gateway.clone());
        tokio::spawn(async move {
            let _accepted = accepted;
            let handshake = async {
                let start = LazyConfigAcceptor::new(Acceptor::default(), socket)
                    .await
                    .ok()?;
                let tenant = names.tenant(start.client_hello().server_name())?;
                let tls = directory.material.read().unwrap().get(&tenant)?.clone();
                let stream = start.into_stream(tls).await.ok()?;
                let leaf = stream.get_ref().1.peer_certificates()?.first()?.clone();
                Some((tenant, leaf.into_owned(), stream))
            };
            let Ok(Some((tenant, leaf, stream))) = timeout(HANDSHAKE, handshake).await else {
                return;
            };
            drop(permit);
            let source = remote.ip();
            let service = service_fn(move |req: Request<Incoming>| {
                let (gateway, directory, leaf) = (gateway.clone(), directory.clone(), leaf.clone());
                async move {
                    let peer = match (req.method(), req.uri().path()) {
                        (&Method::POST, "/tunnel") => match directory.member(tenant, &leaf) {
                            Some(Membership::Active(id)) => Some(Peer::Member(id)),
                            Some(Membership::Evicted) => return Ok(status(StatusCode::GONE)),
                            None => None,
                        },
                        (&Method::POST, "/renewal") => {
                            pki::pem(&leaf).map(|pem| Peer::Renewal(pem.into()))
                        }
                        (&Method::PUT | &Method::GET, "/transfer") => {
                            return Ok(transfer(req, gateway, tenant).await);
                        }
                        _ => return Ok(status(StatusCode::NOT_FOUND)),
                    };
                    Ok::<_, Infallible>(match peer {
                        Some(peer) => h2::open(req, gateway, tenant, peer, source).await,
                        None => status(StatusCode::FORBIDDEN),
                    })
                }
            });
            let _ = http2::Builder::new(TokioExecutor::new())
                .timer(TokioTimer::new())
                .keep_alive_interval(PING)
                .keep_alive_timeout(PONG)
                .max_concurrent_streams(STREAMS)
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

//! The member listener. Each tenant has its own cluster authority, so the
//! server name of the client hello selects the tenant and its TLS
//! configuration.
use crate::{HANDSHAKE, Tenant, h2, names::Names, status, transfer};
use engine::{
    Engine, EntityChanges, Error, Result,
    cluster::Slot,
    hosting::Membership,
    series::{CONTROL_WRITE, NODE, SECRET},
};
use hyper::{
    Method, Request, StatusCode, body::Incoming, server::conn::http2, service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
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
use tokio_util::sync::CancellationToken;

const PING: Duration = Duration::from_secs(25);
const PONG: Duration = Duration::from_secs(20);
const STREAMS: u32 = 16;

/// Hyper drives streams in separate tasks. Bind their lifetime, the TLS
/// handshake, the socket and each tunnel driver to the same CA.
#[derive(Debug, Clone, Default)]
pub(super) struct Connections(CancellationToken);

impl Connections {
    async fn run<F: Future>(&self, task: F) -> Option<F::Output> {
        tokio::select! {
            biased;
            _ = self.0.cancelled() => None,
            value = task => Some(value),
        }
    }
}

impl<F: Future + Send + 'static> hyper::rt::Executor<F> for Connections
where
    F::Output: Send + 'static,
{
    fn execute(&self, task: F) {
        let connections = self.clone();
        tokio::spawn(async move {
            connections.run(task).await;
        });
    }
}

#[derive(Debug, Clone)]
struct Material {
    pin: [u8; 32],
    config: Arc<ServerConfig>,
    connections: Connections,
}

/// What the listener reads at each handshake and each tunnel. The host
/// replaces an entry when the committed state of a tenant changes.
#[derive(Debug, Default)]
pub struct Directory {
    material: RwLock<HashMap<Tenant, Material>>,
    members: RwLock<HashMap<Tenant, HashMap<[u8; 32], Membership>>>,
}

impl Directory {
    /// Renewal under the same CA leaves established connections intact.
    /// Each new configuration has its own independent TLS resumption cache.
    fn install(&self, tenant: Tenant, material: &pki::Material, pin: [u8; 32]) -> Result<()> {
        let config =
            server_config(material).ok_or(Error::Host("invalid member TLS configuration"))?;
        let mut table = self.material.write().unwrap();
        let connections = match table.get(&tenant) {
            Some(entry) if entry.pin == pin => entry.connections.clone(),
            Some(entry) => {
                entry.connections.0.cancel();
                Connections::default()
            }
            None => Connections::default(),
        };
        table.insert(
            tenant,
            Material {
                pin,
                config,
                connections,
            },
        );
        Ok(())
    }

    pub fn set_material(&self, tenant: Tenant, material: &pki::Material) {
        let pin = pki::fingerprint(&material.ca.certificate).expect("cluster CA of a tenant");
        self.install(tenant, material, pin)
            .expect("cluster material of a tenant");
    }

    pub fn set_members(&self, tenant: Tenant, members: HashMap<[u8; 32], Membership>) {
        self.members.write().unwrap().insert(tenant, members);
    }

    /// Call at host startup without changes, and from `Host::published`
    /// with the changes of the block. A CA change returns the replacement
    /// material so the host can reissue its own member certificate.
    pub fn refresh(
        &self,
        tenant: Tenant,
        engine: &Engine,
        changes: Option<&EntityChanges>,
        host: &impl Host,
    ) -> Result<Option<pki::Material>> {
        if changes.is_none_or(|c| c.contains_key(&NODE)) {
            self.set_members(tenant, engine.members()?);
        }
        let renew = match changes.and_then(|c| c.get(&SECRET)) {
            Some(secrets) => {
                secrets.contains_key(&engine.cluster_secret(Slot::PrimaryCert)?.0)
                    || secrets.contains_key(&engine.cluster_secret(Slot::CaCert)?.0)
            }
            None => changes.is_none(),
        };
        if !renew && !changes.is_some_and(|c| c.contains_key(&CONTROL_WRITE)) {
            return Ok(None);
        }
        let expected = engine
            .control()
            .map(|c| c.state.cluster_identity.value.cluster_ca_fingerprint);
        let current = self.material.read().unwrap().get(&tenant).map(|v| v.pin);
        let changed = expected.is_some() && current.is_some() && expected != current;
        if changed {
            // Fail closed even if the replacement material cannot be opened.
            if let Some(entry) = self.material.write().unwrap().remove(&tenant) {
                entry.connections.0.cancel();
            }
        } else if !renew {
            return Ok(None);
        }
        let material = enrollment::load(engine, tenant, host)?;
        let pin =
            pki::fingerprint(&material.ca.certificate).ok_or(Error::Host("invalid cluster CA"))?;
        if expected.is_some_and(|p| p != pin) {
            return Err(Error::Host("cluster CA conflicts with control policy"));
        }
        self.install(tenant, &material, pin)?;
        Ok(changed.then_some(material))
    }

    fn member(&self, tenant: Tenant, leaf: &CertificateDer<'_>) -> Option<Membership> {
        let key = pki::NodeKey::from_handshake(leaf)?;
        self.members
            .read()
            .unwrap()
            .get(&tenant)?
            .get(key.fingerprint())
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
                let stream = tls
                    .connections
                    .run(start.into_stream(tls.config))
                    .await?
                    .ok()?;
                let leaf = stream.get_ref().1.peer_certificates()?.first()?.clone();
                Some((tenant, leaf.into_owned(), stream, tls.connections))
            };
            let Ok(Some((tenant, leaf, stream, connections))) = timeout(HANDSHAKE, handshake).await
            else {
                return;
            };
            drop(permit);
            let source = remote.ip();
            let tunnels = connections.clone();
            let service = service_fn(move |req: Request<Incoming>| {
                let tunnels = tunnels.clone();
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
                        Some(peer) => h2::open(req, gateway, tenant, peer, source, tunnels).await,
                        None => status(StatusCode::FORBIDDEN),
                    })
                }
            });
            let serving = http2::Builder::new(connections.clone())
                .timer(TokioTimer::new())
                .keep_alive_interval(PING)
                .keep_alive_timeout(PONG)
                .max_concurrent_streams(STREAMS)
                .serve_connection(TokioIo::new(stream), service);
            tokio::select! {
                biased;
                _ = connections.0.cancelled() => {}
                _ = serving => {}
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_change_of_ca_disconnects_a_tenants_members() {
        let directory = Directory::default();
        let first = [1; 32];
        let other = [2; 32];
        let now = 1_800_000_000_000;
        let old = pki::Material::generate(&[1; 32], now).unwrap();
        directory.set_material(first, &old);
        directory.set_material(other, &old);
        let entry = |tenant| directory.material.read().unwrap()[&tenant].clone();
        let original = entry(first);
        let renewed = pki::Material::with_ca(old.ca, &[1; 32], now).unwrap();
        directory.set_material(first, &renewed);
        assert!(!original.connections.0.is_cancelled());

        let cache = entry(first).config.session_storage.clone();
        assert!(cache.put(vec![1], vec![2]));
        directory.set_material(first, &pki::Material::generate(&[1; 32], now).unwrap());
        assert!(original.connections.0.is_cancelled());
        assert!(!entry(first).connections.0.is_cancelled());
        assert!(!entry(other).connections.0.is_cancelled());
        assert!(entry(first).config.session_storage.get(&[1]).is_none());
    }
}

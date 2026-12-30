//! The client hello selects the tenant. Each tenant presents its leader's
//! transport key and accepts only its current members' pins.
use crate::{HANDSHAKE, Tenant, h2, names::Names, status, transfer};
use engine::{
    Engine, EntityChanges, Error, Result,
    hosting::Membership,
    series::{CONTROL_WRITE, NODE},
};
use hyper::{
    Method, Request, StatusCode, body::Incoming, server::conn::http2, service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use runtime::{Host, Listener, Peer, pki, wire::Gateway};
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
    rustls::{ServerConfig, pki_types::CertificateDer, server::Acceptor},
};
use tokio_util::sync::CancellationToken;

const PING: Duration = Duration::from_secs(25);
const PONG: Duration = Duration::from_secs(20);
const STREAMS: u32 = 16;

/// Hyper drives streams in separate tasks. Bind their lifetime, the TLS
/// handshake, the socket and each tunnel driver to the same set of accepted keys.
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
    fn install_config(&self, tenant: Tenant, config: Arc<ServerConfig>, pin: [u8; 32]) {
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
    }

    pub fn set_members(&self, tenant: Tenant, members: HashMap<[u8; 32], Membership>) {
        self.members.write().unwrap().insert(tenant, members);
    }

    /// The hosted leader presents its own key. Refresh the allowlist and
    /// terminate outstanding handshakes and tunnels on a key change.
    pub fn refresh(
        &self,
        tenant: Tenant,
        engine: &Engine,
        changes: Option<&EntityChanges>,
        host: &impl Host,
    ) -> Result<()> {
        if changes.is_some_and(|c| !c.contains_key(&NODE) && !c.contains_key(&CONTROL_WRITE)) {
            return Ok(());
        }
        let members = engine.members()?;
        let pin = engine
            .leader_transport_key()
            .ok_or(Error::Host("missing leader transport key"))?;
        let same = self.members.read().unwrap().get(&tenant) == Some(&members);
        let old = self.material.read().unwrap().get(&tenant).cloned();
        if let Some(entry) = old {
            if entry.pin == pin && same {
                return Ok(());
            }
            if entry.pin != pin
                || self
                    .members
                    .read()
                    .unwrap()
                    .get(&tenant)
                    .is_some_and(|prior| {
                        prior.iter().any(|(key, previous)| match members.get(key) {
                            None => true,
                            Some(Membership::Evicted) => false,
                            Some(active) => active != previous,
                        })
                    })
            {
                self.material.write().unwrap().remove(&tenant);
                entry.connections.0.cancel();
            }
        }
        let keys = host
            .vault(tenant)
            .and_then(|v| v.current())
            .ok_or(Error::Host("missing leader identity"))?;
        let identity = pki::Secondary::of(keys.machine_keys())
            .ok_or(Error::Host("invalid leader identity"))?;
        if identity.fingerprint != pin {
            if changes.is_some() {
                log::warn!(
                    "Member listener suspended until the new leader transport key is installed"
                );
                return Ok(());
            }
            return Err(Error::Host(
                "local transport key does not match leader assignment",
            ));
        }
        let config = runtime::participant_tls::participant_server(
            &identity,
            host.now(),
            members.keys().copied(),
            b"h2",
        )
        .ok_or(Error::Host("invalid member TLS configuration"))?;
        self.set_members(tenant, members);
        self.install_config(tenant, config, pin);
        Ok(())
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

/// Member tunnels authenticate both participants by pinned key.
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
                let hello = start.client_hello();
                let name = hello.server_name();
                let tenant = name
                    .and_then(pki::member_cluster)
                    .or_else(|| names.tenant(name))?;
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
                    // Evicted keys remain known solely to return an authenticated
                    // eviction notice. They cannot start a tunnel or transfer.
                    let id = match directory.member(tenant, &leaf) {
                        Some(Membership::Active(id)) => id,
                        Some(Membership::Evicted) => return Ok(status(StatusCode::GONE)),
                        None => return Ok(status(StatusCode::FORBIDDEN)),
                    };
                    Ok::<_, Infallible>(match (req.method(), req.uri().path()) {
                        (&Method::POST, "/tunnel") => {
                            h2::open(req, gateway, tenant, Peer::Member(id), source, tunnels).await
                        }
                        (&Method::PUT | &Method::GET, "/transfer") => {
                            transfer(req, gateway, tenant).await
                        }
                        _ => status(StatusCode::NOT_FOUND),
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
    fn only_a_change_of_transport_key_disconnects_a_tenants_members() {
        let directory = Directory::default();
        let first = [1; 32];
        let other = [2; 32];
        let now = 1_800_000_000_000;
        let install = |tenant, identity: &pki::Secondary| {
            let config =
                runtime::participant_tls::participant_server(identity, now, [], b"h2").unwrap();
            directory.install_config(tenant, config, identity.fingerprint);
        };
        let old = pki::Secondary::generate().unwrap();
        install(first, &old);
        install(other, &old);
        let entry = |tenant| directory.material.read().unwrap()[&tenant].clone();
        let original = entry(first);
        install(first, &old);
        assert!(!original.connections.0.is_cancelled());

        let cache = entry(first).config.session_storage.clone();
        assert!(!cache.can_cache());
        assert!(!cache.put(vec![1], vec![2]));
        install(first, &pki::Secondary::generate().unwrap());
        assert!(original.connections.0.is_cancelled());
        assert!(!entry(first).connections.0.is_cancelled());
        assert!(!entry(other).connections.0.is_cancelled());
        assert!(entry(first).config.session_storage.get(&[1]).is_none());
    }
}

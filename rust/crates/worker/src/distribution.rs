//! Delegated projection streams. A worker keeps its leader session for
//! everything else. A stream lasts at most one verified control head.
use crate::{
    Config, PROTOCOL, Result, enrollment, full::Replica, store::Store, subscription::Subscription,
};
use application::pki::{self, Secondary};
use datamodel::{
    protocols::{DistributionRequest, SubscriptionMode},
    protocols::{Empty, messages::Distribute},
    wire::ProjectionFrame,
};
use projection::ProjectionCursor;
use protocol::{ExchangeId, Frame, Message};
use std::{collections::HashMap, future::pending, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    task::JoinSet,
    time::timeout,
};
use tokio_rustls::{
    TlsAcceptor, TlsConnector,
    rustls::{ServerConfig, pki_types::ServerName},
};

const ALPN: &[u8] = b"opendeploy-projection/1";
const OPEN: Duration = Duration::from_secs(10);
const HEARTBEAT: Duration = Duration::from_secs(15);
type Pin = [u8; 32];

// The dedicated listener carries one Cluster.Distribute exchange.
async fn send(socket: &mut (impl AsyncWrite + Unpin), message: Distribute) -> Result<()> {
    let bytes = Frame {
        id: ExchangeId(1),
        message: message.into(),
    }
    .encode();
    if bytes.len() > protocol::framing::SERVER_LIMIT {
        return Err("projection exceeds frame limit".into());
    }
    socket.write_u32(bytes.len() as u32).await?;
    socket.write_all(&bytes).await?;
    Ok(())
}

async fn read(socket: &mut (impl AsyncRead + Unpin), limit: usize) -> Result<Distribute> {
    let len = socket.read_u32().await? as usize;
    if len > limit {
        return Err("distribution frame exceeds limit".into());
    }
    let mut bytes = vec![0; len];
    socket.read_exact(&mut bytes).await?;
    let frame = Frame::decode(&bytes).map_err(|_| "invalid distribution frame")?;
    match (frame.id, frame.message) {
        (ExchangeId(1), Message::Distribute(message)) => Ok(message),
        _ => Err("unexpected exchange on distributor connection".into()),
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Supplier {
    id: u32,
    address: String,
    pin: Pin,
    head: Pin,
    cluster: Pin,
}

pub(crate) fn select(cfg: &Config, store: &mut Store) -> Result<Option<Supplier>> {
    if cfg.primary.is_some() || !store.may_resume() {
        return Ok(None);
    }
    let at = store.control()?;
    let state = &at.state;
    let routes = store.routes()?;
    let mut candidates = Vec::new();
    for endpoint in routes.member {
        let Some(id) = endpoint.principal_id else {
            continue;
        };
        if id == control::leader(state).id || !control::is_distributor(state, id) {
            continue;
        }
        let principal = control::principal(state, id).unwrap();
        candidates.push(Supplier {
            address: endpoint.address,
            id,
            pin: principal.keys.tls_key_fingerprint.unwrap(),
            head: at.control_head,
            cluster: at.cluster_id,
        });
    }
    let leader = state.verification.value.leader_projections;
    let count = candidates.len() + usize::from(leader);
    if count == 0 {
        return Err("no authorised projection endpoint available".into());
    }
    let index = store.next_supplier % count;
    store.next_supplier = store.next_supplier.wrapping_add(1);
    Ok(candidates.into_iter().nth(index))
}

pub(crate) struct Feed {
    frames: mpsc::Receiver<ProjectionFrame>,
    reader: JoinSet<Result<()>>,
}

impl Feed {
    pub(crate) fn open(supplier: Supplier, key: &Secondary, minimum_block: u64) -> Result<Self> {
        let mut config = enrollment::participant_tls(vec![supplier.pin], key)?;
        Arc::get_mut(&mut config).unwrap().alpn_protocols = vec![ALPN.to_vec()];
        let (tx, frames) = mpsc::channel(4);
        let mut reader = JoinSet::new();
        reader.spawn(receive(supplier, config, minimum_block, tx));
        Ok(Self { frames, reader })
    }

    pub(crate) async fn next(feed: &mut Option<Self>) -> Result<ProjectionFrame> {
        let Some(feed) = feed else {
            return pending().await;
        };
        if let Some(frame) = feed.frames.recv().await {
            return Ok(frame);
        }
        feed.reader.join_next().await.unwrap()??;
        Err("distributor disconnected".into())
    }
}

async fn receive(
    supplier: Supplier,
    config: Arc<tokio_rustls::rustls::ClientConfig>,
    minimum_block: u64,
    tx: mpsc::Sender<ProjectionFrame>,
) -> Result<()> {
    let mut socket = timeout(OPEN, async {
        let name = ServerName::try_from(pki::member_name(&supplier.cluster))?;
        let tcp = TcpStream::connect(&supplier.address).await?;
        let mut socket = TlsConnector::from(config).connect(name, tcp).await?;
        if socket.get_ref().1.alpn_protocol() != Some(ALPN) {
            return Err("incorrect projection protocol".into());
        }
        let request = DistributionRequest {
            cluster_protocol_version: PROTOCOL,
            control_head: supplier.head,
            minimum_block,
        };
        send(&mut socket, Distribute::Request(request)).await?;
        Result::Ok(socket)
    })
    .await??;
    let mut snapshot = true;
    loop {
        let message = timeout(
            if snapshot { OPEN } else { HEARTBEAT * 3 },
            read(&mut socket, protocol::framing::SERVER_LIMIT),
        )
        .await??;
        let frame = match message {
            Distribute::Snapshot(frame) if snapshot => frame,
            Distribute::Update(frame) if !snapshot => frame,
            Distribute::Alive(_) if !snapshot => continue,
            Distribute::Closed(_) => return Err("projection stream closed".into()),
            _ => return Err("unexpected distribution message".into()),
        };
        if frame.control.is_some() || frame.snapshot != snapshot || frame.block_seq < minimum_block
        {
            return Err("unexpected distributor frame".into());
        }
        if snapshot {
            log::info!(target:"opendeploy", "Receiving projections from distributor {}", supplier.id);
            snapshot = false;
        }
        if tx.send(frame).await.is_err() {
            return Ok(());
        }
    }
}

struct Client {
    pin: Pin,
    minimum: u64,
    frames: mpsc::Sender<ProjectionFrame>,
    cursor: ProjectionCursor,
    live: bool,
}

async fn serve(
    socket: TcpStream,
    tls: Arc<ServerConfig>,
    cluster: Pin,
    head: Pin,
    ready: mpsc::Sender<Client>,
) -> Result<()> {
    let (mut stream, mut rx) = timeout(OPEN, async {
        let mut stream = TlsAcceptor::from(tls).accept(socket).await?;
        let conn = &stream.get_ref().1;
        if conn.alpn_protocol() != Some(ALPN)
            || conn.server_name().and_then(pki::member_cluster) != Some(cluster)
        {
            return Err("wrong projection listener".into());
        }
        let leaf = conn
            .peer_certificates()
            .and_then(|c| c.first())
            .ok_or("missing member certificate")?;
        let pin = *pki::NodeKey::from_handshake(leaf)
            .ok_or("invalid member certificate")?
            .fingerprint();
        let Distribute::Request(request) = read(&mut stream, 256).await? else {
            return Err("expected projection request".into());
        };
        if request.cluster_protocol_version != PROTOCOL || request.control_head != head {
            return Err("different distribution version or control head".into());
        }
        let (frames, rx) = mpsc::channel(4);
        ready
            .send(Client {
                pin,
                minimum: request.minimum_block,
                frames,
                cursor: ProjectionCursor::default(),
                live: false,
            })
            .await
            .map_err(|_| "distribution ended")?;
        Result::Ok((stream, rx))
    })
    .await??;
    let Some(snapshot) = timeout(OPEN, rx.recv()).await? else {
        return Ok(());
    };
    timeout(HEARTBEAT, send(&mut stream, Distribute::Snapshot(snapshot))).await??;
    loop {
        let message = tokio::select! {
            frame = rx.recv() => match frame {
                Some(frame) => Distribute::Update(frame),
                None => return Ok(()),
            },
            _ = stream.read_u8() => return Ok(()),
            _ = tokio::time::sleep(HEARTBEAT) => Distribute::Alive(Empty{}),
        };
        timeout(HEARTBEAT, send(&mut stream, message)).await??;
    }
}

pub(crate) struct Server {
    listener: TcpListener,
    tls: Arc<ServerConfig>,
    cluster: Pin,
    head: Pin,
    members: HashMap<Pin, u64>,
    clients: Vec<Client>,
    ready: mpsc::Sender<Client>,
    incoming: mpsc::Receiver<Client>,
    tasks: JoinSet<()>,
}

fn members(sub: &Subscription, replica: Option<&Replica>) -> Result<HashMap<Pin, u64>> {
    if let Some(replica) = replica {
        return Ok(replica
            .distribution()
            .0
            .members()?
            .into_iter()
            .filter_map(|(pin, status)| match status {
                engine::hosting::Membership::Active(id) if !engine::hosting::standalone(id) => {
                    Some((pin, id))
                }
                _ => None,
            })
            .collect());
    }
    Ok(sub.replay.as_ref().unwrap().member_pins().collect())
}

fn config(key: &Secondary, members: &HashMap<Pin, u64>) -> Result<Arc<ServerConfig>> {
    runtime::participant_tls::participant_server(key, crate::now(), members.keys().copied(), ALPN)
        .ok_or_else(|| "invalid distributor identity".into())
}

impl Server {
    pub(crate) async fn start(
        cfg: &Config,
        key: &Secondary,
        store: &Store,
        sub: &Subscription,
        replica: Option<&Replica>,
    ) -> Result<Option<Self>> {
        let at = store.control()?;
        if !store.responsibilities().unwrap().distributor || cfg.primary.is_some() {
            return Ok(None);
        }
        let file = cfg.data.join("distributor-listen");
        if !file.try_exists()? {
            return Ok(None);
        }
        let address: SocketAddr = std::fs::read_to_string(file)?.trim().parse()?;
        if !matches!(
            sub.mode,
            SubscriptionMode::Entities | SubscriptionMode::Full
        ) {
            return Err("distributor requires verified entity history".into());
        }
        let members = members(sub, replica)?;
        let tls = config(key, &members)?;
        let (ready, incoming) = mpsc::channel(64);
        let listener = TcpListener::bind(address).await?;
        log::info!(target:"opendeploy", "Serving verified worker projections on {}", listener.local_addr()?);
        Ok(Some(Self {
            listener,
            tls,
            head: at.control_head,
            cluster: at.cluster_id,
            members,
            clients: vec![],
            ready,
            incoming,
            tasks: JoinSet::new(),
        }))
    }

    pub(crate) async fn accept(server: &mut Option<Self>) -> Result<()> {
        let Some(server) = server else {
            return pending().await;
        };
        loop {
            tokio::select! {
                Some(client) = server.incoming.recv() => {
                    server.clients.push(client);
                    return Ok(());
                }
                Some(_) = server.tasks.join_next() => {
                    server.clients.retain(|c| !c.frames.is_closed());
                }
                accepted = server.listener.accept(), if server.tasks.len() < server.members.len() + 64 => {
                    let (socket,_) = accepted?;
                    let task = serve(socket,server.tls.clone(),server.cluster,server.head,server.ready.clone());
                    server.tasks.spawn(async move {
                        if let Err(error) = task.await {
                            log::debug!("Projection subscriber disconnected: {error}");
                        }
                    });
                }
            }
        }
    }

    pub(crate) fn publish(
        &mut self,
        key: &Secondary,
        sub: &Subscription,
        replica: Option<&Replica>,
        changes: Option<&crate::subscription::Changes>,
    ) -> Result<()> {
        if changes.is_some_and(|c| c.members) {
            let pins = members(sub, replica)?;
            if pins != self.members {
                self.tls = config(key, &pins)?;
                self.members = pins;
            }
        }
        self.clients.retain_mut(|client| {
            let Some(&id) = self.members.get(&client.pin) else {
                return false;
            };
            if client.minimum > sub.block_seq || changes.is_none() && client.live {
                return true;
            }
            let snapshot = !client.live;
            let frame = match replica {
                Some(replica) => {
                    client
                        .cursor
                        .from_forest(replica.distribution().1, id, sub.block_seq, snapshot)
                }
                None => sub
                    .replay
                    .as_ref()
                    .unwrap()
                    .projection(id, &mut client.cursor, snapshot),
            };
            client.live = true;
            match frame {
                Ok(frame) => client.frames.try_send(frame).is_ok(),
                Err(e) => {
                    log::warn!("Cannot project worker {id}: {e}");
                    false
                }
            }
        });
        Ok(())
    }
}

pub(crate) async fn next(
    leader: &mut client::Exchange<client::msg::ClusterSubscribe>,
    feed: &mut Option<Feed>,
) -> Result<client::msg::ClusterSubscribe> {
    use client::msg::ClusterSubscribe::*;
    tokio::select! {
        biased;
        result = leader.next() => match result? {
            message @ (Connectivity(_) | Resets(_) | Evicted(_) | Closed(_)) => Ok(message),
            message if feed.is_none() => Ok(message),
            _ => Err("unexpected leader data during a delegated subscription".into()),
        },
        frame = Feed::next(feed) => {
            let frame = frame?;
            Ok(if frame.snapshot { Snapshot(frame) } else { Update(frame) })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{
        config as worker_config, decided, founded, founding, member_key, root, sequence,
    };
    use datamodel::{
        control::{ParticipantKeys, SignatureRole, WriteTrust},
        wire::{ClusterConnectivity, MemberEndpoint},
    };

    #[test]
    fn routing_is_only_a_hint_and_cannot_restore_a_removed_supplier() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cfg = worker_config(&dir);
        let keys = root();
        let mut founding = founding(1, WriteTrust::VerifiedWrites, keys.bundle());
        founding.verification.leader_projections = false;
        let (first, genesis) = founded(&founding);
        let signer = keys.signer(&genesis.state).unwrap();
        let signers = &[(&signer, SignatureRole::Root)];
        let mut id = 0;
        let (appoint, at) = decided(&genesis, signers, |d| {
            id = d.create_participant(ParticipantKeys::member(member_key(3), [6; 32]));
            d.create_distributor(id);
        });
        let mut store = Store::open(&cfg, 2)?;
        store.trust.genesis = Some(genesis.cluster_id);
        store.save_control(Some(&sequence(1, &[first, appoint])), true)?;
        let route = |principal_id| MemberEndpoint {
            principal_id,
            address: "untrusted:9444".into(),
        };
        store.remember_routes(&ClusterConnectivity {
            public: vec![],
            member: vec![
                route(None),
                route(Some(999)),
                route(Some(control::leader(&at.state).id)),
                route(Some(id)),
            ],
        })?;
        let approved = select(&cfg, &mut store)?.unwrap();
        assert_eq!(
            (approved.id, approved.pin, approved.head),
            (id, [6; 32], at.control_head)
        );
        let (remove, _) = decided(&at, signers, |d| d.delete_distributor(id));
        store.save_control(Some(&sequence(3, &[remove])), false)?;
        assert!(select(&cfg, &mut store).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn distributor_rejects_unknown_workers_wrong_pins_and_other_heads() -> Result<()> {
        let worker = Secondary::generate().unwrap();
        let supplier = Secondary::generate().unwrap();
        let other = Secondary::generate().unwrap();
        let tls = config(&supplier, &HashMap::from([(worker.fingerprint, 2)]))?;
        for (key, pin, head) in [
            (&other, supplier.fingerprint, [1; 32]),
            (&worker, other.fingerprint, [1; 32]),
            (&worker, supplier.fingerprint, [2; 32]),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await?;
            let address = listener.local_addr()?.to_string();
            let (tx, mut rx) = mpsc::channel(1);
            let mut feed = Some(Feed::open(
                Supplier {
                    id: 3,
                    address,
                    pin,
                    head,
                    cluster: [8; 32],
                },
                key,
                12,
            )?);
            let (socket, _) = listener.accept().await?;
            assert!(
                serve(socket, tls.clone(), [8; 32], [1; 32], tx)
                    .await
                    .is_err()
            );
            assert!(rx.recv().await.is_none());
            assert!(Feed::next(&mut feed).await.is_err());
        }
        Ok(())
    }
}

//! Select an endpoint, authenticate the transport and establish the leader's
//! authority before servicing any requests on the connection.
use crate::{Config, PROTOCOL, Result, enrollment, recovery::Recovery, store::Store};
use application::pki::Secondary;
use client::{cluster::ReverseRequest, http2, payload as p};
use std::{
    io,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::timeout;

type Driver = Pin<
    Box<
        dyn Future<Output = std::result::Result<(), client::stream::TransportError<io::Error>>>
            + Send,
    >,
>;

pub(crate) struct Connection {
    pub member: http2::Member,
    pub driver: Driver,
    pub publication: Option<p::PublicationPosition>,
}

trait History {
    fn current(&self) -> Option<&control::Verified>;
    fn accept(&mut self, page: &p::ClusterBootstrap) -> Result<()>;
}

impl History for Store {
    fn current(&self) -> Option<&control::Verified> {
        self.control().ok()
    }
    fn accept(&mut self, page: &p::ClusterBootstrap) -> Result<()> {
        self.save_control(Some(&page.control), true)
    }
}

// A one-shot publisher starts from the operator's verified control file.
impl History for control::Verified {
    fn current(&self) -> Option<&control::Verified> {
        Some(self)
    }
    fn accept(&mut self, page: &p::ClusterBootstrap) -> Result<()> {
        *self = control::sequence::receive(
            Some(&self.cluster_id),
            None,
            &page.control,
            Some(self.clone()),
            |_| Err("expected a control extension".into()),
            auth::vault::verify_control_key,
            |_| (),
        )?;
        Ok(())
    }
}

fn candidates(at: &control::Verified) -> Vec<[u8; 32]> {
    std::iter::once(control::leader(&at.state))
        .chain(control::standbys(&at.state))
        .filter_map(|p| p.keys.tls_key_fingerprint)
        .collect()
}

fn accept_page(
    history: &mut impl History,
    peer: [u8; 32],
    query: &p::ControlQuery,
    page: &p::ClusterBootstrap,
) -> Result<()> {
    control::sequence::check_page(query, page)?;
    history.accept(page)?;
    let at = history.current().ok_or("missing verified control")?;
    if !page.more && control::leader(&at.state).keys.tls_key_fingerprint != Some(peer) {
        return Err("authenticated peer is not the verified leader".into());
    }
    Ok(())
}

async fn greet(member: &http2::Member, history: &mut impl History) -> Result<p::ClusterBootstrap> {
    loop {
        let query = p::ControlQuery {
            checkpoint: None,
            after: history.current().map(control::sequence::position),
        };
        let page = member
            .client
            .connect(p::MemberHello {
                cluster_protocol_version: PROTOCOL,
                control: query.clone(),
            })
            .await?;
        accept_page(history, member.peer, &query, &page)?;
        if !page.more {
            return Ok(page);
        }
    }
}

async fn dial<R: FnMut(ReverseRequest) + Clone + Send + 'static>(
    addresses: Vec<String>,
    key: &Secondary,
    local: Option<[u8; 32]>,
    history: &mut impl History,
    reverse: R,
) -> Result<(Connection, datamodel::wire::ClusterConnectivity)> {
    let mut last: crate::Result<_> = Err("no reachable member endpoint".into());
    for address in addresses {
        // The co-located worker shares the installed listener key. Its
        // stored control position can predate an offline key replacement.
        let (cluster, pins, leader) = if let Some(cluster) = local {
            (cluster, vec![key.fingerprint], Some(key.fingerprint))
        } else {
            let at = history.current().ok_or("no verified control history")?;
            (
                at.cluster_id,
                candidates(at),
                control::leader(&at.state).keys.tls_key_fingerprint,
            )
        };
        let name = application::pki::member_name(&cluster);
        let tls = enrollment::participant_tls(pins, key)?;
        let ready = Arc::new(AtomicBool::new(false));
        let allowed = ready.clone();
        let mut handle = reverse.clone();
        let (member, pump) = match http2::connect(address, &name, tls, move |request| {
            if allowed.load(Ordering::Acquire) {
                handle(request)
            }
        })
        .await
        {
            Ok(pair) => pair,
            Err(e) if http2::is_evicted(&e) => {
                if leader.is_some() && http2::evicted_by(&e) == leader {
                    return Err(e.into());
                }
                last = Err("eviction from a non-leader".into());
                continue;
            }
            Err(e) => {
                last = Err(e.into());
                continue;
            }
        };
        let mut driver: Driver = Box::pin(pump);
        let result = tokio::select! {
            result=timeout(Duration::from_secs(15),greet(&member,history))=>result.unwrap_or_else(|e|Err(e.into())),
            _=&mut driver=>Err("member disconnected during greeting".into()),
        };
        match result {
            Ok(page) => {
                ready.store(true, Ordering::Release);
                return Ok((
                    Connection {
                        member,
                        driver,
                        publication: page.publication,
                    },
                    page.connectivity,
                ));
            }
            Err(e) => last = Err(e),
        }
    }
    last
}

pub(crate) async fn connect<R: FnMut(ReverseRequest) + Clone + Send + 'static>(
    cfg: &Config,
    key: &Secondary,
    store: &mut Store,
    recovery: &mut Recovery,
    reverse: R,
) -> Result<Connection> {
    store.begin_connection(None);
    recovery.before_connect(cfg, store).await?;
    let local = cfg.primary.as_ref().map(|p| p.tenant);
    let mut refreshed = false;
    loop {
        match dial(
            store.member_addresses(cfg)?,
            key,
            local,
            store,
            reverse.clone(),
        )
        .await
        {
            Ok((connection, routes)) => {
                let keys = control::leader(&store.control()?.state).keys.clone();
                store.begin_connection(Some(keys));
                store.remember_routes(&routes)?;
                recovery.connected();
                return Ok(connection);
            }
            Err(err) => {
                if refreshed
                    || err
                        .downcast_ref::<io::Error>()
                        .is_some_and(http2::is_evicted)
                {
                    return Err(err);
                }
                if !recovery.refresh(cfg, store).await {
                    return Err(err);
                }
                refreshed = true;
            }
        }
    }
}

/// A publication uses the same authenticated greeting as a subscription.
pub async fn advertise(
    keys: &auth::node::MachineKeys,
    mut position: control::Verified,
    address: String,
    public: Vec<String>,
    member: Vec<String>,
) -> Result<u32> {
    use datamodel::{
        entities::core::{ParticipantConnectivity, PublicEndpoint},
        operations::Mutation,
    };
    let (connection, _) = dial(
        vec![address],
        &enrollment::tls_key(keys),
        None,
        &mut position,
        |_| {},
    )
    .await?;
    let principal = control::principal_by_key(&position.state, &keys.principal_key())
        .ok_or("unknown principal")?;
    let (id, prior) = connection.publication.map_or((0, 0), |p| (p.id, p.version));
    let version = prior
        .checked_add(1)
        .ok_or("publication version exhausted")?;
    let entity = ParticipantConnectivity {
        id,
        principal_id: principal.id,
        public: public
            .into_iter()
            .map(|address| PublicEndpoint { address })
            .collect(),
        member,
    }
    .into();
    let change = if id == 0 {
        Mutation::Create(entity)
    } else {
        Mutation::Update { entity, version }
    };
    let mut op = crate::session::write(
        u64::from(principal.id),
        datamodel::operation_id::cluster::PUBLISH_CONNECTIVITY,
        change,
    );
    op.header.author_kind = datamodel::block::AuthorKind::ControlPrincipal;
    auth::authority::NodeSigner::new(position.cluster_id, keys)
        .sign(&mut op, None)
        .ok_or("signing route publication")?;
    tokio::select! {
        result=connection.member.client.publish_connectivity(op)=>{result?; Ok(version)},
        _=connection.driver=>Err("member disconnected during route publication".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{decided, founded, founding, member_key, root, sequence};
    use datamodel::control::{BlockReference, ParticipantKeys, SignatureRole, WriteTrust};

    #[test]
    fn a_known_standby_needs_a_verified_promotion() {
        let root = root();
        let mut founding = founding(1, WriteTrust::VerifiedWrites, root.bundle());
        founding.standbys = vec![ParticipantKeys::member(member_key(2), [5; 32])];
        let (_, mut at) = founded(&founding);
        assert_eq!(candidates(&at), vec![[4; 32], [5; 32]]);
        let signer = root.signer(&at.state).unwrap();
        let id = control::standbys(&at.state).next().unwrap().id;
        let (write, next) = decided(&at, &[(&signer, SignatureRole::Root)], |d| {
            d.promote(
                id,
                BlockReference {
                    block_seq: 1,
                    core_head_hash: [8; 32],
                    reported_head_hash: [9; 32],
                    write_seq: 1,
                },
            )
        });
        let mut query = p::ControlQuery {
            after: Some(control::sequence::position(&at)),
            checkpoint: None,
        };
        let mut page = p::ClusterBootstrap {
            control: sequence(2, &[]),
            more: false,
            publication: None,
            connectivity: Default::default(),
        };
        assert!(accept_page(&mut at, [5; 32], &query, &page).is_err());
        page.more = true;
        assert!(accept_page(&mut at, [4; 32], &query, &page).is_err());
        page.more = false;
        page.control = sequence(2, &[write]);
        let mut standby = at.clone();
        accept_page(&mut standby, [5; 32], &query, &page).unwrap();
        // A former leader can supply valid evidence of its own replacement.
        assert!(accept_page(&mut at, [4; 32], &query, &page).is_err());
        assert_eq!(at, next);
        query.after = Some(control::sequence::position(&at));
        assert!(accept_page(&mut at, [5; 32], &query, &page).is_err());
        page.control = sequence(3, &[]);
        accept_page(&mut at, [5; 32], &query, &page).unwrap();
    }
}

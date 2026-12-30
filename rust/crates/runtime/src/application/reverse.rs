//! Only member discovery needs a shared lock. Each application owns both
//! halves of its local exchanges. Replies travel through the normal inbox.
use super::*;
use crate::{NodeQuery, NodeReply, ServerRequest, observability::Plan, secrets::Purpose};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

const QUERY_IDLE: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct Directory {
    members: HashMap<(TenantId, u64), ConnectionId>,
    next: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    client: ConnectionId,
    request: RequestId,
    node: u64,
    member: ConnectionId,
    exchange: ExchangeId,
}

#[derive(Debug)]
pub(crate) enum Route {
    Start(Link, NodeQuery),
    Respond(ConnectionId, ExchangeId, NodeReply),
    Deliver(Link, NodeReply),
    Cancel(Link),
    Replaced(ConnectionId),
}

struct Pending {
    client: ConnectionId,
    deadline: Instant,
    plan: Plan,
    waiting: BTreeMap<u64, Link>,
    replies: BTreeMap<u64, NodeReply>,
}

#[derive(Default)]
pub(super) struct Reverse {
    pending: HashMap<RequestId, Pending>,
    deadlines: BTreeSet<(Instant, RequestId)>,
    serving: BTreeMap<(ConnectionId, ExchangeId), (Link, bool)>,
    /// What the engine asked of a member.
    asked: BTreeMap<(ConnectionId, ExchangeId), Purpose>,
}

fn complete(plan: Plan, mut replies: BTreeMap<u64, NodeReply>) -> Result<Step> {
    if let crate::observability::Completion::Acquisition(request) = plan.completion {
        let NodeQuery::Transfer(transfer) = plan.query else {
            unreachable!()
        };
        let Some((donor, NodeReply::Transfer(result))) = replies.pop_first() else {
            let call = crate::node::Call::not_transferred(plan.nodes[0], transfer.join_id);
            return Ok(Step::Call(call, None));
        };
        let reply = crate::secrets::TransferReply {
            donor,
            transfer: *transfer,
            request,
            result,
        };
        return Ok(Step::Call(crate::node::Call::transferred(reply), None));
    }
    if let NodeQuery::Contribute(call) = plan.query {
        let Some((node, NodeReply::Contribution(reply))) = replies.pop_first() else {
            return Err(Error::Unavailable);
        };
        if reply.source != call.source {
            return Err(Error::Denied);
        }
        return Ok(Step::Call(
            crate::Request::Reveal(Box::new(call.request), Some((node, reply))),
            None,
        ));
    }
    plan.finish(replies).map(Step::Reply)
}

impl Application {
    /// Reply to a primary-initiated exchange on the indicated member tunnel.
    pub fn respond(
        &self,
        connection: ConnectionId,
        id: ExchangeId,
        result: NodeReply,
    ) -> io::Result<()> {
        self.enqueue(Event::Route(Box::new(Route::Respond(
            connection, id, result,
        ))))
    }
}

impl ApplicationThread {
    fn route(&self, target: ConnectionId, message: Route) {
        // A closed inbox during shutdown abandons the linked exchange.
        let _ = self.router.inboxes[target.application].send(Event::Route(Box::new(message)));
    }

    pub(super) fn register_member(
        &mut self,
        connection: ConnectionId,
        node: u64,
    ) -> io::Result<()> {
        let (tenant, engine, source) = self.connections[&connection];
        self.exchanges.members.insert(connection, node);
        // The engine counts the tunnel against the rate of its node.
        let Some(charge) = self.admission.reserve(tenant, Class::Member, 0, source) else {
            self.failed.push(connection);
            return Ok(());
        };
        self.send(
            connection,
            tenant,
            engine,
            Incoming::MemberAuthenticated { node },
            Some(charge),
        )
    }

    // The greeting and a one-shot route publication must leave an existing
    // subscriber and all its reverse exchanges alone.
    pub(super) fn activate_member(&mut self, connection: ConnectionId) -> io::Result<()> {
        let (tenant, engine, source) = self.connections[&connection];
        let node = self.exchanges.members[&connection];
        // Serialize the engine's registration order with directory replacement,
        // including concurrent reconnects on different application threads.
        let old = {
            let mut directory = self.directory.lock().unwrap();
            self.send(
                connection,
                tenant,
                engine,
                Incoming::NodeConnected { node, source },
                None,
            )?;
            directory.members.insert((tenant, node), connection)
        };
        if let Some(old) = old {
            self.route(old, Route::Replaced(old));
        }
        Ok(())
    }

    // An ask that cannot start is dropped. The custodian of the leader
    // and its reconciler ask again after their deadline.
    pub(super) fn ask(&mut self, ask: crate::secrets::Ask) {
        let crate::secrets::Ask {
            member,
            node,
            purpose,
            query,
        } = ask;
        let id = {
            let mut routes = self.directory.lock().unwrap();
            routes.next += 2;
            ExchangeId(routes.next)
        };
        if self.exchanges.members.get(&member) == Some(&node)
            && self.server_request(ServerRequest::Open {
                connection: member,
                id,
                query,
            })
        {
            self.reverse.asked.insert((member, id), purpose);
        }
    }

    /// The end of a rewrap, whose exchange stayed open for the receipt of
    /// its write.
    pub(super) fn answer(&mut self, answer: crate::secrets::Answer) {
        let crate::secrets::Answer {
            member,
            exchange,
            result,
        } = answer;
        if self.reverse.asked.remove(&(member, exchange)).is_some() {
            self.server_request(ServerRequest::Answer {
                connection: member,
                id: exchange,
                result,
            });
        }
    }

    pub(super) fn observe(
        &mut self,
        client: ConnectionId,
        request: RequestId,
        plan: Plan,
    ) -> io::Result<()> {
        let tenant = self.connections[&client].0;
        let mut waiting = BTreeMap::new();
        let mut replies = BTreeMap::new();
        {
            let mut routes = self.directory.lock().unwrap();
            for &node in &plan.nodes {
                if let Some(&member) = routes.members.get(&(tenant, node)) {
                    routes.next += 2;
                    waiting.insert(
                        node,
                        Link {
                            client,
                            request,
                            node,
                            member,
                            exchange: ExchangeId(routes.next),
                        },
                    );
                } else {
                    replies.insert(node, NodeReply::Failed);
                }
            }
        }
        if waiting.is_empty() {
            return self.step(client, request, complete(plan, replies));
        }
        for &link in waiting.values() {
            let mut query = plan.query.clone();
            if let NodeQuery::QueryMetrics(q) = &mut query {
                use crate::observability::Scope;
                match &mut q.scope {
                    Scope::Nodes(node) => *node = Some(link.node),
                    Scope::Workload(scope) => scope.node_id = Some(link.node),
                }
            }
            self.route(link.member, Route::Start(link, query));
        }
        let deadline = Instant::now() + QUERY_IDLE;
        self.reverse.deadlines.insert((deadline, request));
        self.reverse.pending.insert(
            request,
            Pending {
                client,
                deadline,
                plan,
                waiting,
                replies,
            },
        );
        Ok(())
    }

    pub(super) fn cancel_routes(&mut self, id: RequestId) {
        if let Some(p) = self.reverse.pending.remove(&id) {
            self.reverse.deadlines.remove(&(p.deadline, id));
            for link in p.waiting.into_values() {
                self.route(link.member, Route::Cancel(link));
            }
        }
    }

    pub(super) fn detach(&mut self, connection: ConnectionId, tenant: TenantId) -> Incoming {
        let mut end = Incoming::Disconnect;
        if let Some(&node) = self.exchanges.members.get(&connection) {
            end = Incoming::NodeDisconnected { node };
            {
                let mut routes = self.directory.lock().unwrap();
                if routes.members.get(&(tenant, node)) == Some(&connection) {
                    routes.members.remove(&(tenant, node));
                }
            }
            let range = (connection, ExchangeId(0))..=(connection, ExchangeId(u64::MAX));
            self.reverse.asked.retain(|(c, _), _| *c != connection);
            let links: Vec<_> = self
                .reverse
                .serving
                .extract_if(range, |_, _| true)
                .map(|(_, v)| v.0)
                .collect();
            for link in links {
                self.route(link.client, Route::Deliver(link, NodeReply::Failed));
            }
        }
        let range = (connection, ExchangeId(0))..=(connection, ExchangeId(u64::MAX));
        let ids: Vec<_> = self
            .exchanges
            .active
            .range(range)
            .map(|(_, id)| *id)
            .collect();
        for id in ids {
            self.cancel_transfer(id);
            self.cancel_routes(id)
        }
        self.exchanges.disconnect(connection);
        end
    }

    pub(super) fn handle_route(&mut self, event: Route) -> io::Result<()> {
        match event {
            Route::Replaced(c) => {
                if let Some((tenant, engine, _)) = self.connections.remove(&c) {
                    let message = self.detach(c, tenant);
                    self.emit(Output::Close { connection: c })?;
                    self.send(c, tenant, engine, message, None)?;
                }
            }
            Route::Start(link, query) => {
                let key = (link.member, link.exchange);
                let stream = matches!(query, NodeQuery::PrepareOutput(_));
                if self.exchanges.members.get(&link.member) == Some(&link.node)
                    && self.server_request(ServerRequest::Open {
                        connection: link.member,
                        id: link.exchange,
                        query,
                    })
                {
                    self.reverse.serving.insert(key, (link, stream));
                } else {
                    self.route(link.client, Route::Deliver(link, NodeReply::Failed));
                }
            }
            Route::Respond(c, id, result) => {
                if let Some(&purpose) = self.reverse.asked.get(&(c, id)) {
                    let node = self.exchanges.members[&c];
                    let message = match (result, purpose) {
                        (NodeReply::Transfer(transfer), Purpose::Transfer(key)) => {
                            Incoming::Transferred {
                                node,
                                key,
                                transfer,
                            }
                        }
                        (NodeReply::Rewrap(write), Purpose::Copy(key)) => Incoming::Rewrapped {
                            node,
                            key,
                            exchange: id,
                            write: *write,
                        },
                        _ => Incoming::Declined { node, purpose },
                    };
                    if !matches!(message, Incoming::Rewrapped { .. }) {
                        self.reverse.asked.remove(&(c, id));
                    }
                    let (tenant, engine, _) = self.connections[&c];
                    return self.send(c, tenant, engine, message, None);
                }
                let Some(&(link, stream)) = self.reverse.serving.get(&(c, id)) else {
                    return Ok(());
                };
                if !stream || !matches!(result, NodeReply::Chunk(_)) {
                    self.reverse.serving.remove(&(c, id));
                }
                self.route(link.client, Route::Deliver(link, result));
            }
            Route::Cancel(link) => {
                if self
                    .reverse
                    .serving
                    .remove(&(link.member, link.exchange))
                    .is_some()
                {
                    self.server_request(ServerRequest::Cancel {
                        connection: link.member,
                        id: link.exchange,
                    });
                }
            }
            Route::Deliver(link, result) => {
                let id = link.request;
                let Some(p) = self.reverse.pending.get_mut(&id) else {
                    return Ok(());
                };
                if matches!(p.plan.query, NodeQuery::PrepareOutput(_))
                    && let NodeReply::Chunk(bytes) = result
                {
                    self.reverse.deadlines.remove(&(p.deadline, id));
                    p.deadline = Instant::now() + QUERY_IDLE;
                    self.reverse.deadlines.insert((p.deadline, id));
                    return self.reply(
                        link.client,
                        self.exchanges.pending[&id],
                        Ok(Reply::Chunk(bytes)),
                    );
                }
                p.waiting.remove(&link.node);
                p.replies.insert(link.node, result);
                if p.waiting.is_empty() {
                    self.complete_query(id)?;
                }
            }
        }
        Ok(())
    }

    fn complete_query(&mut self, id: RequestId) -> io::Result<()> {
        let mut p = self.reverse.pending.remove(&id).unwrap();
        self.reverse.deadlines.remove(&(p.deadline, id));
        for link in p.waiting.into_values() {
            self.route(link.member, Route::Cancel(link));
            p.replies.insert(link.node, NodeReply::Failed);
        }
        self.step(p.client, id, complete(p.plan, p.replies))
    }

    pub(super) fn next_event(&mut self) -> io::Result<Option<Event>> {
        use mpsc::RecvTimeoutError;
        loop {
            self.expire_transfers()?;
            self.expire_guests();
            if let Some(connection) = self.failed.pop() {
                return Ok(Some(Event::Disconnect(connection)));
            }
            let next = self.reverse.deadlines.first().copied();
            let transfer = self.transfers.deadline();
            let guest = self.guests.first().map(|g| g.0);
            let wakes = next.map(|p| p.0).into_iter().chain(transfer).chain(guest);
            let Some(deadline) = wakes.min() else {
                return Ok(self.inbox.recv().ok());
            };
            let now = Instant::now();
            if deadline > now {
                match self.inbox.recv_timeout(deadline - now) {
                    Ok(event) => return Ok(Some(event)),
                    Err(RecvTimeoutError::Disconnected) => return Ok(None),
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
            if let Some((time, id)) = next
                && time == deadline
            {
                self.complete_query(id)?;
            }
        }
    }
}

//! Registration identity is the connection and the opening engine request.
//! The application selects which registrations can coexist.
use crate::{ConnectionId, Message, Output, RequestId, engine_thread::Batch};
use datamodel::block::Block;
use engine::{Caller, Engine, EntityChanges, Identity, Result};
use projection::{Delta, Scope};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    sync::Arc,
};

type Registration = (ConnectionId, RequestId);

/// Authorization is identical across sessions of one principal and class.
/// Expiry and revocation are still checked per connection before publication.
#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
enum Viewer {
    User(u64),
    Agent(u64),
    Service(u64),
}

#[derive(Debug)]
struct Group {
    scope: Scope,
    registrations: HashSet<Registration>,
}

#[derive(Debug)]
enum Selection {
    Blocks(Option<u32>),
    State(Viewer),
}

#[derive(Debug, Default)]
pub(super) struct Subscriptions {
    blocks: HashSet<Registration>,
    series: HashMap<u32, HashSet<Registration>>,
    viewers: HashMap<Viewer, Group>,
    selected: BTreeMap<Registration, Selection>,
}

impl Subscriptions {
    pub(super) fn follow(
        &mut self,
        connection: ConnectionId,
        id: RequestId,
        session: Identity,
        scope: Scope,
    ) {
        let viewer = match session.caller {
            Caller::UserSession(_) => Viewer::User(session.principal_id),
            Caller::AgentSession(_) => Viewer::Agent(session.principal_id),
            Caller::InstanceSession(_) => Viewer::Service(session.principal_id),
            _ => unreachable!(),
        };
        let key = (connection, id);
        self.selected.insert(key, Selection::State(viewer));
        self.viewers
            .entry(viewer)
            .or_insert_with(|| Group {
                scope,
                registrations: HashSet::new(),
            })
            .registrations
            .insert(key);
    }

    pub(super) fn subscribe(
        &mut self,
        connection: ConnectionId,
        id: RequestId,
        series: Option<u32>,
    ) {
        let key = (connection, id);
        self.selected.insert(key, Selection::Blocks(series));
        if let Some(series) = series {
            self.series.entry(series).or_default().insert(key);
        } else {
            self.blocks.insert(key);
        }
    }

    pub(super) fn stop(&mut self, connection: ConnectionId, id: RequestId, replies: &mut Batch) {
        if self.remove((connection, id)) {
            replies.push((connection, Message::End { id }));
        }
    }

    pub(super) fn remove_all(
        &mut self,
        connection: ConnectionId,
        mut ended: impl FnMut(RequestId),
    ) {
        let range = (connection, RequestId(0))..=(connection, RequestId(u64::MAX));
        while let Some((&key, _)) = self.selected.range(range.clone()).next() {
            self.remove(key);
            ended(key.1);
        }
    }

    fn remove(&mut self, key: Registration) -> bool {
        match self.selected.remove(&key) {
            None => return false,
            Some(Selection::Blocks(None)) => {
                self.blocks.remove(&key);
            }
            Some(Selection::Blocks(Some(s))) => {
                let set = self.series.get_mut(&s).unwrap();
                set.remove(&key);
                if set.is_empty() {
                    self.series.remove(&s);
                }
            }
            Some(Selection::State(v)) => {
                let group = self.viewers.get_mut(&v).unwrap();
                group.registrations.remove(&key);
                if group.registrations.is_empty() {
                    self.viewers.remove(&v);
                }
            }
        }
        true
    }

    pub(super) fn publish(
        &self,
        block: &Block,
        changes: &EntityChanges,
        outbox: &mut VecDeque<Output>,
    ) {
        let affected = changes.keys().filter_map(|s| self.series.get(s)).flatten();
        for &(connection, id) in self.blocks.iter().chain(affected) {
            outbox.push_back(Output::Send {
                connection,
                message: Message::Committed {
                    id,
                    seq: block.block_seq.0,
                },
            });
        }
    }
}
impl crate::engine_thread::Tenant {
    pub(super) fn publish_state(
        &mut self,
        e: &Engine,
        now: i64,
        delta: &Delta,
        secrets: Option<datamodel::wire::SecretsStatus>,
        root_changed: bool,
        outbox: &mut VecDeque<Output>,
    ) -> Result<()> {
        let forest = &self.forest;
        for group in self.subscriptions.viewers.values_mut() {
            let old = if delta.rescope {
                let connection = group.registrations.iter().next().unwrap().0;
                let new = forest.scope(e, self.connections[&connection].unwrap(), now)?;
                Some(std::mem::replace(&mut group.scope, new))
            } else {
                None
            };
            let update = forest.update(
                e.head().unwrap(),
                delta,
                old.as_ref().unwrap_or(&group.scope),
                &group.scope,
                self.log_size,
            );
            // A root rotation can be the only change in the block. No
            // root record is ever part of the viewer's state tree.
            let secrets = secrets.as_ref().filter(|_| {
                group.scope.cluster_view()
                    && (old.as_ref().is_some_and(|prior| !prior.cluster_view()) || root_changed)
            });
            let mut update = match update {
                Some(message) => message,
                None if secrets.is_some() => datamodel::wire::ViewerMessage {
                    heartbeat: false,
                    block_seq: e.head().unwrap().block_seq.0 as i64,
                    block: None,
                    node_access: None,
                    backup_status: None,
                    ingress_diagnostics: None,
                    secrets_status: None,
                },
                None => continue,
            };
            update.secrets_status = secrets.cloned();
            let state = Arc::new(update);
            for &(connection, id) in &group.registrations {
                outbox.push_back(Output::Send {
                    connection,
                    message: Message::Update {
                        id,
                        state: state.clone(),
                    },
                });
            }
        }
        Ok(())
    }
}

impl crate::engine_thread::Tenant {
    pub(super) fn publish_backup(
        &mut self,
        status: datamodel::wire::BackupStatus,
        outbox: &mut VecDeque<Output>,
    ) {
        if self.backup_status.as_ref() == Some(&status) {
            return;
        }
        let previous = self.backup_status.replace(status.clone());
        if !status.configured && !previous.is_some_and(|s| s.configured) {
            return;
        }
        let state = Arc::new(datamodel::wire::ViewerMessage {
            heartbeat: false,
            block_seq: self.nodes.seq as i64,
            block: None,
            node_access: None,
            backup_status: Some(status),
            ingress_diagnostics: None,
            secrets_status: None,
        });
        for group in self
            .subscriptions
            .viewers
            .values()
            .filter(|g| g.scope.cluster_view())
        {
            for &(connection, id) in &group.registrations {
                outbox.push_back(Output::Send {
                    connection,
                    message: Message::Update {
                        id,
                        state: state.clone(),
                    },
                });
            }
        }
    }
}

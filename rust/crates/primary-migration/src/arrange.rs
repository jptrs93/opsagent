//! The operation of each event of the new history. A write of the Go
//! primary before operation groups states no operation, and one event of it
//! can hold what the new history writes as several: the write of a user, the
//! pass of the scheduler that followed it, the use of a link. The first block
//! of a Go history is the import of an earlier store and holds every entity
//! of it in the order of that store.
use crate::schema::{self, core_entity::Value};
use datamodel::{
    block::{AuthorKind, EventHeader, Mutation, MutationKind, WriteEvent},
    operation_id::{client, cluster, system},
    operations::EntityType as T,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// One mutation of the new history under the header of its event.
#[derive(Debug, Clone)]
pub(crate) struct Item {
    pub(crate) header: EventHeader,
    /// The header by the mutation alone, with no regard to the operation
    /// the Go primary stated.
    pub(crate) plain: EventHeader,
    pub(crate) mutation: Mutation,
    /// The mutation starts an event.
    pub(crate) first: bool,
    /// The mutation belongs to the event of the mutation before it.
    pub(crate) joined: bool,
    /// The deployment version an instance was made for.
    pub(crate) pin: Option<(u64, u32)>,
}

/// What a version of an entity of the Go primary states that decides the
/// operation of the write after it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) status: i32,
    pub(crate) uses: u32,
    pub(crate) pin: Option<(u64, u32)>,
}

impl Seen {
    pub(crate) fn of(value: Option<&Value>) -> Self {
        match value {
            Some(Value::User(u)) => Self {
                status: u.status,
                ..Self::default()
            },
            Some(Value::NodeInvite(i)) => Self {
                uses: i.uses,
                ..Self::default()
            },
            Some(Value::UserInvite(i)) => Self {
                uses: i.uses,
                ..Self::default()
            },
            Some(Value::AgentSessionInvite(i)) => Self {
                uses: i.uses,
                ..Self::default()
            },
            Some(Value::Instance(i)) => Self {
                pin: i.deployment.as_ref().map(|d| (d.deployment_id, d.version)),
                ..Self::default()
            },
            _ => Self::default(),
        }
    }
}

/// The write of an event of the Go primary that stated no operation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Write<'a> {
    pub(crate) primary: u64,
    pub(crate) header: &'a EventHeader,
    /// The event also holds a certificate an ACME order returned.
    pub(crate) certificate: bool,
    /// The event holds a new value of a secret before this mutation.
    pub(crate) secret_value: bool,
}

const fn t(kind: T) -> u32 {
    kind as u32
}

impl Write<'_> {
    fn stated(&self, operation_id: u32) -> EventHeader {
        EventHeader {
            operation_id,
            ..self.header.clone()
        }
    }

    fn primary(&self, operation_id: u32) -> EventHeader {
        self.node(operation_id, self.primary)
    }

    fn node(&self, operation_id: u32, author: u64) -> EventHeader {
        EventHeader {
            author_kind: AuthorKind::Node,
            author,
            session: None,
            author_time: self.header.author_time,
            nonce: None,
            operation_id,
        }
    }

    fn root(&self, operation_id: u32) -> EventHeader {
        EventHeader {
            author_kind: AuthorKind::Root,
            author: 0,
            session: None,
            author_time: self.header.author_time,
            nonce: None,
            operation_id,
        }
    }

    pub(crate) fn user(&self, operation_id: u32, user: u64) -> EventHeader {
        let own = self.header.author_kind == AuthorKind::User && self.header.author == user;
        EventHeader {
            author_kind: AuthorKind::User,
            author: user,
            session: self.header.session.clone().filter(|_| own),
            author_time: self.header.author_time,
            nonce: None,
            operation_id,
        }
    }

    /// The header of the event that makes one mutation: the operation the
    /// Rust primary writes it under, and the author of that operation.
    pub(crate) fn header(
        &self,
        entity_type: u32,
        id: u64,
        kind: MutationKind,
        before: Option<&Seen>,
        now: &Seen,
    ) -> EventHeader {
        use MutationKind::{Create, Update};
        let by_node = self.header.author_kind == AuthorKind::Node;
        if entity_type == t(T::Instance) {
            return self.primary(system::SCHEDULE_INSTANCES);
        }
        // A user and its initial credentials belong to the same ceremony,
        // even where the source stated an ordinary write group.
        if entity_type == t(T::User) && kind == Create {
            return if self.header.author_kind == AuthorKind::UserInvite {
                self.stated(client::ACCEPT_INVITE)
            } else {
                self.root(system::BOOTSTRAP_ACCESS)
            };
        }
        if entity_type == t(T::UserKey) {
            let operation = if kind == Create {
                client::PASSKEY_REGISTER
            } else {
                client::DELETE_PASSKEY
            };
            return self.user(operation, id);
        }
        if entity_type == t(T::AssetContent) {
            return self.primary(if kind == Create {
                system::REGISTER_ASSET_CONTENT
            } else {
                system::ATTACH_ASSET_CONTENT
            });
        }
        if self.header.operation_id != 0 {
            return self.header.clone();
        }
        let used = before.is_some_and(|b| now.uses > b.uses);
        if entity_type == t(T::Node) {
            return match kind {
                Create if self.header.author_kind == AuthorKind::NodeInvite => {
                    self.stated(client::ENROLLMENT_REQUEST)
                }
                Create => self.primary(system::BOOTSTRAP_CLUSTER),
                _ if by_node => self.node(cluster::NODE_REPORT, id),
                _ => self.stated(client::ENTITY_WRITES),
            };
        }
        if entity_type == t(T::Secret) {
            return match kind {
                Create | Update if self.certificate => {
                    self.primary(cluster::ACME_ATTEMPT_CERTIFICATE)
                }
                Create if by_node => self.primary(system::BOOTSTRAP_CLUSTER),
                // The legacy renewal operation exists only in pre-30 histories.
                Update if by_node => self.primary(0x0003_000a),
                Create | Update => self.stated(client::SECRET_VALUE),
                _ => self.stated(client::ENTITY_WRITES),
            };
        }
        if entity_type == t(T::AcmeIssuanceAttempt) {
            return self.primary(if self.certificate && kind == Update {
                cluster::ACME_ATTEMPT_CERTIFICATE
            } else {
                system::RECONCILE_CERTIFICATES
            });
        }
        if entity_type == t(T::User) {
            return match before {
                Some(b) if b.status != now.status => self.stated(client::USER_APPROVAL),
                _ if self.header.author_kind == AuthorKind::User && self.header.author == id => {
                    self.stated(client::RENAME_ACCOUNT)
                }
                _ => self.stated(client::VIEWED_UPDATES),
            };
        }
        if entity_type == t(T::SystemConfig) && kind == Create {
            return self.root(system::PROVISION_SETTINGS);
        }
        if entity_type == t(T::ClusterGrant) && kind == Create && by_node {
            return self.root(system::BOOTSTRAP_ACCESS);
        }
        if [
            t(T::Space),
            t(T::ClusterGrantTemplate),
            t(T::SpaceGrantTemplate),
            t(T::NodeAccessPolicy),
            t(T::DomainAllocation),
        ]
        .contains(&entity_type)
            && kind == Create
            && by_node
        {
            return self.primary(system::BOOTSTRAP_CLUSTER);
        }
        if kind == Update {
            let consume = [
                (t(T::NodeInvite), system::CONSUME_NODE_INVITE),
                (t(T::UserInvite), system::CONSUME_USER_INVITE),
                (t(T::AgentSessionInvite), system::CONSUME_AGENT_INVITE),
            ];
            if let Some((_, operation)) = consume.iter().find(|(kind, _)| *kind == entity_type) {
                return if used {
                    self.primary(*operation)
                } else if by_node && entity_type == t(T::AgentSessionInvite) {
                    self.primary(system::END_SESSIONS)
                } else {
                    self.stated(client::VIEWED_UPDATES)
                };
            }
            if entity_type == t(T::UserRecovery) {
                return self.stated(client::VIEWED_UPDATES);
            }
        }
        if entity_type == t(T::NixStoreGeneration) {
            return self.stated(client::RESET_NIX_STORE);
        }
        if entity_type == t(T::InstanceSession) {
            return self.stated(cluster::INSTANCE_SESSION);
        }
        if self.secret_value
            && kind == Update
            && (entity_type == t(T::Deployment) || entity_type == t(T::Ingress))
        {
            return self.stated(client::SECRET_VALUE);
        }
        self.stated(client::ENTITY_WRITES)
    }
}

/// The header of an event of the reported stream that stated no operation,
/// by the first entity it holds.
pub(crate) fn reported(
    primary: u64,
    header: &EventHeader,
    entity_type: u32,
    kind: MutationKind,
    passkey: bool,
) -> EventHeader {
    if header.operation_id != 0 {
        return header.clone();
    }
    let by_node = header.author_kind == AuthorKind::Node;
    let created = kind == MutationKind::Create;
    let own = |operation_id| EventHeader {
        operation_id,
        ..header.clone()
    };
    let system = |operation_id| EventHeader {
        author_kind: AuthorKind::Node,
        author: primary,
        session: None,
        author_time: header.author_time,
        nonce: None,
        operation_id,
    };
    match entity_type {
        k if k == t(T::InstanceStatus) => own(cluster::INSTANCE_STATUSES),
        k if k == t(T::NodeReportedStatus) => own(cluster::NODE_STATUS),
        k if k == t(T::NodeObservedStatus) => system(system::OBSERVE_NODE),
        k if k == t(T::UserSession) && created && passkey => own(client::PASSKEY_LOGIN),
        k if k == t(T::UserSession) && created => own(client::PASSWORD_LOGIN),
        k if k == t(T::UserSession) => own(client::REVOKE_SESSION),
        k if k == t(T::AgentSession) && created => own(client::REQUEST_AGENT_SESSION),
        k if k == t(T::AgentSession) && by_node => own(client::COLLECT_AGENT_SESSION),
        k if k == t(T::AgentSession) => own(client::VIEWED_UPDATES),
        _ if created => system(system::RECONCILE_CHUNKS),
        _ => system(system::ARCHIVE_CHUNKS),
    }
}

fn joins(last: &WriteEvent, held: &HashSet<(u32, u64)>, item: &Item) -> bool {
    if item.first || last.header != item.header {
        return false;
    }
    if item.joined {
        return true;
    }
    let h = &item.mutation.header;
    let free = !held.contains(&(h.entity_type, h.entity_id));
    match item.header.operation_id {
        system::SCHEDULE_INSTANCES => true,
        client::ENTITY_WRITES
        | client::VIEWED_UPDATES
        | system::BOOTSTRAP_CLUSTER
        | system::BOOTSTRAP_ACCESS
        | system::ATTACH_ASSET_CONTENT
        | system::END_SESSIONS => free,
        client::SECRET_VALUE => free && h.entity_type != t(T::Secret),
        _ => false,
    }
}

/// The events of one write of the Go primary. The operation it stated
/// stands where the Rust primary makes the same mutations under it. A Go
/// operation made more than its Rust counterpart, and then each mutation
/// goes by what it is.
pub(crate) fn write(mut items: Vec<Item>) -> Vec<WriteEvent> {
    let stated = events(items.clone());
    let accepted =
        |e: &WriteEvent| engine::verifier::shape(&datamodel::wire::CoreEvent::from_full(e)).is_ok();
    if stated.iter().all(accepted) {
        return stated;
    }
    for item in &mut items {
        if item.header.operation_id == client::ACCEPT_INVITE && item.joined {
            continue;
        }
        item.header = item.plain.clone();
        item.joined = false;
    }
    events(items)
}

/// The events of a run of mutations: a mutation joins the event before it
/// when the operation of both takes more than one mutation.
pub(crate) fn events(items: Vec<Item>) -> Vec<WriteEvent> {
    let mut events: Vec<WriteEvent> = vec![];
    let mut held = HashSet::new();
    let mut creates_space = false;
    for item in items {
        let key = (
            item.mutation.header.entity_type,
            item.mutation.header.entity_id,
        );
        // The importer inserts the custody exchange after the write that
        // creates a space. Its first secret needs the established key.
        let needs_key = creates_space && key.0 == t(T::Secret);
        let new_space = key.0 == t(T::Space) && item.mutation.header.kind == MutationKind::Create;
        match events.last_mut() {
            Some(last) if !needs_key && joins(last, &held, &item) => {
                last.mutations.push(item.mutation)
            }
            _ => {
                creates_space = false;
                held.clear();
                events.push(WriteEvent {
                    header: item.header,
                    mutations: vec![item.mutation],
                    signature: None,
                });
            }
        }
        creates_space |= new_space;
        held.insert(key);
    }
    events
}

/// The order of the entities of the first block: an entity follows what it
/// names, and an instance follows the version of the deployment it was made
/// for.
pub(crate) fn import(items: Vec<Item>) -> Vec<Item> {
    const PHASES: [&[T]; 8] = [
        &[T::ControlWrite],
        &[T::NodeProfile],
        &[
            T::Node,
            T::Space,
            T::ClusterGrantTemplate,
            T::SpaceGrantTemplate,
            T::NodeAccessPolicy,
            T::DomainAllocation,
        ],
        &[T::User],
        &[T::UserKey],
        &[T::VaultDirectory, T::AssetDirectory, T::SpaceServiceAccount],
        &[
            T::AssetContent,
            T::Asset,
            T::AssetPlacement,
            T::PlainValue,
            T::PlainValuePlacement,
            T::Secret,
            T::SecretPlacement,
        ],
        &[T::SystemConfig],
    ];
    let mut phases: Vec<Vec<Item>> = (0..=PHASES.len() + 1).map(|_| vec![]).collect();
    for item in items {
        let kind = item.mutation.header.entity_type;
        let phase = PHASES
            .iter()
            .position(|p| p.iter().any(|k| *k as u32 == kind))
            .unwrap_or(
                if [t(T::Deployment), t(T::Instance), t(T::Ingress)].contains(&kind) {
                    PHASES.len()
                } else {
                    PHASES.len() + 1
                },
            );
        phases[phase].push(item);
    }
    let mut made: BTreeMap<(u64, u32), Vec<Item>> = BTreeMap::new();
    let mut pins: HashMap<u64, (u64, u32)> = HashMap::new();
    let mut deployments = vec![];
    for item in std::mem::take(&mut phases[PHASES.len()]) {
        let h = &item.mutation.header;
        if h.entity_type != t(T::Instance) {
            deployments.push(item);
            continue;
        }
        let pin = *pins
            .entry(h.entity_id)
            .or_insert(item.pin.unwrap_or_default());
        made.entry(pin).or_default().push(item);
    }
    let mut ordered = vec![];
    for item in deployments {
        let h = &item.mutation.header;
        let version = (h.entity_type == t(T::Deployment)).then_some((h.entity_id, h.version));
        ordered.push(item);
        if let Some(instances) = version.and_then(|v| made.remove(&v)) {
            ordered.extend(instances);
        }
    }
    ordered.extend(made.into_values().flatten());
    phases[PHASES.len()] = ordered;
    phases.into_iter().flatten().collect()
}

/// The first version of an instance the Go history first states as ended.
pub(crate) fn placed(mut instance: schema::Instance) -> schema::Instance {
    instance.state = schema::InstanceTarget::RunStandby as i32;
    instance.ending = schema::InstanceEnding::Unspecified as i32;
    instance.pending_resource = 0;
    instance
}

/// The first version of an ACME attempt the Go history first states past
/// its request.
pub(crate) fn requested(mut attempt: schema::AcmeIssuanceAttempt) -> schema::AcmeIssuanceAttempt {
    attempt.state = schema::AcmeIssuanceState::Requested as i32;
    attempt.challenge = None;
    attempt.certificate = None;
    attempt.failure = None;
    attempt.ready_reports.clear();
    attempt
}

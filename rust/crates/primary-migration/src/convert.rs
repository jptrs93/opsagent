//! The conversion of the history: every source block up to the cut becomes
//! at most one block of the new history, with the ids and the versions of
//! the entities it keeps.
use crate::{
    Result,
    arrange::{self, Item, Seen, Write},
    deployment::{Pins, Publication},
    history::{DEPLOYMENT, History, NODE, USER},
    schema::core_entity::Value,
    source::{self, Kind, Source},
};
use datamodel::{
    block::{
        AuthorKind, Block, EventHeader, EventHeaderSession, Mutation, MutationBody, MutationHeader,
        MutationKind, WriteEvent,
    },
    entities::core::{ControlRecord, LogicalAssetContent},
    operation_id::{client, cluster, system},
    operations::{Entity, EntityType},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

/// The public values the new chain is founded on.
#[derive(Debug, Clone)]
pub struct Founding {
    pub nonce: [u8; 32],
    pub root_commitment: [u8; 32],
    pub root_signing_public_key: [u8; 32],
    pub node_signing_public_keys: BTreeMap<u64, [u8; 32]>,
}

/// What a conversion read and wrote.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub tenant: [u8; 32],
    pub primary_node: u64,
    pub source_blocks: i64,
    pub blocks: u64,
    pub mutations: u64,
    /// Mutations of entities the new history leaves out.
    pub dropped: u64,
    /// Root key and keyslot records of the Go primary, which have no place
    /// in the new history.
    pub legacy_keys: u64,
    pub skipped_deletes: u64,
    /// Events that state no operation.
    pub unspecified: u64,
    /// Versions of the Go history that change nothing the new shapes hold,
    /// which the new history leaves out.
    pub unchanged: u64,
    pub contents: u64,
    pub archived: u64,
    /// Policies that named all spaces but some, which now name spaces.
    pub expanded_policies: u64,
    /// Pins of a repeated version of an asset, kept as stated.
    pub repeated_asset_pins: u64,
    /// References of a deployment to an entity the new history leaves out.
    pub stripped_references: u64,
    pub ingresses: u64,
    /// Nodes whose profile reference the last block moved to the version
    /// of the profile at the cut.
    pub repinned_nodes: u64,
    pub user_keys: u64,
    /// Passkeys a user version stated more than once.
    pub repeated_credentials: u64,
    pub revoked_keys: u64,
    /// Sessions of users and agents, which sign no write.
    pub read_sessions: u64,
    /// The hostnames more than one deployment claims.
    pub shared: Vec<Shared>,
    /// Secrets of a space the settings alone name, which the new history
    /// states as system secrets.
    pub system_secrets: u64,
    pub copied_secrets: Vec<crate::settings::Copied>,
    /// The entity types whose next id in the new history is below the next
    /// id of the Go primary: the type, the next id here and the next id
    /// there. The ids between belonged to entities the history leaves out,
    /// and the Rust primary gives them out again.
    pub reused_ids: Vec<(u32, u64, u64)>,
    highest: BTreeMap<u32, u64>,
}

/// A hostname more than one deployment claims: the deployment that holds
/// it, and those whose routes for it the new history leaves out.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Shared {
    pub hostname: String,
    pub holder: u64,
    pub withheld: Vec<u64>,
}

/// The operation of each operation group of the Go primary. A write of
/// before groups states none.
const OPERATIONS: [u32; 19] = [
    0,
    client::ENTITY_WRITES,
    client::DEPLOYMENT_MOVE,
    client::PLAIN_VALUE_MOVE,
    client::ASSET_MOVE,
    cluster::INSTANCE_STATUSES,
    cluster::ACME_ATTEMPT_FAILURE,
    cluster::ACME_ATTEMPT_REPORT,
    cluster::ACME_ATTEMPT_CERTIFICATE,
    client::ENROLLMENT_REQUEST,
    client::SECRET_VALUE,
    client::SECRET_PLACEMENT,
    client::SECRET_MOVE,
    client::VIEWED_UPDATES,
    client::USER_APPROVAL,
    cluster::NODE_REPORT,
    cluster::NODE_STATUS,
    cluster::INSTANCE_SESSION,
    client::REQUEST_AGENT_SESSION,
];

// The tags of the source this module names.
const SPACE: u32 = 8;
const ASSET: u32 = 6;
const SECRET_KEYSLOT: u32 = 21;
const ROOT_KEY: u32 = 35;
const SECRET: u32 = 4;
const ACME_ATTEMPT: u32 = 27;
const SETTINGS: u32 = 15;
const AGENT_SESSION: u32 = 18;
const USER_SESSION: u32 = 19;

pub(crate) struct Converter<'a> {
    pub(crate) founding: &'a Founding,
    /// The keys of the new history. With none the secrets keep the seal of
    /// the Go primary, which no Rust primary opens.
    pub(crate) keys: Option<&'a crate::Keys>,
    /// The key of each space, and under 0 of no space.
    pub(crate) custody: HashMap<u64, datamodel::protocols::CustodyKeyContext>,
    /// The events that establish a minted key, which the block after its
    /// reservation holds.
    acquired: Vec<WriteEvent>,
    /// The events of the key of each space a block creates. The key is
    /// minted before the block is converted, because a secret of the space
    /// can stand in the same block.
    minted: HashMap<u64, (WriteEvent, Vec<WriteEvent>)>,
    /// The last seal of each secret in the source, and the seal that took
    /// its place.
    pub(crate) resealed: HashMap<u64, (Vec<u8>, datamodel::entities::core::SecretSealed)>,
    pub(crate) primary: u64,
    pub(crate) history: History,
    pub(crate) report: Report,
    genesis: ControlRecord,
    /// The first version of the primary node, which founds the history.
    leader: Option<crate::schema::Node>,
    /// The asset content of each storage key.
    pub(crate) contents: HashMap<String, LogicalAssetContent>,
    pub(crate) archives: HashSet<String>,
    /// The version of the settings the new history ends at, which every
    /// archived content and chunk names.
    pub(crate) final_settings: u32,
    pub(crate) setting_secrets: crate::settings::SettingSecrets,
    /// The version of each node profile at the block in hand.
    pub(crate) profiles: HashMap<u64, u32>,
    /// The last version of each node the history holds.
    pub(crate) nodes: BTreeMap<u64, (u32, datamodel::entities::core::LogicalNode)>,
    /// The time of the last block written.
    time: i64,
    /// The spaces the history keeps, in order.
    pub(crate) spaces: Vec<u64>,
    pub(crate) pins: HashMap<crate::history::Key, Pins>,
    /// The references stripped at the last check of a deployment, and the
    /// entity the last of them named.
    pub(crate) stripped: u64,
    pub(crate) last_stripped: crate::history::Key,
    /// The hostnames each deployment publishes, the deployment that holds
    /// each hostname, and what each deployment asks to publish.
    pub(crate) publications: HashMap<u64, BTreeMap<String, Publication>>,
    pub(crate) hosts: HashMap<String, u64>,
    pub(crate) wanted: BTreeMap<u64, BTreeMap<String, datamodel::entities::core::Ingress>>,
    /// The user key of each passkey by its credential id, and the passkeys
    /// each user holds.
    pub(crate) credentials: HashMap<Vec<u8>, datamodel::entities::core::UserKey>,
    pub(crate) active: HashMap<u64, Vec<Vec<u8>>>,
    /// What the last version of an entity stated that decides the operation
    /// of the next, the last payload of each entity no version of which is
    /// named, and how far the versions of an entity moved from the source.
    seen: HashMap<(u32, u64), Seen>,
    last: HashMap<(u32, u64), Vec<u8>>,
    shift: HashMap<(u32, u64), i32>,
    engine: engine::Engine,
    log: blocklog::Log,
    unwritten: Vec<blocklog::Record>,
}

impl std::fmt::Debug for Converter<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Converter")
            .field("report", &self.report)
            .finish_non_exhaustive()
    }
}

/// Converts the history of the Go primary at `source` into a new data
/// directory at `out`: the block log and the materialised state of the
/// tenant. `out` is made by the call. The source is read alone.
pub fn convert(
    source: &Path,
    out: &Path,
    founding: &Founding,
    keys: Option<&crate::Keys>,
) -> Result<Report> {
    let source = Source::open(source)?;
    let cut = source.last_block()?;
    let primary = source.primary_node()?;
    let genesis = crate::founding::genesis(founding, primary)?;
    let tenant = genesis.statement.digest();
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(out)?;
    }
    if let Some(keys) = keys {
        keys.attach(out)?;
    }
    let mut c = Converter {
        founding,
        keys,
        custody: HashMap::new(),
        acquired: vec![],
        minted: HashMap::new(),
        resealed: HashMap::new(),
        primary,
        history: History::default(),
        report: Report {
            tenant,
            primary_node: primary,
            source_blocks: cut,
            ..Report::default()
        },
        genesis,
        leader: None,
        contents: HashMap::new(),
        archives: source.archived_assets()?.into_iter().collect(),
        final_settings: 0,
        setting_secrets: Default::default(),
        profiles: HashMap::new(),
        nodes: BTreeMap::new(),
        time: 0,
        spaces: vec![],
        pins: HashMap::new(),
        stripped: 0,
        last_stripped: (0, 0),
        publications: HashMap::new(),
        hosts: HashMap::new(),
        wanted: BTreeMap::new(),
        credentials: HashMap::new(),
        active: HashMap::new(),
        seen: HashMap::new(),
        last: HashMap::new(),
        shift: HashMap::new(),
        engine: engine::Engine::create(
            crate::check::state(out, &tenant),
            matstate::PageSize::new(crate::check::PAGE).unwrap(),
        )?,
        log: blocklog::Log::open(out, crate::check::CHUNK)?,
        unwritten: vec![],
    };
    // Earlier imports put deployments before the values they pin, so the
    // blocks up to the cut are all noted before the first is converted.
    source.blocks(cut, |block| c.note(&block))?;
    c.history.settle();
    c.spaces.retain(|id| !c.history.dropped((SPACE, *id)));
    c.spaces.sort_unstable();
    c.sort_setting_secrets()?;
    source.blocks(cut, |block| c.block(block))?;
    let mut closing = c.close_settings(c.time)?;
    closing.extend(c.repin());
    if !closing.is_empty() {
        c.write(c.time, &closing, &[])?;
    }
    c.flush()?;
    c.engine.sync()?;
    c.report.shared = c.shared();
    for (tag, next) in source.next_ids()? {
        // The keys of the Go primary have no place in the new history.
        if tag == SECRET_KEYSLOT || tag == ROOT_KEY {
            continue;
        }
        let entity_type = if tag >= 15 { tag - 1 } else { tag };
        let here = c.report.highest.get(&entity_type).map_or(1, |id| id + 1);
        if here < next {
            c.report.reused_ids.push((entity_type, here, next));
        }
    }
    c.engine.close()?;
    Ok(c.report)
}

impl Converter<'_> {
    fn note(&mut self, block: &source::Block) -> Result<()> {
        for m in block.reported.iter().flat_map(|e| &e.mutations) {
            self.history.note(m);
        }
        for m in block.core.iter().flat_map(|e| &e.mutations) {
            self.history.note(m);
            self.setting_secrets.note(m);
            self.index(m);
            if m.entity_type == SETTINGS {
                self.final_settings = m.version;
            }
            if m.entity_type == SPACE && m.entity_id != 0 && m.version == 1 {
                self.spaces.push(m.entity_id);
            }
            if m.entity_type == NODE && m.entity_id == self.primary && m.version == 1 {
                let Some(crate::schema::core_entity::Value::Node(node)) = &m.value else {
                    return Err("the first version of the primary node states no node".into());
                };
                self.leader = Some(node.clone());
            }
        }
        Ok(())
    }

    fn block(&mut self, block: source::Block) -> Result<()> {
        let (mut core, mut reported) = (vec![], vec![]);
        let import = self.report.blocks == 0;
        let mut imported = vec![];
        if import && self.keys.is_some() {
            self.found(block.time)?;
            core.append(&mut self.acquired);
        } else if import {
            let leader = self
                .leader
                .take()
                .ok_or_else(|| format!("the history has no primary node {}", self.primary))?;
            let mut leader = self.node(self.primary, &leader)?;
            leader.status = datamodel::entities::core::NodeLifecycleStatus::MemberActive;
            self.nodes.insert(self.primary, (1, leader.clone()));
            core.push(WriteEvent {
                header: EventHeader {
                    author_kind: AuthorKind::RootKey,
                    author: 0,
                    session: None,
                    author_time: block.time,
                    operation_id: system::APPLY_CONTROL,
                },
                mutations: vec![
                    create(self.genesis.clone().into()),
                    create(datamodel::entities::core::Node::from(leader).into()),
                ],
                signature: None,
            });
        }
        let time = block.time;
        if self.keys.is_some() {
            for m in block.core.iter().flat_map(|e| &e.mutations) {
                let id = m.entity_id;
                if m.entity_type == SPACE
                    && m.kind == Kind::Create
                    && id != 0
                    && !self.history.dropped((SPACE, id))
                {
                    let minted = self.mint(id, time)?;
                    self.minted.insert(id, minted);
                }
            }
        }
        for event in block.core.into_iter().chain(block.reported) {
            let mut header = header(&event)?;
            // A move makes an entity from one it deletes. The history leaves
            // out the deleted one, so what stays is a write that makes an
            // entity.
            let moved = event.mutations.iter().any(|m| {
                m.kind == Kind::Clone && self.history.dropped((m.entity_type, m.source_id))
            });
            if moved {
                header.operation_id = 0;
            }
            let holds = |tag| event.mutations.iter().any(|m| m.entity_type == tag);
            let unstated = EventHeader {
                operation_id: 0,
                ..header.clone()
            };
            let mut write = Write {
                primary: self.primary,
                header: &header,
                certificate: header.operation_id == 0 && holds(SECRET) && holds(ACME_ATTEMPT),
                secret_value: false,
            };
            let mut plain = Write {
                header: &unstated,
                certificate: holds(SECRET) && holds(ACME_ATTEMPT),
                ..write
            };
            let (mut opened, mut own, mut attached) = (vec![], vec![], vec![]);
            let mut stated: Vec<Mutation> = vec![];
            let mut passkey = false;
            for m in event.mutations {
                let (t, id, version) = (m.entity_type, m.entity_id, m.version);
                if (t == NODE && id == self.primary && version == 1) || (t == SPACE && id == 0) {
                    continue;
                }
                if self.history.dropped((t, id)) {
                    self.report.dropped += 1;
                    continue;
                }
                if t == ROOT_KEY || t == SECRET_KEYSLOT {
                    self.report.legacy_keys += 1;
                    continue;
                }
                // Old compactions left tombstones without a prior asset create.
                if t == ASSET && m.kind == Kind::Delete && version == 1 {
                    self.report.skipped_deletes += 1;
                    continue;
                }
                // Format 8 reserved tag 14.
                let entity_type = if t >= 15 { t - 1 } else { t };
                let key = (entity_type, id);
                let now = Seen::of(m.value.as_ref());
                let mut kind = match m.kind {
                    Kind::Create => MutationKind::Create,
                    Kind::Update => MutationKind::Update,
                    Kind::Delete => MutationKind::Delete,
                    Kind::Clone if moved => MutationKind::Create,
                    Kind::Clone => MutationKind::Clone,
                };
                let source_id = if moved { 0 } else { m.source_id };
                let mut routes = vec![];
                if t == DEPLOYMENT {
                    let stored = match &m.value {
                        Some(Value::Deployment(d)) => Some(d),
                        _ => None,
                    };
                    routes = self.ingress(id, stored)?;
                }
                let passkeys = match &m.value {
                    Some(Value::User(u)) => {
                        u.authentication.clone().unwrap_or_default().credentials
                    }
                    _ => vec![],
                };
                if t == USER_SESSION || t == AGENT_SESSION {
                    self.report.read_sessions += 1;
                }
                if let Some(Value::UserSession(s)) = &m.value {
                    passkey = self.active.get(&s.user_id).is_some_and(|k| !k.is_empty());
                }
                // The new history makes an entity in its first state.
                let opening = match &m.value {
                    Some(Value::Instance(i))
                        if kind == MutationKind::Create
                            && i.state == crate::schema::InstanceTarget::Finalized as i32 =>
                    {
                        Some(Value::Instance(arrange::placed(i.clone())))
                    }
                    Some(Value::AcmeIssuanceAttempt(a))
                        if kind == MutationKind::Create
                            && a.state != crate::schema::AcmeIssuanceState::Requested as i32 =>
                    {
                        Some(Value::AcmeIssuanceAttempt(arrange::requested(a.clone())))
                    }
                    _ => None,
                };
                if let Some(opening) = opening {
                    let (entity, _) = self.entity(id, version, opening)?;
                    let item = Item {
                        header: write.header(entity_type, id, kind, None, &now),
                        plain: plain.header(entity_type, id, kind, None, &now),
                        mutation: mutation(entity_type, kind, id, 1, 0, Some(entity.encoded())),
                        first: false,
                        joined: false,
                        pin: now.pin,
                    };
                    if entity_type == EntityType::Instance as u32 {
                        own.push(item);
                    } else {
                        opened.push(item);
                    }
                    *self.shift.entry(key).or_default() += 1;
                    kind = MutationKind::Update;
                }
                let mut content = None;
                let payload = match m.value {
                    None => {
                        if t == NODE {
                            self.nodes.remove(&id);
                        }
                        None
                    }
                    Some(value) => {
                        if t == SETTINGS {
                            self.setting_secrets.author = Some(header.clone());
                        }
                        let (entity, added) = self
                            .entity(id, version, value)
                            .and_then(|converted| {
                                if t == DEPLOYMENT {
                                    self.strict(id, version)?;
                                }
                                Ok(converted)
                            })
                            .map_err(|e| format!("type {t} id {id} v{version}: {e}"))?;
                        content = added;
                        Some(entity.encoded())
                    }
                };
                // A version of the Go history can change nothing the new
                // shape holds. Nothing names a version of these entities.
                let unpinned = [
                    EntityType::User as u32,
                    EntityType::Node as u32,
                    EntityType::AuthzGrant as u32,
                    EntityType::AuthzGrantTemplate as u32,
                ]
                .contains(&entity_type);
                let unchanged = unpinned
                    && kind == MutationKind::Update
                    && payload.is_some()
                    && self.last.get(&key) == payload.as_ref();
                if unchanged {
                    *self.shift.entry(key).or_default() -= 1;
                    self.report.unchanged += 1;
                } else if unpinned && let Some(p) = &payload {
                    self.last.insert(key, p.clone());
                }
                let shift = self.shift.get(&key).copied().unwrap_or(0);
                let version = u32::try_from(i64::from(version) + i64::from(shift)).unwrap();
                if t == NODE
                    && let Some(node) = self.nodes.get_mut(&id)
                {
                    node.0 = version;
                }
                if EntityType::is_reported(entity_type) {
                    stated.push(mutation(entity_type, kind, id, version, source_id, payload));
                    continue;
                }
                if let Some(content) = content {
                    use datamodel::entities::core::{
                        AssetContent, AssetContentState, Unclaimed, UploadSessionKind,
                    };
                    let (session_kind, session_id) = match &header.session {
                        Some(EventHeaderSession::AgentSessionId(id)) => {
                            (UploadSessionKind::Agent, *id)
                        }
                        Some(EventHeaderSession::InstanceSessionId(id)) => {
                            (UploadSessionKind::Instance, *id)
                        }
                        Some(EventHeaderSession::UserSessionId(id)) => {
                            (UploadSessionKind::User, *id)
                        }
                        None => (UploadSessionKind::User, 0),
                    };
                    let mut registered = content.clone();
                    registered.state = AssetContentState::Unclaimed(Unclaimed {
                        session_kind,
                        session_id,
                        expires_at: time + 86_400_000,
                    });
                    let of = EntityType::AssetContent as u32;
                    for (kind, version, content, to) in [
                        (MutationKind::Create, 1, registered, &mut own),
                        (MutationKind::Update, 2, content, &mut attached),
                    ] {
                        let entity: Entity = AssetContent::from(content).into();
                        to.push(Item {
                            header: write.header(of, entity.id(), kind, None, &now),
                            plain: plain.header(of, entity.id(), kind, None, &now),
                            mutation: mutation(
                                of,
                                kind,
                                entity.id(),
                                version,
                                0,
                                Some(entity.encoded()),
                            ),
                            first: false,
                            joined: false,
                            pin: None,
                        });
                    }
                }
                let item_header = write.header(entity_type, id, kind, self.seen.get(&key), &now);
                let item_plain = plain.header(entity_type, id, kind, self.seen.get(&key), &now);
                if payload.is_some() {
                    self.seen.insert(key, now.clone());
                }
                if entity_type == EntityType::Secret as u32
                    && kind == MutationKind::Update
                    && item_plain.operation_id == client::SECRET_VALUE
                {
                    write.secret_value = true;
                    plain.secret_value = true;
                }
                let accepted = item_header.operation_id == client::ACCEPT_INVITE;
                if !unchanged {
                    own.push(Item {
                        joined: !own.is_empty()
                            && (header.operation_id != 0 && item_header == header
                                || item_header.operation_id == cluster::ACME_ATTEMPT_CERTIFICATE),
                        header: item_header.clone(),
                        plain: item_plain,
                        mutation: mutation(entity_type, kind, id, version, source_id, payload),
                        first: false,
                        pin: now.pin,
                    });
                }
                if t == USER {
                    for change in self.passkeys(id, &passkeys, time)? {
                        let of = EntityType::UserKey as u32;
                        own.push(Item {
                            header: if accepted && change.header.kind == MutationKind::Create {
                                item_header.clone()
                            } else {
                                write.header(of, id, change.header.kind, None, &now)
                            },
                            plain: plain.header(of, id, change.header.kind, None, &now),
                            mutation: change,
                            first: false,
                            joined: accepted,
                            pin: None,
                        });
                    }
                }
                // A route names its deployment, which the event before it holds.
                for (i, route) in routes.into_iter().enumerate() {
                    let routed = EventHeader {
                        operation_id: client::ENTITY_WRITES,
                        ..header.clone()
                    };
                    own.push(Item {
                        plain: routed.clone(),
                        header: routed,
                        mutation: route,
                        first: i == 0,
                        joined: false,
                        pin: None,
                    });
                }
            }
            let items = opened.into_iter().chain(own).chain(attached);
            if import {
                imported.extend(items);
            } else {
                core.extend(arrange::write(items.collect()));
            }
            if let Some(first) = stated.first() {
                reported.push(WriteEvent {
                    header: arrange::reported(
                        self.primary,
                        &header,
                        first.header.entity_type,
                        first.header.kind,
                        passkey,
                    ),
                    mutations: stated,
                    signature: None,
                });
            }
        }
        core.extend(arrange::events(arrange::import(imported)));
        if self.keys.is_some() {
            core = self.keyed(core);
        }
        if core.is_empty() && reported.is_empty() {
            return Ok(());
        }
        self.write(time, &core, &reported)
    }

    fn system(&self, operation_id: u32, at: i64, mutations: Vec<Mutation>) -> WriteEvent {
        WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::Node,
                author: self.primary,
                session: None,
                author_time: at,
                operation_id,
            },
            mutations,
            signature: None,
        }
    }

    /// The first block of a history with keys: the control record, the root
    /// key with the slots that open the master, the assignment of the leader
    /// and the reservation of the key of no space.
    fn found(&mut self, at: i64) -> Result<()> {
        let keys = self.keys.unwrap();
        let leader = self
            .leader
            .take()
            .ok_or_else(|| format!("the history has no primary node {}", self.primary))?;
        let mut leader = self.node(self.primary, &leader)?;
        leader.status = datamodel::entities::core::NodeLifecycleStatus::MemberActive;
        self.nodes.insert(self.primary, (1, leader.clone()));
        let root = |operation_id, mutations| WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::RootKey,
                author: 0,
                session: None,
                author_time: at,
                operation_id,
            },
            mutations,
            signature: None,
        };
        let assignment = datamodel::entities::core::CustodyAssignment {
            id: crate::keys::ASSIGNMENT,
            holder: datamodel::entities::core::CustodyAssignmentHolder::NodeId(self.primary),
            spaces: datamodel::entities::core::CustodyAssignmentSpaces::AllSpaces(
                datamodel::entities::core::AllSpaces {},
            ),
            system: true,
        };
        let (mut pending, acquired) = self.mint(0, at)?;
        pending.mutations.insert(0, create(assignment.into()));
        let slots = keys.machine_slots(self.report.tenant, self.primary)?;
        let core = [
            root(
                system::APPLY_CONTROL,
                vec![
                    create(self.genesis.clone().into()),
                    create(datamodel::entities::core::Node::from(leader).into()),
                ],
            ),
            root(
                system::BOOTSTRAP_ACCESS,
                keys.access().into_iter().map(create).collect(),
            ),
            pending,
            self.system(
                system::PREPARE_CUSTODY,
                at,
                slots.into_iter().map(create).collect(),
            ),
        ];
        self.acquired = acquired;
        self.write(at, &core, &[])
    }

    /// The reservation of the key of a space, or under 0 of no space, and
    /// the events that establish it.
    fn mint(&mut self, space: u64, at: i64) -> Result<(WriteEvent, Vec<WriteEvent>)> {
        let id = self.custody.len() as u64 + 1;
        let minted = self.keys.unwrap().mint(
            self.report.tenant,
            self.primary,
            id,
            (space != 0).then_some(space),
            at,
        )?;
        let mut established = create(minted.context.key.clone().into());
        established.header.kind = MutationKind::Update;
        established.header.version = 2;
        self.custody.insert(space, minted.context);
        let mut contribution = self.system(
            cluster::ACQUIRE_CUSTODY,
            at,
            vec![create(minted.contribution.into())],
        );
        contribution.signature = minted.signature;
        Ok((
            self.system(
                system::PREPARE_CUSTODY,
                at,
                vec![create(minted.pending.into())],
            ),
            vec![
                contribution,
                self.system(
                    system::ACQUIRE_CUSTODY,
                    at,
                    vec![established, create(minted.recovery.into())],
                ),
            ],
        ))
    }

    /// The events of a block with the key of each space it creates, after
    /// the event that creates the space.
    fn keyed(&mut self, events: Vec<WriteEvent>) -> Vec<WriteEvent> {
        let mut out = Vec::with_capacity(events.len());
        for event in events {
            let spaces: Vec<u64> = event
                .mutations
                .iter()
                .filter(|m| {
                    m.header.entity_type == EntityType::Space as u32
                        && m.header.kind == MutationKind::Create
                })
                .map(|m| m.header.entity_id)
                .collect();
            out.push(event);
            for space in spaces {
                let (pending, acquired) = self.minted.remove(&space).unwrap();
                out.push(pending);
                out.extend(acquired);
            }
        }
        assert!(self.minted.is_empty());
        out
    }

    /// A node of the Go primary follows its profile, and a node of the new
    /// history names one version of it. The last block names the version at
    /// the cut for each node that was last written before its profile.
    fn repin(&mut self) -> Option<WriteEvent> {
        use datamodel::entities::core::{Node, NodeProfileChoice};
        let mut mutations = vec![];
        for (version, node) in self.nodes.values() {
            let mut node = node.clone();
            let Some(NodeProfileChoice::NodeProfileReference(r)) = &mut node.profile else {
                continue;
            };
            let last = self.profiles[&r.profile_id];
            if r.version.0 == last {
                continue;
            }
            r.version.0 = last;
            let mut change = create(Node::from(node).into());
            change.header.kind = MutationKind::Update;
            change.header.version = version + 1;
            mutations.push(change);
        }
        if mutations.is_empty() {
            return None;
        }
        self.report.repinned_nodes = mutations.len() as u64;
        Some(WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::Node,
                author: self.primary,
                session: None,
                author_time: self.time,
                operation_id: client::ENTITY_WRITES,
            },
            mutations,
            signature: None,
        })
    }

    fn write(&mut self, time: i64, core: &[WriteEvent], reported: &[WriteEvent]) -> Result<()> {
        self.time = time;
        for event in core.iter().chain(reported) {
            self.report.mutations += event.mutations.len() as u64;
            self.report.unspecified += u64::from(event.header.operation_id == 0);
            for m in &event.mutations {
                let highest = self.report.highest.entry(m.header.entity_type).or_default();
                *highest = (*highest).max(m.header.entity_id);
            }
        }
        let block: Block = self.engine.restate(1, time, core, reported)?;
        self.report.blocks += 1;
        self.unwritten
            .push(engine::record(self.report.tenant, &block)?);
        if self.unwritten.len() == 256 {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        if !self.unwritten.is_empty() {
            self.log.append(&self.unwritten)?;
            self.unwritten.clear();
        }
        Ok(())
    }
}

fn header(event: &source::Event) -> Result<EventHeader> {
    let operation_id = *usize::try_from(event.group)
        .ok()
        .and_then(|group| OPERATIONS.get(group))
        .ok_or_else(|| format!("unknown operation group {}", event.group))?;
    Ok(EventHeader {
        author_kind: match event.author_kind {
            1 => AuthorKind::User,
            2 => AuthorKind::Node,
            3 => AuthorKind::RootKey,
            4 => AuthorKind::UserInvite,
            5 => AuthorKind::UserRecovery,
            6 => AuthorKind::NodeInvite,
            7 => AuthorKind::ServiceAccount,
            8 => AuthorKind::AgentSessionInvite,
            kind => return Err(format!("unknown author kind {kind}").into()),
        },
        author: event.author,
        session: event.session.map(|s| match s {
            source::Session::User(id) => EventHeaderSession::UserSessionId(id),
            source::Session::Agent(id) => EventHeaderSession::AgentSessionId(id),
            source::Session::Instance(id) => EventHeaderSession::InstanceSessionId(id),
        }),
        author_time: event.author_time,
        operation_id,
    })
}

fn mutation(
    entity_type: u32,
    kind: MutationKind,
    entity_id: u64,
    version: u32,
    source_id: u64,
    payload: Option<Vec<u8>>,
) -> Mutation {
    Mutation {
        header: MutationHeader {
            entity_type,
            kind,
            entity_id,
            version,
            source_id,
        },
        body: MutationBody { payload },
    }
}

pub(crate) fn create(entity: Entity) -> Mutation {
    Mutation {
        header: MutationHeader {
            entity_type: entity.entity_type() as u32,
            kind: MutationKind::Create,
            entity_id: entity.id(),
            version: 1,
            source_id: 0,
        },
        body: MutationBody {
            payload: Some(entity.encoded()),
        },
    }
}

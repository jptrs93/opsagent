//! One pass over the blocks of a tenant. It counts what each step finds and
//! gives the events of each block in the new form.
use crate::{
    Requests, Result,
    field::{self, Miss},
    legacy, lifecycle,
    passwords::{Logins, Passwords},
    requests,
    steps::Step,
};
use datamodel::{
    Record,
    block::{AuthorKind, Block, Mutation, MutationKind, WriteEvent},
    control::BlockReference,
    entities::core::UserKeyMaterial,
    operation_id::{cluster, system},
    operations::{Entity, EntityType},
};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap},
    fmt,
    path::Path,
};

#[cfg(test)]
mod tests;

/// The payloads of one entity and the blocks of the first and the last.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub payloads: u64,
    pub first: u64,
    pub last: u64,
}

/// An entity that takes, in a block, the key another entity holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shared {
    pub block: u64,
    pub entity: u64,
    pub holder: u64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct StepPlan {
    pub name: &'static str,
    /// Whether the dry run names each entity of `absent`.
    pub names_absent: bool,
    pub old: u64,
    pub new: u64,
    /// By entity: the payloads that do not hold the field.
    pub absent: BTreeMap<u64, Span>,
    /// By entity: the payloads of the old form with a text the step states
    /// as Unknown.
    pub unknown: BTreeMap<u64, Span>,
    /// By entity: the payloads whose field is in neither form, and why.
    pub neither: BTreeMap<u64, (Span, &'static str)>,
    pub shared: Vec<Shared>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Signatures {
    pub blocks: u64,
    pub events: u64,
}

#[derive(Debug)]
pub struct Plan {
    pub tenant: [u8; 32],
    pub source_version: u16,
    pub first_legacy_rotation: Option<u64>,
    pub cluster_ca_fingerprint: Option<[u8; 32]>,
    pub public_origin: Option<String>,
    pub settings: u64,
    pub passkeys: u64,
    pub password_hashes: u64,
    pub omitted_writes: u64,
    pub omitted_blocks: u64,
    pub users_without_login_key: Vec<u64>,
    pub lifecycle_records: u64,
    pub cluster_admin_templates: u64,
    pub requests: Requests,
    pub unsupported_signatures: BTreeMap<u32, Span>,
    pub blocks: u64,
    pub events: u64,
    pub joined: u64,
    pub signatures: Signatures,
    pub steps: Vec<StepPlan>,
    /// Block, entity type and entity of each payload that the current
    /// release does not write as it stands after the steps.
    pub unreadable: Vec<(u64, u32, u64)>,
}

impl Plan {
    /// The steps that change a payload of this history.
    pub fn pending(&self) -> Vec<&'static str> {
        let pending = self.steps.iter().filter(|step| step.old != 0);
        pending
            .map(|step| step.name)
            .chain((self.lifecycle_records != 0).then_some("lifecycle-status"))
            .chain((self.cluster_admin_templates != 0).then_some("cluster-admin-custody-rotate"))
            .chain(
                (self.password_hashes != 0 || self.omitted_writes != 0)
                    .then_some("remove-passwords"),
            )
            .collect()
    }

    /// Why this history is not rewritten.
    pub fn refusals(&self) -> Vec<String> {
        let mut refusals = vec![];
        if self.source_version == PREVIOUS {
            if let Some(block) = self.first_legacy_rotation {
                refusals.push(format!(
                    "block {block}: legacy root rotation changed recovery credentials without a signed control transition. Preserve the founding and replacement credentials and the original log. This history requires a separate migration."
                ));
            }
            if self.signatures.blocks != 0 {
                refusals.push("signed block seals require a new signature".into());
            }
            for (operation, span) in &self.unsupported_signatures {
                refusals.push(format!(
                    "unsupported signature for operation {operation:#x}: {span}"
                ));
            }
            if self.passkeys > 0 && self.public_origin.is_none() {
                refusals.push("WebAuthn keys require --public-origin".into());
            }
            if self.public_origin.is_some() && self.settings == 0 {
                refusals.push("no SystemConfig found for --public-origin".into());
            }
        }
        for step in &self.steps {
            let name = step.name;
            if step.old != 0 && step.new != 0 {
                refusals.push(format!(
                    "{name}: {} payloads are in the old form and {} in the new form",
                    step.old, step.new
                ));
            }
            for (entity, (span, why)) in &step.neither {
                refusals.push(format!("{name}: entity {entity}: {span} ({why})"));
            }
            for shared in &step.shared {
                refusals.push(format!(
                    "{name}: block {}: entity {} takes the key that entity {} holds",
                    shared.block, shared.entity, shared.holder
                ));
            }
        }
        for (block, entity_type, entity) in &self.unreadable {
            refusals.push(format!(
                "block {block}: the current release does not write the payload of entity {entity} of type {entity_type} as the history holds it"
            ));
        }
        refusals
    }
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.payloads, self.first, self.last) {
            (1, block, _) => write!(f, "1 payload in block {block}"),
            (payloads, first, last) if first == last => {
                write!(f, "{payloads} payloads in block {first}")
            }
            (payloads, first, last) => write!(f, "{payloads} payloads in blocks {first} to {last}"),
        }
    }
}

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "tenant {}", hex(&self.tenant))?;
        if let Some(pin) = self.cluster_ca_fingerprint {
            writeln!(
                f,
                "  append control decision 2 with cluster CA {}",
                hex(&pin)
            )?;
        }
        writeln!(f, "  {} blocks of {} writes", self.blocks, self.events)?;
        if self.source_version == PREVIOUS {
            writeln!(f, "  {} split writes rejoined", self.joined)?;
        }
        let Signatures { blocks, events } = self.signatures;
        writeln!(f, "  signatures: {blocks} of blocks, {events} of events")?;
        writeln!(
            f,
            "  block format: {} -> {}",
            self.source_version,
            engine::BLOCK_VERSION
        )?;
        if self.source_version == PREVIOUS {
            writeln!(
                f,
                "  requests: {} nonces, {} author times changed, {} link registrations",
                self.requests.assigned, self.requests.retimed, self.requests.links
            )?;
            writeln!(
                f,
                "  public origin: {} ({} settings records, {} passkey records)",
                self.public_origin.as_deref().unwrap_or("unset"),
                self.settings,
                self.passkeys
            )?;
            writeln!(f, "  lifecycle-status: {} records", self.lifecycle_records)?;
            writeln!(
                f,
                "  cluster-admin-custody-rotate: {} templates",
                self.cluster_admin_templates
            )?;
            writeln!(
                f,
                "  remove-passwords: {} hashes discarded, {} writes and {} empty blocks omitted",
                self.password_hashes, self.omitted_writes, self.omitted_blocks
            )?;
        }
        if !self.users_without_login_key.is_empty() {
            writeln!(
                f,
                "  WARNING: users with no usable sign-in key: {:?}",
                self.users_without_login_key
            )?;
        }
        for step in &self.steps {
            writeln!(
                f,
                "  step {}: {}",
                step.name,
                if step.old == 0 { "applied" } else { "to apply" }
            )?;
            writeln!(
                f,
                "    {} payloads in the old form, {} in the new form, {} without the field",
                step.old,
                step.new,
                step.absent.values().map(|span| span.payloads).sum::<u64>()
            )?;
            if step.names_absent {
                for (entity, span) in &step.absent {
                    writeln!(f, "    without the field: entity {entity}: {span}")?;
                }
            }
            if !step.unknown.is_empty() {
                writeln!(
                    f,
                    "    {} payloads hold a text of no value of the new form, stated as Unknown",
                    step.unknown.values().map(|span| span.payloads).sum::<u64>()
                )?;
            }
            for (entity, span) in &step.unknown {
                writeln!(f, "    stated as Unknown: entity {entity}: {span}")?;
            }
        }
        for refusal in self.refusals() {
            writeln!(f, "  refused: {refusal}")?;
        }
        Ok(())
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn note(span: &mut Span, seq: u64) {
    if span.payloads == 0 {
        span.first = seq;
    }
    span.payloads += 1;
    span.last = seq;
}

#[derive(Debug, Default)]
struct Holders {
    key: HashMap<u64, Vec<u8>>,
    entity: HashMap<Vec<u8>, u64>,
}

impl Holders {
    fn leave(&mut self, entity: u64) {
        if let Some(key) = self.key.remove(&entity)
            && self.entity.get(&key) == Some(&entity)
        {
            self.entity.remove(&key);
        }
    }
}

pub(crate) struct Pass {
    pub(crate) plan: Plan,
    steps: &'static [Step],
    holders: Vec<Holders>,
    /// The block before the one in hand, as the old history seals it.
    pub(crate) before: Option<BlockReference>,
    heads: legacy::Heads,
    lifecycle: lifecycle::Lifecycle,
    passwords: Passwords,
    logins: Logins,
    last_settings: Option<Vec<u8>>,
}

fn custody_signature(event: &WriteEvent) -> bool {
    let [change] = event.mutations.as_slice() else {
        return false;
    };
    event.header.operation_id == cluster::ACQUIRE_CUSTODY
        && event.header.author_kind == AuthorKind::Node
        && event.header.session.is_none()
        && event.signature.as_ref().is_some_and(|s| s.0.len() == 64)
        && change.header.entity_type == EntityType::CustodianContribution as u32
        && change.header.kind == MutationKind::Create
}

impl Pass {
    pub(crate) fn new(
        tenant: [u8; 32],
        steps: &'static [Step],
        source_version: u16,
        public_origin: Option<&str>,
    ) -> Self {
        Self {
            plan: Plan {
                tenant,
                source_version,
                first_legacy_rotation: None,
                cluster_ca_fingerprint: None,
                public_origin: public_origin.map(str::to_owned),
                settings: 0,
                passkeys: 0,
                password_hashes: 0,
                omitted_writes: 0,
                omitted_blocks: 0,
                users_without_login_key: Vec::new(),
                lifecycle_records: 0,
                cluster_admin_templates: 0,
                requests: Requests::default(),
                unsupported_signatures: BTreeMap::new(),
                blocks: 0,
                events: 0,
                joined: 0,
                signatures: Signatures::default(),
                steps: steps
                    .iter()
                    .map(|step| StepPlan {
                        name: step.name,
                        names_absent: step.names_absent,
                        ..StepPlan::default()
                    })
                    .collect(),
                unreadable: vec![],
            },
            steps,
            holders: steps.iter().map(|_| Holders::default()).collect(),
            before: None,
            heads: legacy::Heads::default(),
            lifecycle: lifecycle::Lifecycle::default(),
            passwords: Passwords::default(),
            logins: Logins::default(),
            last_settings: None,
        }
    }

    pub(crate) fn block(&mut self, old: legacy::Block) -> Result<Vec<WriteEvent>> {
        let seq = old.block_seq.0;
        self.heads.check(&old)?;
        self.before = Some(old.reference());
        let fragments = old.core.len() + old.reported.len();
        let mut writes =
            requests::merge(old.core, old.reported).map_err(|e| format!("block {seq}: {e}"))?;
        self.plan.joined += (fragments - writes.len()) as u64;
        let before = writes.len();
        self.plan.password_hashes += self
            .passwords
            .rewrite(&mut writes)
            .map_err(|e| format!("block {seq}: {e}"))?;
        self.plan.omitted_writes += (before - writes.len()) as u64;
        self.plan.omitted_blocks += u64::from(writes.is_empty());
        self.plan.lifecycle_records += self
            .lifecycle
            .rewrite(&mut writes, old.time)
            .map_err(|e| format!("block {seq}: {e}"))?;
        self.inspect(seq, &old.seal.signature, &mut writes)?;
        self.plan
            .requests
            .translate(old.time, &mut writes)
            .map_err(|e| format!("block {seq}: {e}"))?;
        Ok(writes)
    }

    pub(crate) fn finish(mut self) -> Plan {
        self.plan.users_without_login_key = self.logins.without_key();
        self.plan
    }

    fn inspect(&mut self, seq: u64, signature: &[u8], writes: &mut [WriteEvent]) -> Result<()> {
        self.plan.blocks += u64::from(!writes.is_empty());
        self.plan.signatures.blocks += u64::from(!signature.is_empty());
        for event in writes {
            self.plan.events += 1;
            self.plan.signatures.events += u64::from(event.signature.is_some());
            // Format 4 let an administrator replace recovery without the
            // control root. A CA successor cannot retroactively authorise it.
            if self.plan.source_version == PREVIOUS
                && (event.header.operation_id == crate::legacy::ROTATE_ROOT_KEY
                    || event.mutations.iter().any(|m| {
                        m.header.entity_type == crate::legacy::ROOT_KEY
                            && (seq != 1
                                || event.header.operation_id != system::BOOTSTRAP_ACCESS
                                || m.header.kind != MutationKind::Create
                                || m.header.entity_id != 1)
                    }))
            {
                self.plan.first_legacy_rotation.get_or_insert(seq);
            }
            if self.plan.source_version == PREVIOUS
                && event.signature.is_some()
                && !custody_signature(event)
            {
                note(
                    self.plan
                        .unsupported_signatures
                        .entry(event.header.operation_id)
                        .or_default(),
                    seq,
                );
            }
            for mutation in &mut event.mutations {
                self.mutation(seq, mutation)?;
            }
        }
        Ok(())
    }

    fn mutation(&mut self, seq: u64, mutation: &mut Mutation) -> Result<()> {
        let (entity_type, id) = (mutation.header.entity_type, mutation.header.entity_id);
        if entity_type == legacy::CONTROL_RECORD {
            return Err(format!("block {seq}: {}", legacy::NOT_WRITTEN).into());
        }
        let all = self.steps;
        let steps = || {
            let steps = all.iter().enumerate();
            steps.filter(move |(_, step)| step.entity_type == entity_type)
        };
        let Some(payload) = &mut mutation.body.payload else {
            for (at, _) in steps() {
                self.holders[at].leave(id);
            }
            return Ok(());
        };
        let mut unexplained = vec![];
        for (at, step) in steps() {
            let unknown = Cell::new(false);
            let leaf = |old: &[u8]| {
                unknown.set(step.unknown.is_some_and(|unknown| unknown(old)));
                (step.leaf)(old)
            };
            match field::replace(payload, step.path, &leaf) {
                Ok(new) => {
                    self.plan.steps[at].old += 1;
                    if unknown.get() {
                        note(self.plan.steps[at].unknown.entry(id).or_default(), seq);
                    }
                    *payload = new;
                }
                Err(Miss::Absent) => note(self.plan.steps[at].absent.entry(id).or_default(), seq),
                Err(Miss::Form(why)) => unexplained.push((at, why)),
                Err(Miss::Malformed) => unexplained.push((at, "not a record of fields")),
            }
        }
        if self.plan.source_version == PREVIOUS && entity_type == EntityType::SystemConfig as u32 {
            // Format 4 auth.require_passkey no longer constrains sign-in.
            match field::replace(payload, &[3, 2, 3], &|auth| {
                let rest = field::without(auth, &[1]).map_err(|_| "invalid auth settings")?;
                Ok((!rest.is_empty()).then_some(rest))
            }) {
                Ok(settings) => *payload = settings,
                Err(Miss::Absent) => {}
                Err(_) => return Err(format!("block {seq}: malformed auth settings").into()),
            }
        }
        let mut entity = Entity::decode(entity_type, payload)
            .ok()
            .filter(|entity| entity.encoded() == *payload);
        if let Some(record) = &entity {
            self.logins.record(record);
        }
        match &mut entity {
            Some(Entity::AuthzGrantTemplate(template))
                if self.plan.source_version == PREVIOUS
                    && template.builtin
                    && template.name.0 == "cluster_admin" =>
            {
                template
                    .spec
                    .rules
                    .push(engine::builtin::custody_rotation());
                *payload = template.encoded();
                self.plan.cluster_admin_templates += 1;
            }
            Some(Entity::SystemConfig(config)) => {
                self.plan.settings += 1;
                if self.plan.source_version == PREVIOUS {
                    let origin = &mut config.unredacted.settings.auth.public_origin;
                    if origin.is_some() {
                        return Err(
                            format!("block {seq}: unexpected public origin in format 4").into()
                        );
                    }
                    origin.clone_from(&self.plan.public_origin);
                    *payload = config.encoded();
                    // Assets and chunks pin the settings version. Dropping
                    // this update would also require rewriting those pins.
                    if self.last_settings.as_ref() == Some(payload) {
                        return Err(format!(
                            "block {seq}: removing require_passkey leaves an unchanged SystemConfig version {}",
                            mutation.header.version
                        ).into());
                    }
                    self.last_settings = Some(payload.clone());
                }
            }
            Some(Entity::UserKey(key))
                if matches!(&key.material, UserKeyMaterial::WebAuthnKey(_)) =>
            {
                self.plan.passkeys += 1;
            }
            _ => {}
        }
        for &(at, why) in &unexplained {
            if entity.is_some() {
                self.plan.steps[at].new += 1;
            } else {
                let found = self.plan.steps[at].neither.entry(id);
                note(&mut found.or_insert((Span::default(), why)).0, seq);
            }
        }
        if entity.is_none() && unexplained.is_empty() {
            self.plan.unreadable.push((seq, entity_type, id));
        }
        for (at, step) in steps() {
            let Some(unique) = step.unique else { continue };
            let holders = &mut self.holders[at];
            holders.leave(id);
            let Some(key) = entity.as_ref().and_then(unique) else {
                continue;
            };
            if let Some(&holder) = holders.entity.get(&key) {
                self.plan.steps[at].shared.push(Shared {
                    block: seq,
                    entity: id,
                    holder,
                });
            }
            holders.entity.insert(key.clone(), id);
            holders.key.insert(id, key);
        }
        Ok(())
    }
}

pub(crate) const PREVIOUS: u16 = 4;
pub(crate) const CHUNK: u64 = 128 << 20;

/// Opens the block log of a data directory as a primary opens it at its
/// start, under the lock of the writer.
pub(crate) fn open(directory: &Path) -> Result<blocklog::Log> {
    if !directory.join("log.id").try_exists()? {
        return Err(format!("{} holds no block log", directory.display()).into());
    }
    blocklog::Log::open(directory, CHUNK).map_err(|error| match error.kind() {
        std::io::ErrorKind::WouldBlock => format!(
            "{} is in use: stop the primary, or read a copy of its *.log files and log.id",
            directory.display()
        )
        .into(),
        _ => error.into(),
    })
}

pub(crate) fn current(log: &blocklog::Reader, tenant: [u8; 32], seq: u64) -> Result<Block> {
    let record = log.get(tenant, seq)?;
    if record.version() != engine::BLOCK_VERSION {
        return Err(format!("block {seq}: mixed block formats").into());
    }
    let block = datamodel::block_codec::decode_block(record.payload())
        .map_err(|_| format!("block {seq} does not decode"))?;
    if block.block_seq.0 != seq {
        return Err(format!("block {seq}: wrong sequence number").into());
    }
    Ok(block)
}

pub(crate) fn scan(
    log: &blocklog::Reader,
    steps: &'static [Step],
    public_origin: Option<&str>,
) -> Result<Vec<Plan>> {
    let tenants = log.tenants();
    if let Some(origin) = public_origin {
        engine::public_origin(origin)?;
        if tenants.len() != 1 {
            return Err("--public-origin requires exactly one tenant".into());
        }
    }
    let mut plans = vec![];
    for tenant in tenants {
        let version = log.get(tenant, 1)?.version();
        if !matches!(version, PREVIOUS | engine::BLOCK_VERSION) {
            return Err(format!("unsupported block format {version}").into());
        }
        if plans
            .first()
            .is_some_and(|plan: &Plan| plan.source_version != version)
        {
            return Err("mixed block formats across tenants".into());
        }
        let mut pass = Pass::new(tenant, steps, version, public_origin);
        for seq in 1..=log.head(&tenant) {
            if version == PREVIOUS {
                pass.block(legacy::read(log, tenant, seq)?)?;
            } else {
                let mut block = current(log, tenant, seq)?;
                pass.inspect(seq, &block.seal.signature, &mut block.writes)?;
                if block.seal.write_seq != pass.plan.events {
                    return Err(format!("block {seq}: wrong global write sequence").into());
                }
            }
        }
        plans.push(pass.finish());
    }
    Ok(plans)
}

// Only the gated fixtures in tests.rs call this.
#[cfg(any())]
/// What a rewrite of the history at `source` finds, for each tenant.
/// Nothing is written beyond what the start of a primary writes to its log.
pub(crate) fn dry_run(source: &Path, public_origin: Option<&str>) -> Result<Vec<Plan>> {
    scan(&open(source)?.reader(), crate::steps::STEPS, public_origin)
}

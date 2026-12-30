//! What a signature on a file permits, as lines for the one who gives it.
//! The commands and the browser show the same lines. A name from a file is
//! escaped, so it cannot write a line of its own.
use super::{recovery::by_reference, *};
use datamodel::{
    Record,
    block::{Mutation, MutationKind},
    control::{
        ControlPermission, ControlState, CustodyEntitlementSelectors as Selector,
        CustodyScopeIdKind as Scope, VerificationLevel, WrappingScheme,
    },
    entities::core::{
        CustodialKeyRecovery, GuardKeyRecovery, Node, NodeReportedUnderlayAddress as Address, User,
        UserKey, UserKeyMaterial, UserKeyStatus, UserProfile,
    },
    operation_id::client as operation,
    operations::{self, Entity, EntityType},
    protocols::{ControlSubmission, ProposedWrite, RecoveryCopyList},
};
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, Ipv6Addr},
};

pub fn list<T: ToString>(items: impl IntoIterator<Item = T>) -> String {
    let items: Vec<_> = items.into_iter().map(|item| item.to_string()).collect();
    match items.as_slice() {
        [] => "none".into(),
        items => items.join(", "),
    }
}

fn signing_key(key: &SigningKey) -> String {
    let scheme = match key.scheme {
        SignatureScheme::Ed25519 => "ed25519",
        SignatureScheme::EcdsaP256 => "ecdsa-p256",
    };
    format!("{scheme} {}", hex(&key.public_key))
}

pub fn trust(trust: WriteTrust) -> &'static str {
    match trust {
        WriteTrust::TrustedLeader => "trusted-leader",
        WriteTrust::VerifiedWrites => "verified-writes",
    }
}

pub fn level(level: VerificationLevel) -> &'static str {
    match level {
        VerificationLevel::Projection => "projection",
        VerificationLevel::Entities => "entities",
    }
}

pub fn permission(permission: ControlPermission) -> &'static str {
    match permission {
        ControlPermission::Promote => "promote",
        ControlPermission::ManageStandbys => "manage-standbys",
        ControlPermission::ManageCustodyEntitlements => "manage-custody-entitlements",
        ControlPermission::ManageDistributors => "manage-distributors",
    }
}

pub fn scope(scope: &Scope) -> String {
    match scope {
        Scope::SpaceScope(space) => format!("space {}", space.id),
        Scope::IngressScope(_) => "ingress".into(),
        Scope::LeaderScope(_) => "the leader scope".into(),
    }
}

fn selector(selector: &Selector) -> String {
    match selector {
        Selector::AllSpaces(_) => "all spaces".into(),
        Selector::ExactScope(exact) => scope(&exact.scope.kind),
    }
}

pub fn reference(reference: &WrappingKeyRef) -> String {
    format!(
        "recipient {} version {}",
        reference.recipient_id, reference.version.0
    )
}

/// A control state, one fact on each line.
pub fn facts(state: &ControlState) -> Vec<String> {
    let ControlState {
        principals,
        root_signing,
        grants,
        leader_assignment: leader,
        wrapping_recipients,
        recovery_policy,
        custody_entitlements,
        distributor_assignments,
        verification,
        cluster_identity: _,
        standby_assignments,
        last_allocated: _,
    } = state;
    let root = &root_signing.value;
    let policy = &verification.value;
    let recovery = &recovery_policy.value;
    let standbys = standby_assignments.iter();
    let distributors = distributor_assignments.iter();
    let mut lines = vec![
        format!(
            "Root: {} of {} signers, principals {}",
            root.threshold,
            root.signers.len(),
            list(&root.signers)
        ),
        format!(
            "Leader: principal {}, leadership epoch {}",
            leader.value.principal_id, leader.version.0
        ),
        format!(
            "Standbys: {}",
            list(standbys.map(|entry| format!("principal {}", entry.value.principal_id)))
        ),
        format!(
            "Distributors: {}",
            list(distributors.map(|entry| format!("principal {}", entry.value.principal_id)))
        ),
        format!("Write trust: {}", trust(policy.write_trust)),
        format!("Leader projections: {}", policy.leader_projections),
        format!("Worker minimum: {}", level(policy.worker_minimum)),
        format!("Custody recipient: {}", recovery.custody),
        format!("Guard recipient: {}", recovery.guard),
    ];
    for entry in wrapping_recipients {
        let key = &entry.value.wrapping_key;
        let scheme = match key.scheme {
            WrappingScheme::HpkeX25519 => "hpke-x25519",
            WrappingScheme::MlKem768X25519 => "ml-kem-768-x25519",
        };
        lines.push(format!(
            "Recipient {}: version {}, {scheme} {}",
            entry.value.id,
            entry.version.0,
            hex(&key.public_key)
        ));
    }
    for entry in principals {
        lines.push(format!(
            "Principal {}: {}",
            entry.value.id,
            signing_key(&entry.value.keys.signing_key)
        ));
        if let Some(pin) = entry.value.keys.tls_key_fingerprint {
            lines.push(format!(
                "Principal {} TLS key {}",
                entry.value.id,
                hex(&pin)
            ));
        }
    }
    for entry in custody_entitlements {
        let entitlement = &entry.value;
        lines.push(format!(
            "Entitlement {}: principal {} for {}",
            entitlement.id,
            entitlement.principal_id,
            list(entitlement.selectors.iter().map(selector))
        ));
    }
    for entry in grants {
        let grant = &entry.value;
        lines.push(format!(
            "Grant {}: principal {} may {}",
            grant.id,
            grant.principal_id,
            list(grant.permissions.iter().copied().map(permission))
        ));
    }
    lines
}

fn admitted(node: &Node) -> String {
    let node = &node.unredacted;
    let address = match &node.reported.underlay_address {
        Address::IPv4Address(address) => Ipv4Addr::from(address.octets).to_string(),
        Address::IPv6Address(address) => Ipv6Addr::from(address.octets).to_string(),
    };
    format!(
        "Admits the control-only node {:?} at {address}, signing key {}",
        node.operator.name.0,
        hex(&node.signing_key.public_key.0)
    )
}

/// What a decision changes: the facts that it ends with a minus, the ones
/// that it brings with a plus, then what it does beside the control state.
pub fn decision_changes(
    position: &Verified,
    submission: &ControlSubmission,
) -> Result<Vec<String>> {
    let after = decision_status(position, submission)?.candidate.state;
    let (before, after) = (facts(&position.state), facts(&after));
    let ended = before.iter().filter(|line| !after.contains(line));
    let brought = after.iter().filter(|line| !before.contains(line));
    let ended = ended.map(|line| format!("- {line}"));
    let mut lines: Vec<_> = ended
        .chain(brought.map(|line| format!("+ {line}")))
        .collect();
    let changes = &submission.write.changes;
    if let Some(block) = control::resume_from(changes) {
        lines.push(format!(
            "The leader resumes from block {}, write {}, core head {}, reported head {}",
            block.block_seq,
            block.write_seq,
            hex(&block.core_head_hash),
            hex(&block.reported_head_hash)
        ));
    }
    if let Some(effects) = &changes.effects {
        lines.push(format!(
            "Replaces the leader’s identity, digest of the changes {}",
            hex(effects)
        ));
    }
    lines.extend(submission.nodes.iter().map(admitted));
    Ok(lines)
}

/// What the leader states about the entities that a write of the root names
/// by ID alone.
#[derive(Debug, Clone)]
pub struct Stated {
    pub admins: Vec<RootAdmin>,
    pub copies: RecoveryCopyList,
}

impl Default for Stated {
    fn default() -> Self {
        Self {
            admins: vec![],
            copies: RecoveryCopyList {
                keys: vec![],
                guard_keys: vec![],
            },
        }
    }
}

impl Operator {
    /// Reads what `write_changes` needs to name what the writes change.
    pub async fn stated(&self, inventory: &Inventory, writes: &[ProposedWrite]) -> Result<Stated> {
        let holds = |id| writes.iter().any(|write| write.header.operation_id == id);
        let mut stated = Stated::default();
        if holds(operation::RECOVER_ROOT_ADMIN) {
            stated.admins = self.root_admins().await?;
        }
        if holds(operation::RETIRE_RECOVERY_COPIES) {
            for (recipient, material) in by_reference(&inventory.coverage, |_| true) {
                let copies = self
                    .recovery_copies(inventory, recipient, material.keys, material.guard_keys)
                    .await?;
                stated.copies.keys.extend(copies.keys);
                stated.copies.guard_keys.extend(copies.guard_keys);
            }
        }
        Ok(stated)
    }
}

pub fn operation(id: u32) -> &'static str {
    match id {
        operation::ADMIT_ADMIN => "admit a cluster admin",
        operation::RECOVER_ROOT_ADMIN => "replace the sign-in keys of a cluster admin",
        operation::REWRAP_RECOVERY => "create recovery copies",
        operation::RETIRE_RECOVERY_COPIES => "delete recovery copies",
        _ => unreachable!("a checked write of the root is one of four operations"),
    }
}

fn unrecognised(mutation: &Mutation) -> String {
    let header = &mutation.header;
    let payload = match &mutation.body.payload {
        Some(payload) => format!("payload {}", hex(payload)),
        None => "no payload".into(),
    };
    format!(
        "NOT RECOGNISED: {:?} of entity type {}, ID {}, version {}, source {}, {payload}",
        header.kind, header.entity_type, header.entity_id, header.version, header.source_id
    )
}

/// The entity of a create or an update that states nothing else.
fn stating<T: Record + Clone + Into<Entity>>(mutation: &Mutation) -> Option<T> {
    let value = T::decode(mutation.body.payload.as_deref()?).ok()?;
    let entity = value.clone().into();
    let version = mutation.header.version;
    let same = match mutation.header.kind {
        MutationKind::Create => operations::Mutation::Create(entity),
        MutationKind::Update => operations::Mutation::Update { entity, version },
        MutationKind::Delete | MutationKind::Clone => return None,
    };
    (Mutation::from(same) == *mutation).then_some(value)
}

fn credential(material: &UserKeyMaterial) -> String {
    let (kind, key) = match material {
        UserKeyMaterial::WebAuthnKey(key) => ("passkey", &key.public_key.0[..]),
        UserKeyMaterial::ExternalSigningKey(key) => ("Ed25519 key", &key.public_key[..]),
        UserKeyMaterial::P256SigningKey(key) => ("P-256 key", &key.public_key[..]),
    };
    let digest = ring::digest::digest(&ring::digest::SHA256, key);
    let fingerprint = hex(digest.as_ref());
    match material {
        UserKeyMaterial::ExternalSigningKey(_) => {
            format!("{kind} {}, SHA-256 fingerprint {fingerprint}", hex(key))
        }
        _ => format!("{kind} with SHA-256 fingerprint {fingerprint}"),
    }
}

fn admission(write: &ProposedWrite) -> Option<Vec<String>> {
    let [user, profile, _, key] = write.mutations.as_slice() else {
        return None;
    };
    let user = stating::<User>(user)?;
    let key = stating::<UserKey>(key)?;
    let name = stating::<UserProfile>(profile)?.redacted.name?.0;
    let header = &write.header;
    let admits = datamodel::authority::admin_proposal(
        header.author,
        header.author_time,
        header.nonce,
        name.clone(),
        user.redacted.web_authn_id,
        key.material.clone(),
    );
    (admits.mutations == write.mutations).then(|| {
        vec![
            format!(
                "Creates the user {name:?} as a cluster admin, under an ID that the leader gives"
            ),
            format!("Sign-in key of {name:?}: {}", credential(&key.material)),
        ]
    })
}

/// The admin whose recovery is exactly this write.
fn recovered<'a>(write: &ProposedWrite, stated: &'a Stated) -> Option<&'a RootAdmin> {
    let key = stating::<UserKey>(write.mutations.last()?)?;
    let admin = stated
        .admins
        .iter()
        .find(|admin| admin.user_id == key.user_id)?;
    let header = &write.header;
    let recovers = datamodel::authority::root_recovery(
        header.author,
        header.author_time,
        header.nonce,
        admin,
        key.material,
    );
    let recovers = recovers.ok()?;
    (recovers.mutations == write.mutations).then_some(admin)
}

fn sign_in_key(mutation: &Mutation) -> Option<String> {
    let key = stating::<UserKey>(mutation)?;
    let user = key.user_id;
    match (mutation.header.kind, key.status) {
        (MutationKind::Create, UserKeyStatus::Active) if key.id == 0 && key.label.is_empty() => {
            Some(format!(
                "New sign-in key of user {user}: {}",
                credential(&key.material)
            ))
        }
        (MutationKind::Update, UserKeyStatus::Revoked) => Some(format!(
            "Revokes sign-in key {} of user {user}: {}",
            key.id,
            credential(&key.material)
        )),
        _ => None,
    }
}

fn recovery(write: &ProposedWrite, stated: &Stated) -> Vec<String> {
    let admin = recovered(write, stated);
    let mut lines = vec![match admin {
        Some(admin) => format!(
            "Recovers the cluster admin {:?}, user {}, as the leader names it",
            admin.name, admin.user_id
        ),
        None => "Of no cluster admin that this device has read from the leader".into(),
    }];
    lines.extend(write.mutations.iter().map(|mutation| {
        if let Some(admin) = admin
            && mutation.header.entity_type == EntityType::User as u32
        {
            return format!("Unlocks user {}", admin.user_id);
        }
        sign_in_key(mutation).unwrap_or_else(|| unrecognised(mutation))
    }));
    lines
}

/// What the mutations of one kind on the copies of one recipient change.
/// The copies of an unknown recipient come last.
#[derive(Default)]
struct Copies {
    groups: BTreeMap<(bool, Purpose, u32, u32), Vec<String>>,
    unrecognised: Vec<String>,
}

impl Copies {
    fn add(&mut self, purpose: Purpose, recipient: Option<&WrappingKeyRef>, item: String) {
        let of = match recipient {
            Some(recipient) => (false, purpose, recipient.recipient_id, recipient.version.0),
            None => (true, purpose, 0, 0),
        };
        self.groups.entry(of).or_default().push(item);
    }

    fn lines(self, position: &Verified, verb: &str, unknown: &str) -> Vec<String> {
        let groups = self.groups.into_iter();
        let lines = groups.map(|((nameless, purpose, recipient_id, version), items)| {
            let (keys, name) = match purpose {
                Purpose::Custody => ("custodial keys", "custody"),
                Purpose::Guard => ("guard keys", "guard"),
            };
            let items = list(items);
            if nameless {
                return format!("{verb} {items} of {keys}, {unknown}");
            }
            let of = WrappingKeyRef {
                recipient_id,
                version: datamodel::control::EntityVersion(version),
            };
            let current = purpose.recipient(&position.state);
            let current = if of == WrappingKeyRef::from(current) {
                "the current"
            } else {
                "not the current"
            };
            format!(
                "{verb} of {keys} {items} for {}, {current} {name} recipient",
                reference(&of)
            )
        });
        lines.chain(self.unrecognised).collect()
    }
}

fn created(position: &Verified, writes: &[ProposedWrite]) -> Vec<String> {
    let mut copies = Copies::default();
    for mutation in writes.iter().flat_map(|write| &write.mutations) {
        let creates =
            mutation.header.kind == MutationKind::Create && mutation.header.entity_id == 0;
        if let Some(copy) = stating::<CustodialKeyRecovery>(mutation).filter(|_| creates) {
            let copy = copy.unredacted;
            copies.add(
                Purpose::Custody,
                Some(&copy.recipient),
                copy.key_id.to_string(),
            );
        } else if let Some(copy) = stating::<GuardKeyRecovery>(mutation).filter(|_| creates) {
            let copy = copy.unredacted;
            copies.add(
                Purpose::Guard,
                Some(&copy.recipient),
                copy.guard_key_id.to_string(),
            );
        } else {
            copies.unrecognised.push(unrecognised(mutation));
        }
    }
    copies.lines(position, "New recovery copies", "")
}

fn deleted(position: &Verified, writes: &[ProposedWrite], stated: &Stated) -> Vec<String> {
    let mut copies = Copies::default();
    for mutation in writes.iter().flat_map(|write| &write.mutations) {
        let id = mutation.header.entity_id;
        let deletes = |entity_type| {
            let version = 2;
            let delete = operations::Mutation::Delete {
                entity_type,
                id,
                version,
            };
            Mutation::from(delete) == *mutation
        };
        let (purpose, copy) = if deletes(EntityType::CustodialKeyRecovery) {
            let mut listed = stated.copies.keys.iter().map(|copy| &copy.unredacted);
            let copy = listed.find(|copy| copy.id == id);
            let copy = copy.map(|copy| (&copy.recipient, copy.key_id));
            (Purpose::Custody, copy)
        } else if deletes(EntityType::GuardKeyRecovery) {
            let mut listed = stated.copies.guard_keys.iter().map(|copy| &copy.unredacted);
            let copy = listed.find(|copy| copy.id == id);
            let copy = copy.map(|copy| (&copy.recipient, copy.guard_key_id));
            (Purpose::Guard, copy)
        } else {
            copies.unrecognised.push(unrecognised(mutation));
            continue;
        };
        let item = match copy {
            Some((_, material)) => format!("{material} (copy {id})"),
            None => id.to_string(),
        };
        copies.add(purpose, copy.map(|(recipient, _)| recipient), item);
    }
    let unknown = "which this device has not read from the leader";
    copies.lines(position, "Deletes the recovery copies", unknown)
}

/// What the writes of a file change. Every mutation is in a line, and one
/// that is not of the form its operation makes is printed as it is.
pub fn write_changes(
    position: &Verified,
    writes: &[ProposedWrite],
    stated: &Stated,
) -> Vec<String> {
    let Some(first) = writes.first() else {
        return vec![];
    };
    match first.header.operation_id {
        operation::REWRAP_RECOVERY => created(position, writes),
        operation::RETIRE_RECOVERY_COPIES => deleted(position, writes, stated),
        operation::RECOVER_ROOT_ADMIN => writes
            .iter()
            .flat_map(|write| recovery(write, stated))
            .collect(),
        _ => writes
            .iter()
            .flat_map(|write| {
                admission(write)
                    .unwrap_or_else(|| write.mutations.iter().map(unrecognised).collect())
            })
            .collect(),
    }
}

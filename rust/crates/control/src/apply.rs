//! The value laws of a decision and the application of its mutations, in
//! order, to a control state.
use crate::{Error, hold};
use datamodel::control::{
    AllocationCounters, BlockReference, ControlChanges, ControlEntityType as Type, ControlGrant,
    ControlMutation, ControlMutationBody as Body, ControlMutationHeader,
    ControlMutationKind as Kind, ControlPrincipal, ControlState, CustodyEntitlement,
    CustodyEntitlementSelectors as Selector, CustodyScopeIdKind as Scope, DistributorAssignment,
    DistributorEntry, EntitlementEntry, EntityVersion, GrantEntry, IdentityEntry, LeaderAssignment,
    LeaderEntry, PrincipalEntry, RecipientEntry, RecoveryEntry, RootSigning, SignatureScheme,
    SigningEntry, SigningKey, StandbyAssignment, StandbyEntry, VerificationEntry, WrappingKey,
    WrappingRecipient, WrappingScheme,
};
use datamodel::laws as law;
use datamodel::laws::Law;
use datamodel::operation_id::control::ENTITY_WRITES;
use std::collections::BTreeSet;

/// A singleton has the identity 1, is created at genesis and never deleted.
pub(crate) fn singleton(ty: Type) -> bool {
    datamodel::views::control_singleton(ty as u32)
}

pub(crate) fn distinct<T: PartialEq>(items: &[T]) -> bool {
    (1..items.len()).all(|i| !items[..i].contains(&items[i]))
}

pub(crate) fn signing_key_laws(key: &SigningKey) -> Result<(), Error> {
    let length = match key.scheme {
        SignatureScheme::Ed25519 => 32,
        SignatureScheme::EcdsaP256 => 65,
    };
    hold(
        key.public_key.len() == length,
        &law::CONTROL_SIGNING_KEY_KEY_LENGTH,
    )?;
    hold(
        key.scheme != SignatureScheme::EcdsaP256 || key.public_key[0] == 4,
        &law::CONTROL_SIGNING_KEY_UNCOMPRESSED_POINT,
    )
}

pub(crate) fn wrapping_key_laws(key: &WrappingKey) -> Result<(), Error> {
    let length = match key.scheme {
        WrappingScheme::HpkeX25519 => 32,
        WrappingScheme::MlKem768X25519 => 1216,
    };
    hold(
        key.public_key.len() == length,
        &law::CONTROL_WRAPPING_KEY_KEY_LENGTH,
    )
}

pub(crate) fn grant_laws(grant: &ControlGrant) -> Result<(), Error> {
    hold(
        distinct(&grant.permissions),
        &law::CONTROL_CONTROL_GRANT_DISTINCT_PERMISSIONS,
    )?;
    hold(
        !grant.permissions.is_empty(),
        &law::CONTROL_CONTROL_GRANT_SOME_PERMISSION,
    )
}

pub(crate) fn entitlement_laws(entitlement: &CustodyEntitlement) -> Result<(), Error> {
    let selectors = &entitlement.selectors;
    hold(
        !selectors.is_empty(),
        &law::CONTROL_CUSTODY_ENTITLEMENT_SELECTION,
    )?;
    let all_spaces = selectors
        .iter()
        .any(|s| matches!(s, Selector::AllSpaces(_)));
    for selector in selectors {
        let Selector::ExactScope(exact) = selector else {
            continue;
        };
        match &exact.scope.kind {
            Scope::SpaceScope(space) => {
                hold(
                    (1..=65535).contains(&space.id),
                    &law::CONTROL_SPACE_SCOPE_SPACE_NUMBER,
                )?;
                hold(!all_spaces, &law::CONTROL_CUSTODY_ENTITLEMENT_NO_OVERLAP)?;
            }
            Scope::IngressScope(_) => {}
            Scope::LeaderScope(_) => {
                return Err(Error::Law(&law::CONTROL_CUSTODY_ENTITLEMENT_LEADER_BY_ROLE));
            }
        }
    }
    hold(
        distinct(selectors),
        &law::CONTROL_CUSTODY_ENTITLEMENT_DISTINCT_SELECTORS,
    )
}

pub(crate) fn root_signing_laws(root: &RootSigning) -> Result<(), Error> {
    hold(
        root.threshold >= 1 && root.threshold <= root.signers.len() as u64,
        &law::CONTROL_ROOT_SIGNING_REACHABLE,
    )?;
    hold(
        distinct(&root.signers),
        &law::CONTROL_ROOT_SIGNING_DISTINCT_SIGNERS,
    )
}

fn header_laws(header: &ControlMutationHeader) -> Result<(), Error> {
    hold(header.version.0 >= 1, &law::CONTROL_ENTITY_VERSION_POSITIVE)?;
    hold(
        header.entity_id >= 1,
        &law::CONTROL_CONTROL_MUTATION_HEADER_IDENTITY,
    )?;
    hold(
        (header.kind == Kind::Create) == (header.version.0 == 1),
        &law::CONTROL_CONTROL_MUTATION_HEADER_INITIAL_VERSION,
    )?;
    if singleton(header.entity_type) {
        hold(
            header.entity_id == 1,
            &law::CONTROL_CONTROL_MUTATION_HEADER_SINGLETON,
        )?;
        hold(
            header.kind != Kind::Delete,
            &law::CONTROL_CONTROL_MUTATION_HEADER_SINGLETON_RETAINED,
        )?;
    }
    hold(
        !matches!(header.entity_type, Type::Standby | Type::Distributor)
            || header.kind != Kind::Update,
        &law::CONTROL_CONTROL_MUTATION_HEADER_APPOINTMENT,
    )
}

/// The entity type a body belongs to, and its key where it has one.
fn body_identity(body: &Body) -> (Type, Option<u32>) {
    match body {
        Body::ControlPrincipal(v) => (Type::Principal, Some(v.id)),
        Body::WrappingRecipient(v) => (Type::Recipient, Some(v.id)),
        Body::ControlGrant(v) => (Type::Grant, Some(v.id)),
        Body::LeaderAssignment(_) => (Type::Leader, None),
        Body::StandbyAssignment(v) => (Type::Standby, Some(v.id)),
        Body::DistributorAssignment(v) => (Type::Distributor, Some(v.id)),
        Body::CustodyEntitlement(v) => (Type::Entitlement, Some(v.id)),
        Body::RootSigning(_) => (Type::Signing, None),
        Body::RecoveryPolicy(_) => (Type::Recovery, None),
        Body::VerificationPolicy(_) => (Type::Verification, None),
        Body::ClusterIdentity(_) => (Type::Identity, None),
    }
}

fn mutation_laws(mutation: &ControlMutation) -> Result<(), Error> {
    let header = &mutation.header;
    header_laws(header)?;
    hold(
        (header.kind == Kind::Delete) == mutation.body.is_none(),
        &law::CONTROL_CONTROL_MUTATION_PAYLOAD,
    )?;
    let Some(body) = &mutation.body else {
        return Ok(());
    };
    let (ty, key) = body_identity(body);
    hold(
        ty == header.entity_type,
        &law::CONTROL_CONTROL_MUTATION_MATCH_HEADER,
    )?;
    hold(
        key.is_none_or(|id| id == header.entity_id),
        &law::CONTROL_CONTROL_MUTATION_MATCH_KEY,
    )?;
    match body {
        Body::ControlPrincipal(v) => signing_key_laws(&v.keys.signing_key),
        Body::WrappingRecipient(v) => wrapping_key_laws(&v.wrapping_key),
        Body::ControlGrant(v) => grant_laws(v),
        Body::CustodyEntitlement(v) => entitlement_laws(v),
        Body::RootSigning(v) => root_signing_laws(v),
        Body::LeaderAssignment(_)
        | Body::StandbyAssignment(_)
        | Body::DistributorAssignment(_)
        | Body::RecoveryPolicy(_)
        | Body::VerificationPolicy(_)
        | Body::ClusterIdentity(_) => Ok(()),
    }
}

fn updates(changes: &ControlChanges, ty: Type) -> impl Iterator<Item = &ControlMutation> {
    changes
        .mutations
        .iter()
        .filter(move |m| m.header.entity_type == ty && m.header.kind == Kind::Update)
}

/// The update of `LeaderAssignment` in a decision.
pub fn leader_update(changes: &ControlChanges) -> Option<&LeaderAssignment> {
    updates(changes, Type::Leader).find_map(|m| match &m.body {
        Some(Body::LeaderAssignment(leader)) => Some(leader),
        _ => None,
    })
}

/// The last block of the leadership epoch that an accepted decision ends.
/// Present exactly when the decision updates `LeaderAssignment`, which
/// opens the next epoch.
pub fn resume_from(changes: &ControlChanges) -> Option<&BlockReference> {
    leader_update(changes)?.resume_from.as_ref()
}

fn rekeyed(changes: &ControlChanges, principal_id: u32) -> bool {
    updates(changes, Type::Principal).any(|m| m.header.entity_id == principal_id)
}

/// The value laws of `ControlChanges` and of everything it holds.
pub(crate) fn changes_laws(changes: &ControlChanges) -> Result<(), Error> {
    hold(
        changes.operation_id == ENTITY_WRITES,
        &law::CONTROL_CONTROL_CHANGES_OPERATION,
    )?;
    let mutations = &changes.mutations;
    hold(!mutations.is_empty(), &law::CONTROL_CONTROL_CHANGES_CHANGES)?;
    let mut targets = BTreeSet::new();
    for mutation in mutations {
        mutation_laws(mutation)?;
        hold(
            targets.insert((mutation.header.entity_type, mutation.header.entity_id)),
            &law::CONTROL_CONTROL_CHANGES_ONCE,
        )?;
    }
    let replacement = leader_update(changes).is_some_and(|v| rekeyed(changes, v.principal_id));
    hold(
        changes.effects.is_some() == replacement,
        &law::CONTROL_CONTROL_CHANGES_LEADER_REPLACEMENT,
    )
}

/// The laws of `LeaderAssignment` over a successor: it advances exactly when
/// the leader or the signing key of the leader changes.
pub(crate) fn leadership_laws(
    before: &ControlState,
    changes: &ControlChanges,
) -> Result<(), Error> {
    let outgoing = before.leader_assignment.value.principal_id;
    let signing_change = |id| {
        updates(changes,Type::Principal).any(|m| {
        matches!(&m.body, Some(Body::ControlPrincipal(p)) if p.id == id &&
            crate::principal(before,id).is_some_and(|old| old.keys.signing_key != p.keys.signing_key))
    })
    };
    match leader_update(changes) {
        Some(incoming) => hold(
            incoming.principal_id != outgoing || signing_change(incoming.principal_id),
            &law::CONTROL_LEADER_ASSIGNMENT_UPDATE_NEEDS_LEADER_CHANGE,
        ),
        None => hold(
            !signing_change(outgoing),
            &law::CONTROL_LEADER_ASSIGNMENT_LEADER_REKEY_NEEDS_UPDATE,
        ),
    }
}

trait Entry {
    type Value: Clone + PartialEq;
    fn new(version: EntityVersion, value: Self::Value) -> Self;
    fn value(&self) -> &Self::Value;
    fn parts(&mut self) -> (&mut EntityVersion, &mut Self::Value);
}

macro_rules! entry {
    ($($Entry:ident: $Value:ident,)*) => {$(
        impl Entry for $Entry {
            type Value = datamodel::control::$Value;
            fn new(version: EntityVersion, value: Self::Value) -> Self {
                Self { version, value }
            }
            fn value(&self) -> &Self::Value {
                &self.value
            }
            fn parts(&mut self) -> (&mut EntityVersion, &mut Self::Value) {
                (&mut self.version, &mut self.value)
            }
        }
    )*};
}

entry!(
    PrincipalEntry: ControlPrincipal,
    RecipientEntry: WrappingRecipient,
    GrantEntry: ControlGrant,
    LeaderEntry: LeaderAssignment,
    StandbyEntry: StandbyAssignment,
    DistributorEntry: DistributorAssignment,
    EntitlementEntry: CustodyEntitlement,
    SigningEntry: RootSigning,
    RecoveryEntry: RecoveryPolicy,
    VerificationEntry: VerificationPolicy,
    IdentityEntry: ClusterIdentity,
);

trait Keyed {
    fn id(&self) -> u32;
}

macro_rules! keyed {
    ($($Value:ident,)*) => {$(
        impl Keyed for $Value {
            fn id(&self) -> u32 {
                self.id
            }
        }
    )*};
}

keyed!(
    ControlPrincipal,
    WrappingRecipient,
    ControlGrant,
    StandbyAssignment,
    DistributorAssignment,
    CustodyEntitlement,
);

fn advance(version: &mut EntityVersion, header: &ControlMutationHeader) -> Result<(), Error> {
    hold(
        version.0.checked_add(1) == Some(header.version.0),
        &law::CONTROL_APPLICATION_CHANGE_NEEDS_NEXT_VERSION,
    )?;
    *version = header.version;
    Ok(())
}

/// Applies one mutation of an allocated type. Returns the entity as it was
/// before an update or delete.
fn allocated<E: Entry>(
    list: &mut Vec<E>,
    last: &mut u32,
    header: &ControlMutationHeader,
    body: Option<&E::Value>,
) -> Result<Option<E::Value>, Error>
where
    E::Value: Keyed,
{
    if header.kind == Kind::Create {
        hold(
            last.checked_add(1) == Some(header.entity_id),
            &law::CONTROL_APPLICATION_CREATE_NEEDS_NEXT_ID,
        )?;
        *last = header.entity_id;
        let value = body.expect("a create has a body").clone();
        list.push(E::new(header.version, value));
        return Ok(None);
    }
    let live = list
        .iter()
        .position(|entry| entry.value().id() == header.entity_id);
    let Some(at) = live else {
        return Err(Error::Law(
            &law::CONTROL_APPLICATION_CHANGE_NEEDS_LIVE_ENTITY,
        ));
    };
    let (version, value) = list[at].parts();
    advance(version, header)?;
    match body {
        Some(body) => {
            hold(value != body, &law::CONTROL_APPLICATION_UPDATE_NEEDS_CHANGE)?;
            Ok(Some(std::mem::replace(value, body.clone())))
        }
        None => Ok(Some(list.remove(at).value().clone())),
    }
}

/// Applies one mutation of a singleton that the state holds. Returns the
/// entity as it was.
fn single<E: Entry>(
    entry: &mut E,
    header: &ControlMutationHeader,
    body: Option<&E::Value>,
) -> Result<E::Value, Error> {
    hold(
        header.kind != Kind::Create,
        &law::CONTROL_APPLICATION_CREATE_NEEDS_ABSENT_SINGLETON,
    )?;
    let (version, value) = entry.parts();
    advance(version, header)?;
    let body = body.expect("the update of a singleton has a body");
    hold(value != body, &law::CONTROL_APPLICATION_UPDATE_NEEDS_CHANGE)?;
    Ok(std::mem::replace(value, body.clone()))
}

fn fixed_principal(
    before: Option<u32>,
    after: Option<u32>,
    law: &'static Law,
) -> Result<(), Error> {
    match (before, after) {
        (Some(before), Some(after)) => hold(before == after, law),
        _ => Ok(()),
    }
}

macro_rules! body {
    ($mutation:expr, $Arm:ident) => {
        match &$mutation.body {
            Some(Body::$Arm(value)) => Some(value),
            _ => None,
        }
    };
}

/// Applies one mutation whose value laws hold.
pub(crate) fn step(state: &mut ControlState, mutation: &ControlMutation) -> Result<(), Error> {
    let header = &mutation.header;
    let last = &mut state.last_allocated;
    match header.entity_type {
        Type::Principal => {
            let body = body!(mutation, ControlPrincipal);
            allocated(&mut state.principals, &mut last.principal, header, body).map(drop)
        }
        Type::Recipient => {
            let body = body!(mutation, WrappingRecipient);
            let list = &mut state.wrapping_recipients;
            allocated(list, &mut last.wrapping_recipient, header, body).map(drop)
        }
        Type::Grant => {
            let body = body!(mutation, ControlGrant);
            let before = allocated(&mut state.grants, &mut last.grant, header, body)?;
            fixed_principal(
                before.map(|v| v.principal_id),
                body.map(|v| v.principal_id),
                &law::CONTROL_CONTROL_GRANT_FIXED_PRINCIPAL,
            )
        }
        Type::Standby => {
            let body = body!(mutation, StandbyAssignment);
            let list = &mut state.standby_assignments;
            allocated(list, &mut last.standby_assignment, header, body).map(drop)
        }
        Type::Distributor => {
            let body = body!(mutation, DistributorAssignment);
            let list = &mut state.distributor_assignments;
            allocated(list, &mut last.distributor_assignment, header, body).map(drop)
        }
        Type::Entitlement => {
            let body = body!(mutation, CustodyEntitlement);
            let list = &mut state.custody_entitlements;
            let before = allocated(list, &mut last.custody_entitlement, header, body)?;
            fixed_principal(
                before.map(|v| v.principal_id),
                body.map(|v| v.principal_id),
                &law::CONTROL_CUSTODY_ENTITLEMENT_FIXED_PRINCIPAL,
            )
        }
        Type::Leader => {
            let body = body!(mutation, LeaderAssignment);
            single(&mut state.leader_assignment, header, body)?;
            hold(
                state.leader_assignment.value.resume_from.is_some(),
                &law::CONTROL_LEADER_ASSIGNMENT_LATER_EPOCH,
            )
        }
        Type::Signing => {
            let body = body!(mutation, RootSigning);
            single(&mut state.root_signing, header, body).map(drop)
        }
        Type::Recovery => {
            let body = body!(mutation, RecoveryPolicy);
            single(&mut state.recovery_policy, header, body).map(drop)
        }
        Type::Verification => {
            let body = body!(mutation, VerificationPolicy);
            single(&mut state.verification, header, body).map(drop)
        }
        Type::Identity => {
            let body = body!(mutation, ClusterIdentity);
            let before = single(&mut state.cluster_identity, header, body)?;
            hold(
                state.cluster_identity.value.nonce == before.nonce,
                &law::CONTROL_CLUSTER_IDENTITY_FIXED_NONCE,
            )
        }
    }
}

macro_rules! founding {
    ($changes:expr, $Arm:ident) => {
        $changes
            .mutations
            .iter()
            .find_map(|mutation| body!(mutation, $Arm))
            .ok_or(Error::Law(&law::CONTROL_APPLICATION_FOUNDING))?
            .clone()
    };
}

/// Applies the first decision, whose value laws hold, to the empty state.
pub(crate) fn found(changes: &ControlChanges) -> Result<ControlState, Error> {
    let version = EntityVersion(1);
    let mut state = ControlState {
        principals: Vec::new(),
        root_signing: SigningEntry {
            version,
            value: founding!(changes, RootSigning),
        },
        grants: Vec::new(),
        leader_assignment: LeaderEntry {
            version,
            value: founding!(changes, LeaderAssignment),
        },
        wrapping_recipients: Vec::new(),
        recovery_policy: RecoveryEntry {
            version,
            value: founding!(changes, RecoveryPolicy),
        },
        custody_entitlements: Vec::new(),
        distributor_assignments: Vec::new(),
        verification: VerificationEntry {
            version,
            value: founding!(changes, VerificationPolicy),
        },
        cluster_identity: IdentityEntry {
            version,
            value: founding!(changes, ClusterIdentity),
        },
        standby_assignments: Vec::new(),
        last_allocated: AllocationCounters::default(),
    };
    for mutation in &changes.mutations {
        if singleton(mutation.header.entity_type) {
            hold(
                mutation.header.kind == Kind::Create,
                &law::CONTROL_APPLICATION_CHANGE_NEEDS_LIVE_ENTITY,
            )?;
        } else {
            step(&mut state, mutation)?;
        }
    }
    hold(
        state.leader_assignment.value.resume_from.is_none(),
        &law::CONTROL_LEADER_ASSIGNMENT_FIRST_EPOCH,
    )?;
    Ok(state)
}

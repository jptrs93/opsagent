//! What the rest of the system asks of a control state. A policy is a plain
//! field: `state.verification.value`, `state.root_signing.value`,
//! `state.cluster_identity.value.cluster_ca_fingerprint`.
use datamodel::control::{
    ControlGrant, ControlPrincipal, ControlState, CustodyEntitlementSelectors as Selector,
    CustodyScopeIdKind as Scope, EntitlementEntry, RecipientEntry, SigningKey, StandbyEntry,
};

pub fn principal(state: &ControlState, id: u32) -> Option<&ControlPrincipal> {
    let entry = state.principals.iter().find(|e| e.value.id == id)?;
    Some(&entry.value)
}

pub fn principal_by_key<'a>(
    state: &'a ControlState,
    key: &SigningKey,
) -> Option<&'a ControlPrincipal> {
    let entry = state
        .principals
        .iter()
        .find(|e| e.value.signing_key == *key)?;
    Some(&entry.value)
}

fn named(state: &ControlState, id: u32) -> &ControlPrincipal {
    principal(state, id).expect("a control state names live principals")
}

pub fn leader(state: &ControlState) -> &ControlPrincipal {
    named(state, state.leader_assignment.value.principal_id)
}

/// The leadership epoch: the version of `LeaderAssignment`.
pub fn leadership_epoch(state: &ControlState) -> u32 {
    state.leader_assignment.version.0
}

pub fn standbys(state: &ControlState) -> impl Iterator<Item = &ControlPrincipal> {
    state
        .standby_assignments
        .iter()
        .map(|e| named(state, e.value.principal_id))
}

pub fn standby_assignment(state: &ControlState, principal_id: u32) -> Option<&StandbyEntry> {
    state
        .standby_assignments
        .iter()
        .find(|e| e.value.principal_id == principal_id)
}

/// True for the leader and for each standby.
pub fn is_member(state: &ControlState, principal_id: u32) -> bool {
    state.leader_assignment.value.principal_id == principal_id
        || standby_assignment(state, principal_id).is_some()
}

pub fn is_distributor(state: &ControlState, principal_id: u32) -> bool {
    state
        .distributor_assignments
        .iter()
        .any(|e| e.value.principal_id == principal_id)
}

pub fn grant(state: &ControlState, principal_id: u32) -> Option<&ControlGrant> {
    let entry = state
        .grants
        .iter()
        .find(|e| e.value.principal_id == principal_id)?;
    Some(&entry.value)
}

pub fn entitlement(state: &ControlState, principal_id: u32) -> Option<&EntitlementEntry> {
    state
        .custody_entitlements
        .iter()
        .find(|e| e.value.principal_id == principal_id)
}

/// True when one of the selectors covers the scope. No selector covers the
/// leader scope.
pub fn covers(selectors: &[Selector], scope: &Scope) -> bool {
    selectors.iter().any(|selector| match selector {
        Selector::AllSpaces(_) => matches!(scope, Scope::SpaceScope(_)),
        Selector::ExactScope(exact) => exact.scope.kind == *scope,
    })
}

/// True when the principal may hold the keys of the scope, in every
/// retained epoch. The leader scope belongs to the leader and the standbys.
pub fn may_hold(state: &ControlState, principal_id: u32, scope: &Scope) -> bool {
    match scope {
        Scope::LeaderScope(_) => is_member(state, principal_id),
        scope => {
            entitlement(state, principal_id).is_some_and(|e| covers(&e.value.selectors, scope))
        }
    }
}

/// The signers of the root, in the order of `RootSigning`.
pub fn root_signers(state: &ControlState) -> impl Iterator<Item = &ControlPrincipal> {
    state
        .root_signing
        .value
        .signers
        .iter()
        .map(|id| named(state, *id))
}

fn recipient(state: &ControlState, id: u32) -> &RecipientEntry {
    state
        .wrapping_recipients
        .iter()
        .find(|e| e.value.id == id)
        .expect("a control state has the recipients of its recovery policy")
}

/// The recipient of the recovery copies of custodial keys. A recovery copy
/// names its ID and its version.
pub fn custody_recipient(state: &ControlState) -> &RecipientEntry {
    recipient(state, state.recovery_policy.value.custody)
}

/// The recipient of the recovery copies of guard keys.
pub fn guard_recipient(state: &ControlState) -> &RecipientEntry {
    recipient(state, state.recovery_policy.value.guard)
}

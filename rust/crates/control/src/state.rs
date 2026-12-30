//! The entity laws and the state laws of a control state.
use crate::apply::{
    distinct, entitlement_laws, grant_laws, root_signing_laws, signing_key_laws, wrapping_key_laws,
};
use crate::query::principal;
use crate::{Error, hold};
use datamodel::control::{ControlState, EntityVersion, SignatureScheme, WrappingScheme};
use datamodel::laws as law;
use datamodel::laws::Law;

fn one_per_principal(
    principals: impl Iterator<Item = u32>,
    law: &'static Law,
) -> Result<(), Error> {
    hold(distinct(&principals.collect::<Vec<_>>()), law)
}

fn live(
    state: &ControlState,
    mut principals: impl Iterator<Item = u32>,
    law: &'static Law,
) -> Result<(), Error> {
    hold(principals.all(|id| principal(state, id).is_some()), law)
}

/// The laws that every result of a decision is checked against.
pub(crate) fn laws(state: &ControlState) -> Result<(), Error> {
    let grants = || state.grants.iter().map(|e| e.value.principal_id);
    let standbys = || {
        state
            .standby_assignments
            .iter()
            .map(|e| e.value.principal_id)
    };
    let distributors = || {
        state
            .distributor_assignments
            .iter()
            .map(|e| e.value.principal_id)
    };
    let entitlements = || {
        state
            .custody_entitlements
            .iter()
            .map(|e| e.value.principal_id)
    };
    let leader = state.leader_assignment.value.principal_id;
    one_per_principal(grants(), &law::CONTROL_CONTROL_GRANT_ONE_PER_PRINCIPAL)?;
    one_per_principal(
        standbys(),
        &law::CONTROL_STANDBY_ASSIGNMENT_ONE_PER_PRINCIPAL,
    )?;
    one_per_principal(
        distributors(),
        &law::CONTROL_DISTRIBUTOR_ASSIGNMENT_ONE_PER_PRINCIPAL,
    )?;
    one_per_principal(
        entitlements(),
        &law::CONTROL_CUSTODY_ENTITLEMENT_ONE_PER_PRINCIPAL,
    )?;
    let keys: Vec<_> = state
        .principals
        .iter()
        .map(|e| &e.value.keys.signing_key)
        .collect();
    let pins: Vec<_> = state
        .principals
        .iter()
        .filter_map(|p| p.value.keys.tls_key_fingerprint)
        .collect();
    hold(
        !pins.contains(&[0; 32]) && distinct(&pins),
        &law::CONTROL_CONTROL_STATE_DISTINCT_KEYS,
    )?;
    hold(distinct(&keys), &law::CONTROL_CONTROL_STATE_DISTINCT_KEYS)?;
    live(
        state,
        [leader].into_iter(),
        &law::CONTROL_CONTROL_STATE_LEADER,
    )?;
    live(
        state,
        standbys(),
        &law::CONTROL_CONTROL_STATE_STANDBY_PRINCIPALS,
    )?;
    hold(
        standbys().all(|id| id != leader),
        &law::CONTROL_CONTROL_STATE_STANDBY_NOT_LEADER,
    )?;
    let signers = state.root_signing.value.signers.iter().copied();
    live(state, signers, &law::CONTROL_CONTROL_STATE_ROOT_SIGNERS)?;
    live(
        state,
        grants(),
        &law::CONTROL_CONTROL_STATE_GRANT_PRINCIPALS,
    )?;
    live(
        state,
        entitlements(),
        &law::CONTROL_CONTROL_STATE_ENTITLEMENT_PRINCIPALS,
    )?;
    live(
        state,
        distributors(),
        &law::CONTROL_CONTROL_STATE_DISTRIBUTOR_PRINCIPALS,
    )?;
    let recipient = |id: u32, scheme: WrappingScheme| {
        state
            .wrapping_recipients
            .iter()
            .any(|e| e.value.id == id && e.value.wrapping_key.scheme == scheme)
    };
    let policy = &state.recovery_policy.value;
    hold(
        recipient(policy.custody, WrappingScheme::HpkeX25519),
        &law::CONTROL_CONTROL_STATE_CUSTODY_RECIPIENT,
    )?;
    hold(
        recipient(policy.guard, WrappingScheme::MlKem768X25519),
        &law::CONTROL_CONTROL_STATE_GUARD_RECIPIENT,
    )?;
    hold(
        [leader]
            .into_iter()
            .chain(standbys())
            .chain(distributors())
            .all(|id| principal(state, id).is_some_and(|p| p.keys.tls_key_fingerprint.is_some())),
        &law::CONTROL_CONTROL_STATE_OPERATIONAL_KEYS,
    )?;
    hold(
        [leader]
            .into_iter()
            .chain(standbys())
            .chain(distributors())
            .chain(entitlements())
            .all(|id| {
                principal(state, id)
                    .is_some_and(|p| p.keys.signing_key.scheme == SignatureScheme::Ed25519)
            }),
        &law::CONTROL_CONTROL_STATE_OPERATIONAL_KEYS,
    )
}

fn ordered(ids: impl Iterator<Item = u32>, last: u32) -> Result<(), Error> {
    let mut previous = 0;
    for id in ids {
        hold(id > previous, &law::CONTROL_CONTROL_STATE_ORDERED)?;
        hold(id <= last, &law::CONTROL_CONTROL_STATE_ALLOCATED)?;
        previous = id;
    }
    Ok(())
}

fn positive(versions: impl IntoIterator<Item = EntityVersion>) -> Result<(), Error> {
    hold(
        versions.into_iter().all(|version| version.0 >= 1),
        &law::CONTROL_ENTITY_VERSION_POSITIVE,
    )
}

/// The laws of a state that replay did not produce: those that replay
/// keeps by construction, then the laws of every result.
pub(crate) fn materialised_laws(state: &ControlState) -> Result<(), Error> {
    let last = &state.last_allocated;
    ordered(state.principals.iter().map(|e| e.value.id), last.principal)?;
    ordered(
        state.wrapping_recipients.iter().map(|e| e.value.id),
        last.wrapping_recipient,
    )?;
    ordered(state.grants.iter().map(|e| e.value.id), last.grant)?;
    ordered(
        state.standby_assignments.iter().map(|e| e.value.id),
        last.standby_assignment,
    )?;
    ordered(
        state.distributor_assignments.iter().map(|e| e.value.id),
        last.distributor_assignment,
    )?;
    ordered(
        state.custody_entitlements.iter().map(|e| e.value.id),
        last.custody_entitlement,
    )?;
    positive(state.principals.iter().map(|e| e.version))?;
    positive(state.wrapping_recipients.iter().map(|e| e.version))?;
    positive(state.grants.iter().map(|e| e.version))?;
    positive(state.standby_assignments.iter().map(|e| e.version))?;
    positive(state.distributor_assignments.iter().map(|e| e.version))?;
    positive(state.custody_entitlements.iter().map(|e| e.version))?;
    positive([
        state.root_signing.version,
        state.leader_assignment.version,
        state.recovery_policy.version,
        state.verification.version,
        state.cluster_identity.version,
    ])?;
    for entry in &state.principals {
        signing_key_laws(&entry.value.keys.signing_key)?;
    }
    for entry in &state.wrapping_recipients {
        wrapping_key_laws(&entry.value.wrapping_key)?;
    }
    for entry in &state.grants {
        grant_laws(&entry.value)?;
    }
    for entry in &state.custody_entitlements {
        entitlement_laws(&entry.value)?;
    }
    root_signing_laws(&state.root_signing.value)?;
    laws(state)
}

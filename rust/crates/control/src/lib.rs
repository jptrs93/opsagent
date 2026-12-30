//! Replay of the control sequence: the decisions of a cluster about its own
//! authority, checked without any operational entity. See README.md.
mod apply;
mod authorise;
mod checkpoint;
mod decision;
mod digest;
mod history;
pub mod law;
mod query;
pub mod sequence;
mod state;
mod summary;
#[cfg(test)]
mod tests;

pub use apply::{leader_update, resume_from};
pub use authorise::{Outstanding, changes_root, outstanding};
pub use checkpoint::{checkpoint, resume};
pub use decision::{Decision, Founding};
pub use digest::{
    checkpoint_digest, control_head, effects_commitment, root_bundle_digest, state_hash,
};
pub use query::{
    Leadership, Responsibilities, covers, custody_recipient, entitlement, grant, guard_recipient,
    has_participant_role, is_distributor, is_member, leader, leadership_epoch, may_hold, principal,
    principal_by_key, responsibilities, responsibilities_by_key, root_signers, standby_assignment,
    standbys,
};
pub use summary::{EntitlementLoss, Transition, transition};

use datamodel::control::{
    ControlChanges, ControlHistory, ControlSignature, ControlState, SigningKey,
};
use datamodel::laws::{AccessLaw, Law};
use std::fmt;

/// Why a decision is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Law(&'static Law),
    Access(&'static AccessLaw),
    /// The decision does not follow this position: its sequence number is
    /// not the next one. The proposer prepares it again on the current head.
    Stale,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Law(law) => write!(f, "{} ({})", law.name, law.written),
            Error::Access(law) => write!(f, "{} ({})", law.name, law.written),
            Error::Stale => f.write_str("the control head has advanced"),
        }
    }
}

impl std::error::Error for Error {}

fn hold(holds: bool, law: &'static Law) -> Result<(), Error> {
    if holds { Ok(()) } else { Err(Error::Law(law)) }
}

fn permit(holds: bool, law: &'static AccessLaw) -> Result<(), Error> {
    if holds {
        Ok(())
    } else {
        Err(Error::Access(law))
    }
}

/// A verified position of the control sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    /// The control head at sequence 1.
    pub cluster_id: [u8; 32],
    pub control_seq: u32,
    pub control_head: [u8; 32],
    pub state: ControlState,
    pub history: ControlHistory,
}

/// The result of a decision that nothing has authorised yet. Each signer
/// signs `control_head`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub control_seq: u32,
    pub control_head: [u8; 32],
    pub state: ControlState,
    pub history: ControlHistory,
}

/// Applies a founding decision to the empty state. The head that results is
/// the cluster ID.
pub fn genesis(
    changes: &ControlChanges,
    signatures: &[ControlSignature],
) -> Result<Verified, Error> {
    hold(signatures.is_empty(), &law::CONTROL_WRITE_UNSIGNED_GENESIS)?;
    apply::changes_laws(changes)?;
    let state = apply::found(changes)?;
    state::laws(&state)?;
    let history = history::found(&state);
    let head = control_head(&[0; 32], 1, changes, &state_hash(&state));
    Ok(Verified {
        cluster_id: head,
        control_seq: 1,
        control_head: head,
        state,
        history,
    })
}

/// Applies a founding decision and compares its head with the cluster ID
/// that the verifier obtained apart from the history.
pub fn genesis_pinned(
    changes: &ControlChanges,
    signatures: &[ControlSignature],
    cluster_id: &[u8; 32],
) -> Result<Verified, Error> {
    let founded = genesis(changes, signatures)?;
    hold(
        founded.cluster_id == *cluster_id,
        &law::CONTROL_WRITE_COMMITMENT,
    )?;
    Ok(founded)
}

/// Applies the changes of the next decision without its signatures: every
/// law of the changes, of the state that results and of its history.
pub fn prepare(previous: &Verified, changes: &ControlChanges) -> Result<Candidate, Error> {
    apply::changes_laws(changes)?;
    let Some(control_seq) = previous.control_seq.checked_add(1) else {
        return Err(Error::Law(
            &datamodel::laws::CONTROL_APPLICATION_CHANGE_NEEDS_NEXT_VERSION,
        ));
    };
    let mut state = previous.state.clone();
    for mutation in &changes.mutations {
        apply::step(&mut state, mutation)?;
    }
    apply::leadership_laws(&previous.state, changes)?;
    state::laws(&state)?;
    let history = history::advance(&previous.history, &previous.state, &state)?;
    let control_head = control_head(
        &previous.control_head,
        control_seq,
        changes,
        &state_hash(&state),
    );
    Ok(Candidate {
        control_seq,
        control_head,
        state,
        history,
    })
}

/// Accepts the decision that follows a position. `control_seq` is the
/// version that the write of `ControlWrite` states. `verify` checks one
/// signature over a control head under a signing key and its scheme.
pub fn accept(
    previous: &Verified,
    control_seq: u32,
    changes: &ControlChanges,
    signatures: &[ControlSignature],
    verify: impl Fn(&SigningKey, &[u8; 32], &[u8]) -> bool,
) -> Result<Verified, Error> {
    if previous.control_seq.checked_add(1) != Some(control_seq) {
        return Err(Error::Stale);
    }
    authorise::write_laws(changes, signatures)?;
    let candidate = prepare(previous, changes)?;
    authorise::authorise(
        &previous.state,
        &candidate.state,
        changes,
        &candidate.control_head,
        signatures,
        verify,
    )?;
    Ok(Verified {
        cluster_id: previous.cluster_id,
        control_seq,
        control_head: candidate.control_head,
        state: candidate.state,
        history: candidate.history,
    })
}

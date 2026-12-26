use crate::{Error, Verified, checkpoint_digest, history, hold, state};
use datamodel::control::{BlockReference, ControlCheckpoint, EntityVersion};
use datamodel::laws as law;

/// The checkpoint of a position. `block` is the accepted block that holds
/// the decision of the position, or a later block before the next decision.
pub fn checkpoint(position: &Verified, block: BlockReference) -> ControlCheckpoint {
    ControlCheckpoint {
        cluster_id: position.cluster_id,
        control_seq: EntityVersion(position.control_seq),
        control_head_hash: position.control_head,
        block,
        state: position.state.clone(),
        history: position.history.clone(),
    }
}

/// The position of a checkpoint whose digest the participant pinned. Replay
/// continues from it as from the same position reached from genesis.
pub fn resume(checkpoint: ControlCheckpoint, digest: &[u8; 32]) -> Result<Verified, Error> {
    hold(
        checkpoint_digest(&checkpoint) == *digest,
        &law::CONTROL_CONTROL_CHECKPOINT_PINNED,
    )?;
    hold(
        checkpoint.control_seq.0 >= 1,
        &law::CONTROL_ENTITY_VERSION_POSITIVE,
    )?;
    hold(
        checkpoint.control_seq.0 != 1 || checkpoint.control_head_hash == checkpoint.cluster_id,
        &law::CONTROL_CONTROL_CHECKPOINT_FOUNDING_HEAD,
    )?;
    state::materialised_laws(&checkpoint.state)?;
    history::materialised_laws(&checkpoint.state, &checkpoint.history)?;
    Ok(Verified {
        cluster_id: checkpoint.cluster_id,
        control_seq: checkpoint.control_seq.0,
        control_head: checkpoint.control_head_hash,
        state: checkpoint.state,
        history: checkpoint.history,
    })
}

use datamodel::Record;
use datamodel::control::{ControlChanges, ControlCheckpoint, ControlState};
use datamodel::entities::core::RootBundle;
use sha2::{Digest, Sha256};

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

pub fn state_hash(state: &ControlState) -> [u8; 32] {
    hash(&[b"OpenDeploy/control-state/v1", &state.encoded()])
}

/// What every signer of a decision signs. `previous` is the head of the
/// decision before it, or 32 zero bytes at sequence 1.
pub fn control_head(
    previous: &[u8; 32],
    control_seq: u32,
    changes: &ControlChanges,
    state_hash: &[u8; 32],
) -> [u8; 32] {
    hash(&[
        b"OpenDeploy/control/v2",
        previous,
        &control_seq.to_be_bytes(),
        &changes.encoded(),
        state_hash,
    ])
}

pub fn checkpoint_digest(checkpoint: &ControlCheckpoint) -> [u8; 32] {
    hash(&[b"OpenDeploy/control-checkpoint/v1", &checkpoint.encoded()])
}

/// What each signer of a root bundle signs.
pub fn root_bundle_digest(bundle: &RootBundle) -> [u8; 32] {
    hash(&[b"OpenDeploy/root-bundle/v2", &bundle.encoded()])
}

/// The value of `ControlChanges.effects`, from the accepted hash of each
/// operational mutation that follows the `ControlWrite` mutation in the
/// outer write, in order.
pub fn effects_commitment(mutations: &[[u8; 32]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"OpenDeploy/control-effects/v1");
    hash.update((mutations.len() as u64).to_be_bytes());
    for mutation in mutations {
        hash.update(mutation);
    }
    hash.finalize().into()
}

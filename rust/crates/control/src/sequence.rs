//! Replay of a received sequence, either from its anchor or against an
//! accepted prefix. Only the caller knows where accepted writes are stored.
use crate::{Verified, accept, genesis, genesis_pinned, resume};
use datamodel::{
    Record,
    control::SigningKey,
    wire::{CheckpointPin, ControlSequence},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub fn position(at: &Verified) -> datamodel::protocols::ControlPosition {
    datamodel::protocols::ControlPosition {
        control_seq: datamodel::control::EntityVersion(at.control_seq),
        control_head: at.control_head,
    }
}

/// A paged response must start exactly where the query left off. Other
/// sources (such as independent block replay) may legally overlap.
pub fn check_page(
    query: &datamodel::protocols::ControlQuery,
    page: &datamodel::protocols::ClusterBootstrap,
) -> Result<()> {
    let sequence = &page.control;
    let after = match (&query.after, &query.checkpoint, &sequence.checkpoint) {
        (Some(position), None, None) => position.control_seq.0,
        (None, Some(pin), Some(_)) => pin.control_seq.0,
        (None, None, None) => 0,
        _ => return Err("unexpected control anchor".into()),
    };
    if after.checked_add(1) != Some(sequence.first.0) || page.more && sequence.writes.is_empty() {
        return Err("invalid control page".into());
    }
    Ok(())
}

/// A complete sequence starts at genesis or at the exact pinned checkpoint.
/// The caller sees the anchor and each position reached from it.
pub fn verify(
    cluster: Option<&[u8; 32]>,
    pin: Option<&CheckpointPin>,
    sequence: &ControlSequence,
    signature: impl Fn(&SigningKey, &[u8; 32], &[u8]) -> bool,
    reached: impl FnMut(&Verified),
) -> Result<Verified> {
    receive(
        cluster,
        pin,
        sequence,
        None,
        |_| unreachable!(),
        signature,
        reached,
    )
}

/// A delta can overlap an accepted prefix. Compare every repeated write
/// with its canonical bytes and verify only the suffix. The position never
/// moves backwards, even if an independent replay is still catching up.
pub fn receive(
    cluster: Option<&[u8; 32]>,
    pin: Option<&CheckpointPin>,
    sequence: &ControlSequence,
    accepted: Option<Verified>,
    mut stored: impl FnMut(u32) -> Result<Option<Vec<u8>>>,
    signature: impl Fn(&SigningKey, &[u8; 32], &[u8]) -> bool,
    mut reached: impl FnMut(&Verified),
) -> Result<Verified> {
    let first = sequence.first.0;
    if first == 0 || sequence.writes.len() > (u32::MAX - first) as usize + 1 {
        return Err("invalid control sequence range".into());
    }
    let mut writes = sequence.writes.iter().zip(first..=u32::MAX);
    let anchor = if let Some(checkpoint) = &sequence.checkpoint {
        let pin = pin.ok_or("control sequence starts at a checkpoint that is not pinned")?;
        let at = resume(checkpoint.clone(), &pin.digest)?;
        if at.control_seq != pin.control_seq.0 {
            return Err("control checkpoint is not at the pinned sequence number".into());
        }
        if at.control_seq.checked_add(1) != Some(first) {
            return Err("control sequence does not immediately follow its checkpoint".into());
        }
        if cluster.is_some_and(|id| *id != at.cluster_id) {
            return Err("the pinned checkpoint is of another cluster".into());
        }
        Some(at)
    } else {
        None
    };

    let mut position = match (accepted, anchor) {
        (Some(position), _) => position,
        (None, Some(at)) => at,
        (None, None) => {
            if pin.is_some() {
                return Err("control sequence does not start at the pinned checkpoint".into());
            }
            let (founding, seq) = writes.next().ok_or("the control sequence is empty")?;
            if seq != 1 {
                return Err("control sequence does not start at genesis".into());
            }
            match cluster {
                Some(id) => genesis_pinned(&founding.changes, &founding.signatures, id)?,
                None => genesis(&founding.changes, &founding.signatures)?,
            }
        }
    };
    if first > position.control_seq.saturating_add(1) {
        return Err("control history gap".into());
    }
    reached(&position);
    for (write, seq) in writes {
        if seq <= position.control_seq {
            match stored(seq)? {
                Some(bytes) if bytes == write.encoded() => continue,
                Some(_) => return Err("conflicting control history".into()),
                None => return Err("missing accepted control write".into()),
            }
        }
        position = accept(
            &position,
            seq,
            &write.changes,
            &write.signatures,
            &signature,
        )?;
        reached(&position);
    }
    Ok(position)
}

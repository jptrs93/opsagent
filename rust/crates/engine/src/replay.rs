//! Reproduce accepted events without re-running producers or appending to
//! the log. Signature verification belongs to the owner of the tenant log.
use crate::{Engine, Entity, Error, Result, delta::Delta, series};
use datamodel::{
    block::{Block, Mutation, MutationKind, WriteEvent},
    block_codec::decode_block,
    entities::core::SchedulingPlacement,
};

impl Engine {
    /// Rebuild a new state file from an authenticated log starting at
    /// genesis. The returned file has a durable root at the end of the log.
    pub fn rebuild<'a>(
        path: impl AsRef<std::path::Path>,
        page: matstate::PageSize,
        log: impl IntoIterator<Item = &'a Block>,
    ) -> Result<Self> {
        let mut engine = Self::create(path, page)?;
        engine.catch_up(log)?;
        engine.sync()?;
        Ok(engine)
    }

    /// Check the next block against this state without publishing it.
    pub fn verify_next(&mut self, block: &Block) -> Result<()> {
        self.reproduce(block, false)
    }

    /// Apply one authenticated block to this materialisation.
    pub fn replay(&mut self, block: &Block) -> Result<()> {
        self.reproduce(block, true)
    }

    pub fn replay_encoded(&mut self, bytes: &[u8]) -> Result<()> {
        self.replay(&decode_block(bytes)?)
    }

    /// A log starting at the durable head (inclusive), or at genesis for
    /// an empty store. Check the anchor before advancing past it.
    pub fn catch_up<'a>(&mut self, log: impl IntoIterator<Item = &'a Block>) -> Result<usize> {
        let mut blocks = log.into_iter();
        if let Some(head) = self.head() {
            let anchor = blocks.next().ok_or(Error::Chain("missing log anchor"))?;
            if (anchor.block_seq, anchor.epoch, anchor.time, &anchor.seal)
                != (head.block_seq, head.epoch, head.time, &head.seal)
            {
                return Err(Error::Chain("log diverges from materialised head"));
            }
        }
        let mut count = 0;
        for block in blocks {
            self.replay(block)?;
            count += 1;
        }
        Ok(count)
    }

    /// Seal events as the next block of this materialisation, as the
    /// converter of another history states them. The authors and the laws
    /// of the events are not checked, and the block has no signature.
    pub fn restate(
        &mut self,
        epoch: u64,
        time: i64,
        core: &[WriteEvent],
        reported: &[WriteEvent],
    ) -> Result<Block> {
        assert!(
            !self.has_pending_writes(),
            "restate a block between blocks of this writer"
        );
        let mut open = self.open_block(epoch, time)?;
        for (stream, events) in [(false, core), (true, reported)] {
            for event in events {
                if event.mutations.is_empty() {
                    return Err(Error::Malformed);
                }
                let mut delta = Delta::default();
                for m in &event.mutations {
                    let value = decode(m, stream)?;
                    open.push(&mut delta, m.header.clone(), value)?;
                }
                open.replay_event(event, stream, delta);
            }
        }
        open.finish_restated()
    }

    fn reproduce(&mut self, block: &Block, apply: bool) -> Result<()> {
        assert!(
            !self.has_pending_writes(),
            "replay a block between blocks of this writer"
        );
        let mut open = self.open_block(block.epoch, block.time)?;
        if open.seq != block.block_seq.0 {
            return Err(Error::Chain("unexpected block sequence"));
        }
        for (reported, stream) in [(false, &block.core), (true, &block.reported)] {
            let Some(stream) = stream else { continue };
            if stream.events.is_empty() {
                return Err(Error::Malformed);
            }
            for event in &stream.events {
                if event.mutations.is_empty() {
                    return Err(Error::Malformed);
                }
                let mut delta = Delta::default();
                for m in &event.mutations {
                    let value = decode(m, reported)?;
                    open.push(&mut delta, m.header.clone(), value)?;
                }
                open.replay_event(event, reported, delta);
            }
        }
        open.finish_replay(block, apply)
    }
}

fn decode(m: &Mutation, reported: bool) -> Result<Option<Entity>> {
    let h = &m.header;
    if series::reported(h.entity_type) != reported
        || (h.kind == MutationKind::Clone) != (h.source_id != 0)
        || (h.kind == MutationKind::Delete) != m.body.payload.is_none()
    {
        return Err(Error::Malformed);
    }
    let Some(bytes) = &m.body.payload else {
        return Ok(None);
    };
    let v = Entity::decode(h.entity_type, bytes)?;
    if v.id() != h.entity_id {
        return Err(Error::Malformed);
    }
    // Indexing needs one placement node. Stored secrets contain
    // ciphertext only, including on recovery.
    match &v {
        Entity::Deployment(d) => {
            let SchedulingPlacement::DedicatedNodesScheduling(p) =
                &d.unredacted.scheduling.placement;
            if p.nodes.len() != 1 {
                return Err(Error::Malformed);
            }
        }
        Entity::Ingress(i) => {
            crate::validation::ingress::change(i, None).map_err(|_| Error::Malformed)?;
        }
        Entity::Secret(s) if s.redacted.value.is_some() || s.redacted.sealed.is_none() => {
            return Err(Error::Malformed);
        }
        _ => {}
    }
    Ok(Some(v))
}

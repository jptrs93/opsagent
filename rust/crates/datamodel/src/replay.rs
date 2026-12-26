//! Welcome selects the record type. The batch format selects its encoding.
use crate::{
    Record,
    block::Block,
    codec::Malformed,
    protocols::{BatchFormat, ReplayBatch},
    wire::CoreStreamFrame,
};

impl ReplayBatch {
    fn records<T: Record>(&self, after: u64) -> Result<Vec<T>, Malformed> {
        if after.checked_add(1) != Some(self.first) || self.through < self.first {
            return Err(Malformed);
        }
        match self.format {
            BatchFormat::Plain => Vec::<T>::decode(&self.data),
        }
    }

    /// The range describes scanned blocks. Genesis and the final checkpoint
    /// are explicit. The core verifier checks every gap against the history hash.
    pub fn redacted_frames(&self, after: u64) -> Result<Vec<CoreStreamFrame>, Malformed> {
        let frames = self.records::<CoreStreamFrame>(after)?;
        if after == 0 && frames.first().map(|f| f.block_seq) != Some(1) {
            return Err(Malformed);
        }
        let mut previous = after;
        for frame in &frames {
            if frame.block_seq <= previous {
                return Err(Malformed);
            }
            previous = frame.block_seq;
        }
        if previous != self.through {
            return Err(Malformed);
        }
        Ok(frames)
    }

    /// Full history includes every block in the declared range.
    pub fn full_blocks(&self, after: u64) -> Result<Vec<Block>, Malformed> {
        let blocks = self.records::<Block>(after)?;
        if blocks
            .iter()
            .map(|b| b.block_seq.0)
            .ne(self.first..=self.through)
        {
            return Err(Malformed);
        }
        Ok(blocks)
    }
}

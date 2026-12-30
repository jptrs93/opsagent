//! Wait for the member sessions that held a withdrawn route at publication.
use crate::ConnectionId;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
struct Drain {
    seq: u64,
    awaiting: BTreeSet<ConnectionId>,
}

#[derive(Debug, Default)]
pub(super) struct Tracker {
    waiting: BTreeMap<u64, Drain>,
    released: Vec<u64>,
}

impl Tracker {
    pub(super) fn ready(&self) -> bool {
        !self.released.is_empty()
    }

    pub(super) fn take_releases(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.released)
    }

    pub(super) fn retain(&mut self, engine: &engine::Engine) {
        let drains = &engine.indexes().drains;
        self.waiting
            .retain(|instance, _| drains.contains_key(instance));
        self.released
            .retain(|instance| drains.contains_key(instance));
    }

    pub(super) fn start(&mut self, instance: u64, seq: u64, awaiting: BTreeSet<ConnectionId>) {
        if awaiting.is_empty() {
            self.released.push(instance);
        } else {
            self.waiting.insert(instance, Drain { seq, awaiting });
        }
    }

    pub(super) fn clear(&mut self, session: ConnectionId, through: Option<u64>) {
        self.waiting.retain(|&instance, drain| {
            if through.is_none_or(|seq| drain.seq <= seq)
                && drain.awaiting.remove(&session)
                && drain.awaiting.is_empty()
            {
                self.released.push(instance);
                return false;
            }
            true
        });
    }
}

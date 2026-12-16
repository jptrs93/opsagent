use blocklog::TenantId;
use std::collections::{BTreeSet, HashMap, VecDeque};

/// A tenant either has a deadline, is runnable, or is idle / awaiting the log.
/// A runnable tenant checks its clock on entry, so it needs no separate timer.
#[derive(Debug)]
enum Scheduled {
    Ready,
    At(i64),
}

#[derive(Debug, Default)]
pub(super) struct Scheduler {
    ready: VecDeque<TenantId>,
    deadlines: BTreeSet<(i64, TenantId)>,
    scheduled: HashMap<TenantId, Scheduled>,
}

impl Scheduler {
    pub(super) fn ready(&mut self, id: TenantId) {
        match self.scheduled.insert(id, Scheduled::Ready) {
            Some(Scheduled::Ready) => return,
            Some(Scheduled::At(at)) => {
                self.deadlines.remove(&(at, id));
            }
            None => {}
        }
        self.ready.push_back(id);
    }

    pub(super) fn cancel(&mut self, id: TenantId) {
        match self.scheduled.remove(&id) {
            Some(Scheduled::Ready) => self.ready.retain(|t| *t != id),
            Some(Scheduled::At(at)) => {
                self.deadlines.remove(&(at, id));
            }
            None => {}
        }
    }

    pub(super) fn arm(&mut self, id: TenantId, at: Option<i64>) {
        match self.scheduled.get(&id) {
            Some(Scheduled::Ready) => return,
            Some(&Scheduled::At(previous)) => {
                if Some(previous) == at {
                    return;
                }
                self.deadlines.remove(&(previous, id));
                self.scheduled.remove(&id);
            }
            None => {}
        }
        if let Some(at) = at {
            self.scheduled.insert(id, Scheduled::At(at));
            self.deadlines.insert((at, id));
        }
    }

    pub(super) fn next_wakeup(&self) -> Option<i64> {
        self.deadlines.first().map(|&(at, _)| at)
    }

    pub(super) fn pop(&mut self, now: i64) -> Option<TenantId> {
        if let Some(&(at, id)) = self.deadlines.first()
            && at <= now
        {
            self.ready(id);
        }
        let id = self.ready.pop_front()?;
        self.scheduled.remove(&id);
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_timers_join_the_queue_once_and_requests_replace_future_timers() {
        let mut s = Scheduler::default();
        let (a, b) = ([1; 32], [2; 32]);
        s.arm(a, Some(100));
        s.arm(b, Some(200));
        assert_eq!(s.pop(99), None);
        s.ready(b);
        assert_eq!(s.pop(100), Some(b));
        s.ready(a);
        s.ready(b);
        assert_eq!(s.pop(101), Some(a));
        assert_eq!(s.pop(101), Some(b));
        assert_eq!(s.next_wakeup(), None);
        assert_eq!(s.pop(200), None);
    }
}

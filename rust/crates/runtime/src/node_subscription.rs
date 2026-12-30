//! The engine owns every cursor and hands snapshots to live publication.
//! A replay job only reads an authorized range of the already published log.
use crate::{
    ConnectionId, Incoming, Input, Message, Output, Reply, RequestId, router::EngineSender,
};
use blocklog::{Reader, TenantId};
use datamodel::{
    Record,
    block::Block,
    codec,
    protocols::{
        self as p,
        SubscriptionMode::{self, *},
    },
    wire::{ControlSequence, CoreStreamFrame},
};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, OnceLock, Weak},
};
use tokio::{runtime::Handle, sync::Semaphore};

const READ_BLOCKS: u64 = 64;
const READ_BYTES: usize = 1024 * 1024;
const TAIL_BYTES: usize = 4 * READ_BYTES;
pub(crate) const CREDIT_BYTES: usize = 4 * READ_BYTES;
// Leave space for unrelated replies in the shared tunnel.
const CREDIT_FRAMES: usize = crate::wire::RETURN_CAPACITY / 2;

#[derive(Debug)]
pub struct Delivery {
    pub(crate) charge: usize,
    pub(crate) credit: Option<crate::wire::DeliveryCredit>,
    pub data: Data,
}

pub enum Data {
    Connectivity(datamodel::wire::ClusterConnectivity),
    Replay(Arc<p::ReplayBatch>),
    CaughtUp(u64),
    Full(Arc<Block>),
    Projection(projection::NodeFrame),
    Core(Arc<CoreStreamFrame>),
    EntitySnapshot(p::EntityFrame),
    EntityUpdate(p::EntityFrame, Arc<CoreStreamFrame>),
}

impl std::fmt::Debug for Data {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connectivity(_) => f.write_str("Connectivity"),
            Self::Replay(b) => write!(f, "Replay({}..={})", b.first, b.through),
            Self::CaughtUp(h) => write!(f, "CaughtUp({h})"),
            Self::Full(b) => write!(f, "Full({})", b.block_seq.0),
            Self::Core(frame) => write!(f, "Core({})", frame.block_seq),
            Self::Projection(frame) => write!(f, "Projection({})", frame.block_seq),
            Self::EntitySnapshot(frame) => write!(f, "EntitySnapshot({})", frame.block_seq),
            Self::EntityUpdate(frame, _) => write!(f, "EntityUpdate({})", frame.block_seq),
        }
    }
}

impl Data {
    pub fn message(self) -> p::messages::ClusterSubscribe {
        use p::messages::ClusterSubscribe as C;
        match self {
            Self::Connectivity(routes) => C::Connectivity(routes),
            Self::Replay(b) => C::Replay(Arc::unwrap_or_clone(b)),
            Self::CaughtUp(h) => C::CaughtUp(h),
            Self::Full(b) => C::Full(b),
            Self::Projection(f) if f.snapshot => C::Snapshot(f.into()),
            Self::Projection(f) => C::Update(f.into()),
            Self::Core(frame) => C::Core(Arc::unwrap_or_clone(frame)),
            Self::EntitySnapshot(entities) => C::EntitySnapshot(entities),
            Self::EntityUpdate(entities, core) => C::EntityUpdate(Box::new(p::EntityUpdate {
                entities,
                core: Arc::unwrap_or_clone(core),
            })),
        }
    }
}

#[derive(Debug)]
pub(super) struct Read {
    pub tenant: TenantId,
    pub connection: ConnectionId,
    mode: SubscriptionMode,
    after: u64,
    target: u64,
    active: Weak<()>,
}

impl Read {
    /// The engine authorizes the whole remaining (after, target] range.
    /// The reader picks the prefix, so a future store of compressed batches
    /// can return a natural batch without changing the subscription.
    fn batch(&self, reader: &Reader) -> io::Result<p::ReplayBatch> {
        let mut through = self.after;
        let mut data = Vec::new();
        let mut bytes = 0;
        let mut pending: Option<CoreStreamFrame> = None;
        // Never split a record. The last one may exceed the byte budget.
        while through < self.target && through - self.after < READ_BLOCKS && bytes < READ_BYTES {
            through += 1;
            let r = reader.get(self.tenant, through)?;
            bytes += r.payload().len();
            match self.mode {
                // The log already contains the canonical Block bytes.
                Full => codec::put_len_prefixed(&mut data, r.payload()),
                Core | Entities => {
                    let b = Block::decode(r.payload()).map_err(|_| io::ErrorKind::InvalidData)?;
                    // Every control decision must be first in its block.
                    // Preserve the preceding seal so the reader can prove it.
                    if let Some(previous) = pending.take()
                        && b.writes.first().is_some_and(|w| {
                            w.header.operation_id == engine::control::APPLY_CONTROL
                        })
                    {
                        codec::put_len_prefixed(&mut data, &previous.encoded());
                    }
                    let frame = CoreStreamFrame::from_block(&b);
                    if frame.events.is_empty() && through != 1 {
                        pending = Some(frame);
                    } else {
                        codec::put_len_prefixed(&mut data, &frame.encoded());
                    }
                }
                Projection => unreachable!(),
            }
        }
        // Every batch ends at a real seal the subscriber can resume from.
        if let Some(last) = pending {
            codec::put_len_prefixed(&mut data, &last.encoded());
        }
        Ok(p::ReplayBatch {
            first: self.after + 1,
            through,
            format: p::BatchFormat::Plain,
            data,
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct ReplayPool {
    io: Handle,
    slots: Arc<Semaphore>,
}
#[derive(Debug)]
pub(super) struct CheckCursor {
    pub tenant: TenantId,
    pub connection: ConnectionId,
    pub id: RequestId,
    pub hello: p::SubscriptionRequest,
}

impl CheckCursor {
    fn matches(&self, reader: &Reader) -> io::Result<bool> {
        let cursor = self.hello.full_through.as_ref().unwrap();
        let record = reader.get(self.tenant, cursor.block_seq)?;
        let block = Block::decode(record.payload()).map_err(|_| io::ErrorKind::InvalidData)?;
        Ok(engine::control::reference(block.block_seq.0, &block.seal) == *cursor)
    }
}

impl ReplayPool {
    /// Check both stream heads on a resumed full subscription before
    /// Welcome. Share the replay pool's I/O budget with historical reads.
    pub(super) fn check(&self, check: CheckCursor, reader: Reader, engine: EngineSender) {
        let slots = self.slots.clone();
        self.io.spawn(async move {
            let permit = slots.acquire_owned().await.unwrap();
            tokio::task::spawn_blocking(move || {
                let matched = check.matches(&reader);
                drop(permit);
                let _ = engine.send(Input {
                    charge: None,
                    tenant: check.tenant,
                    connection: check.connection,
                    message: Incoming::CheckedHello {
                        id: check.id,
                        hello: check.hello,
                        matched,
                    },
                });
            });
        });
    }

    pub(super) fn new(io: Handle, limit: usize) -> Self {
        Self {
            io,
            slots: Arc::new(Semaphore::new(limit)),
        }
    }
    pub(super) fn start(&self, read: Read, reader: Reader, engine: EngineSender) {
        let slots = self.slots.clone();
        self.io.spawn(async move {
            // Only one range per subscription may be waiting or running.
            let permit = slots.acquire_owned().await.unwrap();
            if read.active.upgrade().is_none() {
                return;
            }
            tokio::task::spawn_blocking(move || {
                let batch = read.batch(&reader);
                drop(permit);
                let _ = engine.send(Input {
                    charge: None,
                    tenant: read.tenant,
                    connection: read.connection,
                    message: Incoming::Replay(batch),
                });
            });
        });
    }
}

// Build each representation once per published block. A tail retains just
// the subscribed view, never per-node projection deltas.
pub(super) struct Publication<'a> {
    block: &'a Block,
    bytes: usize,
    redacted: OnceLock<Arc<CoreStreamFrame>>,
    full: OnceLock<Arc<Block>>,
    redacted_tail: OnceLock<Arc<p::ReplayBatch>>,
    full_tail: OnceLock<Arc<p::ReplayBatch>>,
}
impl<'a> Publication<'a> {
    pub(super) fn new(block: &'a Block, bytes: u64) -> Self {
        Self {
            block,
            bytes: bytes as usize,
            redacted: OnceLock::new(),
            full: OnceLock::new(),
            redacted_tail: OnceLock::new(),
            full_tail: OnceLock::new(),
        }
    }
    fn redacted(&self) -> Arc<CoreStreamFrame> {
        self.redacted
            .get_or_init(|| Arc::new(CoreStreamFrame::from_block(self.block)))
            .clone()
    }

    // Each buffered publication is its own replay batch, so it always
    // carries its final seal, including on reported-only blocks.
    fn tail(&self, mode: SubscriptionMode) -> Arc<p::ReplayBatch> {
        let slot = match mode {
            Core | Entities => &self.redacted_tail,
            Full => &self.full_tail,
            Projection => unreachable!(),
        };
        slot.get_or_init(|| {
            let seq = self.block.block_seq.0;
            let mut data = Vec::new();
            match mode {
                Core | Entities => {
                    codec::put_len_prefixed(&mut data, &self.redacted().encoded());
                }
                Full => codec::put_len_prefixed(&mut data, &self.block.encoded()),
                Projection => unreachable!(),
            }
            Arc::new(p::ReplayBatch {
                first: seq,
                through: seq,
                format: p::BatchFormat::Plain,
                data,
            })
        })
        .clone()
    }
}

#[derive(Debug)]
enum Phase {
    Replaying {
        target: u64,
    },
    CatchingUp {
        target: u64,
        tail: VecDeque<(usize, Arc<p::ReplayBatch>)>,
        bytes: usize,
    },
    Live,
}

#[derive(Debug)]
pub(super) struct Subscription {
    pub connection: ConnectionId,
    pub request: RequestId,
    pub mode: SubscriptionMode,
    pub requested_entities: bool,
    pub delegated: bool,
    pub routes: datamodel::wire::ClusterConnectivity,
    /// What the snapshot of a projection stream carries, from its welcome.
    pub control: Option<ControlSequence>,
    through: u64,
    phase: Phase,
    reading: bool,
    active: Arc<()>,
    bytes: usize,
    frames: usize,
}

impl Subscription {
    pub(super) fn new(
        connection: ConnectionId,
        request: RequestId,
        mode: SubscriptionMode,
        through: u64,
        head: u64,
    ) -> Self {
        Self {
            connection,
            request,
            mode,
            requested_entities: false,
            delegated: false,
            routes: Default::default(),
            control: None,
            through,
            phase: Self::phase(through, head),
            reading: false,
            active: Arc::new(()),
            bytes: 0,
            frames: 0,
        }
    }
    fn phase(through: u64, head: u64) -> Phase {
        if head - through > READ_BLOCKS {
            Phase::Replaying { target: head }
        } else {
            Phase::CatchingUp {
                target: head,
                tail: VecDeque::new(),
                bytes: 0,
            }
        }
    }
    pub(super) fn live(&self) -> bool {
        matches!(self.phase, Phase::Live)
    }

    pub(super) fn projecting(&self) -> bool {
        self.live() && self.mode == Projection && !self.delegated
    }

    fn capacity(&self) -> bool {
        self.bytes < CREDIT_BYTES && self.frames < CREDIT_FRAMES
    }
    pub(super) fn drained(&mut self, charge: usize) {
        self.bytes -= charge;
        self.frames -= 1;
    }
    fn queue(&mut self, delivery: Box<Delivery>, out: &mut VecDeque<Output>) {
        self.bytes += delivery.charge;
        self.frames += 1;
        out.push_back(Output::Send {
            connection: self.connection,
            message: Message::Reply {
                id: self.request,
                result: Ok(Reply::NodeData(delivery)),
            },
        });
    }
    pub(super) fn received(&mut self, batch: p::ReplayBatch, out: &mut VecDeque<Output>) {
        self.reading = false;
        self.replay(Arc::new(batch), out);
    }

    fn replay(&mut self, batch: Arc<p::ReplayBatch>, out: &mut VecDeque<Output>) {
        self.through = batch.through;
        self.queue(
            Box::new(Delivery {
                charge: batch.data.len(),
                data: Data::Replay(batch),
                credit: None,
            }),
            out,
        );
    }

    /// Called after Welcome, replay completion and delivery credit. No new
    /// publication is required for the handoff on an idle tenant.
    pub(super) fn advance(
        &mut self,
        tenant: TenantId,
        head: u64,
        snapshot: impl FnOnce(Option<ControlSequence>) -> Data,
        out: &mut VecDeque<Output>,
    ) -> Option<Read> {
        if self.reading || matches!(self.phase, Phase::Live) {
            return None;
        }
        if self.delegated {
            self.phase = Phase::Live;
            return None;
        }
        while self.capacity() {
            if self.mode == Projection || self.through == head {
                let data = if matches!(self.mode, Full | Core) {
                    Data::CaughtUp(head)
                } else {
                    snapshot(self.control.take())
                };
                // One cutover frame per connection, independently bounded
                // by SERVER_LIMIT. It uses a frame slot, no replay bytes.
                self.queue(
                    Box::new(Delivery {
                        charge: 0,
                        data,
                        credit: None,
                    }),
                    out,
                );
                self.through = head;
                self.phase = Phase::Live;
                return None;
            }
            let target = match &mut self.phase {
                Phase::Replaying { target } if self.through == *target => {
                    self.phase = Self::phase(self.through, head);
                    continue;
                }
                Phase::CatchingUp {
                    target,
                    tail,
                    bytes,
                } if self.through >= *target => {
                    let (size, batch) = tail.pop_front().unwrap();
                    *bytes -= size;
                    self.replay(batch, out);
                    continue;
                }
                Phase::Replaying { target } | Phase::CatchingUp { target, .. } => *target,
                Phase::Live => unreachable!(),
            };
            self.reading = true;
            return Some(Read {
                tenant,
                connection: self.connection,
                mode: self.mode,
                after: self.through,
                target,
                active: Arc::downgrade(&self.active),
            });
        }
        None
    }
    /// Live overflow ends the subscription. Replaying consumers can always
    /// fall back to the durable log from the last queued sequence.
    pub(super) fn update_routes(
        &mut self,
        routes: &datamodel::wire::ClusterConnectivity,
        out: &mut VecDeque<Output>,
    ) -> bool {
        if self.routes == *routes {
            return true;
        }
        if !self.capacity() {
            return false;
        }
        self.routes = routes.clone();
        self.queue(
            Box::new(Delivery {
                credit: None,
                charge: routes.encoded().len(),
                data: Data::Connectivity(routes.clone()),
            }),
            out,
        );
        true
    }

    pub(super) fn published(
        &mut self,
        publication: &Publication<'_>,
        frame: Option<projection::NodeFrame>,
        entities: impl FnOnce() -> p::EntityFrame,
        out: &mut VecDeque<Output>,
    ) -> bool {
        if self.delegated {
            return true;
        }
        let seq = publication.block.block_seq.0;
        match &mut self.phase {
            Phase::Replaying { .. } => {}
            Phase::CatchingUp { tail, bytes, .. } => {
                // The source record size also bounds reported-only blocks.
                if *bytes + publication.bytes > TAIL_BYTES {
                    self.phase = Phase::Replaying { target: seq };
                } else {
                    *bytes += publication.bytes;
                    tail.push_back((publication.bytes, publication.tail(self.mode)));
                }
            }
            Phase::Live => {
                if !self.capacity() {
                    return false;
                }
                let data = match self.mode {
                    Full => Data::Full(
                        publication
                            .full
                            .get_or_init(|| Arc::new(publication.block.clone()))
                            .clone(),
                    ),
                    Projection => Data::Projection(frame.unwrap()),
                    Core => Data::Core(publication.redacted()),
                    Entities => Data::EntityUpdate(entities(), publication.redacted()),
                };
                // The transport also accounts for actual encoded live bytes.
                self.queue(
                    Box::new(Delivery {
                        credit: None,
                        charge: publication.bytes,
                        data,
                    }),
                    out,
                );
                self.through = seq;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;

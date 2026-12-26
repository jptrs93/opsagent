//! Convert both the supplied and the locally derived projection into the
//! same reconciler input. A protocol error ends this session, so an
//! incomplete pair can never issue a desired-state update.
use crate::{Result, store::Store};
use client::{
    cluster::NodeProjection,
    msg::Connect,
    payload::SubscriptionMode::{self, Entities, Full, Projection, Redacted},
};

pub(crate) type SharedVerifier = std::sync::Arc<std::sync::Mutex<engine::verifier::CoreVerifier>>;

pub(crate) struct Subscription {
    pub(crate) mode: SubscriptionMode,
    head: u64,
    pub(crate) verifier: SharedVerifier,
    replay: Option<projection::EntityReplay>,
    pub(crate) projection: NodeProjection,
    pub(crate) live: bool,
}

#[derive(Default)]
pub(crate) struct Changes {
    pub(crate) desired: bool,
    pub(crate) custody: bool,
}

impl Subscription {
    pub(crate) fn open(store: &Store, mode: SubscriptionMode, head: u64) -> Result<Self> {
        if mode == Full {
            return Err("worker cannot act as a full replica".into());
        }
        if (mode == Entities) != store.entities || store.authority.is_some() && mode != Entities {
            return Err("worker and primary disagree on entity replay mode".into());
        }
        let mut sub = Self {
            mode,
            head,
            verifier: std::sync::Arc::new(std::sync::Mutex::new(
                store
                    .authority
                    .clone()
                    .map(engine::verifier::CoreVerifier::authenticated)
                    .unwrap_or_default(),
            )),
            replay: (mode == Entities).then(|| projection::EntityReplay::new(store.node)),
            projection: NodeProjection::default(),
            live: false,
        };
        if mode != Projection {
            store.read_core(|frame| sub.catch_up(frame))?;
        }
        Ok(sub)
    }

    pub(crate) fn check_member(
        &self,
        identity: &crate::enrollment::Identity,
        signer: &auth::authority::NodeSigner,
    ) -> Result<()> {
        self.verifier.lock().unwrap().check_member(
            identity.id,
            &identity.key.fingerprint,
            &datamodel::entities::core::NodeSigningKey::ed25519(signer.public_key()),
        )?;
        Ok(())
    }

    fn catch_up(&mut self, frame: &datamodel::wire::CoreStreamFrame) -> Result<()> {
        self.verifier.lock().unwrap().apply(frame)?;
        if let Some(replay) = &mut self.replay {
            replay.core(frame)?;
        }
        Ok(())
    }

    fn verify_live(&self, frame: &datamodel::wire::CoreStreamFrame) -> Result<()> {
        // The verifier accepts gaps for catch-up. Reject a live gap before
        // advancing the history shared with the custodian.
        if self.projection.block_seq.checked_add(1) != Some(frame.block_seq) {
            return Err("missing live core frame".into());
        }
        self.verifier.lock().unwrap().apply(frame)?;
        Ok(())
    }

    pub(crate) fn receive(&mut self, store: &mut Store, message: Connect) -> Result<Changes> {
        let (frame, core) = match (self.mode, self.live, message) {
            (Redacted | Entities, false, Connect::Replay(batch)) => {
                store.save_replay(batch, |frame| self.catch_up(frame))?;
                return Ok(Changes::default());
            }
            (Projection | Redacted, false, Connect::Snapshot(frame)) => (frame, None),
            (Entities, false, Connect::EntitySnapshot(entities)) => {
                let replay = self.replay.as_mut().unwrap();
                let frame = replay.snapshot(&entities)?;
                (frame, None)
            }
            (Projection | Redacted, true, Connect::Update(update)) => {
                (update.projection, update.core)
            }
            (Entities, true, Connect::EntityUpdate(update)) => {
                self.verify_live(&update.core)?;
                let replay = self.replay.as_mut().unwrap();
                (replay.update(&update)?, Some(update.core))
            }
            _ => return Err("unexpected worker subscription message".into()),
        };

        let snapshot = !self.live;
        if snapshot && frame.block_seq < self.head {
            return Err("snapshot predates the advertised head".into());
        }
        if self.mode == Projection {
            if core.is_some() {
                return Err("unexpected core in projection mode".into());
            }
            store.save_control(frame.control.as_ref(), snapshot)?;
        } else if snapshot {
            store.check_replayed_control(self.verifier.lock().unwrap().control())?;
            if frame.block_seq != store.core_cursor()? {
                return Err("snapshot does not match replay".into());
            }
        } else if core.as_ref().map(|c| c.block_seq) != Some(frame.block_seq) {
            return Err("core and projection differ".into());
        } else if self.mode == Redacted {
            self.verify_live(core.as_ref().unwrap())?;
        }
        let desired = snapshot || !frame.entries.is_empty();
        self.projection.apply(frame, snapshot)?;
        let custody = match core {
            Some(c) => {
                let changed = store.save_core(self.projection.block_seq, [c])?;
                if changed {
                    store.check_active_ca()?;
                }
                changed
            }
            None => snapshot && self.mode != Projection,
        };
        self.live = true;
        Ok(Changes { desired, custody })
    }
}

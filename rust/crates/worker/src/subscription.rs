//! Convert both the supplied and the locally derived projection into the
//! same reconciler input. A protocol error ends this session, so an
//! incomplete pair can never issue a desired-state update.
use crate::{Result, store::Store};
use client::{
    cluster::NodeProjection,
    msg::ClusterSubscribe,
    payload::SubscriptionMode::{self, Core, Entities, Full, Projection},
};

pub(crate) type SharedVerifier = std::sync::Arc<std::sync::Mutex<engine::verifier::CoreVerifier>>;

pub(crate) struct Subscription {
    pub(crate) mode: SubscriptionMode,
    head: u64,
    pub(crate) verifier: SharedVerifier,
    pub(crate) replay: Option<projection::EntityReplay>,
    pub(crate) delegated: bool,
    pub(crate) projection: NodeProjection,
    pub(crate) live: bool,
    pub(crate) block_seq: u64,
}

/// Full replication supplies a local view only when the standby is also a worker.
pub(crate) enum Delivery {
    Stream(ClusterSubscribe),
    Replica {
        block_seq: u64,
        projection: Option<datamodel::wire::ProjectionFrame>,
        core: Option<datamodel::wire::CoreStreamFrame>,
    },
}

impl From<ClusterSubscribe> for Delivery {
    fn from(message: ClusterSubscribe) -> Self {
        Self::Stream(message)
    }
}

#[derive(Default)]
pub(crate) struct Changes {
    pub(crate) desired: bool,
    pub(crate) custody: bool,
    pub(crate) members: bool,
}

impl Subscription {
    pub(crate) fn open(store: &Store, mode: SubscriptionMode, head: u64) -> Result<Self> {
        if engine::hosting::standalone(store.node) {
            if !matches!(mode, Core | Full)
                && !(mode == Entities && store.responsibilities().is_some_and(|r| r.distributor))
            {
                return Err("no verified role for this standalone subscription".into());
            }
        } else if mode == Core || (store.entities && mode == Projection) {
            return Err("worker and leader disagree on entity replay mode".into());
        }
        let verifier = if mode == Projection {
            engine::verifier::CoreVerifier::default()
        } else {
            let tenant = store.trust.genesis.ok_or_else(|| crate::session::VerificationRequired(
                "history verification requires the cluster ID. Enrol again with --trusted-genesis instead of --trusted-checkpoint".into(),
            ))?;
            engine::verifier::CoreVerifier::authenticated(engine::verifier::AuthorityPolicy {
                tenant,
                origin: String::new(),
                rp_id: String::new(),
            })
        };
        let mut sub = Self {
            mode,
            head,
            verifier: std::sync::Arc::new(std::sync::Mutex::new(verifier)),
            delegated: false,
            replay: (mode == Entities).then(|| {
                if store.responsibilities().is_some_and(|r| r.distributor) {
                    projection::EntityReplay::distributor(store.node)
                } else {
                    projection::EntityReplay::new(store.node)
                }
            }),
            projection: NodeProjection::default(),
            live: false,
            block_seq: 0,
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

    pub(crate) fn catch_up(&mut self, frame: &datamodel::wire::CoreStreamFrame) -> Result<()> {
        self.verifier.lock().unwrap().apply(frame)?;
        if let Some(replay) = &mut self.replay {
            replay.core(frame)?;
        }
        Ok(())
    }

    fn verify_live(&self, frame: &datamodel::wire::CoreStreamFrame) -> Result<()> {
        // The verifier accepts gaps for catch-up. Reject a live gap before
        // advancing the history shared with the custodian.
        if self.block_seq.checked_add(1) != Some(frame.block_seq) {
            return Err("missing live core frame".into());
        }
        self.verifier.lock().unwrap().apply(frame)?;
        Ok(())
    }

    pub(crate) fn receive(
        &mut self,
        store: &mut Store,
        message: impl Into<Delivery>,
    ) -> Result<Changes> {
        use ClusterSubscribe as C;
        use Delivery::{Replica, Stream};
        let (seq, projection, core) = match (self.mode, self.live, message.into()) {
            (Core | Entities, false, Stream(C::Replay(batch))) => {
                store.save_replay(batch, |frame| self.catch_up(frame))?;
                return Ok(Changes::default());
            }
            (Projection, false, Stream(C::Snapshot(frame)))
            | (Projection, true, Stream(C::Update(frame))) => (frame.block_seq, Some(frame), None),
            (Core, false, Stream(C::CaughtUp(seq))) => (seq, None, None),
            (Core, true, Stream(C::Core(frame))) => (frame.block_seq, None, Some(frame)),
            (Entities, false, Stream(C::EntitySnapshot(entities))) => {
                let frame = self.replay.as_mut().unwrap().snapshot(&entities)?;
                (frame.block_seq, Some(frame), None)
            }
            (Entities, true, Stream(C::EntityUpdate(update))) => {
                self.verify_live(&update.core)?;
                let frame = self.replay.as_mut().unwrap().update(&update)?;
                (frame.block_seq, Some(frame), Some(update.core))
            }
            (
                Full,
                live,
                Replica {
                    block_seq,
                    projection,
                    core,
                },
            ) if live == core.is_some() => (block_seq, projection, core),
            _ => return Err("unexpected member subscription message".into()),
        };

        let snapshot = !self.live;
        if snapshot && seq < self.head {
            return Err("snapshot predates the advertised head".into());
        }
        if self.mode != Projection && snapshot {
            store.check_replayed_control(self.verifier.lock().unwrap().control())?;
            if seq != store.core_cursor()? {
                return Err("handoff does not match replay".into());
            }
        }
        if let Some(c) = &core {
            if c.block_seq != seq {
                return Err("core and projection differ".into());
            }
            if self.mode != Entities {
                self.verify_live(c)?;
            }
        }
        let mut desired = false;
        if let Some(frame) = projection {
            if self.mode == Projection && !self.delegated {
                store.save_control(frame.control.as_ref(), snapshot)?;
                if !store.control()?.state.verification.value.leader_projections {
                    return Err("the leader may not supply projections".into());
                }
            }
            desired = snapshot || !frame.entries.is_empty();
            self.projection.apply(frame, snapshot)?;
        }
        let members = core.as_ref().is_some_and(|frame| {
            frame
                .events
                .iter()
                .flat_map(|e| &e.mutations)
                .any(|m| m.header.entity_type == engine::series::NODE)
        });
        let mut custody = match core {
            Some(c) => {
                let changed = store.save_core(seq, [c])?;
                if changed {
                    store.check_connected_leader()?;
                }
                changed
            }
            None => snapshot && self.mode != Projection,
        };
        if self.mode != Projection {
            let position = control::principal_by_key(
                &store.control()?.state,
                &store.machine_keys.principal_key(),
            )
            .and_then(|p| self.verifier.lock().unwrap().inventory_position(p.id));
            custody |= position != store.inventory_position;
            store.inventory_position = position;
        }
        self.block_seq = seq;
        self.live = true;
        Ok(Changes {
            desired,
            custody,
            members,
        })
    }
}

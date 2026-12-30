//! A standby has one member tunnel. Its agent consumes the projection of
//! the durable engine and shares the ordinary custody and reporting loop.
use crate::{
    Config, Result,
    store::Store,
    subscription::{Delivery, Subscription},
};
use client::msg::ClusterSubscribe;
use datamodel::wire::CoreStreamFrame;
use engine::replica::Standby;
use projection::{Forest, NodeForest};
use runtime::replication::{Inventory, open_engine, open_log};

pub(crate) struct Replica {
    standby: Standby,
    inventory: Inventory,
    projection: Option<(Forest, NodeForest)>,
}

impl Replica {
    pub(crate) fn recover(cfg: &Config, store: &mut Store) -> Result<Option<Self>> {
        if cfg.primary.is_some() || !cfg.data.join("writer.lock").try_exists()? {
            return Ok(None);
        }
        Self::open(cfg, store).map(Some)
    }

    pub(crate) fn open(cfg: &Config, store: &mut Store) -> Result<Self> {
        let id = crate::standby::cluster(&cfg.data)?;
        if cfg.primary.is_some() {
            return Err("a standby must follow from genesis on a separate machine".into());
        }
        let (log, _writer) = open_log(&cfg.data)?;
        if log.reader.tenants().iter().any(|tenant| *tenant != id) {
            return Err("replica log belongs to another cluster".into());
        }
        let engine = open_engine(&cfg.data, id)?;
        let standby = Standby::open(id, store.node, engine, log)?;
        store.merge_standby_control(&standby.engine().control_sequence(0)?)?;
        Ok(Self {
            standby,
            inventory: Inventory::new(store.machine_keys.clone(), cfg.data.join("custody")),
            projection: None,
        })
    }

    pub(crate) fn distribution(&self) -> (&engine::Engine, &NodeForest) {
        (self.standby.engine(), &self.projection.as_ref().unwrap().1)
    }

    pub(crate) fn through(&self) -> Option<datamodel::control::BlockReference> {
        self.standby.engine().block_reference()
    }

    // Catch-up can start on either side of the cached redacted cursor.
    // Never use a cache that disagrees with the durable branch.
    fn catch_up(&self, store: &mut Store, sub: &mut Subscription) -> Result<()> {
        let cursor = store.core_cursor()?;
        if cursor > self.standby.durable {
            return Err("replica is behind accepted core history".into());
        }
        if cursor > 0 {
            store.check_core_tip(&self.standby.core_frame(cursor)?)?;
        }
        let mut after = cursor;
        while after < self.standby.durable {
            let through = self.standby.durable.min(after + 64);
            let mut frames = Vec::new();
            for seq in after + 1..=through {
                let frame = self.standby.core_frame(seq)?;
                sub.catch_up(&frame)?;
                frames.push(frame);
            }
            store.save_core(through, frames)?;
            after = through;
        }
        store.check_replayed_control(self.standby.engine().control())?;
        self.inventory.check_assignment(&self.standby)?;
        Ok(())
    }

    pub(crate) async fn receive(
        mut self,
        store: &mut Store,
        sub: &mut Subscription,
        message: ClusterSubscribe,
    ) -> Result<(Self, Option<Delivery>)> {
        let live = sub.live;
        let (replica, local) = tokio::task::spawn_blocking(move || -> Result<_> {
            let local = self.apply(message, live)?;
            Ok((self, local))
        })
        .await??;
        if matches!(local, Some(Delivery::Replica { core: None, .. })) {
            replica.catch_up(store, sub)?;
        }
        Ok((replica, local))
    }

    fn apply(&mut self, message: ClusterSubscribe, live: bool) -> Result<Option<Delivery>> {
        let node = self.standby.node;
        match message {
            replay @ ClusterSubscribe::Replay(_) if !live => {
                self.standby.receive(replay)?;
                Ok(None)
            }
            ClusterSubscribe::CaughtUp(seq) if !live => {
                self.standby.receive(ClusterSubscribe::CaughtUp(seq))?;
                let engine = self.standby.engine();
                let worker = !engine::hosting::standalone(node);
                let mut projection = None;
                if worker
                    || engine.member_principal(node).is_some_and(|id| {
                        control::is_distributor(&engine.control().unwrap().state, id)
                    })
                {
                    let forest = Forest::build(engine)?;
                    let nodes = NodeForest::build(&forest);
                    if worker {
                        projection = Some(
                            nodes
                                .snapshot(node, seq)
                                .ok_or("replica has no local node")?
                                .into(),
                        );
                    }
                    self.projection = Some((forest, nodes));
                }
                Ok(Some(Delivery::Replica {
                    block_seq: seq,
                    projection,
                    core: None,
                }))
            }
            ClusterSubscribe::Full(block) if live => {
                let changes = self
                    .projection
                    .as_ref()
                    .map(|_| self.standby.changes(&block));
                let core = CoreStreamFrame::from_block(&block);
                self.standby.receive(ClusterSubscribe::Full(block))?;
                let projection = if let Some((forest, nodes)) = &mut self.projection {
                    let delta = forest.apply(self.standby.engine(), &changes.unwrap())?;
                    let worker = !engine::hosting::standalone(node);
                    let mut frames = nodes.apply(
                        forest,
                        &delta,
                        worker.then_some(node).into_iter(),
                        core.block_seq,
                    );
                    if worker {
                        Some(
                            frames
                                .remove(&node)
                                .ok_or("missing replica projection")?
                                .into(),
                        )
                    } else {
                        None
                    }
                } else {
                    None
                };
                Ok(Some(Delivery::Replica {
                    block_seq: core.block_seq,
                    projection,
                    core: Some(core),
                }))
            }
            _ => Err("unexpected full replication message".into()),
        }
    }

    pub(crate) async fn reconcile(
        &mut self,
        client: &client::ClusterClient,
        store: &mut Store,
    ) -> Result<()> {
        while let Some(next) = self.inventory.next(&self.standby)? {
            if !self.inventory.acquire(client, &self.standby, next).await? {
                // The next decision refreshes the inventory.
                return Ok(());
            }
        }
        if store.replica_inventory.is_none() {
            log::info!(target: "opendeploy", "Replica material ready on node {}", store.node);
        }
        store.replica_inventory = Some(self.inventory.status(&self.standby)?);
        Ok(())
    }
}

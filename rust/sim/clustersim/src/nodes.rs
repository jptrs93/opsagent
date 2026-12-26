use datamodel::{
    Record,
    block::{AuthorKind, MutationKind},
    entities::core::NodeInviteKey,
    operation_id::client,
};

use crate::bodies::{
    self, DeploymentMetricsChunk, LogChunk, MetricsChunk, NodeInvite, NodeMetricsChunk, Put, Secret,
};
use crate::names;
use crate::sim::{DAY, Event, HOUR, SECOND, Sim};
use crate::types::{EntityType, Write};
use crate::world::Phase;

impl Sim<'_> {
    pub(crate) fn invite_node(&mut self) {
        let mut write = self.as_user(0);
        let id = self.world.id(EntityType::NodeInvite);
        let invite = NodeInvite {
            id,
            name: format!("node invite {id}"),
            created_by: self.world.people[0].user.id,
            created_at: self.now,
            expires_at: self.now + DAY,
            status: bodies::INVITE_OPEN,
            node_id: None,
        };
        write.create(&invite);
        self.submit(write);
        let key = NodeInviteKey {
            id: self.world.id(EntityType::NodeInviteKey),
            invite_id: id,
            issuer_signing_key_id: invite.created_by,
            public_key: self.rngs.bodies.bytes(32).try_into().unwrap(),
        };
        let copy = self.as_user(0).operation(client::REGISTER_LINK_KEY).change(
            EntityType::NodeInviteKey,
            MutationKind::Create,
            key.id,
            key.encoded(),
        );
        self.submit(copy);
        self.world.node_invites.insert(id, invite);
        let delay = Self::seconds(&mut self.rngs.nodes, 20.0 * 60.0);
        self.at(delay, Event::Enrol(id));
    }

    pub(crate) fn enrol(&mut self, invite: u64) {
        let id = self.world.id(EntityType::Node);
        let node = self.new_node_body(id, invite, bodies::NODE_REQUESTED);
        let mut write = Write::by(AuthorKind::NodeInvite, invite)
            .operation(datamodel::operation_id::client::ENROLLMENT_REQUEST);
        write.create(&node);
        self.submit(write);
        self.add_node(node);
        let delay = Self::seconds(&mut self.rngs.nodes, 10.0 * 60.0);
        self.at(delay, Event::Accept(id));
    }

    pub(crate) fn accept(&mut self, id: u64) {
        let mut write = self.as_user(0);
        let node = &mut self.world.nodes.get_mut(&id).expect("a node").body;
        node.status = bodies::NODE_ACCEPTED;
        write.update(node);
        let invite = self
            .world
            .node_invites
            .get_mut(&node.invite_id)
            .expect("an invite");
        invite.status = bodies::INVITE_USED;
        invite.node_id = Some(id);
        write.update(invite);
        self.submit(write);
        let mut write = Self::internal();
        for part in ["key", "certificate"] {
            let rng = &mut self.rngs.bodies;
            let size = if part == "key" { 160 } else { 720 };
            write.create(&Secret {
                id: self.world.id(EntityType::Secret),
                name: format!("node-{id}-tls-{part}"),
                space_id: 0,
                value_version: 1,
                ciphertext: rng.bytes(size),
                nonce: rng.bytes(12),
                keyslot_id: 1,
                updated_at: self.now,
                updated_by: 0,
            });
        }
        self.submit(write);
        self.connect(id);
    }

    fn observed(&mut self, id: u64, connected: bool) {
        let now = self.now;
        let node = self.world.nodes.get_mut(&id).expect("a node");
        node.connected = connected;
        node.observed.is_connected = connected;
        node.observed.updated_at = now;
        if connected {
            node.observed.last_connected_at = Some(now);
        }
        let mut write = Self::internal();
        write.update(&node.observed);
        self.submit(write);
    }

    fn reported(&mut self, id: u64, rebooted: bool) {
        let now = self.now;
        let rng = &mut self.rngs.nodes;
        let node = self.world.nodes.get_mut(&id).expect("a node");
        let reported = &mut node.reported;
        reported.updated_at = now;
        reported.software_version = node.body.software_version.clone();
        if rebooted {
            reported.booted_at = now;
        }
        reported.disk_free = reported.disk_total / 100 * rng.between(10, 90);
        reported.memory_available = reported.memory_total / 100 * rng.between(5, 95);
        reported.load = [rng.below(3200), rng.below(3200), rng.below(3200)];
        reported.store_bytes = rng.between(10 << 30, 200 << 30);
        let mut write = Write::by(AuthorKind::Node, id)
            .operation(datamodel::operation_id::cluster::NODE_STATUS);
        write.update(&node.reported);
        self.submit(write);
    }

    pub(crate) fn blip(&mut self, id: u64) {
        let rate = self.config.nodes.blips_per_day;
        let gap = Self::every(&mut self.rngs.nodes, rate).expect("a rate");
        self.at(gap, Event::Blip(id));
        let node = &self.world.nodes[&id];
        if node.up && node.connected {
            self.observed(id, false);
            let median = self.config.nodes.blip_seconds_median;
            let delay = Self::seconds(&mut self.rngs.nodes, median);
            self.at(delay, Event::BlipEnd(id));
        }
    }

    pub(crate) fn blip_end(&mut self, id: u64) {
        let node = &self.world.nodes[&id];
        if node.up && !node.connected {
            self.observed(id, true);
        }
    }

    pub(crate) fn failure(&mut self, id: u64) {
        let rate = self.config.nodes.failures_per_year / 365.0;
        let gap = Self::every(&mut self.rngs.nodes, rate).expect("a rate");
        self.at(gap, Event::Failure(id));
        let node = self.world.nodes.get_mut(&id).expect("a node");
        if !node.up {
            return;
        }
        node.up = false;
        node.life += 1;
        for instance in &node.instances {
            self.world
                .instances
                .get_mut(instance)
                .expect("an instance")
                .life += 1;
        }
        if node.connected {
            self.observed(id, false);
        }
        let median = self.config.nodes.outage_minutes_median * 60.0;
        let delay = Self::seconds(&mut self.rngs.nodes, median);
        self.at(delay, Event::Back(id));
    }

    pub(crate) fn back(&mut self, id: u64) {
        self.world.nodes.get_mut(&id).expect("a node").up = true;
        self.observed(id, true);
        self.reported(id, true);
        if self.world.nodes[&id].body.software_version != self.world.software_version() {
            self.upgrade(id);
        }
        let instances: Vec<u64> = self.world.nodes[&id].instances.iter().copied().collect();
        for instance in instances {
            self.resume(instance);
        }
    }

    pub(crate) fn release(&mut self) {
        let config = &self.config.nodes;
        self.world.release += 1;
        self.world.software_path = names::store_path(&mut self.rngs.bodies, "opendeploy");
        let release = self.world.release;
        let rng = &mut self.rngs.nodes;
        let mut upgrades = Vec::new();
        for node in self.world.accepted_nodes() {
            let delay = (rng.unit() * config.release_rollout_hours * HOUR as f64) as i64;
            upgrades.push((delay, node));
        }
        let next = ((0.5 + rng.unit()) * config.release_every_days * DAY as f64) as i64;
        for (delay, node) in upgrades {
            self.at(delay, Event::Upgrade { node, release });
        }
        self.at(next, Event::Release);
    }

    pub(crate) fn upgrade_event(&mut self, id: u64, release: u64) {
        let node = &self.world.nodes[&id];
        if release == self.world.release
            && node.up
            && node.body.software_version != self.world.software_version()
        {
            self.upgrade(id);
        }
    }

    fn upgrade(&mut self, id: u64) {
        let version = self.world.software_version();
        let path = self.world.software_path.clone();
        let node = &mut self.world.nodes.get_mut(&id).expect("a node").body;
        node.software_version = version;
        node.software_path = path;
        let mut write = Write::by(AuthorKind::Node, id)
            .operation(datamodel::operation_id::cluster::NODE_REPORT);
        write.update(node);
        self.submit(write);
        self.reported(id, false);
        if self.world.nodes[&id].connected {
            self.observed(id, false);
            let delay = Self::seconds(&mut self.rngs.nodes, 5.0);
            self.at(delay, Event::BlipEnd(id));
        }
    }

    pub(crate) fn node_report(&mut self, id: u64) {
        let hours = self.config.nodes.reported_status_every_hours;
        let delay = ((0.8 + 0.4 * self.rngs.nodes.unit()) * hours * HOUR as f64) as i64 + 1;
        self.at(delay, Event::NodeReport(id));
        if self.world.nodes[&id].up {
            self.reported(id, false);
        }
    }

    fn running_on(&self, id: u64) -> Vec<u64> {
        self.world.nodes[&id]
            .instances
            .iter()
            .filter(|instance| {
                matches!(
                    self.world.instances[*instance].phase,
                    Phase::Running | Phase::Crashed | Phase::Draining
                )
            })
            .map(|instance| self.world.instances[instance].body.deployment_id)
            .collect()
    }

    fn next_chunk(&mut self, rate: f64, event: Event) {
        let delay = Self::every(&mut self.rngs.chunks, rate).unwrap_or(DAY);
        self.at(delay, event);
    }

    pub(crate) fn log_chunk(&mut self, id: u64) {
        let config = &self.config.chunks;
        let running = self.running_on(id);
        let per_instance = config.log_chunks_per_instance_per_day * running.len() as f64;
        let rate = config.log_chunks_per_node_per_day + per_instance;
        if self.world.nodes[&id].up && rate > 0.0 {
            let rng = &mut self.rngs.chunks;
            let deployment = if rng.unit() * rate < per_instance {
                *rng.pick(&running)
            } else {
                0
            };
            let chunk_id = self.world.id(EntityType::LogChunk);
            let rng = &mut self.rngs.chunks;
            let node = self.world.nodes.get_mut(&id).expect("a node");
            node.log_seq += 1;
            let day = (self.now / DAY) as u64;
            let chunk = LogChunk {
                id: chunk_id,
                deployment_id: deployment,
                node_id: id,
                day,
                level: 0,
                seq: node.log_seq,
                min_time: self.now - rng.between(60_000, 6 * 3_600_000) as i64,
                max_time: self.now,
                row_count: rng.lognormal(20_000.0, 1.2) as u64 + 1,
                size_bytes: rng.lognormal(400_000.0, 1.2) as u64 + 1,
                path: format!("logs/{id}/{deployment}/{day}/{:08}.parquet", node.log_seq),
            };
            node.log_chunks.push_back((self.now, chunk_id));
            let mut write = Write::by(AuthorKind::Node, id);
            write.create(&chunk);
            self.submit(write);
        }
        self.next_chunk(rate, Event::LogChunk(id));
    }

    fn metrics_chunk(&mut self, id: u64, deployment: Option<u64>) -> MetricsChunk {
        let rng = &mut self.rngs.chunks;
        let day = (self.now / DAY) as u64;
        MetricsChunk {
            id: 0,
            deployment_id: deployment,
            node_id: id,
            day,
            min_time: self.now - DAY,
            max_time: self.now,
            row_count: rng.lognormal(8_000.0, 0.8) as u64 + 1,
            size_bytes: rng.lognormal(120_000.0, 0.8) as u64 + 1,
            path: format!("metrics/{id}/{}/{day}.parquet", deployment.unwrap_or(0)),
        }
    }

    pub(crate) fn deployment_metrics(&mut self, id: u64) {
        let mut running = self.running_on(id);
        running.sort_unstable();
        running.dedup();
        let per = self
            .config
            .chunks
            .deployment_metrics_chunks_per_deployment_per_day;
        let rate = per * running.len() as f64;
        if self.world.nodes[&id].up && !running.is_empty() && rate > 0.0 {
            let deployment = *self.rngs.chunks.pick(&running);
            let mut chunk = self.metrics_chunk(id, Some(deployment));
            chunk.id = self.world.id(EntityType::DeploymentMetricsChunk);
            let mut write = Write::by(AuthorKind::Node, id);
            write.create(&DeploymentMetricsChunk(chunk));
            self.submit(write);
        }
        self.next_chunk(rate, Event::DeploymentMetrics(id));
    }

    pub(crate) fn node_metrics(&mut self, id: u64) {
        if self.world.nodes[&id].up {
            let mut chunk = self.metrics_chunk(id, None);
            chunk.id = self.world.id(EntityType::NodeMetricsChunk);
            let mut write = Write::by(AuthorKind::Node, id);
            write.create(&NodeMetricsChunk(chunk));
            self.submit(write);
        }
        let rate = self.config.chunks.node_metrics_chunks_per_node_per_day;
        self.next_chunk(rate, Event::NodeMetrics(id));
    }

    pub(crate) fn retention(&mut self) {
        let cutoff = self.now - (self.config.chunks.log_retention_days * DAY as f64) as i64;
        let ids: Vec<u64> = self.world.nodes.keys().copied().collect();
        for id in ids {
            let node = self.world.nodes.get_mut(&id).expect("a node");
            if !node.up {
                continue;
            }
            let mut write = Write::by(AuthorKind::Node, id);
            while let Some((created, chunk)) = node.log_chunks.front().copied()
                && created < cutoff
            {
                node.log_chunks.pop_front();
                write.remove(EntityType::LogChunk, chunk);
            }
            self.submit(write);
        }
        let jitter = self.rngs.chunks.between(0, 600) as i64 * SECOND;
        self.at(DAY - 300 * SECOND + jitter, Event::Retention);
    }

    pub(crate) fn new_node(&mut self) {
        self.at(0, Event::InviteNode);
        let rate = self.config.cluster.new_nodes_per_30_days / 30.0;
        let gap = Self::every(&mut self.rngs.nodes, rate).expect("a rate");
        self.at(gap, Event::NewNode);
    }
}

use std::io;

use datamodel::{
    Record,
    block::{AuthorKind, Block, EventHeaderSession, MutationKind},
    operation_id::client,
};

use crate::agenda::Agenda;
use crate::bodies::{
    self, AuthzGrant, Backup, Node, NodeObservedStatus, NodeProfile, NodeReportedStatus,
    ProfileUser, Put, SystemConfig,
};
use crate::config::Config;
use crate::leader::Leader;
use crate::names;
use crate::rng::Rng;
use crate::types::{EntityType, Write};
use crate::world::{NodeState, PRIMARY, World};

pub(crate) const SECOND: i64 = 1000;
pub(crate) const MINUTE: i64 = 60 * SECOND;
pub(crate) const HOUR: i64 = 60 * MINUTE;
pub(crate) const DAY: i64 = 24 * HOUR;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Prepare(u32),
    Run,
    Crash,
    Restart,
    Stop,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seed {
    Secret,
    PlainValue,
    Asset,
    Deployment,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Event {
    FirstAdmin,
    InvitePerson { admin: bool },
    Join { invite: u64, admin: bool },
    Approve(usize),
    InviteNode,
    Enrol(u64),
    Accept(u64),
    Seed(Seed, u64),
    PersonDay(usize),
    Act(usize),
    AgentRun(usize),
    AgentApprove(usize),
    AgentStep(usize),
    AgentEnd(usize),
    Built { deployment: u64, build: u64 },
    Instance { id: u64, life: u64, step: Step },
    Drained(u64),
    Finalize(u64),
    ServiceWrite(u64),
    Blip(u64),
    BlipEnd(u64),
    Failure(u64),
    Back(u64),
    Release,
    Upgrade { node: u64, release: u64 },
    NodeReport(u64),
    LogChunk(u64),
    DeploymentMetrics(u64),
    NodeMetrics(u64),
    Retention,
    Operators,
    Operate(usize),
    NewNode,
    NewPerson,
}

#[derive(Debug)]
pub(crate) struct Rngs {
    pub(crate) people: Rng,
    pub(crate) deployments: Rng,
    pub(crate) instances: Rng,
    pub(crate) nodes: Rng,
    pub(crate) chunks: Rng,
    pub(crate) bodies: Rng,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub blocks: u64,
    pub end_ms: i64,
}

pub(crate) struct Sim<'a> {
    pub(crate) config: &'a Config,
    pub(crate) now: i64,
    pub(crate) agenda: Agenda<Event>,
    pub(crate) leader: Leader,
    pub(crate) rngs: Rngs,
    pub(crate) world: World,
    pub(crate) organisation: String,
}

pub fn run(config: &Config, sink: &mut dyn FnMut(Block) -> io::Result<()>) -> io::Result<Outcome> {
    assert_eq!(config.check(), Ok(()), "a checked config");
    let seed = config.seed;
    let mut sim = Sim {
        config,
        now: config.start_ms,
        agenda: Agenda::new(),
        leader: Leader::new(&config.leader, seed),
        rngs: Rngs {
            people: Rng::new(seed, "people"),
            deployments: Rng::new(seed, "deployments"),
            instances: Rng::new(seed, "instances"),
            nodes: Rng::new(seed, "nodes"),
            chunks: Rng::new(seed, "chunks"),
            bodies: Rng::new(seed, "bodies"),
        },
        world: World::default(),
        organisation: String::new(),
    };
    let end = config.start_ms + (config.days * DAY as f64) as i64;
    sim.genesis();
    let mut blocks = 0;
    while let Some((at, event)) = sim.agenda.pop() {
        if at > end {
            break;
        }
        sim.now = at;
        sim.leader.advance(at);
        sim.handle(event);
        for block in sim.leader.closed.drain(..) {
            blocks += 1;
            sink(block)?;
        }
    }
    sim.leader.finish();
    for block in sim.leader.closed.drain(..) {
        blocks += 1;
        sink(block)?;
    }
    Ok(Outcome {
        blocks,
        end_ms: end,
    })
}

impl Sim<'_> {
    pub(crate) fn at(&mut self, delay: i64, event: Event) {
        assert!(delay >= 0, "an event in the future");
        self.agenda.at(self.now + delay, event);
    }

    pub(crate) fn submit(&mut self, write: Write) {
        if !write.changes.is_empty() {
            self.leader.submit(self.now, write);
        }
    }

    pub(crate) fn internal() -> Write {
        Write::by(AuthorKind::Node, PRIMARY)
    }

    pub(crate) fn seconds(rng: &mut Rng, median: f64) -> i64 {
        (rng.lognormal(median, 0.6) * SECOND as f64) as i64
    }

    pub(crate) fn every(rng: &mut Rng, per_day: f64) -> Option<i64> {
        (per_day > 0.0).then(|| (rng.exponential(DAY as f64 / per_day)) as i64 + 1)
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::FirstAdmin => self.first_admin(),
            Event::InvitePerson { admin } => self.invite_person(admin),
            Event::Join { invite, admin } => self.join(invite, admin),
            Event::Approve(person) => self.approve(person),
            Event::InviteNode => self.invite_node(),
            Event::Enrol(invite) => self.enrol(invite),
            Event::Accept(node) => self.accept(node),
            Event::Seed(seed, space) => self.seed(seed, space),
            Event::PersonDay(person) => self.person_day(person),
            Event::Act(person) => self.act(person),
            Event::AgentRun(person) => self.agent_run(person),
            Event::AgentApprove(person) => self.agent_approve(person),
            Event::AgentStep(person) => self.agent_step(person),
            Event::AgentEnd(person) => self.agent_end(person),
            Event::Built { deployment, build } => self.built(deployment, build),
            Event::Instance { id, life, step } => self.instance_step(id, life, step),
            Event::Drained(id) => self.drained(id),
            Event::Finalize(id) => self.finalize(id),
            Event::ServiceWrite(deployment) => self.service_write(deployment),
            Event::Blip(node) => self.blip(node),
            Event::BlipEnd(node) => self.blip_end(node),
            Event::Failure(node) => self.failure(node),
            Event::Back(node) => self.back(node),
            Event::Release => self.release(),
            Event::Upgrade { node, release } => self.upgrade_event(node, release),
            Event::NodeReport(node) => self.node_report(node),
            Event::LogChunk(node) => self.log_chunk(node),
            Event::DeploymentMetrics(node) => self.deployment_metrics(node),
            Event::NodeMetrics(node) => self.node_metrics(node),
            Event::Retention => self.retention(),
            Event::Operators => self.operators(),
            Event::Operate(at) => self.operate(at),
            Event::NewNode => self.new_node(),
            Event::NewPerson => self.new_person(),
        }
    }

    fn genesis(&mut self) {
        let config = self.config;
        let rng = &mut self.rngs.bodies;
        self.organisation = names::word(rng).to_string();
        let system = SystemConfig {
            id: 1,
            cluster_name: format!("{}-cluster", self.organisation),
            web_domain: format!("deploy.{}.example.com", self.organisation),
            acme_email: format!("ops@{}.example.com", self.organisation),
            ula_prefix: format!("fd{}::/48", names::hex(rng, 10)),
            dns_servers: vec!["1.1.1.1".into(), "9.9.9.9".into()],
            log_retention_days: config.chunks.log_retention_days as u64,
            metrics_retention_days: 30,
            backup: Backup {
                endpoint: format!("https://{}:8333", names::private_address(rng)),
                bucket: "opendeploy-blocks".into(),
                region: "us-east-1".into(),
                prefix: format!("{}/", self.organisation),
                interval_seconds: 5,
            },
            ntp_servers: vec!["time.cloudflare.com".into()],
            banner: String::new(),
        };
        let guard_key = bodies::GuardKey {
            id: 1,
            version: 1,
            commitment: rng.bytes(32),
        };
        let profile = NodeProfile {
            id: self.world.id(EntityType::NodeProfile),
            name: "default".into(),
            version: 1,
            group: "ops".into(),
            users: vec![ProfileUser {
                name: "ops".into(),
                keys: (0..2).map(|_| names::ssh_key(rng, "ops")).collect(),
                shell: "/run/current-system/sw/bin/bash".into(),
            }],
            sudo: vec!["ops".into()],
            packages: (0..12).map(|_| names::package(rng)).collect(),
        };
        self.world.software_path = names::store_path(rng, "opendeploy");
        let node_id = self.world.id(EntityType::Node);
        assert_eq!(node_id, PRIMARY, "the primary is the first node");
        let node = self.new_node_body(node_id, 0, bodies::NODE_ACCEPTED);
        let mut write = Write::by(AuthorKind::Root, 0);
        write.create(&system);
        write.create(&guard_key);
        write.create(&profile);
        write.create(&node);
        self.submit(write);
        self.world.profile = Some(profile);
        self.add_node(node);
        self.connect(PRIMARY);
        self.at(MINUTE, Event::FirstAdmin);
        self.at(DAY, Event::Retention);
        if config.operators.count > 0 {
            let start = (config.operators.start_day * DAY as f64) as i64;
            self.at(start, Event::Operators);
        }
        let release = (config.nodes.release_every_days * DAY as f64) as i64;
        self.at(release, Event::Release);
        if let Some(gap) = Self::every(
            &mut self.rngs.nodes,
            config.cluster.new_nodes_per_30_days / 30.0,
        ) {
            self.at(gap, Event::NewNode);
        }
        if let Some(gap) = Self::every(
            &mut self.rngs.people,
            config.cluster.new_people_per_30_days / 30.0,
        ) {
            self.at(gap, Event::NewPerson);
        }
    }

    pub(crate) fn new_node_body(&mut self, id: u64, invite_id: u64, status: u64) -> Node {
        let rng = &mut self.rngs.bodies;
        let large = rng.chance(0.3);
        Node {
            id,
            name: format!("node-{id}"),
            status,
            address: names::public_address(rng),
            wireguard_key: names::base64url(rng, 43),
            profile_id: 1,
            software_version: self.world.software_version(),
            software_path: self.world.software_path.clone(),
            cpus: if large { 64 } else { *rng.pick(&[8, 16, 32]) },
            memory_mib: if large {
                262_144
            } else {
                *rng.pick(&[32_768, 65_536, 131_072])
            },
            disk_gib: *rng.pick(&[500, 1000, 2000, 4000]),
            gpus: if large && rng.chance(0.3) {
                vec!["nvidia.com/gpu=0".into(), "nvidia.com/gpu=1".into()]
            } else {
                Vec::new()
            },
            labels: vec![format!("zone={}", rng.pick(&["a", "b", "c"]))],
            enrolled_at: self.now,
            invite_id,
            overlay_address: format!("fd00::{:x}", id),
        }
    }

    pub(crate) fn add_node(&mut self, body: Node) {
        let rng = &mut self.rngs.bodies;
        let id = body.id;
        let observed = NodeObservedStatus {
            node_id: id,
            updated_at: self.now,
            is_connected: false,
            last_connected_at: None,
            remote_address: format!("{}:{}", body.address, rng.between(30_000, 60_000)),
        };
        let reported = NodeReportedStatus {
            node_id: id,
            updated_at: self.now,
            software_version: body.software_version.clone(),
            kernel: format!("6.12.{}", rng.between(1, 60)),
            booted_at: self.now,
            disk_total: body.disk_gib << 30,
            disk_free: (body.disk_gib << 30) / 2,
            memory_total: body.memory_mib << 20,
            memory_available: (body.memory_mib << 20) / 2,
            load: [0, 0, 0],
            store_bytes: 20 << 30,
        };
        self.world.nodes.insert(
            id,
            NodeState {
                body,
                observed,
                reported,
                up: false,
                connected: false,
                life: 0,
                instances: Default::default(),
                log_chunks: Default::default(),
                log_seq: 0,
            },
        );
    }

    pub(crate) fn connect(&mut self, id: u64) {
        let config = self.config;
        let node = self.world.nodes.get_mut(&id).expect("a node");
        node.up = true;
        node.connected = true;
        node.observed.is_connected = true;
        node.observed.updated_at = self.now;
        node.observed.last_connected_at = Some(self.now);
        let mut observed = Self::internal();
        observed.create(&node.observed);
        let mut reported = Write::by(AuthorKind::Node, id)
            .operation(datamodel::operation_id::cluster::NODE_STATUS);
        node.reported.updated_at = self.now;
        reported.create(&node.reported);
        self.submit(observed);
        self.submit(reported);
        let rng = &mut self.rngs.nodes;
        let blip = Self::every(rng, config.nodes.blips_per_day);
        let failure = Self::every(rng, config.nodes.failures_per_year / 365.0);
        let report =
            (rng.unit() * config.nodes.reported_status_every_hours * HOUR as f64) as i64 + 1;
        let rng = &mut self.rngs.chunks;
        let log = Self::every(rng, 1.0).expect("a rate");
        let metrics = Self::every(rng, 1.0).expect("a rate");
        let node_metrics = Self::every(rng, config.chunks.node_metrics_chunks_per_node_per_day);
        if let Some(gap) = blip {
            self.at(gap, Event::Blip(id));
        }
        if let Some(gap) = failure {
            self.at(gap, Event::Failure(id));
        }
        self.at(report, Event::NodeReport(id));
        self.at(log, Event::LogChunk(id));
        self.at(metrics, Event::DeploymentMetrics(id));
        if let Some(gap) = node_metrics {
            self.at(gap, Event::NodeMetrics(id));
        }
    }

    fn first_admin(&mut self) {
        let (person, key) = self.new_person_state(true, 0);
        let mut write = Write::by(AuthorKind::Root, 0).operation(client::ADMIT_ADMIN);
        write.create(&self.world.people[person].user);
        let grant = AuthzGrant {
            id: self.world.id(EntityType::AuthzGrant),
            name: "cluster admins".into(),
            users: vec![self.world.people[person].user.id],
            spaces: Vec::new(),
            permissions: vec![1],
        };
        write.create(&grant);
        self.world.grants.push(grant);
        self.submit(write.change(
            EntityType::UserKey,
            MutationKind::Create,
            key.id,
            key.encoded(),
        ));
        self.make_spaces();
        self.at(0, Event::PersonDay(person));
    }

    fn make_spaces(&mut self) {
        let config = self.config;
        let mut write = self.as_user(0);
        for _ in 0..config.cluster.spaces {
            let id = self.world.id(EntityType::Space);
            let mut name = names::space_name(&mut self.rngs.bodies);
            if self.world.spaces.len() >= 8 {
                name = format!("{name}-{id}");
            }
            write.create(&bodies::Space { id, name });
            self.world.spaces.insert(id, Default::default());
        }
        self.submit(write);
        self.world.people[0].spaces = self.world.spaces.keys().copied().collect();
        let rng = &mut self.rngs.people;
        let mut events = Vec::new();
        for at in 0..(config.people.admins - 1 + config.people.developers) {
            let admin = at < config.people.admins - 1;
            let delay = (rng.unit() * 8.0 * HOUR as f64) as i64 + MINUTE;
            events.push((delay, Event::InvitePerson { admin }));
        }
        for _ in 1..config.cluster.nodes {
            let delay = (rng.unit() * 2.0 * HOUR as f64) as i64 + MINUTE;
            events.push((delay, Event::InviteNode));
        }
        let ramp = (config.cluster.ramp_days * DAY as f64) as i64;
        let mut seeds = Vec::new();
        for space in self.world.spaces.keys() {
            for (seed, count) in [
                (Seed::Secret, config.cluster.secrets_per_space),
                (Seed::PlainValue, config.cluster.plain_values_per_space),
                (Seed::Asset, config.cluster.assets_per_space),
            ] {
                for _ in 0..count {
                    seeds.push((seed, *space));
                }
            }
        }
        let spaces: Vec<u64> = self.world.spaces.keys().copied().collect();
        for _ in 0..config.cluster.deployments {
            seeds.push((Seed::Deployment, *rng.pick(&spaces)));
        }
        for (seed, space) in seeds {
            let early = if seed == Seed::Deployment {
                3 * HOUR
            } else {
                HOUR
            };
            let delay = early + (rng.unit() * ramp as f64) as i64;
            events.push((delay, Event::Seed(seed, space)));
        }
        for (delay, event) in events {
            self.at(delay, event);
        }
    }

    pub(crate) fn as_user(&mut self, person: usize) -> Write {
        let session = self.ensure_session(person);
        let user = self.world.people[person].user.id;
        Write::by(AuthorKind::User, user)
            .session(EventHeaderSession::UserSessionId(session))
            .operation(datamodel::operation_id::client::ENTITY_WRITES)
    }
}

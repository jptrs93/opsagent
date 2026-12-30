use std::collections::BTreeMap;

use datamodel::{
    block::{AuthorKind, EventHeaderSession},
    entities::core::ServiceAccountRef,
};

use crate::bodies::{
    self, Deployment, EnvValue, Instance, InstanceSession, InstanceStatus, Port, Preparer, Put,
    Runner, Source, SpaceServiceAccount,
};
use crate::names;
use crate::rng::Rng;
use crate::sim::{Event, SECOND, Sim, Step};
use crate::types::{EntityType, Write};
use crate::world::{DeploymentState, InstanceState, Operated, Phase, Reference};

fn pickup(rng: &mut Rng) -> i64 {
    rng.between(200, 2000) as i64
}

fn commit(rng: &mut Rng, organisation: &str, repo: &str) -> String {
    format!("github:{organisation}/{repo}/{}", names::hex(rng, 40))
}

impl Sim<'_> {
    fn placement(&mut self, replicas: u32) -> Vec<u64> {
        let rng = &mut self.rngs.deployments;
        let mut nodes: Vec<(usize, u64, u64)> = self
            .world
            .nodes
            .iter()
            .filter(|(_, node)| node.body.status == bodies::NODE_ACCEPTED)
            .map(|(id, node)| (node.instances.len(), rng.next_u64(), *id))
            .collect();
        nodes.sort_unstable();
        (0..replicas as usize)
            .map(|at| nodes[at % nodes.len()].2)
            .collect()
    }

    fn env(&mut self, space: u64, name: &str) -> BTreeMap<String, EnvValue> {
        let config = self.config;
        let held = &self.world.spaces[&space];
        let rng = &mut self.rngs.bodies;
        let count = rng.size(config.deployments.env_vars_median, 0.5, 0, 60);
        let mut env = BTreeMap::new();
        for _ in 0..count {
            let key = names::env_key(rng);
            let key = if env.contains_key(&key) {
                format!("{key}_{}", names::word(rng).to_uppercase())
            } else {
                key
            };
            let value = match rng.below(20) {
                0..=3 if !held.secrets.is_empty() => EnvValue::Secret(*rng.pick(&held.secrets)),
                4..=5 if !held.values.is_empty() => EnvValue::PlainValue(*rng.pick(&held.values)),
                6 if !held.assets.is_empty() => EnvValue::Asset(*rng.pick(&held.assets)),
                7 if !held.deployments.is_empty() => EnvValue::Address {
                    deployment_id: *rng.pick(&held.deployments),
                    space_id: space,
                },
                _ => EnvValue::Literal(if key == "PORT" {
                    "8080".into()
                } else {
                    names::env_literal(rng)
                }),
            };
            env.insert(key, value);
        }
        if env.is_empty() {
            env.insert("NAME".into(), EnvValue::Literal(name.into()));
        }
        env
    }

    pub(crate) fn create_deployment(&mut self, space: u64, write: Write) {
        self.create_deployment_of(space, write, false);
    }

    pub(crate) fn create_deployment_of(
        &mut self,
        space: u64,
        mut write: Write,
        operator: bool,
    ) -> u64 {
        let config = self.config;
        let id = self.world.id(EntityType::Deployment);
        let rng = &mut self.rngs.deployments;
        let remote = rng.chance(config.deployments.remote_image_share);
        let weights: Vec<f64> = config
            .deployments
            .replicas
            .iter()
            .map(|r| r.weight)
            .collect();
        let replicas = config.deployments.replicas[rng.weighted(&weights)].count;
        let flaky = rng.chance(config.instances.flaky_share);
        let draining = rng.chance(config.deployments.draining_share);
        let with_account = rng.chance(config.deployments.service_account_share);
        let (remote, replicas, flaky, draining, with_account) = if operator {
            (true, 1, false, false, true)
        } else {
            (remote, replicas, flaky, draining, with_account)
        };
        let rng = &mut self.rngs.bodies;
        let name = names::deployment_name(rng, id);
        let source = if remote {
            Source::Remote {
                image: names::image(rng),
            }
        } else {
            let repo = names::word(rng).to_string();
            Source::Nix {
                repo: format!("https://github.com/{}/{repo}", self.organisation),
                flake: commit(rng, &self.organisation, &repo),
                target: format!("packages.x86_64-linux.{}", names::word(rng)),
            }
        };
        let version = match &source {
            Source::Remote { image } => Some(image.clone()),
            Source::Nix { .. } => None,
        };
        let command = if rng.chance(0.3) {
            vec!["serve".into(), "--port".into(), "8080".into()]
        } else {
            Vec::new()
        };
        let working_dir = if rng.chance(0.3) {
            "/app".into()
        } else {
            String::new()
        };
        let volume = rng.chance(0.4);
        let ports = (0..rng.between(0, 2))
            .map(|at| Port {
                container_port: 8080 + at,
                protocol: 1,
                hostname: format!("{name}.{}.example.com", self.organisation),
            })
            .collect();
        let service_account = if with_account {
            let accounts = &self.world.spaces[&space].service_accounts;
            Some(ServiceAccountRef::space(match accounts.first() {
                Some(id) => *id,
                None => {
                    let account = SpaceServiceAccount {
                        id: self.world.id(EntityType::SpaceServiceAccount),
                        name: format!("{name}-account"),
                        space_id: space,
                        description: "writes the assets of its deployment".into(),
                        created_at: self.now,
                    };
                    write.create(&account);
                    let held = self.world.spaces.get_mut(&space).expect("a space");
                    held.service_accounts.push(account.id);
                    account.id
                }
            }))
        } else {
            None
        };
        let env = self.env(space, &name);
        let placement = self.placement(replicas);
        let body = Deployment {
            id,
            name,
            space_id: space,
            source,
            user: if remote { String::new() } else { "app".into() },
            env,
            command,
            working_dir,
            volume_path: if volume {
                "/data".into()
            } else {
                String::new()
            },
            version,
            ports,
            service_account,
            running: true,
            placement,
            restart_generation: 0,
            volume_id: volume.then_some(id),
        };
        write.create(&body);
        self.world.deployments.insert(
            id,
            DeploymentState {
                body,
                replicas,
                flaky,
                draining,
                built: remote,
                serving: Vec::new(),
                starting: Vec::new(),
                build: 0,
            },
        );
        self.world
            .spaces
            .get_mut(&space)
            .expect("a space")
            .deployments
            .push(id);
        if remote {
            self.roll(id, 1, &mut write);
        } else {
            self.start_build(id);
        }
        self.submit(write);
        if with_account
            && let Some(gap) = Self::every(
                &mut self.rngs.deployments,
                config.deployments.service_writes_per_day,
            )
        {
            self.at(gap, Event::ServiceWrite(id));
        }
        id
    }

    pub(crate) fn operators(&mut self) {
        let config = &self.config.operators;
        let mut free: Vec<u64> = self
            .world
            .deployments
            .iter()
            .filter(|(_, deployment)| deployment.replicas == 1)
            .map(|(id, _)| *id)
            .collect();
        for _ in 0..config.count {
            if free.is_empty() {
                return;
            }
            let rng = &mut self.rngs.deployments;
            let target = free.swap_remove(rng.index(free.len()));
            let rate = rng.lognormal(config.updates_per_day_median, config.updates_per_day_sigma);
            let space = self.world.deployments[&target].body.space_id;
            let members: Vec<usize> = self
                .world
                .people
                .iter()
                .enumerate()
                .filter(|(_, person)| {
                    person.user.status == datamodel::entities::core::UserStatus::Active
                        && person.spaces.contains(&space)
                })
                .map(|(at, _)| at)
                .collect();
            let person = *self.rngs.people.pick(&members);
            let write = self.as_user(person);
            let operator = self.create_deployment_of(space, write, true);
            self.world.operated.push(Operated {
                target,
                operator,
                rate,
            });
            let at = self.world.operated.len() - 1;
            let gap = Self::every(&mut self.rngs.deployments, rate).expect("a rate");
            self.at(gap, Event::Operate(at));
        }
    }

    pub(crate) fn operate(&mut self, at: usize) {
        let Operated {
            target,
            operator,
            rate,
        } = self.world.operated[at];
        let (Some(held), true) = (
            self.world.deployments.get(&operator),
            self.world.deployments.contains_key(&target),
        ) else {
            return;
        };
        let account = held
            .body
            .service_account
            .as_ref()
            .expect("a service account");
        let session = held
            .serving
            .iter()
            .find_map(|id| self.world.instances[id].session);
        if let Some(session) = session {
            let write = Write::by(account.author_kind(), account.id())
                .session(EventHeaderSession::InstanceSessionId(session))
                .operation(datamodel::operation_id::client::ENTITY_WRITES);
            let value = names::hex(&mut self.rngs.bodies, 12);
            let env = &mut self
                .world
                .deployments
                .get_mut(&target)
                .expect("a deployment")
                .body
                .env;
            env.insert("MODEL_VERSION".into(), EnvValue::Literal(value));
            self.update_and_roll(target, write);
        }
        let gap = Self::every(&mut self.rngs.deployments, rate).expect("a rate");
        self.at(gap, Event::Operate(at));
    }

    fn start_build(&mut self, id: u64) {
        let deployment = self.world.deployments.get_mut(&id).expect("a deployment");
        deployment.build += 1;
        let build = deployment.build;
        let minutes = self.config.deployments.build_minutes_median;
        let delay = Self::seconds(&mut self.rngs.deployments, minutes * 60.0);
        self.at(
            delay,
            Event::Built {
                deployment: id,
                build,
            },
        );
    }

    fn pick_deployment(&mut self, person: usize) -> Option<u64> {
        let deployments: Vec<u64> = self.world.people[person]
            .spaces
            .iter()
            .flat_map(|space| self.world.spaces[space].deployments.iter().copied())
            .collect();
        (!deployments.is_empty()).then(|| *self.rngs.deployments.pick(&deployments))
    }

    fn next_version(&self, id: u64) -> u32 {
        self.leader.version(EntityType::Deployment, id) + 1
    }

    fn update_and_roll(&mut self, id: u64, mut write: Write) {
        let version = self.next_version(id);
        let deployment = &self.world.deployments[&id];
        write.update(&deployment.body);
        if deployment.body.running && deployment.built {
            self.roll(id, version, &mut write);
        }
        self.submit(write);
    }

    pub(crate) fn edit_config(&mut self, person: usize, write: Write) {
        let Some(id) = self.pick_deployment(person) else {
            return;
        };
        let rng = &mut self.rngs.bodies;
        let env = &mut self
            .world
            .deployments
            .get_mut(&id)
            .expect("a deployment")
            .body
            .env;
        let literals: Vec<String> = env
            .iter()
            .filter(|(_, value)| matches!(value, EnvValue::Literal(_)))
            .map(|(key, _)| key.clone())
            .collect();
        match rng.below(10) {
            0..=5 if !literals.is_empty() => {
                env.insert(
                    rng.pick(&literals).clone(),
                    EnvValue::Literal(names::env_literal(rng)),
                );
            }
            6 if env.len() > 1 => {
                let key = env.keys().nth(rng.index(env.len())).expect("a key").clone();
                env.remove(&key);
            }
            _ => {
                let key = format!("{}_{}", names::env_key(rng), rng.below(100));
                env.insert(key, EnvValue::Literal(names::env_literal(rng)));
            }
        }
        self.update_and_roll(id, write);
    }

    pub(crate) fn deploy(&mut self, person: usize, write: Write) {
        let Some(id) = self.pick_deployment(person) else {
            return;
        };
        let rng = &mut self.rngs.bodies;
        let deployment = self.world.deployments.get_mut(&id).expect("a deployment");
        match &mut deployment.body.source {
            Source::Remote { image } => {
                *image = names::image(rng);
                deployment.body.version = Some(image.clone());
                self.update_and_roll(id, write);
            }
            Source::Nix { repo, flake, .. } => {
                let name = repo.rsplit('/').next().expect("a name").to_string();
                *flake = commit(rng, &self.organisation, &name);
                let mut write = write;
                write.update(&deployment.body);
                self.submit(write);
                self.start_build(id);
            }
        }
    }

    pub(crate) fn built(&mut self, id: u64, build: u64) {
        let Some(deployment) = self.world.deployments.get_mut(&id) else {
            return;
        };
        if deployment.build != build {
            return;
        }
        let name = deployment.body.name.clone();
        deployment.body.version = Some(names::store_path(&mut self.rngs.bodies, &name));
        deployment.built = true;
        let write = Self::internal();
        self.update_and_roll(id, write);
    }

    pub(crate) fn restart(&mut self, person: usize, write: Write) {
        let Some(id) = self.pick_deployment(person) else {
            return;
        };
        self.world
            .deployments
            .get_mut(&id)
            .expect("a deployment")
            .body
            .restart_generation += 1;
        self.update_and_roll(id, write);
    }

    pub(crate) fn stop_start(&mut self, person: usize, mut write: Write) {
        let Some(id) = self.pick_deployment(person) else {
            return;
        };
        let deployment = self.world.deployments.get_mut(&id).expect("a deployment");
        deployment.body.running = !deployment.body.running;
        if deployment.body.running {
            self.update_and_roll(id, write);
            return;
        }
        write.update(&deployment.body);
        let mut ending = std::mem::take(&mut deployment.serving);
        ending.append(&mut deployment.starting);
        self.terminate(&ending, &mut write);
        self.submit(write);
    }

    pub(crate) fn delete_deployment(&mut self, person: usize, mut write: Write) {
        let Some(id) = self.pick_deployment(person) else {
            return;
        };
        let space = self.world.deployments[&id].body.space_id;
        if self
            .world
            .references(space)
            .contains(&Reference::Deployment(id))
        {
            return;
        }
        let mut deployment = self.world.deployments.remove(&id).expect("a deployment");
        let mut ending = std::mem::take(&mut deployment.serving);
        ending.append(&mut deployment.starting);
        self.terminate(&ending, &mut write);
        write.remove(EntityType::Deployment, id);
        self.submit(write);
        let held = self.world.spaces.get_mut(&space).expect("a space");
        held.deployments.retain(|held| *held != id);
    }

    fn roll(&mut self, id: u64, version: u32, write: &mut Write) {
        let deployment = self.world.deployments.get_mut(&id).expect("a deployment");
        let superseded = std::mem::take(&mut deployment.starting);
        self.terminate(&superseded, write);
        let deployment = &self.world.deployments[&id];
        let placement = deployment.body.placement.clone();
        let artifact = deployment.body.version.clone().expect("a built deployment");
        let flaky = deployment.flaky;
        let service_account = deployment.body.service_account.clone();
        let mut starting = Vec::new();
        for ordinal in 0..deployment.replicas as usize {
            let instance = self.world.id(EntityType::Instance);
            let node = placement[ordinal % placement.len()];
            let body = Instance {
                id: instance,
                node_id: node,
                ordinal: ordinal as u64,
                state: bodies::RUN_SERVING,
                deployment_id: id,
                deployment_version: u64::from(version),
                ending: None,
            };
            write.create(&body);
            self.world.instances.insert(
                instance,
                InstanceState {
                    body,
                    status: None,
                    phase: Phase::Assigned,
                    life: 0,
                    artifact: artifact.clone(),
                    flaky,
                    service_account: service_account.clone(),
                    session: None,
                },
            );
            self.world
                .nodes
                .get_mut(&node)
                .expect("a node")
                .instances
                .insert(instance);
            starting.push(instance);
            let delay = pickup(&mut self.rngs.instances);
            self.node_step(instance, Step::Prepare(1), delay);
        }
        self.world
            .deployments
            .get_mut(&id)
            .expect("a deployment")
            .starting = starting;
    }

    pub(crate) fn node_step(&mut self, id: u64, step: Step, delay: i64) {
        let instance = &self.world.instances[&id];
        if self.world.nodes[&instance.body.node_id].up {
            let life = instance.life;
            self.at(delay, Event::Instance { id, life, step });
        }
    }

    fn terminate(&mut self, ids: &[u64], write: &mut Write) {
        for id in ids {
            let instance = self.world.instances.get_mut(id).expect("an instance");
            match instance.phase {
                Phase::Assigned => {
                    instance.body.state = bodies::FINALIZED;
                    instance.body.ending = Some(bodies::ENDING_NEVER_PLACED);
                    write.update(&instance.body);
                    self.end(*id);
                }
                Phase::Preparing(_) | Phase::Running | Phase::Crashed | Phase::Draining => {
                    instance.body.state = bodies::TERMINATE;
                    instance.phase = Phase::Terminating;
                    instance.life += 1;
                    write.update(&instance.body);
                    let delay = pickup(&mut self.rngs.instances);
                    self.node_step(*id, Step::Stop, delay);
                }
                Phase::Terminating | Phase::Stopping | Phase::Stopped => {}
            }
        }
    }

    fn end(&mut self, id: u64) {
        let instance = self.world.instances.remove(&id).expect("an instance");
        let node = self
            .world
            .nodes
            .get_mut(&instance.body.node_id)
            .expect("a node");
        node.instances.remove(&id);
    }

    fn retire(&mut self, ids: Vec<u64>, draining: bool) {
        let mut write = Self::internal();
        let mut ending = Vec::new();
        for id in ids {
            let instance = self.world.instances.get_mut(&id).expect("an instance");
            if draining && matches!(instance.phase, Phase::Running | Phase::Crashed) {
                instance.body.state = bodies::RUN_DRAINING;
                instance.phase = Phase::Draining;
                write.update(&instance.body);
                let median = self.config.instances.drain_seconds_median;
                let delay = Self::seconds(&mut self.rngs.instances, median);
                self.at(delay, Event::Drained(id));
            } else {
                ending.push(id);
            }
        }
        self.terminate(&ending, &mut write);
        self.submit(write);
    }

    fn progress(&mut self, deployment: u64) {
        let Some(held) = self.world.deployments.get_mut(&deployment) else {
            return;
        };
        let ready = !held.starting.is_empty()
            && held
                .starting
                .iter()
                .all(|id| self.world.instances[id].phase == Phase::Running);
        if ready {
            let old = std::mem::replace(&mut held.serving, std::mem::take(&mut held.starting));
            let draining = held.draining;
            self.retire(old, draining);
        }
    }

    pub(crate) fn drained(&mut self, id: u64) {
        let Some(instance) = self.world.instances.get(&id) else {
            return;
        };
        if instance.phase == Phase::Draining {
            let mut write = Self::internal();
            self.terminate(&[id], &mut write);
            self.submit(write);
        }
    }

    pub(crate) fn finalize(&mut self, id: u64) {
        let instance = self.world.instances.get_mut(&id).expect("an instance");
        assert_eq!(instance.phase, Phase::Stopped, "a stopped instance");
        instance.body.state = bodies::FINALIZED;
        instance.body.ending = Some(bodies::ENDING_CONFIRMED);
        let mut write = Self::internal();
        write.update(&instance.body);
        self.submit(write);
        self.end(id);
    }

    fn runner(instance: &InstanceState, status: u64) -> Runner {
        let before = instance
            .status
            .as_ref()
            .and_then(|status| status.runner.as_ref());
        match before {
            Some(before) => Runner {
                status,
                exit_code: None,
                crash_reason: None,
                ..before.clone()
            },
            None => Runner {
                pid: None,
                artifact: instance.artifact.clone(),
                status,
                restarts: 0,
                last_restart_at: None,
                diagnostics: Vec::new(),
                exit_code: None,
                crash_reason: None,
            },
        }
    }

    fn running(&mut self, id: u64, restarted: bool) {
        let now = self.now;
        let rng = &mut self.rngs.instances;
        let instance = self.world.instances.get_mut(&id).expect("an instance");
        let mut runner = Self::runner(instance, bodies::RUNNER_RUNNING);
        runner.pid = Some(rng.between(1000, 4_000_000));
        runner.diagnostics = vec![
            format!("wireguard: peer {} reachable", names::private_address(rng)),
            format!(
                "dns: {} answered in {} ms",
                names::private_address(rng),
                rng.between(1, 40)
            ),
            format!(
                "netns: ns-{id} veth up, {} nftables rules",
                rng.between(8, 90)
            ),
        ];
        if restarted {
            runner.restarts += 1;
            runner.last_restart_at = Some(now);
        }
        instance.phase = Phase::Running;
        self.write_runner(id, runner);
        self.schedule_crash(id);
    }

    fn schedule_crash(&mut self, id: u64) {
        let instance = &self.world.instances[&id];
        let config = &self.config.instances;
        let rate = if instance.flaky {
            config.flaky_crashes_per_day
        } else {
            config.crashes_per_day
        };
        if let Some(delay) = Self::every(&mut self.rngs.instances, rate) {
            self.node_step(id, Step::Crash, delay);
        }
    }

    fn write_runner(&mut self, id: u64, runner: Runner) {
        let now = self.now;
        let instance = self.world.instances.get_mut(&id).expect("an instance");
        let status = instance.status.as_mut().expect("a status");
        status.updated_at = now;
        status.runner = Some(runner);
        let mut write = Write::by(AuthorKind::Node, instance.body.node_id)
            .operation(datamodel::operation_id::cluster::INSTANCE_STATUSES);
        write.update(status);
        self.submit(write);
    }

    pub(crate) fn instance_step(&mut self, id: u64, life: u64, step: Step) {
        let Some(instance) = self.world.instances.get(&id) else {
            return;
        };
        if instance.life != life {
            return;
        }
        let steps = self.config.instances.prepare_steps;
        match step {
            Step::Prepare(done) => {
                let instance = self.world.instances.get_mut(&id).expect("an instance");
                let last = done == steps;
                let preparer = Preparer {
                    artifact: if last {
                        instance.artifact.clone()
                    } else {
                        String::new()
                    },
                    inputs: if done == 1 {
                        bodies::INPUTS_FETCHING
                    } else {
                        bodies::INPUTS_READY
                    },
                    image: match (done, last) {
                        (_, true) => Some(bodies::IMAGE_READY),
                        (1, false) => None,
                        _ => Some(bodies::IMAGE_BUILDING),
                    },
                };
                let runner = last.then(|| Self::runner(instance, bodies::RUNNER_STARTING));
                let mut write = Write::by(AuthorKind::Node, instance.body.node_id)
                    .operation(datamodel::operation_id::cluster::INSTANCE_STATUSES);
                match &mut instance.status {
                    Some(status) => {
                        status.updated_at = self.now;
                        status.preparer = Some(preparer);
                        status.runner = runner;
                        write.update(status);
                    }
                    None => {
                        let status = InstanceStatus {
                            instance_id: id,
                            updated_at: self.now,
                            preparer: Some(preparer),
                            runner,
                        };
                        write.create(&status);
                        instance.status = Some(status);
                    }
                }
                instance.phase = Phase::Preparing(done);
                self.submit(write);
                let median = self.config.instances.prepare_seconds_median / f64::from(steps);
                let delay = Self::seconds(&mut self.rngs.instances, median);
                let next = if last {
                    Step::Run
                } else {
                    Step::Prepare(done + 1)
                };
                self.node_step(id, next, delay);
            }
            Step::Run => {
                self.running(id, false);
                let instance = self.world.instances.get_mut(&id).expect("an instance");
                if let Some(account) = instance.service_account.clone() {
                    let node = instance.body.node_id;
                    let session = InstanceSession {
                        id: self.world.id(EntityType::InstanceSession),
                        instance_id: id,
                        service_account: account,
                        node_id: node,
                        created_at: self.now,
                        key_hash: self.rngs.bodies.bytes(32),
                    };
                    let instance = self.world.instances.get_mut(&id).expect("an instance");
                    instance.session = Some(session.id);
                    let mut write = Self::internal();
                    write.create(&session);
                    self.submit(write);
                }
                let deployment = self.world.instances[&id].body.deployment_id;
                self.progress(deployment);
            }
            Step::Crash => {
                let rng = &mut self.rngs.instances;
                let instance = self.world.instances.get_mut(&id).expect("an instance");
                let mut runner = Self::runner(instance, bodies::RUNNER_CRASHED);
                runner.pid = None;
                runner.exit_code = Some(*rng.pick(&[1, 2, 137, 139]));
                runner.crash_reason = Some(rng.between(1, 4));
                instance.phase = Phase::Crashed;
                self.write_runner(id, runner);
                let median = self.config.instances.restart_seconds_median;
                let delay = Self::seconds(&mut self.rngs.instances, median);
                self.node_step(id, Step::Restart, delay);
            }
            Step::Restart => {
                self.running(id, true);
                let deployment = self.world.instances[&id].body.deployment_id;
                self.progress(deployment);
            }
            Step::Stop => {
                let instance = self.world.instances.get_mut(&id).expect("an instance");
                let runner = Self::runner(instance, bodies::RUNNER_STOPPING);
                instance.phase = Phase::Stopping;
                self.write_runner(id, runner);
                let median = self.config.instances.stop_seconds_median;
                let delay = Self::seconds(&mut self.rngs.instances, median);
                self.node_step(id, Step::Stopped, delay);
            }
            Step::Stopped => {
                let instance = self.world.instances.get_mut(&id).expect("an instance");
                let mut runner = Self::runner(instance, bodies::RUNNER_STOPPED);
                runner.pid = None;
                runner.exit_code = Some(0);
                instance.phase = Phase::Stopped;
                self.write_runner(id, runner);
                let delay = pickup(&mut self.rngs.instances);
                self.at(delay, Event::Finalize(id));
            }
        }
    }

    pub(crate) fn resume(&mut self, id: u64) {
        let instance = self.world.instances.get_mut(&id).expect("an instance");
        let steps = self.config.instances.prepare_steps;
        let delay = pickup(&mut self.rngs.instances);
        match instance.phase {
            Phase::Assigned => self.node_step(id, Step::Prepare(1), delay),
            Phase::Preparing(done) if done < steps => {
                self.node_step(id, Step::Prepare(done + 1), delay);
            }
            Phase::Preparing(_) => self.node_step(id, Step::Run, delay),
            Phase::Running => {
                let mut runner = Self::runner(instance, bodies::RUNNER_NODE_LOST);
                runner.pid = None;
                runner.exit_code = Some(137);
                self.write_runner(id, runner);
                self.running(id, true);
            }
            Phase::Crashed => self.node_step(id, Step::Restart, delay),
            Phase::Terminating => self.node_step(id, Step::Stop, delay),
            Phase::Stopping => self.node_step(id, Step::Stopped, delay),
            Phase::Draining | Phase::Stopped => {}
        }
    }

    pub(crate) fn service_write(&mut self, deployment: u64) {
        let Some(held) = self.world.deployments.get(&deployment) else {
            return;
        };
        let account = held
            .body
            .service_account
            .as_ref()
            .expect("a service account");
        let space = held.body.space_id;
        let session = held
            .serving
            .iter()
            .find_map(|id| self.world.instances[id].session);
        if let Some(session) = session {
            let write = Write::by(account.author_kind(), account.id())
                .session(EventHeaderSession::InstanceSessionId(session))
                .operation(datamodel::operation_id::client::ENTITY_WRITES);
            let assets = self.world.spaces[&space].assets.clone();
            self.upload_asset_in(&assets, space, write);
        }
        let rate = self.config.deployments.service_writes_per_day;
        let gap = Self::every(&mut self.rngs.deployments, rate).expect("a rate");
        self.at(gap + SECOND, Event::ServiceWrite(deployment));
    }
}

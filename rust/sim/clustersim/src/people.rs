use datamodel::{
    Record,
    authority::{MAX_AGENT_LIFETIME, MAX_USER_SESSION_LIFETIME},
    block::{AuthorKind, EventHeaderSession, MutationKind},
    entities::core::{
        AgentSessionInvite, AgentSessionInviteKey, AgentSessionInviteStatus, AgentSigningKey,
        AgentSigningKeyStatus, AssetContent, AssetContentState, AssetPlacement, Attached,
        CustodialSealed, FileName, GuardSeal, Label, LogicalAgentSessionInvite,
        LogicalAssetPlacement, LogicalPlainValue, LogicalPlainValuePlacement, LogicalSecret,
        LogicalSecretPlacement, NonEmptyBytes, NonEmptyString, PlainValuePlacement, PositiveU32,
        SecretPlacement, SpaceNumber, Unclaimed, UploadSessionKind, UserInviteKey, UserKey,
        UserKeyMaterial, UserKeyStatus, UserStatus, WebAuthnKey,
    },
    entities::reported::{
        AgentSession, AgentSessionStatus, AgentToken, LogicalAgentSession, LogicalUserSession,
        UserSession, UserSessionStatus,
    },
    operation_id::{client, system},
};

use crate::bodies::{self, Asset, AuthzGrant, PlainValue, Put, Secret, User, UserInvite};
use crate::names;
use crate::rng::Rng;
use crate::sim::{DAY, Event, HOUR, MINUTE, Seed, Sim};
use crate::types::{EntityType, Write};
use crate::world::{AgentRun, Person, Reference};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    EditConfig,
    Deploy,
    Restart,
    StopStart,
    CreateDeployment,
    DeleteDeployment,
    CreateSecret,
    EditSecret,
    DeleteSecret,
    EditPlainValue,
    UploadAsset,
    DeleteAsset,
    SavePreferences,
    EditNode,
    EditProfile,
    EditGrant,
}

const ACTIONS: [Action; 16] = [
    Action::EditConfig,
    Action::Deploy,
    Action::Restart,
    Action::StopStart,
    Action::CreateDeployment,
    Action::DeleteDeployment,
    Action::CreateSecret,
    Action::EditSecret,
    Action::DeleteSecret,
    Action::EditPlainValue,
    Action::UploadAsset,
    Action::DeleteAsset,
    Action::SavePreferences,
    Action::EditNode,
    Action::EditProfile,
    Action::EditGrant,
];

impl Sim<'_> {
    fn weights(&self, admin: bool, agent: bool) -> [f64; 16] {
        let actions = &self.config.actions;
        ACTIONS.map(|action| {
            let (weight, by_admin, by_agent) = match action {
                Action::EditConfig => (actions.edit_config, false, true),
                Action::Deploy => (actions.deploy, false, true),
                Action::Restart => (actions.restart, false, true),
                Action::StopStart => (actions.stop_start, false, true),
                Action::CreateDeployment => (actions.create_deployment, false, true),
                Action::DeleteDeployment => (actions.delete_deployment, false, false),
                Action::CreateSecret => (actions.create_secret, false, true),
                Action::EditSecret => (actions.edit_secret, false, false),
                Action::DeleteSecret => (actions.delete_secret, false, false),
                Action::EditPlainValue => (actions.edit_plain_value, false, false),
                Action::UploadAsset => (actions.upload_asset, false, true),
                Action::DeleteAsset => (actions.delete_asset, false, false),
                Action::SavePreferences => (actions.save_preferences, false, false),
                Action::EditNode => (actions.edit_node, true, false),
                Action::EditProfile => (actions.edit_profile, true, false),
                Action::EditGrant => (actions.edit_grant, true, false),
            };
            if (by_admin && !admin) || (agent && !by_agent) {
                0.0
            } else {
                weight
            }
        })
    }

    pub(crate) fn new_person_state(&mut self, admin: bool, invite: u64) -> (usize, UserKey) {
        let config = self.config;
        let id = self.world.id(EntityType::User);
        let rng = &mut self.rngs.bodies;
        let (username, display_name) = names::person(rng);
        let size = rng.size(3000.0, 1.0, 200, 60_000);
        let preferences = names::preferences(rng, size);
        let user = User {
            id,
            username: format!("{username}{id}"),
            display_name,
            status: if invite == 0 {
                UserStatus::Active
            } else {
                UserStatus::UnapprovedLocked
            },
            preferences,
            created_at: self.now,
        };
        // Each synthetic account has one permanent key, with the same ID.
        let mut public_key = vec![4];
        public_key.extend(rng.bytes(64));
        let key = UserKey {
            id,
            user_id: id,
            material: UserKeyMaterial::WebAuthnKey(WebAuthnKey {
                credential_id: NonEmptyBytes(rng.bytes(32)),
                public_key: NonEmptyBytes(public_key),
            }),
            status: UserKeyStatus::Active,
            label: "laptop".into(),
        };
        let rng = &mut self.rngs.people;
        let mut spaces: Vec<u64> = self.world.spaces.keys().copied().collect();
        if !admin {
            let keep = (config.people.spaces_per_developer as usize).min(spaces.len());
            for at in 0..keep {
                let pick = at + rng.index(spaces.len() - at);
                spaces.swap(at, pick);
            }
            spaces.truncate(keep);
            spaces.sort_unstable();
        }
        let spread = config.people.time_zone_spread_hours;
        let offset_ms = ((rng.unit() - 0.5) * spread).round() as i64 * HOUR;
        self.world.people.push(Person {
            user,
            admin,
            spaces,
            session: None,
            offset_ms,
            agent_invite: None,
            agent: None,
        });
        (self.world.people.len() - 1, key)
    }

    pub(crate) fn ensure_session(&mut self, person: usize) -> u64 {
        if let Some((id, expires)) = self.world.people[person].session
            && expires > self.now
        {
            return id;
        }
        let id = self.world.id(EntityType::UserSession);
        let user_id = self.world.people[person].user.id;
        let lifetime = ((self.config.people.session_days * DAY as f64) as i64)
            .clamp(1, MAX_USER_SESSION_LIFETIME);
        let rng = &mut self.rngs.bodies;
        let session = UserSession::from(LogicalUserSession {
            id,
            session_id: NonEmptyString(names::base64url(rng, 22)),
            user_id,
            lifetime,
            status: UserSessionStatus::Active,
            requesting_address: names::public_address(rng),
            user_agent: names::user_agent(rng),
            token_hash: Some(NonEmptyBytes(rng.bytes(32))),
            user_key_id: Some(user_id),
        });
        self.submit(Self::internal().operation(client::PASSKEY_LOGIN).change(
            EntityType::UserSession,
            MutationKind::Create,
            id,
            session.encoded(),
        ));
        self.world.people[person].session = Some((id, self.now + lifetime));
        id
    }

    pub(crate) fn invite_person(&mut self, admin: bool) {
        let mut write = self.as_user(0);
        let id = self.world.id(EntityType::UserInvite);
        let invite = UserInvite {
            id,
            created_by: self.world.people[0].user.id,
            created_at: self.now,
            expires_at: self.now + 7 * DAY,
            status: bodies::INVITE_OPEN,
            user_id: None,
        };
        write.create(&invite);
        self.submit(write);
        let key = UserInviteKey {
            id: self.world.id(EntityType::UserInviteKey),
            invite_id: id,
            issuer_signing_key_id: invite.created_by,
            public_key: self.rngs.bodies.bytes(32).try_into().unwrap(),
        };
        let copy = self.as_user(0).operation(client::REGISTER_LINK_KEY).change(
            EntityType::UserInviteKey,
            MutationKind::Create,
            key.id,
            key.encoded(),
        );
        self.submit(copy);
        self.world.user_invites.insert(id, invite);
        let delay = Self::seconds(&mut self.rngs.people, 2.0 * 3600.0);
        self.at(delay, Event::Join { invite: id, admin });
    }

    pub(crate) fn join(&mut self, invite: u64, admin: bool) {
        let (person, key) = self.new_person_state(admin, invite);
        let user = &self.world.people[person].user;
        let mut write = Write::by(AuthorKind::UserInvite, invite)
            .operation(datamodel::operation_id::client::ACCEPT_INVITE);
        write.create(user);
        let user_id = user.id;
        self.submit(write.change(
            EntityType::UserKey,
            MutationKind::Create,
            user_id,
            key.encoded(),
        ));
        let mut write = Self::internal().operation(system::CONSUME_USER_INVITE);
        let invite = self.world.user_invites.get_mut(&invite).expect("an invite");
        invite.status = bodies::INVITE_USED;
        invite.user_id = Some(user_id);
        write.update(invite);
        self.submit(write);
        let delay = Self::seconds(&mut self.rngs.people, 3600.0);
        self.at(delay, Event::Approve(person));
    }

    pub(crate) fn approve(&mut self, person: usize) {
        let mut write = self
            .as_user(0)
            .operation(datamodel::operation_id::client::USER_APPROVAL);
        let candidate = &mut self.world.people[person];
        candidate.user.status = UserStatus::Active;
        write.update(&candidate.user);
        let grant = AuthzGrant {
            id: 0,
            name: format!("{} in their spaces", candidate.user.username),
            users: vec![candidate.user.id],
            spaces: candidate.spaces.clone(),
            permissions: if candidate.admin {
                vec![1]
            } else {
                vec![2, 3, 4]
            },
        };
        let grant = AuthzGrant {
            id: self.world.id(EntityType::AuthzGrant),
            ..grant
        };
        write.create(&grant);
        self.world.grants.push(grant);
        self.submit(write);
        self.at(0, Event::PersonDay(person));
    }

    pub(crate) fn person_day(&mut self, person: usize) {
        let config = &self.config.people;
        let offset = self.world.people[person].offset_ms;
        let local = self.now + offset;
        let day = local.div_euclid(DAY);
        let weekday = (day + 3).rem_euclid(7);
        let factor = if weekday >= 5 {
            config.weekend_activity
        } else {
            1.0
        };
        let window_start = day * DAY + (config.workday_start_hour * HOUR as f64) as i64 - offset;
        let window = config.workday_hours * HOUR as f64;
        let rng = &mut self.rngs.people;
        let acts = rng.poisson(config.actions_per_day * factor);
        let runs = rng.poisson(config.agent_runs_per_day * factor);
        let mut times = Vec::new();
        for at in 0..acts + runs {
            let time = window_start + (rng.unit() * window) as i64;
            times.push((time, at < acts));
        }
        for (time, act) in times {
            if time > self.now {
                let event = if act {
                    Event::Act(person)
                } else {
                    Event::AgentRun(person)
                };
                self.at(time - self.now, event);
            }
        }
        self.at(
            (day + 1) * DAY - offset - self.now,
            Event::PersonDay(person),
        );
    }

    pub(crate) fn act(&mut self, person: usize) {
        let weights = self.weights(self.world.people[person].admin, false);
        let action = ACTIONS[self.rngs.people.weighted(&weights)];
        let write = self.as_user(person);
        self.perform(person, action, write);
    }

    fn perform(&mut self, person: usize, action: Action, write: Write) {
        match action {
            Action::EditConfig => self.edit_config(person, write),
            Action::Deploy => self.deploy(person, write),
            Action::Restart => self.restart(person, write),
            Action::StopStart => self.stop_start(person, write),
            Action::CreateDeployment => {
                let space = *self.rngs.people.pick(&self.world.people[person].spaces);
                self.create_deployment(space, write);
            }
            Action::DeleteDeployment => self.delete_deployment(person, write),
            Action::CreateSecret => {
                let space = *self.rngs.people.pick(&self.world.people[person].spaces);
                self.create_secret(space, write);
            }
            Action::EditSecret => self.edit_secret(person, write),
            Action::DeleteSecret => self.delete_secret(person, write),
            Action::EditPlainValue => self.edit_plain_value(person, write),
            Action::UploadAsset => self.upload_asset(person, write),
            Action::DeleteAsset => self.delete_asset(person, write),
            Action::SavePreferences => self.save_preferences(person, write),
            Action::EditNode => self.edit_node(write),
            Action::EditProfile => self.edit_profile(write),
            Action::EditGrant => self.edit_grant(write),
        }
    }

    pub(crate) fn seed(&mut self, seed: Seed, space: u64) {
        let members: Vec<usize> = self
            .world
            .people
            .iter()
            .enumerate()
            .filter(|(_, person)| {
                person.user.status == UserStatus::Active && person.spaces.contains(&space)
            })
            .map(|(at, _)| at)
            .collect();
        let person = *self.rngs.people.pick(&members);
        let write = self.as_user(person);
        match seed {
            Seed::Secret => self.create_secret(space, write),
            Seed::PlainValue => self.create_plain_value(space, write),
            Seed::Asset => self.create_asset(space, write),
            Seed::Deployment => self.create_deployment(space, write),
        }
    }

    pub(crate) fn agent_run(&mut self, person: usize) {
        if self.world.people[person].agent.is_some() {
            return;
        }
        let user_id = self.world.people[person].user.id;
        let invite_id = match self.world.people[person].agent_invite {
            Some(id) => id,
            None => {
                let id = self.world.id(EntityType::AgentSessionInvite);
                let invite = AgentSessionInvite::from(LogicalAgentSessionInvite {
                    id,
                    user_id,
                    label: Some(Label("coding agent".into())),
                    max_uses: Some(PositiveU32(1000)),
                    uses: 0,
                    expires_at: self.now + 365 * DAY,
                    status: AgentSessionInviteStatus::Active,
                });
                let write = self.as_user(person).change(
                    EntityType::AgentSessionInvite,
                    MutationKind::Create,
                    id,
                    invite.encoded(),
                );
                self.submit(write);
                let key = AgentSessionInviteKey {
                    id: self.world.id(EntityType::AgentSessionInviteKey),
                    invite_id: id,
                    issuer_signing_key_id: user_id,
                    public_key: self.rngs.bodies.bytes(32).try_into().unwrap(),
                };
                let copy = self
                    .as_user(person)
                    .operation(client::REGISTER_LINK_KEY)
                    .change(
                        EntityType::AgentSessionInviteKey,
                        MutationKind::Create,
                        key.id,
                        key.encoded(),
                    );
                self.submit(copy);
                self.world.people[person].agent_invite = Some(id);
                id
            }
        };
        let id = self.world.id(EntityType::AgentSession);
        let rng = &mut self.rngs.bodies;
        let body = AgentSession::from(LogicalAgentSession {
            id,
            user_id,
            invite: Some(invite_id),
            session_id: NonEmptyString(names::base64url(rng, 22)),
            status: AgentSessionStatus::Pending,
            requesting_address: names::public_address(rng),
            approval_code: Some(NonEmptyString(names::base64url(rng, 8))),
            token: Some(AgentToken {
                hash: Some(NonEmptyBytes(rng.bytes(32))),
                prefix: NonEmptyString(names::base64url(rng, 8)),
                lifetime: MAX_AGENT_LIFETIME,
            }),
            requested_signing_key: Some(rng.bytes(32).try_into().unwrap()),
            signing_key_id: None,
        });
        self.submit(
            Write::by(AuthorKind::AgentSessionInvite, invite_id)
                .operation(client::REQUEST_AGENT_SESSION)
                .change(
                    EntityType::AgentSession,
                    MutationKind::Create,
                    id,
                    body.encoded(),
                ),
        );
        let rng = &mut self.rngs.people;
        let steps = 1 + rng.poisson((self.config.people.agent_steps_mean - 1.0).max(0.0));
        let delay = Self::seconds(rng, 60.0);
        self.world.people[person].agent = Some(AgentRun {
            body,
            deadline: self.now + 10 * MINUTE,
            steps_left: steps,
        });
        self.at(delay, Event::AgentApprove(person));
    }

    pub(crate) fn agent_approve(&mut self, person: usize) {
        let mut run = self.world.people[person].agent.take().expect("a run");
        if self.now >= run.deadline {
            return;
        }
        let session = run.body.unredacted.id;
        let mut key = AgentSigningKey {
            id: self.world.id(EntityType::AgentSigningKey),
            user_id: run.body.unredacted.user_id,
            user_key_id: None,
            public_key: run.body.unredacted.requested_signing_key.unwrap(),
            status: AgentSigningKeyStatus::AwaitingCollection,
            lifetime: MAX_AGENT_LIFETIME,
        };
        let approval = self
            .as_user(person)
            .operation(client::APPROVE_AGENT_KEY)
            .change(
                EntityType::AgentSigningKey,
                MutationKind::Create,
                key.id,
                key.encoded(),
            );
        self.submit(approval);
        run.body.unredacted.status = AgentSessionStatus::Approved;
        run.body.unredacted.signing_key_id = Some(key.id);
        self.submit(
            Self::internal()
                .operation(system::APPROVE_AGENT_SESSION)
                .change(
                    EntityType::AgentSession,
                    MutationKind::Update,
                    session,
                    run.body.encoded(),
                ),
        );
        key.status = AgentSigningKeyStatus::Active;
        self.submit(
            Write::by(AuthorKind::Agent, key.user_id)
                .operation(client::COLLECT_AGENT_SESSION)
                .change(
                    EntityType::AgentSigningKey,
                    MutationKind::Update,
                    key.id,
                    key.encoded(),
                ),
        );
        run.body.unredacted.status = AgentSessionStatus::Active;
        self.submit(
            Self::internal()
                .operation(system::ACTIVATE_AGENT_SESSION)
                .change(
                    EntityType::AgentSession,
                    MutationKind::Update,
                    session,
                    run.body.encoded(),
                ),
        );
        run.deadline = self.now + key.lifetime;
        self.world.people[person].agent = Some(run);
        self.next_agent_step(person);
    }

    fn next_agent_step(&mut self, person: usize) {
        let mean = self.config.people.agent_step_minutes_mean * MINUTE as f64;
        let delay = self.rngs.people.exponential(mean) as i64 + 1;
        let run = self.world.people[person].agent.as_ref().unwrap();
        self.at(delay.min(run.deadline - self.now), Event::AgentStep(person));
    }

    pub(crate) fn agent_step(&mut self, person: usize) {
        let run = self.world.people[person].agent.as_mut().expect("a run");
        if self.now >= run.deadline {
            self.world.people[person].agent = None;
            return;
        }
        if run.steps_left == 0 {
            let delay = self.rngs.people.exponential(20.0 * MINUTE as f64) as i64 + 1;
            let remaining = run.deadline - self.now;
            self.at(delay.min(remaining), Event::AgentEnd(person));
            return;
        }
        run.steps_left -= 1;
        let session = run.body.unredacted.id;
        let weights = self.weights(self.world.people[person].admin, true);
        let action = ACTIONS[self.rngs.people.weighted(&weights)];
        let write = Write::by(AuthorKind::Agent, self.world.people[person].user.id)
            .session(EventHeaderSession::AgentSessionId(session))
            .operation(datamodel::operation_id::client::ENTITY_WRITES);
        self.perform(person, action, write);
        self.next_agent_step(person);
    }

    pub(crate) fn agent_end(&mut self, person: usize) {
        let mut run = self.world.people[person].agent.take().expect("a run");
        if self.now < run.deadline {
            run.body.unredacted.status = AgentSessionStatus::Revoked;
            self.submit(
                Write::by(AuthorKind::Agent, run.body.unredacted.user_id)
                    .operation(client::REVOKE_AGENT_SESSION)
                    .change(
                        EntityType::AgentSession,
                        MutationKind::Update,
                        run.body.unredacted.id,
                        run.body.encoded(),
                    ),
            );
        }
    }

    pub(crate) fn new_person(&mut self) {
        self.at(0, Event::InvitePerson { admin: false });
        let rate = self.config.cluster.new_people_per_30_days / 30.0;
        if let Some(gap) = Self::every(&mut self.rngs.people, rate) {
            self.at(gap, Event::NewPerson);
        }
    }

    fn in_spaces(
        &self,
        person: usize,
        items: impl Fn(&crate::world::SpaceState) -> &Vec<u64>,
    ) -> Vec<u64> {
        self.world.people[person]
            .spaces
            .iter()
            .flat_map(|space| items(&self.world.spaces[space]).iter().copied())
            .collect()
    }

    fn save_preferences(&mut self, person: usize, mut write: Write) {
        let rng = &mut self.rngs.bodies;
        let size = rng.size(3000.0, 1.0, 200, 60_000);
        let user = &mut self.world.people[person].user;
        user.preferences = names::preferences(rng, size);
        write.update(user);
        self.submit(write);
    }

    fn edit_node(&mut self, mut write: Write) {
        let nodes = self.world.accepted_nodes();
        let rng = &mut self.rngs.bodies;
        let node = &mut self
            .world
            .nodes
            .get_mut(rng.pick(&nodes))
            .expect("a node")
            .body;
        if node.labels.len() > 1 && rng.chance(0.5) {
            node.labels.pop();
        } else {
            node.labels.push(format!("role={}", names::word(rng)));
        }
        write.update(node);
        self.submit(write);
    }

    fn edit_profile(&mut self, mut write: Write) {
        let rng = &mut self.rngs.bodies;
        let profile = self.world.profile.as_mut().expect("a profile");
        profile.version += 1;
        if rng.chance(0.5) {
            profile.packages.push(names::package(rng));
        } else {
            let user = &mut profile.users[0];
            if user.keys.len() > 1 && rng.chance(0.4) {
                user.keys.remove(0);
            }
            user.keys.push(names::ssh_key(rng, "ops"));
        }
        write.update(profile);
        self.submit(write);
    }

    fn edit_grant(&mut self, mut write: Write) {
        let spaces: Vec<u64> = self.world.spaces.keys().copied().collect();
        let rng = &mut self.rngs.bodies;
        let at = rng.index(self.world.grants.len());
        let grant = &mut self.world.grants[at];
        let space = *rng.pick(&spaces);
        match grant.spaces.iter().position(|held| *held == space) {
            Some(position) if grant.spaces.len() > 1 => {
                grant.spaces.remove(position);
            }
            Some(_) => grant.permissions.push(5),
            None => grant.spaces.push(space),
        }
        write.update(grant);
        self.submit(write);
    }

    pub(crate) fn create_secret(&mut self, space: u64, write: Write) {
        let id = self.world.id(EntityType::Secret);
        let rng = &mut self.rngs.bodies;
        let space_id = Some(SpaceNumber(space));
        let placement = SecretPlacement::from(LogicalSecretPlacement {
            secret_id: id,
            space_id,
            key: FileName(format!("{}_{id}", names::env_key(rng).to_lowercase())),
            directory_id: None,
        });
        let secret = Secret::from(LogicalSecret {
            id,
            space_id,
            purpose: None,
            ingress_hostname: None,
            sealed: Some(sample_seal(rng)),
        });
        self.submit(
            write
                .operation(client::SECRET_VALUE)
                .change(
                    EntityType::Secret,
                    MutationKind::Create,
                    id,
                    secret.encoded(),
                )
                .change(
                    EntityType::SecretPlacement,
                    MutationKind::Create,
                    id,
                    placement.encoded(),
                ),
        );
        self.world.secrets.insert(id, secret);
        self.world
            .spaces
            .get_mut(&space)
            .expect("a space")
            .secrets
            .push(id);
    }

    fn edit_secret(&mut self, person: usize, write: Write) {
        let secrets = self.in_spaces(person, |space| &space.secrets);
        if secrets.is_empty() {
            return;
        }
        let rng = &mut self.rngs.bodies;
        let id = *rng.pick(&secrets);
        let secret = self.world.secrets.get_mut(&id).expect("a secret");
        secret.redacted.sealed = Some(sample_seal(rng));
        let write = write.operation(client::SECRET_VALUE).change(
            EntityType::Secret,
            MutationKind::Update,
            id,
            secret.encoded(),
        );
        self.submit(write);
    }

    fn delete_secret(&mut self, person: usize, mut write: Write) {
        let secrets = self.in_spaces(person, |space| &space.secrets);
        if secrets.is_empty() {
            return;
        }
        let id = *self.rngs.bodies.pick(&secrets);
        let space = self.world.secrets[&id]
            .unredacted
            .space_id
            .expect("a space secret")
            .0;
        if self
            .world
            .references(space)
            .contains(&Reference::Secret(id))
        {
            return;
        }
        write.remove(EntityType::SecretPlacement, id);
        write.remove(EntityType::Secret, id);
        self.submit(write);
        self.world.secrets.remove(&id);
        let list = &mut self.world.spaces.get_mut(&space).expect("a space").secrets;
        list.retain(|held| *held != id);
    }

    pub(crate) fn create_plain_value(&mut self, space: u64, write: Write) {
        let id = self.world.id(EntityType::PlainValue);
        let rng = &mut self.rngs.bodies;
        let space_id = SpaceNumber(space);
        let placement = PlainValuePlacement::from(LogicalPlainValuePlacement {
            plain_value_id: id,
            space_id,
            key: FileName(format!("{}_{id}", names::env_key(rng).to_lowercase())),
            directory_id: None,
        });
        let value = PlainValue::from(LogicalPlainValue {
            id,
            space_id,
            value: names::env_literal(rng),
        });
        self.submit(
            write
                .change(
                    EntityType::PlainValue,
                    MutationKind::Create,
                    id,
                    value.encoded(),
                )
                .change(
                    EntityType::PlainValuePlacement,
                    MutationKind::Create,
                    id,
                    placement.encoded(),
                ),
        );
        self.world.values.insert(id, value);
        self.world
            .spaces
            .get_mut(&space)
            .expect("a space")
            .values
            .push(id);
    }

    fn edit_plain_value(&mut self, person: usize, write: Write) {
        let values = self.in_spaces(person, |space| &space.values);
        if values.is_empty() {
            return;
        }
        let rng = &mut self.rngs.bodies;
        let id = *rng.pick(&values);
        let value = self.world.values.get_mut(&id).expect("a value");
        value.redacted.value = names::env_literal(rng);
        let write = write.change(
            EntityType::PlainValue,
            MutationKind::Update,
            id,
            value.encoded(),
        );
        self.submit(write);
    }

    fn store_asset(&mut self, write: Write, asset: &Asset, placement: Option<AssetPlacement>) {
        let (session_kind, session_id) = match write.session {
            Some(EventHeaderSession::UserSessionId(id)) => (UploadSessionKind::User, id),
            Some(EventHeaderSession::AgentSessionId(id)) => (UploadSessionKind::Agent, id),
            Some(EventHeaderSession::InstanceSessionId(id)) => (UploadSessionKind::Instance, id),
            None => unreachable!(),
        };
        let rng = &mut self.rngs.bodies;
        let id = asset.content_id;
        let mut content = AssetContent::from(datamodel::entities::core::LogicalAssetContent {
            id,
            storage_key: NonEmptyString(names::hex(rng, 64)),
            sha256: rng.bytes(32).try_into().unwrap(),
            size_bytes: rng.lognormal(40_000.0, 2.0) as u64 + 1,
            archive: None,
            state: AssetContentState::Unclaimed(Unclaimed {
                session_kind,
                session_id,
                expires_at: self.now + DAY,
            }),
        });
        let primary = |op, kind, bytes| {
            Self::internal()
                .operation(datamodel::operation_id::SYSTEM | op)
                .change(EntityType::AssetContent, kind, id, bytes)
        };
        self.submit(primary(13, MutationKind::Create, content.encoded()));
        let write = match placement {
            Some(placement) => write
                .change(
                    EntityType::Asset,
                    MutationKind::Create,
                    asset.id,
                    asset.encoded(),
                )
                .change(
                    EntityType::AssetPlacement,
                    MutationKind::Create,
                    asset.id,
                    placement.encoded(),
                ),
            None => write.change(
                EntityType::Asset,
                MutationKind::Update,
                asset.id,
                asset.encoded(),
            ),
        };
        self.submit(write);
        content.unredacted.state = AssetContentState::Attached(Attached {});
        self.submit(primary(14, MutationKind::Update, content.encoded()));
    }

    pub(crate) fn create_asset(&mut self, space: u64, write: Write) {
        let id = self.world.id(EntityType::Asset);
        let rng = &mut self.rngs.bodies;
        let placement = AssetPlacement::from(LogicalAssetPlacement {
            asset_id: id,
            key: FileName(format!(
                "{}.{}",
                names::word(rng),
                rng.pick(&["json", "yaml", "csv", "bin", "pem"])
            )),
            directory_id: None,
            space_id: SpaceNumber(space),
        });
        let asset = Asset {
            id,
            space_id: SpaceNumber(space),
            content_id: self.world.id(EntityType::AssetContent),
        };
        self.store_asset(write, &asset, Some(placement));
        self.world.assets.insert(id, asset);
        self.world
            .spaces
            .get_mut(&space)
            .expect("a space")
            .assets
            .push(id);
    }

    pub(crate) fn upload_asset(&mut self, person: usize, write: Write) {
        let assets = self.in_spaces(person, |space| &space.assets);
        let space = *self.rngs.people.pick(&self.world.people[person].spaces);
        self.upload_asset_in(&assets, space, write);
    }

    pub(crate) fn upload_asset_in(&mut self, assets: &[u64], space: u64, write: Write) {
        let rng = &mut self.rngs.bodies;
        if assets.is_empty() || rng.chance(0.2) {
            self.create_asset(space, write);
            return;
        }
        let id = *rng.pick(assets);
        let mut asset = self.world.assets[&id].clone();
        asset.content_id = self.world.id(EntityType::AssetContent);
        self.store_asset(write, &asset, None);
        self.world.assets.insert(id, asset);
    }

    fn delete_asset(&mut self, person: usize, mut write: Write) {
        let assets = self.in_spaces(person, |space| &space.assets);
        if assets.is_empty() {
            return;
        }
        let id = *self.rngs.bodies.pick(&assets);
        let space = self.world.assets[&id].space_id.0;
        if self.world.references(space).contains(&Reference::Asset(id)) {
            return;
        }
        write.remove(EntityType::AssetPlacement, id);
        write.remove(EntityType::Asset, id);
        self.submit(write);
        self.world.assets.remove(&id);
        let list = &mut self.world.spaces.get_mut(&space).expect("a space").assets;
        list.retain(|held| *held != id);
    }
}

fn sample_seal(rng: &mut Rng) -> CustodialSealed {
    let size = rng.size(300.0, 1.0, 24, 5000);
    CustodialSealed {
        key_id: 1,
        encrypted_value: NonEmptyBytes(rng.bytes(size)),
        wrap_hash: rng.bytes(32).try_into().unwrap(),
        sealed_dek_wrap: GuardSeal {
            guard_key_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(rng.bytes(48)),
            nonce: NonEmptyBytes(rng.bytes(12)),
        },
    }
}

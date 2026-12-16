//! Checks that use the predecessor and the event, before staging references.
use super::*;
use datamodel::block::MutationKind::*;
use deployments::host;

impl CoreVerifier {
    pub(super) fn change(
        &self,
        event: &CoreEvent,
        m: &CoreMutation,
        staged: &[(Key, Option<Row>)],
        time: i64,
    ) -> Result<Row> {
        let h = &m.header;
        let key = (h.entity_type, h.entity_id);
        let before = self.rows.get(&key);
        let old = before.and_then(|r| r.value.as_ref());
        crate::writer::check_version(h, before.map(|r| r.version), old.is_some())?;
        if (h.kind == Clone) != (h.source_id != 0) || (h.kind == Delete) != m.payload.is_none() {
            return Err(Error::Malformed);
        }
        let value = m
            .payload
            .as_deref()
            .map(|b| Value::decode(key.0, b))
            .transpose()?;
        if value.as_ref().is_some_and(|v| v.id() != key.1)
            || m.parts.len() != part_count(value.as_ref())
        {
            return Err(Error::Malformed);
        }
        let op = event.header.operation_id;
        if before.is_none()
            && (matches!(key.0, USER_KEY | USER_SIGNING_KEY | AGENT_SIGNING_KEY)
                || h.kind == Clone
                || matches!(
                    op,
                    client::ENTITY_WRITES
                        | client::ADMIT_ADMIN
                        | client::CREATE_ROOT_ADMIN
                        | client::RECOVER_ROOT_ADMIN
                        | client::SECRET_VALUE
                        | client::ACCEPT_INVITE
                        | client::USER_APPROVAL
                        | client::CREATE_INVITE
                        | client::CREATE_RECOVERY
                        | client::ENROLLMENT_REQUEST
                        | client::REQUEST_AGENT_SESSION
                        | client::CREATE_AGENT_SESSION
                        | cluster::INSTANCE_SESSION
                        | system::SCHEDULE_INSTANCES
                ))
            && key.1 != self.next_id(key.0)
        {
            return Err(Error::Invalid("incorrect assigned ID"));
        }
        let previous = match old {
            Some(Value::Whole(e)) => Some(e),
            _ => None,
        };
        match &value {
            None => validation::validate_delete(key.0, key.1, previous)?,
            Some(Value::Whole(e)) => validation::validate_value(e, previous)?,
            _ => {}
        }
        if op == client::DEPLOYMENT_MOVE && matches!(key.0, GRANT | GRANT_TEMPLATE) {
            let source = event.mutations.last().unwrap().header.entity_id;
            if !before.unwrap().references.contains(&(DEPLOYMENT, source)) {
                return Err(Error::Invalid("unrelated grant in deployment move"));
            }
        }
        let mut row = Row {
            version: h.version,
            created_at: before.map_or(time, |r| r.created_at),
            value,
            parts: m.parts.clone(),
            references: BTreeSet::new(),
            claims: vec![],
            account: None,
        };
        let Some(v) = &row.value else {
            if let Some(Value::Deployment(d)) = old
                && d.scheduling.running
            {
                return Err(Error::Invalid("deployment must be stopped"));
            }
            if let Some(Value::Secret(s)) = old
                && internal(s)
            {
                return Err(Error::Invalid("cannot delete internal secret"));
            }
            return Ok(row);
        };
        if let Some(prior) = before
            && prior.value == row.value
            && prior.parts == row.parts
            && !matches!(v, Value::Whole(_))
        {
            return Err(Error::Invalid("unchanged entity"));
        }
        if matches!(
            op,
            client::SECRET_MOVE
                | client::PLAIN_VALUE_MOVE
                | client::ASSET_MOVE
                | client::DEPLOYMENT_MOVE
        ) {
            self.move_change(event, m, v)?;
        }
        match v {
            Value::Whole(e) => {
                references::references(e, |target| {
                    row.references.insert(target);
                });
                match e {
                    Entity::Instance(i) if i.state != InstanceTarget::Finalized => {
                        let pin = &i.deployment;
                        // Earlier incarnations retain their original inputs
                        // even after their deployment has gone away.
                        if let Some(prev) = before {
                            row.account = prev.account;
                            row.references.clone_from(&prev.references);
                        } else {
                            let d = self.deployment(pin.deployment_id)?;
                            if self.rows[&(DEPLOYMENT, pin.deployment_id)].version != pin.version.0
                                || host(d) != i.node_id
                            {
                                return Err(Error::Invalid(
                                    "invalid instance placement or version",
                                ));
                            }
                            row.account = d.spec.as_container().service_account;
                            deployments::pins(&d.dependencies, |s, id, _| {
                                row.references.insert((s, id));
                            });
                        }
                    }
                    Entity::Instance(_) => row.references.clear(),
                    Entity::Ingress(i) => {
                        let d = i.deployment_id().ok_or(Error::Malformed)?;
                        let next = self.deployment(d)?;
                        for port in i.host_ports() {
                            row.claims.push(proposal::Claim::Listener(host(next), port));
                        }
                        if let Some(Value::Whole(Entity::Ingress(previous))) = old {
                            let target = previous.deployment_id().ok_or(Error::Malformed)?;
                            // The old target can be deleted earlier in this proposal.
                            let prior = match self.deployment(target) {
                                Ok(before) => before,
                                Err(e) => {
                                    let Some(Value::Deployment(before)) = staged
                                        .iter()
                                        .find(|(k, _)| *k == (DEPLOYMENT, target))
                                        .and_then(|(_, row)| row.as_ref()?.value.as_ref())
                                    else {
                                        return Err(e);
                                    };
                                    before
                                }
                            };
                            if prior.space_id != next.space_id {
                                return Err(Error::Invalid("ingress space is fixed"));
                            }
                        }
                    }
                    Entity::ControlRecord(c)
                        if c.id != c.statement.sequence.0
                            || c.id != self.next_id(CONTROL_RECORD) =>
                    {
                        return Err(Error::Invalid("control sequence mismatch"));
                    }
                    Entity::AuthzGrant(g) if op == client::USER_APPROVAL => {
                        let id = event.mutations[0].header.entity_id;
                        if !crate::submission::approval_grant(g, id) {
                            return Err(Error::Invalid(
                                "approval grants must target this user alone",
                            ));
                        }
                    }
                    _ if h.kind == Create && op == client::ENTITY_WRITES => {
                        crate::submission::check_builtin(e)?
                    }
                    _ => {}
                }
            }
            Value::Deployment(d) => {
                let previous = match old {
                    Some(Value::Deployment(p)) => Some(p.as_ref()),
                    _ => None,
                };
                validation::deployment::visible_change(d, previous)?;
                if !d.dependencies.distinct() {
                    return Err(Error::Invalid("duplicate deployment dependency"));
                }
            }
            Value::Node(n) => {
                validation::visible_node(n)?;
                if let Some(Value::Node(p)) = old {
                    match op {
                        client::ENTITY_WRITES => {
                            validation::operator_update(p, n)?;
                            if before.unwrap().parts != row.parts {
                                return Err(Error::Invalid("operator changes node inventory"));
                            }
                        }
                        cluster::NODE_REPORT => {
                            if !validation::report_update(p, n) {
                                return Err(Error::Invalid(
                                    "node report changes identity or operator fields",
                                ));
                            }
                        }
                        crate::control::APPLY_CONTROL => {
                            let mut expected = p.clone();
                            expected.status = NodeLifecycleStatus::MemberEvicted;
                            if expected != *n || p.operator.worker {
                                return Err(Error::Invalid("invalid control-only eviction"));
                            }
                        }
                        _ if p != n => {
                            return Err(Error::Invalid("inventory changes visible node fields"));
                        }
                        _ => {}
                    }
                } else if op == client::ENROLLMENT_REQUEST {
                    validation::visible_enrollment(n)?;
                } else if n.status != NodeLifecycleStatus::MemberActive {
                    return Err(Error::Invalid("invalid initial member"));
                }
            }
            Value::SystemConfig(c) => {
                let previous = match old {
                    Some(Value::SystemConfig(p)) => Some(p.as_ref()),
                    _ => None,
                };
                validation::validate_config_change(c, previous)?;
                if c.settings.retention != RetentionPolicy::forever() {
                    return Err(Error::Invalid("unsupported retention"));
                }
            }
            Value::Secret(s) => {
                let previous = match old {
                    Some(Value::Secret(p)) => Some(p.as_ref()),
                    _ => None,
                };
                validation::validate_file_change(&s.key, s.space_id, previous.map(|p| p.space_id))?;
                if s.space_id.is_none() && s.directory_id.is_some()
                    || matches!(op, client::SECRET_VALUE | client::SECRET_PLACEMENT)
                        && (internal(s) || previous.is_some_and(internal))
                {
                    return Err(Error::Invalid("invalid secret scope"));
                }
                if op == client::SECRET_PLACEMENT && before.unwrap().parts != row.parts {
                    return Err(Error::Invalid("secret placement changed sealed value"));
                }
            }
            Value::PlainValue(_)
            | Value::Asset(_)
            | Value::AssetDirectory(_)
            | Value::VaultDirectory(_) => {
                if let Some(prev) = old
                    && proposal::directory(v).0 != proposal::directory(prev).0
                {
                    return Err(Error::Invalid("file space is fixed"));
                }
            }
            Value::InstanceSession(s) => {
                let k = (INSTANCE, s.instance_id);
                let Value::Whole(Entity::Instance(i)) = self.get(k)? else {
                    unreachable!()
                };
                if s.node_id != i.node_id
                    || s.node_id != event.header.author
                    || !crate::resources::wants_running(i.state)
                    || self.rows[&k].account != Some(s.service_account_id)
                {
                    return Err(Error::Invalid("session does not match instance"));
                }
                self.get((SERVICE_ACCOUNT, s.service_account_id))?;
            }
            Value::SecretKeyslot(s) if s.key_version.0 == 0 => {
                return Err(Error::Invalid("invalid key version"));
            }
            Value::AssetContent(content) => {
                let prior = match old {
                    Some(Value::AssetContent(p)) => Some(p.as_ref()),
                    _ => None,
                };
                crate::assets::visible_transition(content, prior)?;
                if before.is_some_and(|r| r.parts != row.parts) {
                    return Err(Error::Invalid("asset storage changed"));
                }
            }
            Value::User(_)
            | Value::UserInvite(_)
            | Value::UserRecovery(_)
            | Value::AgentSessionInvite(_)
            | Value::NodeInvite(_) => {
                sessions::change(event, v, old, before.is_some_and(|r| r.parts != row.parts))?
            }
            Value::SecretKeyslot(_) | Value::CustodialKeyRecovery(_) | Value::NodeProfile(_) => {}
        }
        row.index()?;
        Ok(row)
    }

    fn next_id(&self, s: u32) -> u64 {
        self.rows
            .range((s, 0)..=(s, u64::MAX))
            .next_back()
            .map_or(crate::writer::first_id(s), |((_, id), _)| id + 1)
    }
}

pub(super) fn internal(s: &public::Secret) -> bool {
    s.space_id.is_none() && s.key.0.starts_with("internal.")
}

// Verify the structure of the evidence. Hash and signature verification
// require a trusted history and are outside this pass.
fn part_count(v: Option<&Value>) -> usize {
    match v {
        None | Some(Value::Whole(_)) => 0,
        Some(Value::Secret(s)) if validation::custodial_secret(s) => 4,
        Some(Value::CustodialKeyRecovery(c)) => match c.material {
            public::CustodialKeyRecoveryMaterial::Standard(_) => 2,
            public::CustodialKeyRecoveryMaterial::Threshold(_) => 3,
        },
        _ => 1,
    }
}

impl CoreVerifier {
    fn move_change(&self, event: &CoreEvent, m: &CoreMutation, v: &Value) -> Result<()> {
        use crate::submission::moves::{Target, rewrite_target};
        let h = &m.header;
        let assigned = event
            .mutations
            .iter()
            .find(|m| m.header.kind == Clone)
            .unwrap();
        let from = (assigned.header.entity_type, assigned.header.source_id);
        let source = self.get(from)?;
        if h.kind == Clone {
            let mut expected = source.clone();
            let (old, new) = match (&mut expected, v) {
                (Value::Deployment(p), Value::Deployment(n)) => {
                    if p.scheduling.running {
                        return Err(Error::Invalid("deployment must be stopped"));
                    }
                    p.volume_id = Some(p.volume_id.unwrap_or(p.id));
                    p.id = n.id;
                    (&mut p.space_id, n.space_id)
                }
                (Value::Asset(p), Value::Asset(n)) => {
                    p.id = n.id;
                    p.directory_id = n.directory_id;
                    (&mut p.space_id, n.space_id)
                }
                (Value::PlainValue(p), Value::PlainValue(n)) => {
                    p.id = n.id;
                    p.directory_id = n.directory_id;
                    (&mut p.space_id, n.space_id)
                }
                (Value::Secret(p), Value::Secret(n)) => {
                    p.id = n.id;
                    p.directory_id = n.directory_id;
                    (
                        p.space_id
                            .as_mut()
                            .ok_or(Error::Invalid("system secret move"))?,
                        n.space_id.ok_or(Error::Invalid("system secret move"))?,
                    )
                }
                _ => return Err(Error::Malformed),
            };
            if *old == new {
                return Err(Error::Invalid("move within one space"));
            }
            *old = new;
            // Secret resealing changes its hidden bytes. Other clones
            // retain their predecessor's opaque commitment.
            if expected != *v || from.0 != SECRET && self.rows[&from].parts != m.parts {
                return Err(Error::Invalid("move changed clone content"));
            }
        } else {
            let k = (h.entity_type, h.entity_id);
            if matches!(k.0, GRANT | GRANT_TEMPLATE) {
                return Ok(());
            }
            let mut expected = self.get(k)?.clone();
            let target = match &mut expected {
                Value::Deployment(d) => Target::Deployment(&mut d.dependencies),
                Value::Whole(Entity::Ingress(i)) => Target::Ingress(i),
                Value::Whole(Entity::NetworkPolicy(p)) => Target::NetworkPolicy(p),
                _ => return Err(Error::Malformed),
            };
            let id = assigned.header.entity_id;
            let space = match self.get((from.0, id))? {
                Value::Deployment(d) => d.space_id,
                other => proposal::directory(other).0,
            };
            rewrite_target(target, from.0, from.1, self.rows[&from].version, id, space)?;
            if expected != *v || self.rows[&k].parts != m.parts {
                return Err(Error::Invalid("move changes unrelated fields"));
            }
        }
        Ok(())
    }
}

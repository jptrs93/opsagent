//! Checks that use the predecessor and the event, before staging references.
use super::*;
use crate::{Rule, law};
use datamodel::block::MutationKind::*;
use deployments::host;

/// The reported portion of a mixed write is committed in full. We can
/// check its encoding and identity without knowing its prior version.
pub(super) fn check_reported(m: &CoreMutation) -> Result<()> {
    let h = &m.header;
    if (h.kind == Clone) != (h.source_id != 0)
        || (h.kind == Delete) != m.unredacted.is_none()
        || h.entity_id == 0
        || h.version == 0
    {
        return Err(Error::Malformed);
    }
    let split = datamodel::partitions::is_split(h.entity_type);
    if m.commitments.len() != usize::from(split && h.kind != Delete) {
        return Err(Error::Malformed);
    }
    if let Some(bytes) = &m.unredacted
        && datamodel::operations::reported_key(h.entity_type, bytes)? != h.entity_id
    {
        return Err(Error::Malformed);
    }
    Ok(())
}

impl CoreVerifier {
    pub(super) fn change(
        &self,
        control: &::control::Verified,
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
        if (h.kind == Clone) != (h.source_id != 0) || (h.kind == Delete) != m.unredacted.is_none() {
            return Err(Error::Malformed);
        }
        let value = m
            .unredacted
            .as_deref()
            .map(|b| Value::decode(key.0, b))
            .transpose()?;
        if value.as_ref().is_some_and(|v| v.id() != key.1)
            || m.commitments.len() != part_count(value.as_ref())
        {
            return Err(Error::Malformed);
        }
        let op = event.header.operation_id;
        if before.is_none()
            && (matches!(key.0, USER_KEY | USER_SIGNING_KEY | AGENT_SIGNING_KEY)
                || h.kind == Clone
                || op == crate::control::APPLY_CONTROL
                    && matches!(key.0, NODE | GUARD_KEY | CUSTODIAL_KEY | CUSTODIAN_PAIR)
                || matches!(
                    op,
                    client::ENTITY_WRITES
                        | client::ROTATE_CUSTODIAL_KEYS
                        | client::ROTATE_GUARD_KEY
                        | client::ADMIT_ADMIN
                        | client::CREATE_ROOT_ADMIN
                        | client::RECOVER_ROOT_ADMIN
                        | client::REWRAP_RECOVERY
                        | client::SECRET_VALUE
                        | client::ACCEPT_INVITE
                        | client::USER_APPROVAL
                        | client::CREATE_INVITE
                        | client::CREATE_RECOVERY
                        | client::REGISTER_LINK_KEY
                        | client::ENROLLMENT_REQUEST
                        | client::REQUEST_AGENT_SESSION
                        | cluster::INSTANCE_SESSION
                        | cluster::REWRAP_CUSTODY
                        | system::REWRAP_GUARD_KEY
                        | system::SCHEDULE_INSTANCES
                ))
            && key.1 != self.next_id(key.0)
        {
            return Err(Error::Chain("incorrect assigned ID"));
        }
        let previous = match old {
            Some(Value::Whole(e)) => Some(e),
            _ => None,
        };
        match &value {
            None => validation::validate_delete(key.0, key.1, previous.map(Into::into).as_ref())?,
            Some(Value::Whole(e)) => {
                validation::validate_value(&e.into(), previous.map(Into::into).as_ref())?;
                // The key's own approval sets the collection window.
                if let Entity::AgentSigningKey(k) = e
                    && k.status == AgentSigningKeyStatus::Active
                {
                    crate::hold(
                        op == client::COLLECT_AGENT_SESSION
                            && datamodel::authority::agent_collection_open(
                                before.unwrap().accepted_at,
                                time,
                            ),
                        &law::AGENT_SIGNING_KEY_TRANSITION,
                    )?;
                }
            }
            _ => {}
        }
        if op == client::DEPLOYMENT_MOVE && matches!(key.0, GRANT | GRANT_TEMPLATE) {
            let source = event.mutations.last().unwrap().header.entity_id;
            if !before.unwrap().references.contains(&(DEPLOYMENT, source)) {
                return Err(Error::Rule(Rule::MoveReferrersDiffer));
            }
        }
        let mut row = Row {
            version: h.version,
            accepted_at: time,
            value,
            parts: m.commitments.clone(),
            references: BTreeSet::new(),
            claims: vec![],
            account: None,
        };
        let Some(v) = &row.value else {
            if let Some(Value::Deployment(d)) = old
                && d.scheduling.running
            {
                return Err(Error::Law(&law::DEPLOYMENT_DELETE_NEEDS_STOPPED));
            }
            if let Some(Value::Secret(s)) = old
                && internal(s)
            {
                return Err(Error::Denied);
            }
            return Ok(row);
        };
        if let Some(prior) = before
            && prior.value == row.value
            && prior.parts == row.parts
            && !matches!(v, Value::Whole(_))
        {
            return Err(Error::Rule(datamodel::wire::OperationRule::Unchanged));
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
                references::references(&e.into(), |target| {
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
                            if host(d) != i.node_id {
                                return Err(Error::Invalid("instance on wrong node"));
                            }
                            crate::hold(
                                self.rows[&(DEPLOYMENT, pin.deployment_id)].version
                                    == pin.version.0,
                                &law::INSTANCE_DEPLOYMENT_LIVE_AT_CREATION,
                            )?;
                            row.account = d.spec.as_container().service_account;
                            deployments::pins(&d.dependencies, |s, id, _| {
                                row.references.insert((s, id));
                            });
                        }
                    }
                    Entity::Instance(_) => row.references.clear(),
                    Entity::UserRecovery(r) => {
                        // A legacy trusted recovery can omit an unchanged
                        // profile only if it is already awaiting approval.
                        if op == client::REDEEM_RECOVERY
                            && event.mutations[0].header.entity_type == USER_RECOVERY
                            && !matches!(self.get((USER,r.user_id))?,Value::User(u) if u.status==UserStatus::RecoveringLocked)
                        {
                            return Err(Error::Denied);
                        }
                        sessions::change(event, v, old, false)?;
                    }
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
                                return Err(Error::Law(&law::INGRESS_SPACE_FIXED));
                            }
                        }
                    }
                    Entity::AuthzGrant(g) if op == client::USER_APPROVAL => {
                        let id = event.mutations[0].header.entity_id;
                        crate::hold(
                            g.builtin == AuthzGrantBuiltin::None,
                            &law::AUTHZ_GRANT_BUILTIN_RESERVED,
                        )?;
                        if !crate::submission::approval_grant(g, id) {
                            return Err(Error::Rule(Rule::UserApprovalChangesMore));
                        }
                    }
                    _ if h.kind == Create && op == client::ENTITY_WRITES => {
                        crate::submission::check_builtin(&e.into())?
                    }
                    _ => {}
                }
            }
            Value::Deployment(d) => {
                let previous = match old {
                    Some(Value::Deployment(p)) => Some(p.as_ref()),
                    _ => None,
                };
                if h.kind == Create {
                    crate::hold(d.volume_id.is_none(), &law::DEPLOYMENT_VOLUME_FROM_MOVE)?;
                }
                validation::deployment::visible_change(d, previous)?;
                if !d.dependencies.distinct() {
                    return Err(Error::Law(&law::DEPLOYMENT_EXACT_DEPENDENCIES));
                }
            }
            Value::Node(n) => {
                validation::visible_node(n)?;
                if let Some(Value::Node(p)) = old {
                    match op {
                        client::ENTITY_WRITES => {
                            validation::operator_update(p, n, time)?;
                            // Only the profile can affect the redacted partition
                            // in an operator update. It includes the profile
                            // choice and inline SSH and sudo settings.
                            let inline = |n: &public::Node| {
                                matches!(
                                    n.profile,
                                    Some(public::NodeProfileChoice::InlineNodeProfile(_))
                                )
                            };
                            let profile = p.profile.is_some() != n.profile.is_some()
                                || inline(p)
                                || inline(n);
                            if before.unwrap().parts != row.parts && !profile {
                                return Err(Error::Rule(Rule::NodeFieldsFixed));
                            }
                        }
                        cluster::NODE_REPORT => {
                            if !validation::report_update(p, n) {
                                return Err(Error::Rule(Rule::NodeReportChangesMore));
                            }
                            if !validation::reported_form(&n.reported) {
                                return Err(Error::Rule(Rule::NodeReportForm));
                            }
                        }
                        crate::control::APPLY_CONTROL => {}
                        _ if p != n => {
                            return Err(Error::Chain("inventory changes visible node fields"));
                        }
                        _ => {}
                    }
                } else if op == client::ENROLLMENT_REQUEST {
                    validation::visible_enrollment(n)?;
                } else if n.status != NodeLifecycleStatus::MemberActive {
                    return Err(Error::Chain("invalid initial member"));
                }
                let previous = match old {
                    Some(Value::Node(p)) => Some(p.as_ref()),
                    _ => None,
                };
                node_laws(&control.state, n, previous)?;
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
                if let Some(prior) = previous {
                    let held = datamodel::views::of(prior);
                    let stated = datamodel::views::of(s.as_ref());
                    crate::cluster::check_ca_slot(op, &held.as_ref(), Some(&stated.as_ref()))?;
                }
                validation::validate_file_change(
                    &s.key.0,
                    s.space_id,
                    previous.map(|p| p.space_id),
                    &crate::law::SECRET_FIXED_AFTER_CREATION,
                )?;
                crate::hold(
                    s.space_id.is_some() || s.directory_id.is_none(),
                    &law::SECRET_SYSTEM_SECRET_HAS_NO_DIRECTORY,
                )?;
                if matches!(op, client::SECRET_VALUE | client::SECRET_PLACEMENT)
                    && (internal(s) || previous.is_some_and(internal))
                {
                    return Err(Error::Denied);
                }
                if op == client::SECRET_PLACEMENT && before.unwrap().parts != row.parts {
                    return Err(Error::Rule(Rule::SecretPlacementShape));
                }
            }
            Value::PlainValue(_)
            | Value::Asset(_)
            | Value::AssetDirectory(_)
            | Value::VaultDirectory(_) => {
                if let Some(prev) = old {
                    crate::hold(
                        proposal::directory(v).0 == proposal::directory(prev).0,
                        match v {
                            Value::PlainValue(_) => &law::PLAIN_VALUE_FIXED_AFTER_CREATION,
                            Value::Asset(_) => &law::ASSET_FIXED_AFTER_CREATION,
                            Value::AssetDirectory(_) => &law::ASSET_DIRECTORY_FIXED_AFTER_CREATION,
                            _ => &law::VAULT_DIRECTORY_FIXED_AFTER_CREATION,
                        },
                    )?;
                }
            }
            Value::InstanceSession(s) => {
                // Historical trusted sessions can be bearer-only. A node
                // endorsement must bind the workload's signing key.
                match &s.signing_public_key {
                    Some(key) => super::proof::require(super::proof::valid_public(key))?,
                    None => super::proof::require(event.signature.is_none())?,
                }
                let k = (INSTANCE, s.instance_id);
                let Value::Whole(Entity::Instance(i)) = self.get(k)? else {
                    unreachable!()
                };
                if s.node_id != event.header.author
                    || self.rows[&k].account != Some(s.service_account_id)
                {
                    return Err(Error::Rule(Rule::InstanceSessionAccount));
                }
                if s.node_id != i.node_id || !crate::resources::wants_running(i.state) {
                    return Err(Error::Denied);
                }
                self.get((SERVICE_ACCOUNT, s.service_account_id))?;
            }
            Value::AssetContent(content) => {
                let prior = match old {
                    Some(Value::AssetContent(p)) => Some(p.as_ref()),
                    _ => None,
                };
                crate::assets::visible_transition(content, prior)?;
                if before.is_some_and(|r| r.parts != row.parts) {
                    return Err(Error::Law(&law::ASSET_CONTENT_FIXED_CONTENT));
                }
            }
            Value::User(_)
            | Value::UserInvite(_)
            | Value::AgentSessionInvite(_)
            | Value::NodeInvite(_) => {
                sessions::change(event, v, old, before.is_some_and(|r| r.parts != row.parts))?
            }
            Value::GuardKeyRecovery(_) => {
                crate::hold(before.is_none(), &law::GUARD_KEY_RECOVERY_NEVER_UPDATED)?;
            }
            Value::CustodialKeyRecovery(_) => {
                crate::hold(before.is_none(), &law::CUSTODIAL_KEY_RECOVERY_NEVER_UPDATED)?;
            }
            Value::NodeProfile(_) => {}
        }
        row.index()?;
        Ok(row)
    }

    pub(super) fn next_id(&self, s: u32) -> u64 {
        self.rows
            .range((s, 0)..=(s, u64::MAX))
            .next_back()
            .map_or(crate::writer::first_id(s), |((_, id), _)| id + 1)
    }
}

pub(crate) fn node_laws(
    state: &datamodel::control::ControlState,
    n: &public::Node,
    previous: Option<&public::Node>,
) -> Result<()> {
    use NodeLifecycleStatus::*;
    if n.status == MemberEvicted
        && let Some(p) = previous
        && p.status != MemberEvicted
    {
        crate::hold(
            p.principal_id.is_none_or(|id| {
                !::control::is_member(state, id) && ::control::entitlement(state, id).is_none()
            }),
            &law::NODE_EVICTION_NEEDS_NO_APPOINTMENT,
        )?;
    }
    let principal = if matches!(n.status, MemberActive | MemberDraining) {
        let key = crate::control::principal_key(&n.signing_key);
        ::control::principal_by_key(state, &key).map(|p| p.id)
    } else {
        None
    };
    crate::hold(n.principal_id == principal, &law::NODE_NODE_IDENTITY)?;
    let member = principal.is_some_and(|id| ::control::is_member(state, id));
    crate::hold(
        !member || n.status == MemberActive,
        &law::NODE_CONTROL_MEMBER_ACTIVE,
    )?;
    crate::hold(
        n.worker() || n.status != MemberActive || member,
        &law::NODE_MEMBERSHIP,
    )
}

pub(super) fn internal(s: &public::Secret) -> bool {
    s.space_id.is_none() && s.key.0.starts_with("internal.")
}

// Verify the structure of the evidence. Hash and signature verification
// require a trusted history and are outside this pass.
fn part_count(v: Option<&Value>) -> usize {
    match v {
        None | Some(Value::Whole(_)) => 0,
        Some(Value::Secret(_)) => 4,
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
                        return Err(Error::Rule(Rule::MoveNotStopped));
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
                            .ok_or(Error::Rule(Rule::MoveOfSystemSecret))?,
                        n.space_id.ok_or(Error::Rule(Rule::MoveToSystemSecret))?,
                    )
                }
                _ => return Err(Error::Malformed),
            };
            if *old == new {
                return Err(Error::Rule(Rule::MoveSameSpace));
            }
            *old = new;
            // Resealing a secret changes its redacted partition. Other
            // clones must preserve the entire commitments list.
            if expected != *v || from.0 != SECRET && self.rows[&from].parts != m.commitments {
                return Err(Error::Rule(Rule::MoveMutationsDiffer));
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
            if expected != *v || self.rows[&k].parts != m.commitments {
                return Err(Error::Rule(Rule::MoveMutationsDiffer));
            }
        }
        Ok(())
    }
}

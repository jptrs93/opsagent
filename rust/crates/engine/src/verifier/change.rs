//! Checks that use the predecessor and the event, before staging references.
use super::*;
use crate::submission::moves::{Target, rewrite_target};
use crate::{EntityRecord, Rule, law};
use datamodel::{Record, block::MutationKind::*};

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
        let value = value(m)?;
        if value.as_ref().is_some_and(|v| v.id() != key.1)
            || m.commitments.len() != part_count(value.as_ref())
        {
            return Err(Error::Malformed);
        }
        let op = event.header.operation_id;
        if before.is_none()
            && (matches!(
                key.0,
                PARTICIPANT_CONNECTIVITY
                    | PRINCIPAL_INVENTORY
                    | USER_KEY
                    | USER_SIGNING_KEY
                    | AGENT_SIGNING_KEY
            ) || h.kind == Clone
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
            && key.0 != USER_PROFILE
            && !is_placement(key.0)
            && key.1 != self.next_id(key.0)
        {
            return Err(Error::Chain("incorrect assigned ID"));
        }
        let previous = match old {
            Some(CoreView::Whole(e)) => Some(e),
            _ => None,
        };
        match &value {
            None => validation::validate_delete(key.0, key.1, previous)?,
            Some(CoreView::Whole(e)) => {
                validation::validate_value(e, previous)?;
                // The key's own approval sets the collection window.
                if let EntityView::AgentSigningKey(k) = e
                    && k.status() == AgentSigningKeyStatus::Active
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
        if op == client::DEPLOYMENT_MOVE && matches!(key.0, SPACE_GRANT | SPACE_GRANT_TEMPLATE) {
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
            assignment: None,
        };
        let Some(v) = &row.value else {
            if let Some(EntityView::CustodianPair(p)) = previous {
                row.claims
                    .push(proposal::Claim::PairPoint(p.key_id(), p.custodian_point()));
            }
            if let Some(CoreView::Deployment(d)) = old
                && d.scheduling().running()
            {
                return Err(Error::Law(&law::DEPLOYMENT_DELETE_NEEDS_STOPPED));
            }
            if let Some(CoreView::Secret(s)) = old
                && s.purpose().is_some_and(SystemSecretPurpose::is_internal)
            {
                return Err(Error::Denied);
            }
            return Ok(row);
        };
        if let Some(prior) = before
            && prior.value == row.value
            && prior.parts == row.parts
            && !matches!(v, CoreView::Whole(_))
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
            CoreView::Whole(e) => {
                if let EntityView::ParticipantConnectivity(v) = e {
                    super::proof::require(
                        op == cluster::PUBLISH_CONNECTIVITY
                            && event.header.author == u64::from(v.principal_id())
                            && crate::hosting::publisher(&control.state, v.principal_id()),
                    )?;
                }
                references::references(e, |target| {
                    row.references.insert(target);
                });
                match e {
                    EntityView::Instance(i) if i.state() != InstanceTarget::Finalized => {
                        let pin = i.deployment();
                        // Earlier incarnations retain their original inputs
                        // even after their deployment has gone away.
                        if let Some(prev) = before {
                            row.account = prev.account;
                            row.assignment = prev.assignment.clone();
                            row.references.clone_from(&prev.references);
                        } else {
                            let d = self.get::<Deployment>(pin.deployment_id())?;
                            if deployments::node(&d).is_some_and(|n| n != i.node_id()) {
                                return Err(Error::Invalid("instance on wrong node"));
                            }
                            crate::hold(
                                self.rows[&(DEPLOYMENT, pin.deployment_id())].version
                                    == pin.version().0,
                                &law::INSTANCE_DEPLOYMENT_LIVE_AT_CREATION,
                            )?;
                            row.account = d
                                .spec()
                                .as_container()
                                .service_account()
                                .map(|a| a.entity_key());
                            if let Some(account) = row.account {
                                row.references.insert(account);
                            }
                            let CoreView::Deployment(pinned) =
                                self.live((DEPLOYMENT, pin.deployment_id()))?
                            else {
                                return Err(Error::Malformed);
                            };
                            row.assignment = Some(pinned.clone());
                            deployments::pins(d.dependencies(), |s, id, _| {
                                row.references.insert((s, id));
                            });
                        }
                        let d = row.assignment.as_ref().ok_or(Error::Denied)?;
                        if previous.is_none()
                            || previous.is_some_and(|v| {
                                Instance::viewed(v).state() == InstanceTarget::Pending
                            }) && crate::resources::wants_running(i.state())
                        {
                            let host = self.get::<Node>(i.node_id())?;
                            if self.policy.is_some() {
                                self.can_host(i.node_id(), &d.as_ref())?;
                            }
                            let spec = d.spec().as_container();
                            let mut used =
                                crate::operators::scheduler::resources::Amount::default();
                            if spec.container().runtime().resources().is_some() {
                                for other in self.all::<Instance>().filter(|v| {
                                    v.node_id() == i.node_id()
                                        && !matches!(
                                            v.state(),
                                            InstanceTarget::Pending | InstanceTarget::Finalized
                                        )
                                }) {
                                    let config = self.rows[&(INSTANCE, other.id())]
                                        .assignment
                                        .as_ref()
                                        .ok_or(Error::Malformed)?;
                                    used.reserve(&config.spec().as_container());
                                }
                            }
                            let shortage = crate::operators::scheduler::resources::shortage_after(
                                &host, &spec, used,
                            );
                            crate::hold(
                                host.status() == NodeLifecycleStatus::MemberActive
                                    && i.pending_resource() == shortage
                                    && self.rows[&(DEPLOYMENT, pin.deployment_id())].version
                                        == pin.version().0,
                                &law::INSTANCE_ELIGIBLE_HOST,
                            )?;
                        }
                        let source_id = d.spec().as_container().source_ref().source_id();
                        if crate::resources::wants_running(i.state()) {
                            if previous.is_none_or(|v| {
                                !crate::resources::wants_running(Instance::viewed(v).state())
                            }) {
                                let source = self.get::<Source>(source_id)?.to_owned_record()?;
                                crate::hold(
                                    d.scheduling().running()
                                        && crate::sources::available(&source, d.space_id()),
                                    &law::DEPLOYMENT_AUTHORISED_ORIGIN,
                                )?;
                            }
                            row.references.insert((SOURCE, source_id));
                        } else {
                            row.references.remove(&(SOURCE, source_id));
                        }
                    }
                    EntityView::Instance(_) => row.references.clear(),
                    EntityView::UserRecovery(r) => {
                        // A legacy trusted recovery can omit an unchanged
                        // profile only if it is already awaiting approval.
                        if op == client::REDEEM_RECOVERY
                            && event.mutations[0].header.entity_type == USER_RECOVERY
                            && self.get::<User>(r.user_id())?.status()
                                != UserStatus::RecoveringLocked
                        {
                            return Err(Error::Denied);
                        }
                        sessions::change(event, v, old, false)?;
                    }
                    EntityView::Ingress(i) => {
                        let i = i.as_ref();
                        let next =
                            self.get::<Deployment>(i.deployment_id().ok_or(Error::Malformed)?)?;
                        if let Some(node) = deployments::node(&next) {
                            for port in i.host_ports() {
                                row.claims.push(proposal::Claim::Listener(node, port));
                            }
                        }
                        if let Some(previous) = old.map(Ingress::visible) {
                            let target = previous.deployment_id().ok_or(Error::Malformed)?;
                            // The old target can be deleted earlier in this proposal.
                            let prior = match self.get::<Deployment>(target) {
                                Ok(before) => before,
                                Err(e) => staged
                                    .iter()
                                    .find(|(k, _)| *k == (DEPLOYMENT, target))
                                    .and_then(|(_, row)| row.as_ref()?.value.as_ref())
                                    .map(Deployment::visible)
                                    .ok_or(e)?,
                            };
                            if prior.space_id() != next.space_id() {
                                return Err(Error::Law(&law::INGRESS_SPACE_FIXED));
                            }
                        }
                    }
                    g @ (EntityView::ClusterGrant(_) | EntityView::SpaceGrant(_))
                        if op == client::USER_APPROVAL =>
                    {
                        let id = event.mutations[0].header.entity_id;
                        crate::submission::check_builtin(g)?;
                        if !crate::submission::approval_grant(g, id) {
                            return Err(Error::Rule(Rule::UserApprovalChangesMore));
                        }
                    }
                    _ if h.kind == Create && op == client::ENTITY_WRITES => {
                        crate::submission::check_builtin(e)?
                    }
                    _ => {}
                }
            }
            CoreView::Deployment(d) => {
                let d = d.as_ref();
                if h.kind == Create {
                    crate::hold(d.volume_id().is_none(), &law::DEPLOYMENT_VOLUME_FROM_MOVE)?;
                }
                validation::deployment::visible_change(&d, old.map(Deployment::visible).as_ref())?;
                if !d.dependencies().distinct() {
                    return Err(Error::Law(&law::DEPLOYMENT_EXACT_DEPENDENCIES));
                }
            }
            CoreView::Node(n) => {
                let n = n.as_ref();
                let previous = old.map(Node::visible);
                validation::visible_node(&n)?;
                if let Some(p) = &previous {
                    if op != client::ENTITY_WRITES && before.unwrap().parts != row.parts {
                        return Err(Error::Law(&law::NODE_PROFILE_FROM_ENTITY_WRITE));
                    }
                    match op {
                        client::ENTITY_WRITES => {
                            validation::operator_update(p, &n, time)?;
                            // Only the profile can affect the redacted partition
                            // in an operator update. It includes the profile
                            // choice and inline SSH and sudo settings.
                            let inline = |n: &visible::NodeView<&[u8]>| {
                                matches!(
                                    n.profile(),
                                    Some(visible::NodeProfileChoiceView::InlineNodeProfile(_))
                                )
                            };
                            let profile = p.profile().is_some() != n.profile().is_some()
                                || inline(p)
                                || inline(&n);
                            if before.unwrap().parts != row.parts && !profile {
                                return Err(Error::Rule(Rule::NodeFieldsFixed));
                            }
                        }
                        cluster::NODE_REPORT => {
                            if !validation::report_update(p, &n) {
                                return Err(Error::Rule(Rule::NodeReportChangesMore));
                            }
                            if !validation::reported_form(&n.reported()) {
                                return Err(Error::Rule(Rule::NodeReportForm));
                            }
                        }
                        crate::control::APPLY_CONTROL => {}
                        _ if *p != n => {
                            return Err(Error::Chain("unexpected node update"));
                        }
                        _ => {}
                    }
                } else if op == client::ENROLLMENT_REQUEST {
                    validation::visible_enrollment(&n)?;
                } else if n.status() != NodeLifecycleStatus::MemberActive {
                    return Err(Error::Chain("invalid initial member"));
                }
                validation::node_laws(&control.state, &n, previous.as_ref())?;
            }
            CoreView::SystemConfig(c) => {
                validation::discovery(&c.as_ref())?;
                validation::validate_config_change(
                    &c.as_ref(),
                    old.map(SystemConfig::visible).as_ref(),
                )?;
                if c.settings().retention() != datamodel::views::of(&RetentionPolicy::forever()) {
                    return Err(Error::Invalid("unsupported retention"));
                }
            }
            CoreView::Secret(s) => {
                let s = s.as_ref();
                let previous = old.map(Secret::visible);
                validation::secret_owner(&s, previous.as_ref())?;
                if op == client::SECRET_VALUE
                    && s.purpose().is_some_and(SystemSecretPurpose::is_internal)
                {
                    return Err(Error::Denied);
                }
                if op == cluster::ACME_ATTEMPT_CERTIFICATE {
                    let attempt = stated::<AcmeIssuanceAttempt>(&event.mutations[1])?;
                    let pin = attempt
                        .certificate()
                        .ok_or(Error::Rule(Rule::AcmeCertificateShape))?
                        .secret();
                    crate::hold(
                        event.header.author_kind == datamodel::block::AuthorKind::Node
                            && attempt.initiator() == event.header.author
                            && attempt.state() == AcmeIssuanceState::Issued
                            && s.purpose() == Some(SystemSecretPurpose::IngressCertificate)
                            && s.ingress_hostname() == Some(attempt.hostname())
                            && (pin.secret_id(), pin.version().0) == (s.id(), h.version),
                        &law::ACME_ISSUANCE_ATTEMPT_INTERNAL_CERTIFICATE,
                    )?;
                }
            }
            CoreView::SecretPlacement(p) => {
                crate::hold(
                    p.space_id().is_some() || p.directory_id().is_none(),
                    &law::SECRET_PLACEMENT_DIRECTORY_IN_SPACE,
                )?;
                crate::hold(
                    old.is_none_or(|prior| {
                        SecretPlacement::visible(prior).space_id() == p.space_id()
                    }),
                    &law::SECRET_PLACEMENT_FIXED_AFTER_CREATION,
                )?;
            }
            CoreView::PlainValue(p) => {
                crate::hold(
                    old.is_none_or(|prior| PlainValue::visible(prior).space_id() == p.space_id()),
                    &law::PLAIN_VALUE_FIXED_AFTER_CREATION,
                )?;
            }
            CoreView::PlainValuePlacement(_)
            | CoreView::AssetPlacement(_)
            | CoreView::AssetDirectory(_)
            | CoreView::VaultDirectory(_) => {
                if let Some(prev) = old {
                    crate::hold(
                        proposal::directory(v).0 == proposal::directory(prev).0,
                        match v {
                            CoreView::PlainValuePlacement(_) => {
                                &law::PLAIN_VALUE_PLACEMENT_FIXED_AFTER_CREATION
                            }
                            CoreView::AssetPlacement(_) => {
                                &law::ASSET_PLACEMENT_FIXED_AFTER_CREATION
                            }
                            CoreView::AssetDirectory(_) => {
                                &law::ASSET_DIRECTORY_FIXED_AFTER_CREATION
                            }
                            _ => &law::VAULT_DIRECTORY_FIXED_AFTER_CREATION,
                        },
                    )?;
                }
            }
            CoreView::InstanceSession(s) => {
                // Historical trusted sessions can be bearer-only. A node
                // endorsement must bind the workload's signing key.
                match s.signing_public_key() {
                    Some(key) => super::proof::require(super::proof::valid_public(&key))?,
                    None => super::proof::require(event.signature.is_none())?,
                }
                let i = self.get::<Instance>(s.instance_id())?;
                if s.node_id() != event.header.author
                    || self.rows[&(INSTANCE, s.instance_id())].account
                        != Some(s.service_account().entity_key())
                {
                    return Err(Error::Rule(Rule::InstanceSessionAccount));
                }
                if s.node_id() != i.node_id() || !crate::resources::wants_running(i.state()) {
                    return Err(Error::Denied);
                }
                self.live(s.service_account().entity_key())?;
            }
            CoreView::AssetContent(content) => {
                crate::assets::visible_transition(
                    &content.as_ref(),
                    old.map(AssetContent::visible).as_ref(),
                )?;
                if before.is_some_and(|r| r.parts != row.parts) {
                    return Err(Error::Law(&law::ASSET_CONTENT_FIXED_CONTENT));
                }
            }
            CoreView::UserProfile(p) => {
                if let Some(previous) = before {
                    if previous.parts == row.parts {
                        return Err(Error::Rule(Rule::Unchanged));
                    }
                    let h = &event.header;
                    if op != client::ENTITY_WRITES
                        || h.author_kind != datamodel::block::AuthorKind::User
                        || h.session.is_some()
                        || h.author != p.user_id()
                        || self.get::<User>(p.user_id())?.status() != UserStatus::Active
                    {
                        return Err(Error::Denied);
                    }
                }
            }
            CoreView::User(_)
            | CoreView::UserInvite(_)
            | CoreView::AgentSessionInvite(_)
            | CoreView::NodeInvite(_) => {
                sessions::change(event, v, old, before.is_some_and(|r| r.parts != row.parts))?
            }
            CoreView::PrincipalInventory(v) => {
                let state = &control.state;
                let p = ::control::principal(state, v.principal_id()).ok_or(Error::Denied)?;
                super::proof::require(
                    event.header.author == u64::from(p.id)
                        && v.signing_key().to_owned_record()? == p.keys.signing_key,
                )?;
                if let Some(CoreView::PrincipalInventory(old)) =
                    before.and_then(|r| r.value.as_ref())
                {
                    crate::hold(
                        old.principal_id() == p.id,
                        &law::PRINCIPAL_INVENTORY_IDENTITY,
                    )?;
                }
            }
            CoreView::GuardKeyRecovery(_) => {
                crate::hold(before.is_none(), &law::GUARD_KEY_RECOVERY_NEVER_UPDATED)?;
            }
            CoreView::CustodialKeyRecovery(_) => {
                crate::hold(before.is_none(), &law::CUSTODIAL_KEY_RECOVERY_NEVER_UPDATED)?;
            }
            CoreView::NodeProfile(_) => {}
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

// Verify the structure of the evidence. Hash and signature verification
// require a trusted history and are outside this pass.
fn part_count(v: Option<&CoreView>) -> usize {
    match v {
        None | Some(CoreView::Whole(_)) => 0,
        Some(CoreView::Secret(_)) => 4,
        Some(CoreView::CustodialKeyRecovery(c)) => match c.material() {
            visible::CustodialKeyRecoveryMaterialView::Standard(_) => 2,
            visible::CustodialKeyRecoveryMaterialView::Threshold(_) => 3,
        },
        _ => 1,
    }
}

impl CoreVerifier {
    fn move_change(&self, event: &CoreEvent, m: &CoreMutation, v: &CoreView) -> Result<()> {
        let h = &m.header;
        let assigned = event
            .mutations
            .iter()
            .find(|m| m.header.kind == Clone)
            .unwrap();
        let from = (assigned.header.entity_type, assigned.header.source_id);
        let differs = if h.kind == Clone {
            // Resealing a secret changes its redacted partition. Other
            // clones must preserve the entire commitments list.
            cloned(self.live(from)?, v)? != *v
                || from.0 != SECRET && self.rows[&from].parts != m.commitments
        } else {
            let k = (h.entity_type, h.entity_id);
            if is_placement(k.0) {
                let prior = self
                    .rows
                    .get(&(k.0, from.1))
                    .ok_or(Error::Rule(Rule::MoveShape))?;
                if prior.parts != m.commitments {
                    return Err(Error::Rule(Rule::MoveMutationsDiffer));
                }
                return Ok(());
            }
            if matches!(k.0, SPACE_GRANT | SPACE_GRANT_TEMPLATE) {
                return Ok(());
            }
            let id = assigned.header.entity_id;
            let space = match self.live((from.0, id))? {
                CoreView::Deployment(d) => d.space_id(),
                CoreView::Secret(s) => s.space_id().ok_or(Error::Rule(Rule::MoveToSystemSecret))?,
                CoreView::PlainValue(p) => p.space_id(),
                CoreView::Whole(EntityView::Asset(a)) => a.space_id(),
                _ => return Err(Error::Rule(Rule::MoveShape)),
            };
            let version = self.rows[&from].version;
            let expected = rewritten(self.live(k)?, |target| {
                rewrite_target(target, from.0, from.1, version, id, space)
            })?;
            expected != v.as_bytes() || self.rows[&k].parts != m.commitments
        };
        if differs {
            return Err(Error::Rule(Rule::MoveMutationsDiffer));
        }
        Ok(())
    }
}

/// The clone that the source and the stated destination give.
fn cloned(source: &CoreView, stated: &CoreView) -> Result<CoreView> {
    let moved = |old, new| {
        if old == new {
            return Err(Error::Rule(Rule::MoveSameSpace));
        }
        Ok(new)
    };
    Ok(match (source, stated) {
        (CoreView::Deployment(p), CoreView::Deployment(n)) => {
            if p.scheduling().running() {
                return Err(Error::Rule(Rule::MoveNotStopped));
            }
            let space = moved(p.space_id(), n.space_id())?;
            CoreView::Deployment(p.with(|d| {
                d.id(n.id());
                d.space_id(space);
                d.volume_id(Some(p.volume_id().unwrap_or(p.id())));
            })?)
        }
        (CoreView::Whole(EntityView::Asset(p)), CoreView::Whole(EntityView::Asset(n))) => {
            let space = moved(p.space_id(), n.space_id())?;
            CoreView::Whole(EntityView::Asset(p.with(|a| {
                a.id(n.id());
                a.space_id(space);
            })?))
        }
        (CoreView::PlainValue(p), CoreView::PlainValue(n)) => {
            let space = moved(p.space_id(), n.space_id())?;
            CoreView::PlainValue(p.with(|v| {
                v.id(n.id());
                v.space_id(space);
            })?)
        }
        (CoreView::Secret(p), CoreView::Secret(n)) => {
            let space = moved(
                p.space_id().ok_or(Error::Rule(Rule::MoveOfSystemSecret))?,
                n.space_id().ok_or(Error::Rule(Rule::MoveToSystemSecret))?,
            )?;
            CoreView::Secret(p.with(|s| {
                s.id(n.id());
                s.space_id(Some(space));
            })?)
        }
        _ => return Err(Error::Malformed),
    })
}

/// The referrer of a moved entity after the move, in canonical bytes.
fn rewritten(
    referrer: &CoreView,
    rewrite: impl FnOnce(Target<'_>) -> Result<()>,
) -> Result<Vec<u8>> {
    Ok(match referrer {
        CoreView::Deployment(d) => {
            let mut config = d.to_owned_record()?;
            rewrite(Target::Deployment(&mut config))?;
            config.encoded()
        }
        CoreView::Whole(EntityView::Ingress(i)) => {
            let mut ingress = i.to_owned_record()?;
            rewrite(Target::Ingress(&mut ingress))?;
            ingress.encoded()
        }
        CoreView::Whole(EntityView::NetworkPolicy(p)) => {
            let mut policy = p.to_owned_record()?;
            rewrite(Target::NetworkPolicy(&mut policy))?;
            policy.encoded()
        }
        _ => return Err(Error::Malformed),
    })
}

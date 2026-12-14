//! The first pass uses only the mutation and its predecessor. The second
//! runs after every index has staged the complete proposed operation.
use crate::{
    Entity, EntityRecord, Error, Result, View, delta::Item, deployments, policies, references,
    series::*,
};
use datamodel::entities::core::*;
use std::collections::HashSet;

use crate::permissions::grants;
mod deployment;
mod enrollment;
pub(crate) use enrollment::validate_enrollment;

pub(crate) fn validate_change(item: &Item) -> Result<()> {
    let before = item.before.as_ref();
    let Some(value) = &item.value else {
        return validate_delete(item.header.entity_type, item.header.entity_id);
    };
    // Repeating a report or a reset advances its version even for identical data.
    if before == Some(value)
        && !matches!(value, Entity::InstanceStatus(_) | Entity::NixStoreReset(_))
    {
        return Err(Error::Invalid("unchanged entity"));
    }
    match value {
        Entity::Deployment(d) => {
            deployment::validate_deployment_change(d, before.map(Deployment::borrow))?
        }
        Entity::Instance(i) => validate_instance_change(i, before.map(Instance::borrow))?,
        Entity::Node(n) => validate_node(n)?,
        Entity::AcmeIssuanceAttempt(a) => {
            validate_attempt(a, before.map(AcmeIssuanceAttempt::borrow))?
        }
        Entity::NodeAccessPolicy(p) => policies::node(p)?,
        Entity::SpaceDomainPolicy(p) => policies::domain(p)?,
        Entity::Space(s) => validate_space(s, before.is_some())?,
        Entity::NodeProfile(p) => label(&p.name)?,
        Entity::NixStoreReset(r) => {
            if r.repo.is_empty() || r.repo.len() > 512 {
                return Err(Error::Invalid("repository must be 1 to 512 bytes"));
            }
            if before.is_some_and(|v| NixStoreReset::borrow(v).repo != r.repo) {
                return Err(Error::Invalid("reset repository is fixed"));
            }
        }
        Entity::ServiceAccount(a) => label(&a.name)?,
        Entity::SystemConfig(c) => validate_config_change(c, before.map(SystemConfig::borrow))?,
        Entity::Secret(v) => {
            validate_sealed_secret(v)?;
            validate_file_change(
                &v.fs.key,
                v.space_id,
                before.map(|v| Secret::borrow(v).space_id),
                true,
            )?;
        }
        Entity::PlainValue(v) => validate_file_change(
            &v.fs.key,
            v.space_id,
            before.map(|v| PlainValue::borrow(v).space_id),
            false,
        )?,
        Entity::AssetContent(v) => crate::assets::validate(v, before.map(AssetContent::borrow))?,
        Entity::Asset(v) => validate_file_change(
            &v.fs.key,
            v.space_id,
            before.map(|v| Asset::borrow(v).space_id),
            false,
        )?,
        Entity::VaultDirectory(v) => validate_file_change(
            &v.key,
            v.space_id,
            before.map(|v| VaultDirectory::borrow(v).space_id),
            false,
        )?,
        Entity::AssetDirectory(v) => validate_file_change(
            &v.key,
            v.space_id,
            before.map(|v| AssetDirectory::borrow(v).space_id),
            false,
        )?,
        Entity::AuthzGrant(g) => grants::grant(g)?,
        Entity::AuthzGrantTemplate(t) => grants::template(t)?,
        // No additional value or transition checks implemented for these series.
        Entity::NetworkPolicy(_)
        | Entity::User(_)
        | Entity::InstanceStatus(_)
        | Entity::NodeObservedStatus(_)
        | Entity::AgentSession(_)
        | Entity::UserSession(_)
        | Entity::SecretKeyslot(_)
        | Entity::LogChunk(_)
        | Entity::DeploymentMetricsChunk(_)
        | Entity::NodeMetricsChunk(_)
        | Entity::UserInvite(_)
        | Entity::UserRecovery(_)
        | Entity::NodeInvite(_)
        | Entity::NodeReportedStatus(_)
        | Entity::InstanceSession(_)
        | Entity::RootKey(_)
        | Entity::AgentSessionInvite(_) => {}
    }
    Ok(())
}

fn validate_attempt(a: &AcmeIssuanceAttempt, previous: Option<&AcmeIssuanceAttempt>) -> Result<()> {
    use AcmeIssuanceState::*;
    if a.attempt.0 == 0
        || !a.answering_nodes.contains(&a.initiator)
        || (matches!(a.state, ChallengePosted | ChallengeReady) && a.challenge.is_none())
        || (a.state == Issued) != a.certificate.is_some()
        || (a.state == Failed) != a.failure.is_some()
    {
        return Err(Error::Invalid("invalid issuance attempt"));
    }
    if let Some(old) = previous {
        if old.hostname != a.hostname
            || old.initiator != a.initiator
            || old.method != a.method
            || old.attempt != a.attempt
            || old.answering_nodes != a.answering_nodes
        {
            return Err(Error::Invalid("issuance assignment is fixed"));
        }
        if !matches!(
            (old.state, a.state),
            (Requested, ChallengePosted | Issued | Failed)
                | (ChallengePosted, ChallengePosted | ChallengeReady | Failed)
                | (ChallengeReady, Issued | Failed)
        ) {
            return Err(Error::Invalid("invalid issuance transition"));
        }
    } else if a.state != Requested {
        return Err(Error::Invalid("a new attempt must be requested"));
    }
    Ok(())
}

fn validate_delete(series: u32, id: u64) -> Result<()> {
    match series {
        SPACE if id < 2 => Err(Error::Invalid("built-in space is fixed")),
        SYSTEM_CONFIG => Err(Error::Invalid("system configuration is a singleton")),
        NIX_STORE_RESET => Err(Error::Invalid("repository resets cannot be deleted")),
        INSTANCE | NODE => Err(Error::Invalid(
            "instances are finalised and nodes are evicted",
        )),
        _ => Ok(()),
    }
}

fn label(name: &Label) -> Result<()> {
    if name.0.is_empty() || name.0.trim() != name.0 {
        return Err(Error::Invalid("invalid label"));
    }
    Ok(())
}

fn validate_space(space: &Space, update: bool) -> Result<()> {
    if update && space.id.0 < 2 {
        return Err(Error::Invalid("built-in space is fixed"));
    }
    if space.id.0 > 65535 {
        return Err(Error::Invalid("space number exceeds 16 bits"));
    }
    label(&space.name)
}

fn validate_node(n: &Node) -> Result<()> {
    label(&n.operator.name)?;
    // Node.primary_not_drained applies to the resulting roles and status.
    if n.operator.roles.contains(&NodeRole::Primary)
        && matches!(
            n.status,
            NodeLifecycleStatus::MemberDraining | NodeLifecycleStatus::MemberEvicted
        )
    {
        return Err(Error::Invalid("primary node cannot drain or be evicted"));
    }
    Ok(())
}

pub(crate) fn validate_operator_update(held: &Node, n: &Node) -> Result<()> {
    use NodeLifecycleStatus::*;
    let accepting = held.status == EnrollmentRequested && n.status == MemberNormal;
    if held.status != n.status {
        match (held.status, n.status) {
            (EnrollmentRequested, MemberNormal) if n.operator.enrolled_time.is_some() => {}
            (EnrollmentRequested, EnrollmentCancelled) => {}
            (
                MemberNormal | MemberMissing | MemberUnhealthy | MemberDraining,
                MemberNormal | MemberDraining | MemberEvicted,
            ) => {}
            _ => return Err(Error::Invalid("invalid node status transition")),
        }
    }
    if n.software != held.software {
        if crate::resources::member(held).is_err() || crate::resources::member(n).is_err() {
            return Err(Error::Invalid("only members can change worker software"));
        }
        if let Some(pair) = &n.software {
            let version = &pair.agent.version.0;
            if pair.agent.version != pair.reconciler.version
                || pair.agent.sha256.is_none()
                || pair.reconciler.sha256.is_none()
                || !version.starts_with(|c: char| c.is_ascii_alphanumeric())
                || !version
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.' | b'_'))
            {
                return Err(Error::Invalid(
                    "expected one worker version and both binary hashes",
                ));
            }
        }
    }
    if n.reported != held.reported
        || n.invite != held.invite
        || n.operator.roles != held.operator.roles
        || (!accepting && n.operator.enrolled_time != held.operator.enrolled_time)
        || (!accepting
            && matches!(
                held.status,
                EnrollmentRequested | EnrollmentCancelled | MemberEvicted
            )
            && n.profile != held.profile)
    {
        return Err(Error::Invalid(
            "operator write changes fields owned by the node or primary",
        ));
    }
    Ok(())
}

fn validate_config_change(c: &SystemConfig, before: Option<&SystemConfig>) -> Result<()> {
    if c.id.0 != 1 {
        return Err(Error::Invalid("system configuration is a singleton"));
    }
    if c.network_ula_prefix[0] != 253
        || before.is_some_and(|old| old.network_ula_prefix != c.network_ula_prefix)
    {
        return Err(Error::Invalid("invalid or changed ULA prefix"));
    }
    Ok(())
}

fn validate_sealed_secret(v: &Secret) -> Result<()> {
    if v.value.is_some()
        || !v.sealed.as_ref().is_some_and(|data| {
            data.smk_version.0 > 0 && !data.ciphertext.0.is_empty() && !data.nonce.0.is_empty()
        })
    {
        return Err(Error::Invalid("a stored secret must be sealed"));
    }
    Ok(())
}

fn validate_file_change(
    name: &FileName,
    space: SpaceNumber,
    previous: Option<SpaceNumber>,
    allow_system: bool,
) -> Result<()> {
    let name = &name.0;
    if (space.0 == 0 && !allow_system)
        || name.is_empty()
        || name.len() > 255
        || name.trim() != name
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', '\0'])
    {
        return Err(Error::Invalid("invalid file name or space"));
    }
    if previous.is_some_and(|old| old != space) {
        return Err(Error::Invalid("file space is fixed"));
    }
    Ok(())
}

fn validate_instance_change(i: &Instance, before: Option<&Instance>) -> Result<()> {
    use InstanceTarget::*;
    if (i.state == Pending) != i.pending_resource.is_some()
        || (i.state == Finalized) != i.ending.is_some()
    {
        return Err(Error::Invalid("invalid pending resource or ending"));
    }
    let valid = if let Some(old) = before {
        if (old.node_id, old.instance_ordinal, &old.deployment)
            != (i.node_id, i.instance_ordinal, &i.deployment)
        {
            return Err(Error::Invalid("instance assignment is fixed"));
        }
        matches!(
            (old.state, i.state),
            // A pending instance can start waiting on a different resource.
            (Pending, Pending | RunServing | RunStandby | Finalized)
                | (RunStandby, RunServing | Terminate | Finalized)
                | (RunServing, RunDraining | Terminate | Finalized)
                | (RunDraining, Terminate | Finalized)
                | (Terminate, Finalized)
        )
    } else {
        matches!(i.state, RunServing | RunStandby | Pending)
    };
    if !valid {
        return Err(Error::Invalid("invalid instance transition"));
    }
    Ok(())
}

/// Run each shared index or cross-series check once for its entire batch.
pub(crate) fn validate_proposal(view: &View<'_>, protect_admin: bool) -> Result<()> {
    let changes = view.operation;
    let indexes = view.laws();
    if changes.affects(&[DEPLOYMENT]) {
        deployment::validate_deployment_claims(view)?;
    }
    if changes.affects(&[INSTANCE]) {
        indexes.deployments.check_serving_ordinals()?;
    }
    if changes.affects(&[SPACE, NODE, NODE_PROFILE, NIX_STORE_RESET, ACME_ISSUANCE]) {
        indexes.names.check_unique()?;
    }
    if changes.affects(&[
        USER,
        AGENT_SESSION,
        USER_SESSION,
        SERVICE_ACCOUNT,
        GRANT_TEMPLATE,
        GRANT,
        SPACE_DOMAIN_POLICY,
        NODE_ACCESS_POLICY,
    ]) {
        indexes.access.check_names_and_credentials()?;
    }
    if changes.affects(&[LOG_CHUNK, DEPLOYMENT_METRICS, NODE_METRICS]) {
        indexes.reports.check_sequences()?;
    }
    if changes.affects(&[SECRET, PLAIN_VALUE, VAULT_DIRECTORY]) {
        indexes.files.check_vault_names()?;
    }
    if changes.affects(&[ASSET_CONTENT]) {
        indexes.files.check_content_keys()?;
    }
    if changes.affects(&[ASSET, ASSET_DIRECTORY]) {
        indexes.files.check_asset_names()?;
    }

    for item in &changes.items {
        let (series, id) = (item.header.entity_type, item.header.entity_id);
        let Some(value) = &item.value else {
            // An instance may keep running a pinned version of a deleted deployment.
            if view
                .referring_to(series, id)
                .any(|(source, _)| !(series == DEPLOYMENT && source == INSTANCE))
            {
                return Err(Error::Referenced { series, id });
            }
            continue;
        };
        match value {
            Entity::Deployment(d) => deployment::validate_deployment(
                view,
                d,
                item.before.as_ref().map(Deployment::borrow),
            )?,
            Entity::Instance(i) => validate_instance(view, i, item.before.is_none())?,
            Entity::Node(n) => validate_node_references(view, n)?,
            Entity::SystemConfig(c) => validate_settings(view, c)?,
            Entity::Secret(v) => {
                validate_directory(view, VAULT_DIRECTORY, v.space_id, v.fs.directory_id)?
            }
            Entity::PlainValue(v) => {
                validate_directory(view, VAULT_DIRECTORY, v.space_id, v.fs.directory_id)?
            }
            Entity::VaultDirectory(v) => {
                validate_directory(view, VAULT_DIRECTORY, v.space_id, v.parent_id)?
            }
            Entity::Asset(v) => {
                validate_directory(view, ASSET_DIRECTORY, v.space_id, v.fs.directory_id)?;
                if matches!(
                    view.require::<AssetContent>(v.content_id)?.state,
                    AssetContentState::Deleting(_)
                ) {
                    return Err(Error::Denied);
                }
            }
            Entity::AssetDirectory(v) => {
                validate_directory(view, ASSET_DIRECTORY, v.space_id, v.parent_id)?
            }
            Entity::AuthzGrantTemplate(t) => {
                validate_references(view, value)?;
                grants::check_dependants(view, t.id)?;
            }
            Entity::UserInvite(i) => {
                validate_references(view, value)?;
                grants::check_invite(view, i)?;
            }
            Entity::AuthzGrant(grant) => {
                grants::check_binding(view, grant)?;
                validate_references(view, value)?;
                if let Some(users) = &grant.users.exact_users
                    && users.iter().any(|&user| !indexes.access.approved(user))
                {
                    return Err(Error::Invalid("grant requires approved users"));
                }
            }
            Entity::NetworkPolicy(policy) => {
                validate_references(view, value)?;
                let space = |peer: &NetworkPolicyPeer| -> Result<SpaceNumber> {
                    match &peer.target {
                        NetworkPolicyPeerTarget::SpacePeer(s) => Ok(s.space_id),
                        NetworkPolicyPeerTarget::DeploymentPeer(d) => {
                            Ok(view.require::<Deployment>(d.deployment_id)?.space_id)
                        }
                    }
                };
                if space(&policy.source)? == space(&policy.destination)? {
                    return Err(Error::Invalid(
                        "network policy peers must be in different spaces",
                    ));
                }
            }
            Entity::NodeAccessPolicy(_)
            | Entity::SpaceDomainPolicy(_)
            | Entity::User(_)
            | Entity::AgentSession(_)
            | Entity::UserSession(_)
            | Entity::UserRecovery(_)
            | Entity::AgentSessionInvite(_)
            | Entity::InstanceStatus(_)
            | Entity::NodeObservedStatus(_)
            | Entity::NodeReportedStatus(_)
            | Entity::SecretKeyslot(_)
            | Entity::LogChunk(_)
            | Entity::DeploymentMetricsChunk(_)
            | Entity::NodeMetricsChunk(_)
            | Entity::AcmeIssuanceAttempt(_) => validate_references(view, value)?,
            Entity::Space(_)
            | Entity::NixStoreReset(_)
            | Entity::NodeProfile(_)
            | Entity::ServiceAccount(_)
            | Entity::RootKey(_)
            | Entity::NodeInvite(_)
            | Entity::AssetContent(_)
            | Entity::InstanceSession(_) => {}
        }
    }
    if protect_admin && !grants::has_admin(view)? {
        return Err(Error::Invalid(
            "cannot remove the last cluster administrator",
        ));
    }
    if changes.affects(&[NODE_ACCESS_POLICY]) {
        view.check_placements()?;
    }
    if changes.affects(&[SPACE_DOMAIN_POLICY]) {
        view.check_domains()?;
    }
    if changes.items.iter().any(|item| {
        item.value.is_none() && matches!(item.header.entity_type, SECRET | PLAIN_VALUE | ASSET)
    }) {
        validate_pinned_files(view)?;
    }
    Ok(())
}

fn require_live(view: &View<'_>, series: u32, id: u64) -> Result<()> {
    if !view.exists(series, id) {
        return Err(Error::Missing { series, id });
    }
    Ok(())
}

fn validate_references(view: &View<'_>, value: &Entity) -> Result<()> {
    let mut missing = None;
    references::references(value, |(series, id)| {
        if !view.exists(series, id) {
            missing = Some(Error::Missing { series, id });
        }
    });
    match missing {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn validate_node_references(view: &View<'_>, n: &Node) -> Result<()> {
    if matches!(
        n.status,
        NodeLifecycleStatus::EnrollmentRequested
            | NodeLifecycleStatus::MemberNormal
            | NodeLifecycleStatus::MemberMissing
            | NodeLifecycleStatus::MemberUnhealthy
            | NodeLifecycleStatus::MemberDraining
    ) && !view.laws().underlay_fits(&n.reported.underlay_address)
    {
        return Err(Error::Invalid(
            "node underlay address family differs from members",
        ));
    }
    if let Some(id) = n.profile {
        require_live(view, NODE_PROFILE, id)?;
    }
    if let Some(id) = n.invite {
        require_live(view, NODE_INVITE, id)?;
    }
    use NodeLifecycleStatus::*;
    if !matches!(
        n.status,
        MemberNormal | MemberUnhealthy | MemberMissing | MemberDraining
    ) && view.referring_to(NODE, n.id).any(|(s, _)| s == DEPLOYMENT)
    {
        return Err(Error::Referenced {
            series: NODE,
            id: n.id,
        });
    }
    Ok(())
}

fn validate_instance(view: &View<'_>, i: &Instance, creating: bool) -> Result<()> {
    let r = &i.deployment;
    require_live(view, NODE, i.node_id)?;
    // Existing instances can finish after their deployment was deleted.
    if creating {
        require_live(view, DEPLOYMENT, r.deployment_id)?;
    }
    let d = view.pinned::<Deployment>(r.deployment_id, r.version.0)?;
    if i.state != InstanceTarget::Finalized {
        view.check_hosts(&d)?;
    }
    if deployments::node(&d) != i.node_id {
        return Err(Error::Invalid("instance on wrong node"));
    }
    Ok(())
}

fn validate_settings(view: &View<'_>, c: &SystemConfig) -> Result<()> {
    let mut refs = vec![];
    references::settings(&c.settings, |s, id, v| refs.push((s, id, v)));
    for (s, id, v) in refs {
        require_live(view, s, id)?;
        pinned_space(view, s, id, v)?;
    }
    Ok(())
}

fn validate_directory(
    view: &View<'_>,
    directory: u32,
    space: SpaceNumber,
    mut parent: Option<u64>,
) -> Result<()> {
    require_live(view, SPACE, space.0)?;
    let mut seen = HashSet::new();
    while let Some(p) = parent {
        if !seen.insert(p) {
            return Err(Error::Invalid("directory cycle"));
        }
        let (owner, next) = view.directory(directory, p).ok_or(Error::Missing {
            series: directory,
            id: p,
        })?;
        if owner != space {
            return Err(Error::Invalid("directory in another space"));
        }
        parent = next;
    }
    Ok(())
}

fn pinned_space(view: &View<'_>, s: u32, id: u64, v: PositiveU32) -> Result<SpaceNumber> {
    Ok(match s {
        SECRET => {
            let secret = view.pinned::<Secret>(id, v.0)?;
            if crate::permissions::internal_secret(&secret) {
                return Err(Error::Denied);
            }
            secret.space_id
        }
        PLAIN_VALUE => view.pinned::<PlainValue>(id, v.0)?.space_id,
        ASSET => view.pinned::<Asset>(id, v.0)?.space_id,
        _ => unreachable!(),
    })
}

// Running instances can still need files released by the current deployment.
fn validate_pinned_files(view: &View<'_>) -> Result<()> {
    let changes = view.operation;
    for (id, version) in view.pins() {
        let d = view.pinned::<Deployment>(id, version.0)?;
        let mut held = None;
        deployments::pins(&d, |s, i, _| {
            if let Some(&pos) = changes.last.get(&(s, i))
                && changes.items[pos].value.is_none()
            {
                held = Some((s, i));
            }
        });
        if let Some((series, id)) = held {
            return Err(Error::Referenced { series, id });
        }
    }
    Ok(())
}

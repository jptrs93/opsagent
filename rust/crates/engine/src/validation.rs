//! The first pass uses only the mutation and its predecessor. The second
//! runs after every index has staged the complete proposed operation.
use crate::{
    Entity, EntityRecord, Error, Result, View, delta::Item, deployments, policies, references,
    series::*,
};
use datamodel::entities::core::*;
use std::collections::HashSet;
use std::net::{IpAddr, Ipv6Addr};

use crate::permissions::grants;
mod deployment;
mod enrollment;
pub(crate) use enrollment::validate_enrollment;

pub(crate) fn validate_change(item: &Item) -> Result<()> {
    let before = item.before.as_ref();
    let Some(value) = &item.value else {
        return validate_delete(item.header.entity_type, item.header.entity_id, before);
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
        Entity::NodeAccessPolicy(p) => policies::node(p, before.map(NodeAccessPolicy::borrow))?,
        Entity::SpaceDomainPolicy(p) => policies::domain(p)?,
        Entity::Space(s) => validate_space(s, before.is_some())?,
        Entity::NodeProfile(p) => validate_profile(p)?,
        Entity::NixStoreReset(r) => {
            if r.repo.0.is_empty() || r.repo.0.len() > 512 {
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
            if v.space_id.is_none() && v.fs.directory_id.is_some() {
                return Err(Error::Invalid("a system secret has no directory"));
            }
            validate_file_change(
                &v.fs.key,
                v.space_id,
                before.map(|v| Secret::borrow(v).space_id),
            )?;
        }
        Entity::PlainValue(v) => validate_file_change(
            &v.fs.key,
            v.space_id,
            before.map(|v| PlainValue::borrow(v).space_id),
        )?,
        Entity::AssetContent(v) => crate::assets::validate(v, before.map(AssetContent::borrow))?,
        Entity::Asset(v) => validate_file_change(
            &v.fs.key,
            v.space_id,
            before.map(|v| Asset::borrow(v).space_id),
        )?,
        Entity::VaultDirectory(v) => validate_file_change(
            &v.key,
            v.space_id,
            before.map(|v| VaultDirectory::borrow(v).space_id),
        )?,
        Entity::AssetDirectory(v) => validate_file_change(
            &v.key,
            v.space_id,
            before.map(|v| AssetDirectory::borrow(v).space_id),
        )?,
        Entity::AuthzGrant(g) => grants::grant(g)?,
        Entity::AuthzGrantTemplate(t) => grants::template(t)?,
        Entity::NetworkPolicy(p) => {
            for m in &p.ports {
                port(m.range.start)?;
                port(m.range.end)?;
                if m.range.start > m.range.end {
                    return Err(Error::Invalid("port range is not ordered"));
                }
            }
        }
        Entity::InstanceStatus(s) => {
            if let Some(pid) = s.runner.as_ref().and_then(|r| r.running_pid) {
                positive(pid)?;
            }
        }
        Entity::User(u) => validate_user(u, before.map(User::borrow))?,
        // No additional value or transition checks implemented for these series.
        Entity::NodeObservedStatus(_)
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
        || a.challenge
            .as_ref()
            .is_some_and(|c| c.token.0.is_empty() || c.key_authorization.0.is_empty())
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

fn validate_delete(series: u32, id: u64, before: Option<&Entity>) -> Result<()> {
    match series {
        SPACE if id == 1 => Err(Error::Invalid("built-in space is fixed")),
        SYSTEM_CONFIG => Err(Error::Invalid("system configuration is a singleton")),
        NIX_STORE_RESET => Err(Error::Invalid("repository resets cannot be deleted")),
        INSTANCE | NODE => Err(Error::Invalid(
            "instances are finalised and nodes are evicted",
        )),
        _ => match before {
            Some(Entity::Deployment(d)) if d.scheduling.running => {
                Err(Error::Invalid("deployment must be stopped"))
            }
            Some(Entity::NodeAccessPolicy(p)) if p.builtin != NodeAccessBuiltin::None => {
                Err(Error::Invalid("built-in node access policy is fixed"))
            }
            _ => Ok(()),
        },
    }
}

fn label(name: &Label) -> Result<()> {
    if name.0.is_empty() || name.0.trim() != name.0 {
        return Err(Error::Invalid("invalid label"));
    }
    Ok(())
}

fn port(p: Port) -> Result<()> {
    if !(1..=65535).contains(&p.0) {
        return Err(Error::Invalid("port out of range"));
    }
    Ok(())
}

fn positive(v: PositiveU32) -> Result<()> {
    if v.0 == 0 {
        return Err(Error::Invalid("expected a positive number"));
    }
    Ok(())
}

fn positive_u64(v: PositiveU64) -> Result<()> {
    if v.0 == 0 {
        return Err(Error::Invalid("expected a positive number"));
    }
    Ok(())
}

fn distinct<T: PartialEq>(items: &[T]) -> bool {
    items
        .iter()
        .enumerate()
        .all(|(i, item)| !items[..i].contains(item))
}

fn account_names(users: &[NonEmptyString]) -> Result<()> {
    if users.iter().any(|user| {
        let name = user.0.as_bytes();
        name.is_empty()
            || name.len() > 32
            || !matches!(name[0], b'a'..=b'z' | b'_')
            || !name
                .iter()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
    }) || !distinct(users)
    {
        return Err(Error::Invalid("invalid or repeated account name"));
    }
    Ok(())
}

fn validate_profile(p: &NodeProfile) -> Result<()> {
    label(&p.name)?;
    if let Some(ssh) = &p.ssh {
        if ssh.mode == SshKeysMode::Exact && !ssh.password_authentication && ssh.access.is_empty() {
            return Err(Error::Invalid("exact SSH keys leave no way in"));
        }
        for access in &ssh.access {
            if access.users.is_empty() || access.authorized_keys.is_empty() {
                return Err(Error::Invalid("SSH access needs a user and a key"));
            }
            account_names(&access.users)?;
            let mut keys = vec![];
            for k in &access.authorized_keys {
                if k.key.0.is_empty()
                    || k.key
                        .0
                        .chars()
                        .chain(k.comment.chars())
                        .any(char::is_control)
                {
                    return Err(Error::Invalid("SSH key is empty or not one line"));
                }
                let mut fields = k.key.0.split([' ', '\t']).filter(|f| !f.is_empty());
                keys.push((fields.next(), fields.next()));
            }
            if !distinct(&keys) {
                return Err(Error::Invalid("SSH key listed twice"));
            }
        }
    }
    if let Some(sudo) = &p.sudo {
        account_names(&sudo.passwordless_users)?;
    }
    Ok(())
}

fn validate_user(u: &User, before: Option<&User>) -> Result<()> {
    let credentials = &u.authentication.credentials;
    if credentials
        .iter()
        .any(|c| c.id.0.is_empty() || c.data.0.is_empty())
    {
        return Err(Error::Invalid("empty credential"));
    }
    if let Some(old) = before
        && credentials.iter().any(|c| {
            old.authentication
                .credentials
                .iter()
                .any(|held| held.id == c.id && held.created_at != c.created_at)
        })
    {
        return Err(Error::Invalid("credential creation time is fixed"));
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
    if n.reported
        .agent
        .as_ref()
        .is_some_and(|a| a.version.0.is_empty())
    {
        return Err(Error::Invalid("empty agent version"));
    }
    if let Some(capacity) = &n.reported.capacity {
        positive(capacity.cpu_count)?;
        positive_u64(capacity.memory_bytes)?;
        positive_u64(capacity.disk_bytes)?;
        for device in &capacity.devices {
            if let Some(memory) = device.memory_bytes {
                positive_u64(memory)?;
            }
        }
        if capacity
            .devices
            .iter()
            .any(|d| d.id.0.is_empty() || d.model.0.is_empty())
            || !capacity
                .devices
                .windows(2)
                .all(|pair| (pair[0].kind, &pair[0].id) < (pair[1].kind, &pair[1].id))
        {
            return Err(Error::Invalid("invalid node devices"));
        }
    }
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

fn validate_file_change<S: PartialEq>(
    name: &FileName,
    space: S,
    previous: Option<S>,
) -> Result<()> {
    let name = &name.0;
    if name.is_empty()
        || name.len() > 255
        || name.trim() != name
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', '\0'])
    {
        return Err(Error::Invalid("invalid file name"));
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
            // An invite holds nothing that its suggested grants name.
            if view.referring_to(series, id).any(|(source, _)| {
                source != USER_INVITE && !(series == DEPLOYMENT && source == INSTANCE)
            }) {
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
                if let Some(space) = v.space_id {
                    validate_directory(view, VAULT_DIRECTORY, space, v.fs.directory_id)?
                }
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
                let suggested =
                    matches!(&item.before, Some(Entity::UserInvite(old)) if old.grants == i.grants);
                if !suggested {
                    validate_references(view, value)?;
                    grants::check_invite(view, i)?;
                }
            }
            Entity::AuthzGrant(grant) => {
                grants::check_binding(view, grant)?;
                validate_references(view, value)?;
                if let AuthzGrantUsers::AuthzExactUsers(exact) = &grant.users
                    && exact
                        .users
                        .iter()
                        .any(|&user| !indexes.access.approved(user))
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
    let s = &c.settings;
    let mut refs = vec![];
    references::settings(s, |s, id, v| refs.push((s, id, v)));
    for (s, id, v) in refs {
        require_live(view, s, id)?;
        pinned_space(view, s, id, v)?;
    }
    for setting in [
        &s.https_web.tls_self_managed,
        &s.backup.enabled,
        &s.large_assets.use_separate_s3,
        &s.large_assets.keep_local_copy,
        &s.auth.require_passkey,
        &s.archive.enabled,
    ] {
        flag(view, setting)?;
    }
    let http = flag(view, &s.http_web.enabled)?;
    let https = flag(view, &s.https_web.enabled)?;
    if !http && !https {
        return Err(Error::Invalid("no web listener is enabled"));
    }
    let http_listen = text(view, &s.http_web.listen)?;
    let https_listen = text(view, &s.https_web.listen)?;
    let cluster_listen = text(view, &s.cluster.listen)?;
    let valid = |listen: &str| {
        host_port(listen.trim()).is_some_and(|(host, port)| {
            !port.is_empty()
                && host
                    .parse::<Ipv6Addr>()
                    .map_or(true, |a| a.to_ipv4_mapped().is_none())
        })
    };
    if http && !valid(&http_listen) || https && !valid(&https_listen) || !valid(&cluster_listen) {
        return Err(Error::Invalid("invalid listen address"));
    }
    if http && https && http_listen.trim() == https_listen.trim() {
        return Err(Error::Invalid("web listeners share a listen address"));
    }
    let held = listeners(view, s)?;
    for (node, _, id) in view.laws().deployments.placements() {
        if primary(&view.require::<Node>(node)?) {
            deployment::validate_listeners(&view.require::<Deployment>(id)?, &held)?;
        }
    }
    Ok(())
}

fn flag(view: &View<'_>, setting: &BoolSetting) -> Result<bool> {
    match &setting.value {
        BoolSettingValue::Bool(v) => Ok(*v),
        BoolSettingValue::PlainValueRef(r) => view
            .pinned::<PlainValue>(r.plain_value_id, r.version.0)?
            .value
            .parse()
            .map_err(|_| Error::Invalid("setting names a value that is not true or false")),
    }
}

fn text(view: &View<'_>, setting: &StringSetting) -> Result<String> {
    Ok(match &setting.value {
        StringSettingValue::String(v) => v.clone(),
        StringSettingValue::PlainValueRef(r) => {
            view.pinned::<PlainValue>(r.plain_value_id, r.version.0)?
                .value
        }
    })
}

fn host_port(listen: &str) -> Option<(&str, &str)> {
    let (host, port) = listen.rsplit_once(':')?;
    let host = match host.strip_prefix('[') {
        Some(rest) => rest.strip_suffix(']')?,
        None if host.contains(':') => return None,
        None => host,
    };
    (!host.contains(['[', ']']) && !port.contains(['[', ']'])).then_some((host, port))
}

fn primary(n: &Node) -> bool {
    n.operator.roles.contains(&NodeRole::Primary)
}

/// A listener without an address holds its port on every address.
struct Listener {
    address: Option<IpAddr>,
    port: u32,
}

fn listeners(view: &View<'_>, s: &ClusterSettings) -> Result<Vec<Listener>> {
    let mut held = vec![];
    for (enabled, listen) in [
        (Some(&s.http_web.enabled), &s.http_web.listen),
        (Some(&s.https_web.enabled), &s.https_web.listen),
        (None, &s.cluster.listen),
    ] {
        if match enabled {
            Some(setting) => flag(view, setting)?,
            None => true,
        } {
            held.extend(listener(text(view, listen)?.trim()));
        }
    }
    Ok(held)
}

fn listener(listen: &str) -> Option<Listener> {
    let (host, port) = host_port(listen)?;
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port = port.parse().ok().filter(|p| (1..=65535).contains(p))?;
    let address = match host {
        "" => None,
        host => Some(host.parse::<IpAddr>().ok()?).filter(|a| !a.is_unspecified()),
    };
    Some(Listener { address, port })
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

/// None for a system secret.
fn pinned_space(view: &View<'_>, s: u32, id: u64, v: PositiveU32) -> Result<Option<SpaceNumber>> {
    Ok(match s {
        SECRET => {
            let secret = view.pinned::<Secret>(id, v.0)?;
            if crate::permissions::internal_secret(&secret) {
                return Err(Error::Denied);
            }
            secret.space_id
        }
        PLAIN_VALUE => Some(view.pinned::<PlainValue>(id, v.0)?.space_id),
        ASSET => Some(view.pinned::<Asset>(id, v.0)?.space_id),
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

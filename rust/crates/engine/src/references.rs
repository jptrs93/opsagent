use datamodel::entities::core::*;

use crate::{Entity, deployments, series::*};

/// A single reverse walk supports deletion and rechecking dependants
/// after a move, policy edit, node transition or change of user status.
pub(crate) fn references(value: &Entity, mut add: impl FnMut((u32, u64))) {
    match value {
        Entity::Deployment(d) => {
            add((SPACE, d.space_id.0));
            add((NODE, deployments::node(d)));
            if let Some(account) = d.spec.service_account {
                add((SERVICE_ACCOUNT, account));
            }
            for env in deployments::runtime(d).env_vars.values() {
                if let ContainerRuntimeEnvVars::AddressEnv(a) = env {
                    add((SPACE, a.space_id.0));
                    add((DEPLOYMENT, a.deployment_id));
                }
            }
            for m in &deployments::runtime(d).cross_deployment_mounts {
                add((DEPLOYMENT, m.deployment_id));
            }
            deployments::pins(d, |s, id, _| add((s, id)));
        }
        Entity::Instance(i) => {
            add((NODE, i.node_id));
            add((DEPLOYMENT, i.deployment.deployment_id));
        }
        Entity::Node(n) => {
            if let Some(id) = n.profile {
                add((NODE_PROFILE, id));
            }
            if let Some(id) = n.invite {
                add((NODE_INVITE, id));
            }
        }
        Entity::NetworkPolicy(p) => {
            for peer in [&p.source.target, &p.destination.target] {
                match peer {
                    NetworkPolicyPeerTarget::SpacePeer(s) => add((SPACE, s.space_id.0)),
                    NetworkPolicyPeerTarget::DeploymentPeer(d) => {
                        add((DEPLOYMENT, d.deployment_id))
                    }
                }
            }
        }
        Entity::Secret(v) => file(v.space_id, VAULT_DIRECTORY, v.fs.directory_id, add),
        Entity::PlainValue(v) => file(v.space_id, VAULT_DIRECTORY, v.fs.directory_id, add),
        Entity::VaultDirectory(d) => file(d.space_id, VAULT_DIRECTORY, d.parent_id, add),
        Entity::Asset(v) => {
            file(v.space_id, ASSET_DIRECTORY, v.fs.directory_id, &mut add);
            add((ASSET_CONTENT, v.content_id));
        }
        Entity::AssetDirectory(d) => file(d.space_id, ASSET_DIRECTORY, d.parent_id, add),
        Entity::NodeAccessPolicy(p) => {
            for &id in p
                .nodes
                .exact_nodes
                .iter()
                .chain(&p.nodes.all_nodes_excluding)
                .flatten()
            {
                add((NODE, id));
            }
            spaces(&p.rule.selector.spaces, &mut add);
        }
        Entity::SpaceDomainPolicy(p) => spaces(&p.rule.selector.spaces, &mut add),
        Entity::AuthzGrant(g) => {
            for &id in g
                .users
                .exact_users
                .iter()
                .chain(&g.users.all_users_excluding)
                .flatten()
            {
                add((USER, id));
            }
            for &id in g.users.exact_service_accounts.iter().flatten() {
                add((SERVICE_ACCOUNT, id));
            }
            match &g.grant {
                AuthzGrantGrant::AuthzRule(r) => rule(r, &mut add),
                AuthzGrantGrant::AuthzTemplateGrant(t) => binding(t, &mut add),
            }
        }
        Entity::AuthzGrantTemplate(t) => {
            for rule in &t.spec.rules {
                if let AuthzTemplateSelectorSpaces::AuthzSpaceSelector(s) = &rule.selector.spaces {
                    spaces(s, &mut add);
                }
                if let AuthzTemplateSelectorEntityRefs::AuthzEntityRefSelector(s) =
                    &rule.selector.entity_refs
                {
                    entities(s, &mut add);
                }
            }
        }
        Entity::UserInvite(v) => {
            for g in &v.grants {
                match g {
                    UserInviteGrants::AuthzRule(r) => rule(r, &mut add),
                    UserInviteGrants::AuthzTemplateGrant(t) => binding(t, &mut add),
                }
            }
        }
        Entity::User(u) => {
            if let Some(i) = u.invite {
                add((USER_INVITE, i));
            }
        }
        Entity::AgentSession(v) => {
            add((USER, v.user_id));
            if let Some(i) = v.invite {
                add((AGENT_INVITE, i));
            }
        }
        Entity::UserSession(v) => add((USER, v.user_id)),
        Entity::UserRecovery(v) => add((USER, v.user_id)),
        Entity::AgentSessionInvite(v) => add((USER, v.user_id)),
        Entity::InstanceStatus(v) => add((INSTANCE, v.instance_id)),
        Entity::NodeObservedStatus(v) => add((NODE, v.node_id)),
        Entity::NodeReportedStatus(v) => add((NODE, v.node_id)),
        Entity::SecretKeyslot(v) => {
            if let SecretKeyslotWrapping::MachineKey(k) = &v.wrapping {
                add((NODE, k.node_id));
            }
        }
        Entity::LogChunk(v) => add((NODE, v.node_id)),
        Entity::DeploymentMetricsChunk(v) => add((NODE, v.node_id)),
        Entity::NodeMetricsChunk(v) => add((NODE, v.node_id)),
        Entity::AcmeIssuanceAttempt(a) => {
            add((NODE, a.initiator));
            for &n in &a.answering_nodes {
                add((NODE, n));
            }
            for r in &a.ready_reports {
                add((NODE, r.node));
            }
            if let Some(c) = &a.certificate {
                add((SECRET, c.secret.secret_id));
            }
        }
        Entity::SystemConfig(v) => settings(&v.settings, |s, id, _| add((s, id))),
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

fn file(space: SpaceNumber, series: u32, directory: Option<u64>, mut add: impl FnMut((u32, u64))) {
    add((SPACE, space.0));
    if let Some(id) = directory {
        add((series, id));
    }
}

fn spaces(s: &AuthzSpaceSelector, add: &mut impl FnMut((u32, u64))) {
    for space in s
        .exact_spaces
        .iter()
        .chain(&s.all_spaces_excluding)
        .flatten()
    {
        add((SPACE, space.0));
    }
}

fn entity(r: &AuthzEntityRef, add: &mut impl FnMut((u32, u64))) {
    match r.target {
        AuthzEntityRefTarget::DeploymentId(id) => add((DEPLOYMENT, id)),
        AuthzEntityRefTarget::ServiceAccountId(id) => add((SERVICE_ACCOUNT, id)),
    }
}

fn entities(s: &AuthzEntityRefSelector, add: &mut impl FnMut((u32, u64))) {
    for r in s
        .exact_entity_refs
        .iter()
        .chain(&s.all_entity_refs_excluding)
        .flatten()
    {
        entity(r, add);
    }
}

fn rule(r: &AuthzRule, add: &mut impl FnMut((u32, u64))) {
    spaces(&r.selector.spaces, add);
    entities(&r.selector.entity_refs, add);
}

fn binding(t: &AuthzTemplateGrant, add: &mut impl FnMut((u32, u64))) {
    add((GRANT_TEMPLATE, t.template_id));
    for a in &t.args {
        match &a.values {
            AuthzArgumentBindingValues::AuthzSpaceValues(s) => {
                for space in &s.values {
                    add((SPACE, space.0));
                }
            }
            AuthzArgumentBindingValues::AuthzReferenceValues(refs) => {
                for r in &refs.values {
                    entity(r, add);
                }
            }
            AuthzArgumentBindingValues::AuthzPermissionValues(_)
            | AuthzArgumentBindingValues::AuthzEntityValues(_) => {}
        }
    }
}

pub fn settings(s: &ClusterSettings, mut add: impl FnMut(u32, u64, PositiveU32)) {
    let web = &s.https_web;
    let backup = &s.backup;
    let assets = &s.large_assets;
    for secret in [
        &web.tls_cert_pem,
        &s.repo.github_token,
        &backup.s3_secret_access_key,
        &assets.s3_secret_access_key,
    ]
    .into_iter()
    .flatten()
    {
        add(SECRET, secret.secret_id, secret.version);
    }
    for setting in [
        &s.http_web.enabled,
        &web.enabled,
        &web.tls_self_managed,
        &backup.enabled,
        &assets.use_separate_s3,
        &assets.keep_local_copy,
        &s.auth.password_login_enabled,
        &s.auth.require_passkey,
        &s.archive.enabled,
    ] {
        if let BoolSettingValue::PlainValueRef(v) = &setting.value {
            add(PLAIN_VALUE, v.plain_value_id, v.version);
        }
    }
    for setting in [
        &s.http_web.listen,
        &web.listen,
        &web.acme_hosts,
        &web.acme_email,
        &s.cluster.listen,
        &backup.s3_access_key_id,
        &backup.s3_bucket,
        &backup.s3_path,
        &backup.s3_region,
        &backup.s3_endpoint,
        &assets.s3_access_key_id,
        &assets.s3_bucket,
        &assets.s3_path,
        &assets.s3_region,
        &assets.s3_endpoint,
        &s.archive.s3_path,
    ] {
        if let StringSettingValue::PlainValueRef(v) = &setting.value {
            add(PLAIN_VALUE, v.plain_value_id, v.version);
        }
    }
}

type Subject = (u32, u64);
type Edge = (Subject, Subject);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct References {
    pub committed: std::collections::BTreeSet<Edge>,
    staged: crate::staging::Staged<(Edge, bool)>,
}

impl References {
    pub(crate) fn stages(&mut self) -> [&mut dyn crate::staging::Staging; 1] {
        [&mut self.staged]
    }

    pub(crate) fn stage_mutation(&mut self, v: &Entity, add: bool) {
        let source = (v.series(), v.id());
        references(v, |target| {
            self.staged.entries.push(((target, source), add))
        });
    }
    pub fn referring_to(&self, series: u32, id: u64) -> impl Iterator<Item = Subject> + '_ {
        let target = (series, id);
        self.staged
            .range(
                &self.committed,
                (target, (0, 0))..=(target, (u32::MAX, u64::MAX)),
            )
            .map(|(_, source)| source)
    }
    pub(crate) fn apply(&mut self) {
        self.staged.apply_set(&mut self.committed);
    }
}

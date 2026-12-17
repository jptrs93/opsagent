use datamodel::{entities::core::*, partitions::unredacted as public};

use crate::{
    Entity, deployments,
    permissions::{
        Spaces,
        grants::{Scope, template_scopes},
        rule_spaces,
    },
    series::*,
};

/// A single reverse walk supports deletion and rechecking dependants
/// after a move, policy edit, node transition or change of user status.
pub(crate) fn references(value: &Entity, mut add: impl FnMut((u32, u64))) {
    match value {
        Entity::Ingress(i) => {
            if let Some(id) = i.deployment_id() {
                add((DEPLOYMENT, id));
            }
            crate::ingress_pins(i, |s, id, _| add((s, id)));
        }
        Entity::Deployment(d) => deployment(&d.unredacted, add),
        Entity::Instance(i) => {
            add((NODE, i.node_id));
            add((DEPLOYMENT, i.deployment.deployment_id));
        }
        Entity::Node(n) => {
            if let Some(r) = n.unredacted.profile_reference() {
                add((NODE_PROFILE, r.profile_id));
            }
            if let Some(id) = n.unredacted.invite {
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
        Entity::Secret(v) => {
            if let Some(space) = v.unredacted.space_id {
                file(space, VAULT_DIRECTORY, v.unredacted.directory_id, add)
            }
        }
        Entity::PlainValue(v) => file(
            v.unredacted.space_id,
            VAULT_DIRECTORY,
            v.unredacted.directory_id,
            add,
        ),
        Entity::VaultDirectory(d) => file(
            d.unredacted.space_id,
            VAULT_DIRECTORY,
            d.unredacted.parent_id,
            add,
        ),
        Entity::Asset(v) => {
            file(
                v.unredacted.space_id,
                ASSET_DIRECTORY,
                v.unredacted.directory_id,
                &mut add,
            );
            add((ASSET_CONTENT, v.unredacted.content_id));
        }
        Entity::AssetDirectory(d) => file(
            d.unredacted.space_id,
            ASSET_DIRECTORY,
            d.unredacted.parent_id,
            add,
        ),
        Entity::NodeAccessPolicy(p) => {
            match &p.nodes {
                NodeAccessPolicyNodes::ExactNodes(v) => ids(NODE, &v.nodes, &mut add),
                NodeAccessPolicyNodes::AllNodes(v) => ids(NODE, &v.excluding, &mut add),
            }
            spaces((&p.rule.selector.spaces).into(), &mut add);
        }
        Entity::SpaceDomainPolicy(p) => spaces((&p.rule.selector.spaces).into(), &mut add),
        Entity::AuthzGrant(g) => {
            match &g.users {
                AuthzGrantUsers::AuthzExactUsers(v) => ids(USER, &v.users, &mut add),
                AuthzGrantUsers::AuthzAllUsers(v) => ids(USER, &v.excluding, &mut add),
                AuthzGrantUsers::AuthzExactServiceAccounts(v) => {
                    ids(SERVICE_ACCOUNT, &v.service_accounts, &mut add)
                }
            }
            match &g.grant {
                AuthzGrantGrant::AuthzRules(r) => rules(r, &mut add),
                AuthzGrantGrant::AuthzTemplateGrant(t) => binding(t, &mut add),
            }
        }
        Entity::AuthzGrantTemplate(t) => {
            for rule in &t.spec.rules {
                let scopes = template_scopes(&rule.kind);
                if let Some(Scope::Fixed(s)) = scopes.spaces {
                    spaces(Spaces::Listed(&s.values), &mut add);
                }
                if let Some(d) = scopes.deployments {
                    ids(DEPLOYMENT, &d.values, &mut add);
                }
                if let Some(Scope::Fixed(a)) = scopes.service_accounts {
                    ids(SERVICE_ACCOUNT, &a.values, &mut add);
                }
            }
        }
        Entity::UserInvite(v) => invite(&v.unredacted, add),
        Entity::User(u) => {
            if let Some(i) = u.unredacted.invite {
                add((USER_INVITE, i));
            }
        }
        Entity::AgentSession(v) => {
            add((USER, v.unredacted.user_id));
            if let Some(i) = v.unredacted.invite {
                add((AGENT_INVITE, i));
            }
        }
        Entity::UserKey(v) => add((USER, v.user_id)),
        Entity::UserSigningKey(v) => {
            add((USER, v.user_id));
            add((USER_KEY, v.user_key_id));
        }
        Entity::NodeInviteKey(k) => {
            add((NODE_INVITE, k.invite_id));
            add((USER_SIGNING_KEY, k.issuer_signing_key_id));
        }
        Entity::UserInviteKey(k) => {
            add((USER_INVITE, k.invite_id));
            add((USER_SIGNING_KEY, k.issuer_signing_key_id));
        }
        Entity::UserRecoveryKey(k) => {
            add((USER_RECOVERY, k.recovery_id));
            add((USER_SIGNING_KEY, k.issuer_signing_key_id));
            add((USER, k.target_user_id));
        }
        Entity::AgentSigningKey(v) => {
            add((USER, v.user_id));
            add((USER_KEY, v.user_key_id));
        }
        Entity::UserSession(v) => add((USER, v.unredacted.user_id)),
        Entity::UserRecovery(v) => add((USER, v.unredacted.user_id)),
        Entity::AgentSessionInvite(v) => add((USER, v.unredacted.user_id)),
        Entity::InstanceStatus(v) => add((INSTANCE, v.unredacted.instance_id)),
        Entity::NodeObservedStatus(v) => add((NODE, v.unredacted.node_id)),
        Entity::NodeReportedStatus(v) => add((NODE, v.unredacted.node_id)),
        Entity::SecretKeyslot(v) => match &v.unredacted.recipient {
            datamodel::partitions::unredacted::SecretKeyslotRecipient::Machine(m) => {
                add((NODE, m.node_id))
            }
            datamodel::partitions::unredacted::SecretKeyslotRecipient::Recovery(r) => {
                add((ROOT_KEY, r.root_key_id))
            }
        },
        Entity::ControlRecord(_) | Entity::CustodianContribution(_) | Entity::CustodialKey(_) => {}
        Entity::CustodialKeyRecovery(v) => {
            add((CUSTODIAL_KEY, v.unredacted.key_id));
            add((ROOT_KEY, v.unredacted.root_key_id));
        }
        Entity::CustodianPair(v) => {
            add((CUSTODIAL_KEY, v.key_id));
            add((CUSTODY_ASSIGNMENT, v.assignment_id));
        }
        Entity::CustodyAssignment(v) => {
            match v.holder {
                CustodyAssignmentHolder::NodeId(id) => add((NODE, id)),
                CustodyAssignmentHolder::UserId(id) => add((USER, id)),
            }
            if let CustodyAssignmentSpaces::ExactSpaces(s) = &v.spaces {
                for id in &s.ids {
                    add((SPACE, id.0));
                }
            }
        }
        Entity::LogChunk(v) => add((NODE, v.unredacted.node_id)),
        Entity::DeploymentMetricsChunk(v) => add((NODE, v.unredacted.node_id)),
        Entity::NodeMetricsChunk(v) => add((NODE, v.unredacted.node_id)),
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
        Entity::SystemConfig(v) => settings(v, |s, id, _| add((s, id))),
        Entity::Space(_)
        | Entity::NixStoreGeneration(_)
        | Entity::NodeProfile(_)
        | Entity::ServiceAccount(_)
        | Entity::RootKey(_)
        | Entity::NodeInvite(_)
        | Entity::AssetContent(_)
        | Entity::InstanceSession(_) => {}
    }
}

pub(crate) fn invite(v: &public::UserInvite, mut add: impl FnMut((u32, u64))) {
    for g in &v.grants {
        match g {
            UserInviteGrants::AuthzRules(r) => rules(r, &mut add),
            UserInviteGrants::AuthzTemplateGrant(t) => binding(t, &mut add),
        }
    }
}

pub(crate) fn deployment(d: &public::Deployment, mut add: impl FnMut((u32, u64))) {
    add((SPACE, d.space_id.0));
    add((NODE, deployments::host(d)));
    if let Some(account) = d.spec.as_container().service_account {
        add((SERVICE_ACCOUNT, account));
    }
    for a in &d.dependencies.addresses {
        add((SPACE, a.space_id.0));
        add((DEPLOYMENT, a.deployment_id));
    }
    for m in &d.dependencies.volumes {
        add((DEPLOYMENT, m.deployment_id));
    }
    deployments::pins(&d.dependencies, |s, id, _| add((s, id)));
}

pub(crate) fn visible_settings(
    c: &public::SystemConfig,
    mut pin: impl FnMut(u32, u64, PositiveU32),
) {
    let s = &c.settings;
    if let Some(r) = &s.repo.github_token {
        pin(SECRET, r.secret_id, r.version);
    }
    if let BoolSettingValue::PlainValueRef(r) = &s.auth.require_passkey.value {
        pin(PLAIN_VALUE, r.plain_value_id, r.version);
    }
    if let public::ClusterSettingsHost::SelfHosted(h) = &s.host {
        if let StringSettingValue::PlainValueRef(r) = &h.public.hostnames.value {
            pin(PLAIN_VALUE, r.plain_value_id, r.version);
        }
        if let public::PublicListenerTls::CertificateSecret(r) = &h.public.tls {
            pin(SECRET, r.bundle.secret_id, r.bundle.version);
        }
    }
}

fn file(space: SpaceNumber, series: u32, directory: Option<u64>, mut add: impl FnMut((u32, u64))) {
    add((SPACE, space.0));
    if let Some(id) = directory {
        add((series, id));
    }
}

fn spaces(spaces: Spaces<'_>, add: &mut impl FnMut((u32, u64))) {
    if let Spaces::Listed(values) = spaces {
        for space in values {
            add((SPACE, space.0));
        }
    }
}

fn ids(series: u32, values: &[u64], add: &mut impl FnMut((u32, u64))) {
    for &id in values {
        add((series, id));
    }
}

fn rules(r: &AuthzRules, add: &mut impl FnMut((u32, u64))) {
    for rule in &r.rules {
        if let Some(s) = rule_spaces(&rule.kind) {
            spaces(s, add);
        }
        match &rule.kind {
            AuthzRuleKind::AuthzDeploymentRule(AuthzDeploymentRule {
                scope: AuthzDeploymentRuleScope::AuthzDeploymentValues(d),
                ..
            }) => ids(DEPLOYMENT, &d.values, add),
            AuthzRuleKind::AuthzServiceAccountRule(AuthzServiceAccountRule {
                service_accounts:
                    AuthzServiceAccountRuleServiceAccounts::AuthzServiceAccountValues(a),
                ..
            }) => ids(SERVICE_ACCOUNT, &a.values, add),
            _ => {}
        }
    }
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
            AuthzArgumentBindingValues::AuthzDeploymentValues(d) => ids(DEPLOYMENT, &d.values, add),
            AuthzArgumentBindingValues::AuthzServiceAccountValues(s) => {
                ids(SERVICE_ACCOUNT, &s.values, add)
            }
        }
    }
}

pub fn settings(config: &SystemConfig, mut add: impl FnMut(u32, u64, PositiveU32)) {
    use datamodel::partitions::redacted as private;
    visible_settings(&config.unredacted, &mut add);
    let hidden = &config.redacted.settings;
    let mut text = Vec::new();
    let mut stores = Vec::new();
    if let private::ClusterSettingsHost::SelfHosted(private) = &hidden.host {
        if let BoolSettingValue::PlainValueRef(v) = &private.keep_local_copy.value {
            add(PLAIN_VALUE, v.plain_value_id, v.version);
        }
        if let private::PublicListenerTls::Acme(a) = &private.public.tls {
            text.push(&a.email);
        }
        if let SelfHostedBackup::BackupOn(b) = &private.backup {
            stores.push(&b.target);
            text.extend([&b.assets_path, &b.archive_path]);
        }
    }
    if let ClusterSettingsAssets::S3Target(target) = &hidden.assets {
        stores.push(target);
    }
    if let ClusterSettingsArchive::ArchiveOn(ArchiveOn {
        store: ArchiveOnStore::S3Target(target),
    }) = &hidden.archive
    {
        stores.push(target);
    }
    for t in stores {
        if let Some(key) = &t.secret_access_key {
            add(SECRET, key.secret_id, key.version);
        }
        text.extend([&t.access_key_id, &t.bucket, &t.path, &t.region, &t.endpoint]);
    }
    for setting in text {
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

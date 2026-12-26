use datamodel::{
    entities::core::*,
    partitions::unredacted as public,
    views::{Items, core::*, redacted as hidden, unredacted as visible},
};

use crate::{
    EntityView, deployments,
    permissions::{
        Spaces, SpacesView,
        grants::{ScopeView, template_scopes_view},
        rule_spaces, rule_spaces_view,
    },
    series::*,
};

/// A single reverse walk supports deletion and rechecking dependants
/// after a move, policy edit, node transition or change of user status.
pub(crate) fn references(value: &EntityView, mut add: impl FnMut((u32, u64))) {
    match value {
        EntityView::Ingress(i) => {
            if let Some(id) = i.as_ref().deployment_id() {
                add((DEPLOYMENT, id));
            }
            crate::ingress::ingress_pins_view(&i.as_ref(), |s, id, _| add((s, id)));
        }
        EntityView::Deployment(d) => deployment_view(&d.unredacted(), add),
        EntityView::Instance(i) => {
            add((NODE, i.node_id()));
            add((DEPLOYMENT, i.deployment().deployment_id()));
        }
        EntityView::Node(n) => {
            if let Some(r) = n.unredacted().profile_reference() {
                add((NODE_PROFILE, r.profile_id()));
            }
            if let Some(id) = n.unredacted().invite() {
                add((NODE_INVITE, id));
            }
        }
        EntityView::NetworkPolicy(p) => {
            for peer in [p.source().target(), p.destination().target()] {
                match peer {
                    NetworkPolicyPeerTargetView::SpacePeer(s) => add((SPACE, s.space_id().0)),
                    NetworkPolicyPeerTargetView::DeploymentPeer(d) => {
                        add((DEPLOYMENT, d.deployment_id()))
                    }
                }
            }
        }
        EntityView::Secret(v) => {
            if let Some(space) = v.unredacted().space_id() {
                file(space, VAULT_DIRECTORY, v.unredacted().directory_id(), add)
            }
        }
        EntityView::PlainValue(v) => file(
            v.unredacted().space_id(),
            VAULT_DIRECTORY,
            v.unredacted().directory_id(),
            add,
        ),
        EntityView::VaultDirectory(d) => file(
            d.unredacted().space_id(),
            VAULT_DIRECTORY,
            d.unredacted().parent_id(),
            add,
        ),
        EntityView::Asset(v) => {
            file(
                v.unredacted().space_id(),
                ASSET_DIRECTORY,
                v.unredacted().directory_id(),
                &mut add,
            );
            add((ASSET_CONTENT, v.unredacted().content_id()));
        }
        EntityView::AssetDirectory(d) => file(
            d.unredacted().space_id(),
            ASSET_DIRECTORY,
            d.unredacted().parent_id(),
            add,
        ),
        EntityView::NodeAccessPolicy(p) => {
            match p.nodes() {
                NodeAccessPolicyNodesView::ExactNodes(v) => ids_view(NODE, v.nodes(), &mut add),
                NodeAccessPolicyNodesView::AllNodes(v) => ids_view(NODE, v.excluding(), &mut add),
            }
            spaces_view(p.rule().selector().spaces().into(), &mut add);
        }
        EntityView::SpaceDomainPolicy(p) => {
            spaces_view(p.rule().selector().spaces().into(), &mut add)
        }
        EntityView::AuthzGrant(g) => {
            match g.users() {
                AuthzGrantUsersView::AuthzExactUsers(v) => ids_view(USER, v.users(), &mut add),
                AuthzGrantUsersView::AuthzAllUsers(v) => ids_view(USER, v.excluding(), &mut add),
                AuthzGrantUsersView::AuthzExactServiceAccounts(v) => {
                    ids_view(SERVICE_ACCOUNT, v.service_accounts(), &mut add)
                }
            }
            match g.grant() {
                AuthzGrantGrantView::AuthzRules(r) => rules_view(&r, &mut add),
                AuthzGrantGrantView::AuthzTemplateGrant(t) => binding_view(&t, &mut add),
            }
        }
        EntityView::AuthzGrantTemplate(t) => {
            for rule in t.spec().rules() {
                let scopes = template_scopes_view(&rule.kind());
                if let Some(ScopeView::Fixed(s)) = scopes.spaces {
                    spaces_view(SpacesView::Listed(s.values()), &mut add);
                }
                if let Some(d) = scopes.deployments {
                    ids_view(DEPLOYMENT, d.values(), &mut add);
                }
                if let Some(ScopeView::Fixed(a)) = scopes.service_accounts {
                    ids_view(SERVICE_ACCOUNT, a.values(), &mut add);
                }
            }
        }
        EntityView::UserInvite(v) => invite_view(&v.unredacted(), add),
        EntityView::User(u) => {
            if let Some(i) = u.unredacted().invite() {
                add((USER_INVITE, i));
            }
        }
        EntityView::AgentSession(v) => {
            add((USER, v.unredacted().user_id()));
            if let Some(id) = v.unredacted().signing_key_id() {
                add((AGENT_SIGNING_KEY, id));
            }
            if let Some(i) = v.unredacted().invite() {
                add((AGENT_INVITE, i));
            }
        }
        EntityView::UserKey(v) => add((USER, v.user_id())),
        EntityView::UserSigningKey(v) => {
            add((USER, v.user_id()));
            add((USER_KEY, v.user_key_id()));
        }
        EntityView::AgentSessionInviteKey(k) => {
            add((AGENT_INVITE, k.invite_id()));
            add((USER_SIGNING_KEY, k.issuer_signing_key_id()));
        }
        EntityView::NodeInviteKey(k) => {
            add((NODE_INVITE, k.invite_id()));
            add((USER_SIGNING_KEY, k.issuer_signing_key_id()));
        }
        EntityView::UserInviteKey(k) => {
            add((USER_INVITE, k.invite_id()));
            add((USER_SIGNING_KEY, k.issuer_signing_key_id()));
        }
        EntityView::UserRecoveryKey(k) => {
            add((USER_RECOVERY, k.recovery_id()));
            add((USER_SIGNING_KEY, k.issuer_signing_key_id()));
            add((USER, k.target_user_id()));
        }
        EntityView::AgentSigningKey(v) => {
            add((USER, v.user_id()));
            if let Some(id) = v.user_key_id() {
                add((USER_KEY, id));
            }
        }
        EntityView::UserSession(v) => add((USER, v.unredacted().user_id())),
        EntityView::UserRecovery(v) => add((USER, v.user_id())),
        EntityView::AgentSessionInvite(v) => add((USER, v.unredacted().user_id())),
        EntityView::InstanceStatus(v) => add((INSTANCE, v.unredacted().instance_id())),
        EntityView::NodeObservedStatus(v) => add((NODE, v.unredacted().node_id())),
        EntityView::NodeReportedStatus(v) => add((NODE, v.unredacted().node_id())),
        EntityView::GuardKeyRecovery(v) => add((GUARD_KEY, v.unredacted().guard_key_id())),
        EntityView::ControlWrite(_)
        | EntityView::CustodianContribution(_)
        | EntityView::CustodialKey(_) => {}
        EntityView::CustodialKeyRecovery(v) => {
            add((CUSTODIAL_KEY, v.unredacted().key_id()));
        }
        EntityView::CustodianPair(v) => add((CUSTODIAL_KEY, v.key_id())),
        EntityView::LogChunk(v) => add((NODE, v.unredacted().node_id())),
        EntityView::DeploymentMetricsChunk(v) => add((NODE, v.unredacted().node_id())),
        EntityView::NodeMetricsChunk(v) => add((NODE, v.unredacted().node_id())),
        EntityView::AcmeIssuanceAttempt(a) => {
            add((NODE, a.initiator()));
            for n in a.answering_nodes() {
                add((NODE, n));
            }
            for r in a.ready_reports() {
                add((NODE, r.node()));
            }
            if let Some(c) = a.certificate() {
                add((SECRET, c.secret().secret_id()));
            }
        }
        EntityView::SystemConfig(v) => settings_view(v, |s, id, _| add((s, id))),
        EntityView::Space(_)
        | EntityView::NixStoreGeneration(_)
        | EntityView::NodeProfile(_)
        | EntityView::ServiceAccount(_)
        | EntityView::GuardKey(_)
        | EntityView::NodeInvite(_)
        | EntityView::AssetContent(_)
        | EntityView::InstanceSession(_) => {}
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

pub(crate) fn invite_view(v: &visible::UserInviteView<&[u8]>, mut add: impl FnMut((u32, u64))) {
    for g in v.grants() {
        match g {
            UserInviteGrantsView::AuthzRules(r) => rules_view(&r, &mut add),
            UserInviteGrantsView::AuthzTemplateGrant(t) => binding_view(&t, &mut add),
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

pub(crate) fn deployment_view(d: &visible::DeploymentView<&[u8]>, mut add: impl FnMut((u32, u64))) {
    add((SPACE, d.space_id().0));
    add((NODE, deployments::scheduled_node(&d.scheduling())));
    if let Some(account) = d.spec().as_container().service_account() {
        add((SERVICE_ACCOUNT, account));
    }
    for a in d.dependencies().addresses() {
        add((SPACE, a.space_id().0));
        add((DEPLOYMENT, a.deployment_id()));
    }
    for m in d.dependencies().volumes() {
        add((DEPLOYMENT, m.deployment_id()));
    }
    deployments::pins_view(d.dependencies(), |s, id, _| add((s, id)));
}

pub(crate) fn visible_settings(
    c: &public::SystemConfig,
    mut pin: impl FnMut(u32, u64, PositiveU32),
) {
    let s = &c.settings;
    if let Some(r) = &s.repo.github_token {
        pin(SECRET, r.secret_id, r.version);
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

pub(crate) fn visible_settings_view(
    c: &visible::SystemConfigView<&[u8]>,
    mut pin: impl FnMut(u32, u64, PositiveU32),
) {
    let s = c.settings();
    if let Some(r) = s.repo().github_token() {
        pin(SECRET, r.secret_id(), r.version());
    }
    if let visible::ClusterSettingsHostView::SelfHosted(h) = s.host() {
        if let StringSettingValueView::PlainValueRef(r) = h.public().hostnames().value() {
            pin(PLAIN_VALUE, r.plain_value_id(), r.version());
        }
        if let visible::PublicListenerTlsView::CertificateSecret(r) = h.public().tls() {
            pin(SECRET, r.bundle().secret_id(), r.bundle().version());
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

fn spaces_view(spaces: SpacesView<'_>, add: &mut impl FnMut((u32, u64))) {
    if let SpacesView::Listed(values) = spaces {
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

fn ids_view(series: u32, values: Items<'_, u64>, add: &mut impl FnMut((u32, u64))) {
    for id in values {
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

fn rules_view(r: &AuthzRulesView<&[u8]>, add: &mut impl FnMut((u32, u64))) {
    for rule in r.rules() {
        if let Some(s) = rule_spaces_view(&rule.kind()) {
            spaces_view(s, add);
        }
        match rule.kind() {
            AuthzRuleKindView::AuthzDeploymentRule(d) => {
                if let AuthzDeploymentRuleScopeView::AuthzDeploymentValues(d) = d.scope() {
                    ids_view(DEPLOYMENT, d.values(), add)
                }
            }
            AuthzRuleKindView::AuthzServiceAccountRule(a) => {
                if let AuthzServiceAccountRuleServiceAccountsView::AuthzServiceAccountValues(a) =
                    a.service_accounts()
                {
                    ids_view(SERVICE_ACCOUNT, a.values(), add)
                }
            }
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

fn binding_view(t: &AuthzTemplateGrantView<&[u8]>, add: &mut impl FnMut((u32, u64))) {
    add((GRANT_TEMPLATE, t.template_id()));
    for a in t.args() {
        match a.values() {
            AuthzArgumentBindingValuesView::AuthzSpaceValues(s) => {
                for space in s.values() {
                    add((SPACE, space.0));
                }
            }
            AuthzArgumentBindingValuesView::AuthzDeploymentValues(d) => {
                ids_view(DEPLOYMENT, d.values(), add)
            }
            AuthzArgumentBindingValuesView::AuthzServiceAccountValues(s) => {
                ids_view(SERVICE_ACCOUNT, s.values(), add)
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

pub(crate) fn settings_view(config: &SystemConfigView, mut add: impl FnMut(u32, u64, PositiveU32)) {
    visible_settings_view(&config.unredacted(), &mut add);
    let settings = config.redacted().settings();
    let mut text = Vec::new();
    let mut stores = Vec::new();
    if let hidden::ClusterSettingsHostView::SelfHosted(private) = settings.host() {
        if let BoolSettingValueView::PlainValueRef(v) = private.keep_local_copy().value() {
            add(PLAIN_VALUE, v.plain_value_id(), v.version());
        }
        if let hidden::PublicListenerTlsView::Acme(a) = private.public().tls() {
            text.push(a.email());
        }
        if let SelfHostedBackupView::BackupOn(b) = private.backup() {
            stores.push(b.target());
            text.extend([b.assets_path(), b.archive_path()]);
        }
    }
    if let ClusterSettingsAssetsView::S3Target(target) = settings.assets() {
        stores.push(target);
    }
    if let ClusterSettingsArchiveView::ArchiveOn(on) = settings.archive()
        && let ArchiveOnStoreView::S3Target(target) = on.store()
    {
        stores.push(target);
    }
    for t in stores {
        if let Some(key) = t.secret_access_key() {
            add(SECRET, key.secret_id(), key.version());
        }
        text.extend([
            t.access_key_id(),
            t.bucket(),
            t.path(),
            t.region(),
            t.endpoint(),
        ]);
    }
    for setting in text {
        if let StringSettingValueView::PlainValueRef(v) = setting.value() {
            add(PLAIN_VALUE, v.plain_value_id(), v.version());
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

    pub(crate) fn stage_edge(&mut self, source: Subject, target: Subject, add: bool) {
        self.staged.entries.push(((target, source), add));
    }

    pub(crate) fn stage_mutation(&mut self, v: &EntityView, add: bool) {
        let source = (v.series(), v.id());
        references(v, |target| self.stage_edge(source, target, add));
    }
    pub(crate) fn committed_referring_to(
        &self,
        series: u32,
        id: u64,
    ) -> impl Iterator<Item = Subject> + '_ {
        let target = (series, id);
        self.committed
            .range((target, (0, 0))..=(target, (u32::MAX, u64::MAX)))
            .map(|&(_, source)| source)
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

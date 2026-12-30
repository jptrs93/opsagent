use datamodel::{
    entities::core::*,
    views::{Items, core::*, redacted as hidden, unredacted as visible},
};

use crate::{EntityView, deployments, permissions::Spaces, series::*};

/// A single reverse walk supports deletion and rechecking dependants
/// after a move, policy edit, node transition or change of user status.
pub(crate) fn references(value: &EntityView, mut add: impl FnMut((u32, u64))) {
    match value {
        EntityView::Ingress(i) => {
            if let Some(id) = i.as_ref().deployment_id() {
                add((DEPLOYMENT, id));
            }
            crate::ingress::ingress_pins(&i.as_ref(), |s, id, _| add((s, id)));
        }
        EntityView::Source(s) => {
            if let Some(space) = s.space_id() {
                add((SPACE, space.0));
            }
            for space in s.available_to() {
                add((SPACE, space.0));
            }
            if let Some(pin) = s.credential() {
                add((SECRET, pin.secret_id()));
            }
        }
        EntityView::Deployment(d) => deployment(&d.unredacted(), add),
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
            add((SPACE, p.space_id().0));
            match p.destination().target() {
                NetworkPolicyPeerTargetView::SpacePeer(s) => add((SPACE, s.space_id().0)),
                NetworkPolicyPeerTargetView::DeploymentPeer(d) => {
                    add((DEPLOYMENT, d.deployment_id()))
                }
            }
        }
        EntityView::Secret(v) => {
            if let Some(space) = v.unredacted().space_id() {
                add((SPACE, space.0));
            }
        }
        EntityView::PlainValue(v) => add((SPACE, v.unredacted().space_id().0)),
        EntityView::SecretPlacement(v) => {
            if let Some(space) = v.unredacted().space_id() {
                file(space, VAULT_DIRECTORY, v.unredacted().directory_id(), add)
            }
        }
        EntityView::PlainValuePlacement(v) => file(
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
            add((SPACE, v.space_id().0));
            add((ASSET_CONTENT, v.content_id()));
        }
        EntityView::AssetPlacement(v) => file(
            v.unredacted().space_id(),
            ASSET_DIRECTORY,
            v.unredacted().directory_id(),
            add,
        ),
        EntityView::AssetDirectory(d) => file(
            d.unredacted().space_id(),
            ASSET_DIRECTORY,
            d.unredacted().parent_id(),
            add,
        ),
        EntityView::NodeAccessPolicy(p) => {
            match p.nodes() {
                NodeAccessPolicyNodesView::ExactNodes(v) => ids(NODE, v.nodes(), &mut add),
                NodeAccessPolicyNodesView::AllNodes(v) => ids(NODE, v.excluding(), &mut add),
            }
            spaces(p.rule().selector().spaces().into(), &mut add);
        }
        EntityView::DomainAllocation(p) => add((SPACE, p.space_id().0)),
        EntityView::SpaceServiceAccount(a) => add((SPACE, a.space_id().0)),
        EntityView::ClusterGrant(g) => {
            match g.subjects() {
                ClusterGrantSubjectsView::AuthzExactUsers(v) => ids(USER, v.users(), &mut add),
                ClusterGrantSubjectsView::AuthzAllUsers(v) => ids(USER, v.excluding(), &mut add),
                ClusterGrantSubjectsView::AuthzExactClusterServiceAccounts(v) => {
                    ids(CLUSTER_SERVICE_ACCOUNT, v.service_accounts(), &mut add)
                }
            }
            cluster_terms(g.terms(), &mut add);
        }
        EntityView::ClusterGrantTemplate(t) => cluster_rules(t.spec(), &mut add),
        EntityView::SpaceGrant(g) => {
            add((SPACE, g.space_id().0));
            match g.subjects() {
                SpaceGrantSubjectsView::AuthzExactUsers(v) => ids(USER, v.users(), &mut add),
                SpaceGrantSubjectsView::AuthzAllUsers(v) => ids(USER, v.excluding(), &mut add),
                SpaceGrantSubjectsView::AuthzExactClusterServiceAccounts(v) => {
                    ids(CLUSTER_SERVICE_ACCOUNT, v.service_accounts(), &mut add)
                }
                SpaceGrantSubjectsView::AuthzExactServiceAccounts(v) => {
                    ids(SPACE_SERVICE_ACCOUNT, v.service_accounts(), &mut add)
                }
            }
            space_terms(g.terms(), &mut add);
        }
        EntityView::SpaceGrantTemplate(t) => {
            if let Some(space) = t.space_id() {
                add((SPACE, space.0));
            }
            space_rules(t.spec(), &mut add);
        }
        EntityView::UserInvite(v) => invite(&v.unredacted(), add),
        EntityView::UserProfile(p) => add((USER, p.unredacted().user_id())),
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
        EntityView::ParticipantConnectivity(_)
        | EntityView::PrincipalInventory(_)
        | EntityView::ClusterServiceAccount(_)
        | EntityView::ControlWrite(_)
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
        EntityView::SystemConfig(v) => settings(v, |s, id, _| add((s, id))),
        EntityView::Space(_)
        | EntityView::NixStoreGeneration(_)
        | EntityView::NodeProfile(_)
        | EntityView::GuardKey(_)
        | EntityView::NodeInvite(_)
        | EntityView::AssetContent(_)
        | EntityView::InstanceSession(_) => {}
    }
}

pub(crate) fn invite(v: &visible::UserInviteView<&[u8]>, mut add: impl FnMut((u32, u64))) {
    for g in v.grants() {
        match g.suggestion() {
            SuggestedGrantSuggestionView::ClusterGrantTerms(t) => cluster_terms(t, &mut add),
            SuggestedGrantSuggestionView::SuggestedSpaceGrant(t) => {
                add((SPACE, t.space_id().0));
                space_terms(t.terms(), &mut add);
            }
        }
    }
}

pub(crate) fn deployment(d: &visible::DeploymentView<&[u8]>, mut add: impl FnMut((u32, u64))) {
    add((SPACE, d.space_id().0));
    add((SOURCE, d.spec().as_container().source_ref().source_id()));
    if let Some(n) = deployments::node(d) {
        add((NODE, n));
    }
    if let Some(account) = d.spec().as_container().service_account() {
        add(account.entity_key());
    }
    for m in d.dependencies().volumes() {
        add((DEPLOYMENT, m.deployment_id()));
    }
    deployments::pins(d.dependencies(), |s, id, _| add((s, id)));
}

pub(crate) fn visible_settings(
    c: &visible::SystemConfigView<&[u8]>,
    mut pin: impl FnMut(u32, u64, PositiveU32),
) {
    let s = c.settings();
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

fn ids(series: u32, values: Items<'_, u64>, add: &mut impl FnMut((u32, u64))) {
    for id in values {
        add((series, id));
    }
}

fn cluster_terms(terms: ClusterGrantTermsView<&[u8]>, add: &mut impl FnMut((u32, u64))) {
    match terms.grant() {
        ClusterGrantTermsGrantView::ClusterGrantTemplateId(id) => add((CLUSTER_GRANT_TEMPLATE, id)),
        ClusterGrantTermsGrantView::ClusterRules(spec) => cluster_rules(spec, add),
    }
}

fn cluster_rules(spec: ClusterRulesView<&[u8]>, add: &mut impl FnMut((u32, u64))) {
    for rule in spec.rules() {
        if let ClusterRuleKindView::AuthzClusterServiceAccountRule(r) = rule.kind()
            && let Some(targets) = r.targets()
        {
            ids(CLUSTER_SERVICE_ACCOUNT, targets.values(), add);
        }
    }
}

pub(crate) fn space_terms(terms: SpaceGrantTermsView<&[u8]>, add: &mut impl FnMut((u32, u64))) {
    match terms.grant() {
        SpaceGrantTermsGrantView::SpaceRules(r) => space_rules(r, add),
        SpaceGrantTermsGrantView::SpaceTemplateBinding(t) => {
            add((SPACE_GRANT_TEMPLATE, t.template_id()));
            if let Some(d) = t.deployments() {
                ids(DEPLOYMENT, d.values(), add);
            }
            if let Some(a) = t.service_accounts() {
                ids(SPACE_SERVICE_ACCOUNT, a.values(), add);
            }
            if let Some(s) = t.sources() {
                ids(SOURCE, s.values(), add);
            }
        }
    }
}

fn space_rules(r: SpaceRulesView<&[u8]>, add: &mut impl FnMut((u32, u64))) {
    for rule in r.rules() {
        match rule.kind() {
            SpaceRuleKindView::AuthzDeploymentRule(d) => {
                if let Some(d) = d.targets() {
                    ids(DEPLOYMENT, d.values(), add);
                }
            }
            SpaceRuleKindView::AuthzServiceAccountRule(a) => {
                if let Some(a) = a.targets() {
                    ids(SPACE_SERVICE_ACCOUNT, a.values(), add);
                }
            }
            SpaceRuleKindView::AuthzSourceRule(s) => {
                if let Some(s) = s.targets() {
                    ids(SOURCE, s.values(), add);
                }
            }
            _ => {}
        }
    }
}

pub fn settings(config: &SystemConfigView, mut add: impl FnMut(u32, u64, PositiveU32)) {
    visible_settings(&config.unredacted(), &mut add);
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

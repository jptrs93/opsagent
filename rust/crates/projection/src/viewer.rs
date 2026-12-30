use super::*;
use datamodel::{materialised::BlockMeta, wire::*};
use engine::{Caller, Identity, Permissions};

#[derive(Debug, PartialEq, Eq)]
pub struct Scope {
    permissions: Permissions,
    user: Option<u64>,
    caller: Caller,
    visible: BTreeSet<Source>,
    nodes: NodeAccessList,
    hosts: BTreeSet<String>,
}

impl Forest {
    pub(super) fn leaves(&self, series: u32) -> impl Iterator<Item = &C> {
        self.branches
            .range((series, 0)..=(series, u64::MAX))
            .flat_map(|(_, b)| b.core.values().map(Box::as_ref))
    }

    pub fn scope(&self, e: &Engine, identity: Identity, now: i64) -> Result<Scope> {
        let permissions = e.permissions(identity.caller, now)?;
        let user = (!matches!(identity.caller, Caller::InstanceSession(_)))
            .then_some(identity.principal_id);
        let mut visible = BTreeSet::new();
        for id in e.live(CLUSTER_GRANT) {
            let g = current_view::<ClusterGrant>(e, id)?;
            if permissions.cluster_access(AuthzClusterAccessPermission::View)
                || permissions.selects_cluster(&g)
            {
                visible.insert((CLUSTER_GRANT, id));
                if let ClusterGrantTermsGrant::ClusterGrantTemplateId(t) =
                    g.to_owned_record()?.terms.grant
                {
                    visible.insert((CLUSTER_GRANT_TEMPLATE, t));
                }
            }
        }
        for id in e.live(SPACE_GRANT) {
            let g = current_view::<SpaceGrant>(e, id)?;
            if permissions.space_access(AuthzSpaceAccessPermission::View, g.space_id().0)
                || permissions.selects_space(&g)
            {
                visible.insert((SPACE_GRANT, id));
                if let SpaceGrantTermsGrant::SpaceTemplateBinding(t) =
                    g.to_owned_record()?.terms.grant
                {
                    visible.insert((SPACE_GRANT_TEMPLATE, t.template_id));
                }
            }
        }
        for id in e.live(SOURCE) {
            let source = current::<datamodel::entities::core::Source>(e, id)?.value;
            let can_use =
                |space: SpaceNumber| permissions.source(AuthzSourcePermission::Use, space.0, id);
            let allowed = match source.space_id {
                Some(space) => {
                    permissions.space_source(AuthzSpaceSourcePermission::View, space.0)
                        || can_use(space)
                }
                None => {
                    permissions.cluster_source(AuthzClusterSourcePermission::View)
                        || source.available_to.into_iter().any(can_use)
                }
            };
            if allowed {
                visible.insert((SOURCE, id));
            }
        }
        let policies = e
            .indexes()
            .laws
            .access
            .enabled_node_policies
            .iter()
            .map(|&id| current_view::<NodeAccessPolicy>(e, id))
            .collect::<Result<Vec<_>>>()?;
        let spaces: Vec<_> = e
            .live(SPACE)
            .filter(|&s| permissions.views_deployments_in(s))
            .map(SpaceNumber)
            .collect();
        let state = e.control().map(|control| &control.state);
        let mut nodes = NodeAccessList { items: Vec::new() };
        for node_id in e.live(NODE) {
            let node = current_view::<Node>(e, node_id)?;
            let node = node.unredacted();
            let principal = state.and_then(|s| engine::control::node_principal(s, &node));
            let mut run_deployment_spaces = Vec::new();
            for &space in &spaces {
                if engine::can_run(&node, space, policies.iter().map(|p| Ok(p.as_ref())))? {
                    run_deployment_spaces.push(space);
                }
            }
            if !run_deployment_spaces.is_empty() || permissions.node(AuthzNodePermission::View) {
                nodes.items.push(NodeAccess {
                    principal_id: principal,
                    node_id,
                    leader: state.is_some_and(|s| principal == Some(control::leader(s).id)),
                    standby: state
                        .zip(principal)
                        .is_some_and(|(s, p)| control::standby_assignment(s, p).is_some()),
                    run_deployment_spaces,
                });
            }
        }
        let mut hosts = BTreeSet::new();
        for leaf in self.leaves(INGRESS) {
            let C::IngressWrapper(ingress) = leaf else {
                unreachable!()
            };
            if ingress.value.acme_method().is_some() {
                let d = ingress.value.deployment_id().unwrap();
                let space = self.live_deployment(d).unwrap().unredacted.space_id;
                if permissions.deployment(AuthzDeploymentPermission::View, space.0, Some(d)) {
                    hosts.insert(ingress.value.hostname.0.clone());
                }
            }
        }
        Ok(Scope {
            permissions,
            user,
            caller: identity.caller,
            visible,
            nodes,
            hosts,
        })
    }

    pub(super) fn live_deployment(&self, id: u64) -> Option<&Deployment> {
        self.branches
            .get(&(DEPLOYMENT, id))?
            .core
            .values()
            .rev()
            .find_map(|v| match v.as_ref() {
                C::OptionalDeploymentWrapper(d) => Some(d.value.as_ref()),
                _ => None,
            })
            .flatten()
    }

    pub fn snapshot(&self, head: &BlockMeta, scope: &Scope, log_bytes: u64) -> ViewerMessage {
        let mut frame = Frame::default();
        for p in self.parents.keys() {
            frame.parent(p, None, Some(scope));
        }
        for branch in self.branches.values() {
            frame.add(branch, None, scope);
        }
        let block = frame.block(head, scope.log_bytes(log_bytes), true);
        message(head, Some(block), Some(scope.nodes.clone()))
    }

    pub fn update(
        &self,
        head: &BlockMeta,
        delta: &Delta,
        old: &Scope,
        new: &Scope,
        log_bytes: u64,
    ) -> Option<ViewerMessage> {
        let mut frame = Frame::default();
        for (p, existed) in &delta.parents {
            frame.parent(
                p,
                existed.then_some(old),
                self.parents.contains_key(p).then_some(new),
            );
        }
        for (key, previous) in &delta.before {
            let current = self.branches.get(key);
            frame.remove(previous, current, old, new);
            if let Some(current) = current {
                frame.add(current, Some((previous, old)), new);
            }
        }
        if old != new {
            for p in self.parents.keys() {
                if !delta.parents.contains_key(p) {
                    frame.parent(p, Some(old), Some(new));
                }
            }
            // A permission change can reveal or hide data absent from the block.
            for (key, branch) in &self.branches {
                if delta.before.contains_key(key) {
                    continue;
                }
                frame.remove(branch, Some(branch), old, new);
                frame.add(branch, Some((branch, old)), new);
            }
        }
        let access = (old.nodes != new.nodes).then(|| new.nodes.clone());
        if frame.core.is_empty() && frame.reported.is_empty() {
            return access.map(|a| message(head, None, Some(a)));
        }
        let block = frame.block(head, new.log_bytes(log_bytes), false);
        Some(message(head, Some(block), access))
    }
}

impl Scope {
    pub fn cluster_view(&self) -> bool {
        self.permissions.cluster(AuthzClusterPermission::View)
    }

    fn user_handle(&self, id: u64) -> bool {
        matches!(self.caller, Caller::UserSession(_))
            && (self.user == Some(id) || self.permissions.is_cluster_admin())
    }

    fn log_bytes(&self, size: u64) -> u64 {
        if self.cluster_view() { size } else { 0 }
    }

    fn node(&self, id: u64) -> bool {
        self.nodes
            .items
            .binary_search_by_key(&id, |n| n.node_id)
            .is_ok()
    }

    fn core(&self, branch: &Branch, path: &[u64], v: &C) -> bool {
        let p = &self.permissions;
        let secrets = |s| p.secret(AuthzSecretPermission::View, Some(s));
        let plain_values = |s| p.plain_value(AuthzPlainValuePermission::View, s);
        match *path {
            [1, 1] | [1, 8 | 13, _] | [5, _] => p.cluster(AuthzClusterPermission::View),
            [1, 2, n] => self.node(n),
            [1, 4, _] => {
                let C::DomainAllocationWrapper(a) = v else {
                    unreachable!()
                };
                p.domain_allocation(AuthzDomainAllocationPermission::View)
                    || p.deployment(
                        AuthzDeploymentPermission::ManageIngress,
                        a.value.space_id.0,
                        None,
                    )
            }
            [1, 5, _] => p.node_access_policy(AuthzNodeAccessPolicyPermission::View),
            [1, 6, id] => {
                p.cluster_access(AuthzClusterAccessPermission::View)
                    || self.visible.contains(&(CLUSTER_GRANT_TEMPLATE, id))
            }
            [1, 7, id] => self.visible.contains(&(CLUSTER_GRANT, id)),
            [1, 16, id] => {
                let C::SpaceGrantTemplateWrapper(t) = v else {
                    unreachable!()
                };
                p.cluster_access(AuthzClusterAccessPermission::View)
                    || self.visible.contains(&(SPACE_GRANT_TEMPLATE, id))
                    || (t.value.builtin == SpaceTemplateBuiltin::SpaceAdmin
                        && p.can_recover_space())
            }
            [1, 17, id, 1, _] | [2, _, 14, id, 1, _] => self.visible.contains(&(SOURCE, id)),
            [2, s, 10, _] => p.network_policy(AuthzNetworkPolicyPermission::View, s),
            [1, 18, id] => {
                p.cluster_service_account(AuthzClusterServiceAccountPermission::View, Some(id))
            }
            [2, s, 11, id] => p.service_account(AuthzServiceAccountPermission::View, s, Some(id)),
            [2, s, 12, id] => {
                p.space_access(AuthzSpaceAccessPermission::View, s)
                    || self.visible.contains(&(SPACE_GRANT_TEMPLATE, id))
            }
            [2, _, 13, id] => self.visible.contains(&(SPACE_GRANT, id)),
            // The shortened path hash groups leaves. Check access against
            // the exact hostname in each leaf.
            [1, 9, _, ..] => match v {
                C::String(host) => self.hosts.contains(host),
                C::AcmeIssuanceAttemptWrapper(a) => self.hosts.contains(&a.value.hostname.0),
                _ => unreachable!(),
            },
            [1, 10 | 11, _] => p.is_cluster_admin(),
            [1, 12, _] => p.node(AuthzNodePermission::View) && p.node(AuthzNodePermission::Enrol),
            [1, 15, ..] => p.secret(AuthzSecretPermission::View, None),
            [2, s, 1] => p.space_visible(s),
            [2, s, 2, d, ..] => p.deployment(AuthzDeploymentPermission::View, s, Some(d)),
            [2, s, 3, ..] => secrets(s),
            [2, s, 4, ..] => plain_values(s),
            [2, s, 5, _] => plain_values(s) || secrets(s),
            [2, s, 6 | 7, ..] => p.asset(AuthzAssetPermission::View, s),
            [2, s, 9, _] => {
                let C::IngressWrapper(ingress) = v else {
                    unreachable!()
                };
                let d = ingress.value.deployment_id().unwrap();
                p.deployment(AuthzDeploymentPermission::View, s, Some(d))
            }
            [3 | 6, id] => {
                let C::UserWrapper(u) = branch.core[&[3, id][..]].as_ref() else {
                    unreachable!()
                };
                self.user == Some(id)
                    || (p.user(AuthzUserPermission::View)
                        && (u.value.unredacted.status == UserStatus::Active
                            || p.is_cluster_admin()))
            }
            [4, user, ..] if matches!(self.caller, Caller::UserSession(_)) => {
                self.user == Some(user)
            }
            [4, user, 2, id] => self.user == Some(user) && self.caller == Caller::AgentSession(id),
            [4, ..] => false,
            _ => unreachable!(),
        }
    }
    fn reported(&self, path: &[u64]) -> bool {
        match *path {
            [1, s, 1] => self
                .permissions
                .deployment(AuthzDeploymentPermission::View, s, None),
            [1, s, 2, d, ..] => {
                self.permissions
                    .deployment(AuthzDeploymentPermission::View, s, Some(d))
            }
            [2 | 3, n, ..] => self.node(n),
            [4, _] => self.permissions.cluster(AuthzClusterPermission::View),
            _ => unreachable!(),
        }
    }
}

#[derive(Default)]
struct Frame {
    core: Vec<CoreStateChange>,
    reported: Vec<ReportedStateChange>,
}

impl Frame {
    fn parent(&mut self, p: &Parent, old: Option<&Scope>, new: Option<&Scope>) {
        let mut branch = Branch::default();
        match p {
            Parent::Host(host) => branch.core(
                vec![1, 9, hostname_key(host) >> 11, 1],
                C::String(host.clone()),
            ),
            Parent::Sessions(id) => branch.core(vec![4, *id, 1], C::U64(*id)),
            Parent::Space(id) => branch.report(vec![1, *id, 1], R::U64(*id)),
            Parent::Deployment(s, d) => branch.report(vec![1, *s, 2, *d, 1], R::U64(*d)),
        }
        if let Some(old) = old {
            self.remove(&branch, new.map(|_| &branch), old, new.unwrap_or(old));
        }
        if let Some(new) = new {
            self.add(&branch, old.map(|s| (&branch, s)), new);
        }
    }

    fn add(&mut self, b: &Branch, previous: Option<(&Branch, &Scope)>, scope: &Scope) {
        for (path, value) in &b.core {
            if scope.core(b, path, value)
                && !previous.is_some_and(|(old, s)| {
                    old.core.get(path) == Some(value)
                        && s.core(old, path, value)
                        && match value.as_ref() {
                            C::UserWrapper(u) => {
                                let id = u.value.unredacted.id;
                                scope.user_handle(id) == s.user_handle(id)
                            }
                            _ => true,
                        }
                })
            {
                let mut visible = (**value).clone();
                if let C::UserWrapper(u) = &mut visible
                    && !scope.user_handle(u.value.unredacted.id)
                {
                    u.value.redacted.web_authn_id.clear();
                }
                self.core.push(CoreStateChange {
                    path: path.clone(),
                    removed: false,
                    leaf: Some(CoreStateLeaf { value: visible }),
                });
            }
        }
        for (path, value) in &b.reported {
            if scope.reported(path)
                && !previous.is_some_and(|(old, s)| {
                    old.reported.get(path) == Some(value) && s.reported(path)
                })
            {
                self.reported.push(ReportedStateChange {
                    path: path.clone(),
                    removed: false,
                    leaf: Some(ReportedStateLeaf {
                        value: (**value).clone(),
                    }),
                });
            }
        }
    }
    fn remove(&mut self, b: &Branch, current: Option<&Branch>, old: &Scope, new: &Scope) {
        for (path, value) in &b.core {
            if old.core(b, path, value)
                && !current.is_some_and(|b| b.core.get(path).is_some_and(|v| new.core(b, path, v)))
            {
                self.core.push(CoreStateChange {
                    path: path.clone(),
                    removed: true,
                    leaf: None,
                });
            }
        }
        for path in b.reported.keys() {
            if old.reported(path)
                && !(new.reported(path) && current.is_some_and(|b| b.reported.contains_key(path)))
            {
                self.reported.push(ReportedStateChange {
                    path: path.clone(),
                    removed: true,
                    leaf: None,
                });
            }
        }
    }
    fn block(mut self, head: &BlockMeta, log_size_bytes: u64, snapshot: bool) -> BlockFrame {
        self.core.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        self.reported.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        BlockFrame {
            block: head.clone(),
            core: (snapshot || !self.core.is_empty()).then_some(CoreFrame { changes: self.core }),
            reported: (snapshot || !self.reported.is_empty()).then_some(ReportedFrame {
                changes: self.reported,
            }),
            log_size_bytes,
        }
    }
}

fn message(
    head: &BlockMeta,
    block: Option<BlockFrame>,
    node_access: Option<NodeAccessList>,
) -> ViewerMessage {
    ViewerMessage {
        heartbeat: false,
        block_seq: head.block_seq.0 as i64,
        block,
        node_access,
        backup_status: None,
        ingress_diagnostics: None,
        secrets_status: None,
    }
}

impl Forest {
    /// A node invite may see the node it created and no other changes.
    pub fn enrollment_receipt(&self, head: &BlockMeta, node: u64) -> BlockFrame {
        let branch = &self.branches[&(NODE, node)];
        let mut frame = Frame::default();
        let (path, value) = branch.core.first_key_value().unwrap();
        frame.core.push(CoreStateChange {
            path: path.clone(),
            removed: false,
            leaf: Some(CoreStateLeaf {
                value: (**value).clone(),
            }),
        });
        frame.block(head, 0, false)
    }

    /// Resolve only the writer's subjects at the published head. A second write
    /// in the same block may have superseded an intermediate version.
    pub fn receipt(
        &self,
        head: &BlockMeta,
        delta: &Delta,
        scope: &Scope,
        mutations: &[datamodel::block::MutationHeader],
    ) -> BlockFrame {
        let mut frame = Frame::default();
        let keys: BTreeSet<_> = mutations
            .iter()
            .map(|m| {
                (
                    if m.entity_type == USER_PROFILE {
                        USER
                    } else {
                        m.entity_type
                    },
                    m.entity_id,
                )
            })
            .collect();
        for key in keys {
            // The account viewer groups both read sessions under their owner,
            // independently of which stream stores the session.
            if reported(key.0) && !matches!(key.0, USER_SESSION | AGENT_SESSION) {
                continue;
            }
            let current = self.branches.get(&key);
            if let Some(old) = delta.before.get(&key) {
                frame.remove(old, current, scope, scope);
            }
            if let Some(branch) = current {
                frame.add(branch, None, scope);
            }
        }
        frame.block(head, 0, false)
    }
}

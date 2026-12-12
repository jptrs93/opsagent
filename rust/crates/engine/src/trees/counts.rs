//! Classify retained versions independently of physical page layout.
//! A logical delete of an ordinary entity counts as pruned in the tree,
//! even while MatDB retains the tombstone for history.
use super::*;
use crate::{deployments, references};

impl Engine {
    fn totals(&self, s: u32) -> (u64, u64) {
        let mut total = 0;
        let mut pruned = 0;
        for id in self.indexes().trees.ids(s) {
            total += 1;
            if !self.indexes().trees.live(s, id) {
                pruned += 1;
            }
        }
        (total, pruned)
    }

    pub(super) fn core_counts(
        &self,
        cluster: &ClusterState,
        retained: &[DeploymentState],
    ) -> CoreCounts {
        let core = |s| {
            let (total, pruned) = self.totals(s);
            CoreEntityCounts { total, pruned }
        };
        let reconciling = |s| {
            let (total, pruned) = self.totals(s);
            ReconcilingEntityCounts {
                total,
                pruned,
                reconciling: total - pruned,
            }
        };
        let mut pins = BTreeSet::new();
        references::settings(&cluster.system_config.value.settings, |s, id, version| {
            pins.insert((s, id, version));
        });
        let mut deployments = DeploymentCounts {
            total: 0,
            reconciling: 0,
            deleted: 0,
            pruned: 0,
            versions_total: 0,
            versions_reconciling: 0,
            versions_deleted: 0,
            versions_pruned: 0,
        };
        let mut instances = InstanceCounts {
            total: 0,
            reconciling: 0,
            finalised: 0,
            deleted: 0,
            pruned: 0,
        };
        for d in retained {
            let current = d.versions.last().unwrap();
            let deleted = current.value.is_none();
            deployments.total += 1;
            deployments.deleted += u64::from(deleted);
            deployments.reconciling += u64::from(!deleted);
            let mut running = BTreeSet::new();
            if !deleted {
                running.insert(current.metadata.authorship.version);
            }
            for i in &d.instances {
                instances.total += 1;
                if i.value.state != InstanceTarget::Finalized {
                    instances.reconciling += 1;
                    running.insert(i.value.deployment.version);
                } else if deleted {
                    instances.deleted += 1;
                } else {
                    instances.finalised += 1;
                }
            }
            for v in &d.versions {
                deployments.versions_total += 1;
                if running.contains(&v.metadata.authorship.version) {
                    deployments.versions_reconciling += 1;
                    deployments::pins(v.value.as_ref().unwrap(), |s, id, version| {
                        pins.insert((s, id, version));
                    });
                } else if deleted {
                    deployments.versions_deleted += 1;
                }
            }
        }
        let values = |s| {
            let (total, pruned) = self.totals(s);
            let mut counts = ValueCounts {
                total,
                pruned,
                reconciling: 0,
                versions_total: 0,
                versions_pruned: 0,
                versions_reconciling: 0,
            };
            for id in self.indexes().trees.ids(s) {
                let n = u64::from(self.indexes().trees.versions[&(s, id)]);
                if self.indexes().trees.live(s, id) {
                    counts.versions_total += n;
                    let selected = pins
                        .range((s, id, PositiveU32(0))..=(s, id, PositiveU32(u32::MAX)))
                        .count() as u64;
                    counts.versions_reconciling += selected;
                    counts.reconciling += u64::from(selected != 0);
                } else {
                    counts.versions_total += n - 1;
                    counts.versions_pruned += n - 1;
                }
            }
            counts
        };
        let evicted = cluster
            .nodes
            .iter()
            .filter(|n| n.value.status == NodeLifecycleStatus::MemberEvicted)
            .count() as u64;
        let (total, pruned) = self.totals(NODE);
        let mut grants = reconciling(GRANT);
        grants.reconciling = self.indexes().laws.access.enabled_grants.len() as u64;
        let mut grant_templates = reconciling(GRANT_TEMPLATE);
        grant_templates.reconciling = cluster
            .grants
            .iter()
            .filter_map(|g| match &g.value.grant {
                AuthzGrantGrant::AuthzTemplateGrant(t) if !g.value.disabled => Some(t.template_id),
                _ => None,
            })
            .collect::<BTreeSet<_>>()
            .len() as u64;
        CoreCounts {
            deployments,
            instances,
            nodes: NodeCounts {
                total,
                pruned,
                evicted,
                reconciling: total - pruned - evicted,
            },
            secrets: values(SECRET),
            plain_values: values(PLAIN_VALUE),
            assets: values(ASSET),
            network_policies: reconciling(NETWORK_POLICY),
            spaces: reconciling(SPACE),
            users: core(USER),
            vault_directories: core(VAULT_DIRECTORY),
            asset_directories: core(ASSET_DIRECTORY),
            grant_templates,
            grants,
            system_config: reconciling(SYSTEM_CONFIG),
            agent_sessions: core(AGENT_SESSION),
            user_sessions: core(USER_SESSION),
            nix_store_resets: reconciling(NIX_STORE_RESET),
            keyslots: core(SECRET_KEYSLOT),
            space_domain_policies: reconciling(SPACE_DOMAIN_POLICY),
            node_access_policies: reconciling(NODE_ACCESS_POLICY),
            acme_attempts: core(ACME_ISSUANCE),
            user_invites: core(USER_INVITE),
            user_recoveries: core(USER_RECOVERY),
            node_invites: core(NODE_INVITE),
            node_profiles: core(NODE_PROFILE),
            service_accounts: core(SERVICE_ACCOUNT),
            instance_sessions: core(INSTANCE_SESSION),
            root_keys: core(ROOT_KEY),
            agent_session_invites: core(AGENT_INVITE),
        }
    }

    pub(super) fn reported_counts(&self) -> Result<ReportedCounts> {
        let index = self.indexes();
        let entity = |s| {
            let (total, pruned) = self.totals(s);
            ReportedEntityCounts { total, pruned }
        };
        let mut instance_statuses = InstanceStatusCounts {
            total: 0,
            latest: 0,
            finalised: 0,
            deleted: 0,
            pruned: 0,
        };
        for id in index.trees.ids(INSTANCE_STATUS) {
            let n = u64::from(index.trees.versions[&(INSTANCE_STATUS, id)]);
            if !index.trees.live(INSTANCE_STATUS, id) {
                instance_statuses.pruned += n - 1;
                instance_statuses.total += n - 1;
                continue;
            }
            instance_statuses.total += n;
            let i = self.leaf::<Instance>(id)?.value;
            if i.state != InstanceTarget::Finalized {
                instance_statuses.latest += 1;
            } else if index.trees.live(DEPLOYMENT, i.deployment.deployment_id) {
                instance_statuses.finalised += n;
            } else {
                instance_statuses.deleted += n;
            }
        }
        let node = |s| {
            let mut counts = NodeStatusCounts {
                total: 0,
                latest: 0,
                pruned: 0,
            };
            for id in index.trees.ids(s) {
                let n = u64::from(index.trees.versions[&(s, id)]);
                if index.trees.live(s, id) {
                    counts.total += n;
                    counts.latest += 1;
                } else {
                    counts.total += n - 1;
                    counts.pruned += n - 1;
                }
            }
            counts
        };
        Ok(ReportedCounts {
            instance_statuses,
            node_observed_statuses: node(NODE_OBSERVED_STATUS),
            node_reported_statuses: node(NODE_REPORTED_STATUS),
            log_chunks: entity(LOG_CHUNK),
            deployment_metrics_chunks: entity(DEPLOYMENT_METRICS),
            node_metrics_chunks: entity(NODE_METRICS),
        })
    }
}

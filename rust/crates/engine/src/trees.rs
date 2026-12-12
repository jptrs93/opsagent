//! The indexes hold version numbers and parent links. Bodies are read
//! from MatDB only for the branch and versions requested.
use crate::{Engine, EntityRecord, Error, Result, Version, series::*};
use datamodel::{
    entities::{core::*, reported::*},
    materialised::*,
};
use std::collections::{BTreeMap, BTreeSet};

mod counts;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TreeIndex {
    pub versions: BTreeMap<(u32, u64), u32>,
    pub deleted: BTreeSet<(u32, u64)>,
    pub instances: BTreeSet<(u64, u64)>,
}

impl TreeIndex {
    pub fn live(&self, series: u32, id: u64) -> bool {
        self.versions.contains_key(&(series, id)) && !self.deleted.contains(&(series, id))
    }

    pub fn ids(&self, s: u32) -> impl Iterator<Item = u64> + '_ {
        self.versions
            .range((s, 0)..=(s, u64::MAX))
            .map(|(&(_, id), _)| id)
    }
    pub fn instances_of(&self, deployment: u64) -> impl Iterator<Item = u64> + '_ {
        self.instances
            .range((deployment, 0)..=(deployment, u64::MAX))
            .map(|&(_, id)| id)
    }
}

impl Engine {
    fn live(&self, s: u32) -> impl Iterator<Item = u64> + '_ {
        self.indexes()
            .trees
            .ids(s)
            .filter(move |&id| self.indexes().trees.live(s, id))
    }

    fn leaf<T: EntityRecord>(&self, id: u64) -> Result<Wrapper<T>> {
        let series = T::TYPE as u32;
        let v = self.latest::<T>(id)?.ok_or(Error::Missing { series, id })?;
        Ok(Wrapper {
            metadata: v.metadata,
            value: v.value.ok_or(Error::Missing { series, id })?,
        })
    }
    fn current<T: EntityRecord>(&self) -> Result<Vec<Wrapper<T>>> {
        self.live(T::TYPE as u32).map(|id| self.leaf(id)).collect()
    }
    fn versions<T: EntityRecord>(&self, id: u64) -> Result<Vec<Wrapper<T>>> {
        Ok(self
            .history::<T>(id)?
            .into_iter()
            .map(|v| Wrapper {
                metadata: v.metadata,
                value: v.value.unwrap(),
            })
            .collect())
    }
    /// Live core and reported branches. Each distinct pinned version is
    /// read once even when several ordinals still run it.
    pub fn deployment_view(
        &self,
        id: u64,
    ) -> Result<Option<(DeploymentState, ReportedDeployment)>> {
        let Some(&current) = self.indexes().trees.versions.get(&(DEPLOYMENT, id)) else {
            return Ok(None);
        };
        let mut instances = vec![];
        let mut instance_statuses = vec![];
        let mut selected = BTreeSet::from([current]);
        for &(_, pin, instance) in self
            .indexes()
            .laws
            .deployments
            .pins
            .range((id, PositiveU32(0), 0)..=(id, PositiveU32(u32::MAX), u64::MAX))
        {
            selected.insert(pin.0);
            instances.push(self.leaf::<Instance>(instance)?);
            if self.indexes().trees.live(INSTANCE_STATUS, instance) {
                let status = self.leaf::<InstanceStatus>(instance)?;
                instance_statuses.push(InstanceStatuses {
                    instance_id: instance,
                    versions: vec![status.value],
                });
            }
        }
        if instances.is_empty() && !self.indexes().trees.live(DEPLOYMENT, id) {
            return Ok(None);
        }
        instances.sort_by_key(|i| i.value.id);
        instance_statuses.sort_by_key(|s| s.instance_id);
        let mut versions = vec![];
        for version in selected {
            let v = self.version::<Deployment>(id, version)?.unwrap();
            versions.push(deployment_version(v));
        }
        Ok(Some((
            DeploymentState {
                id,
                versions,
                instances,
            },
            ReportedDeployment {
                deployment_id: id,
                instance_statuses,
            },
        )))
    }

    /// Full retained core tree. A tenant has a tree once it has a system configuration.
    pub fn core_tree(&self) -> Result<CoreStateTree> {
        let system_config = self.leaf::<SystemConfig>(1)?;
        let mut acme = BTreeMap::<String, Vec<_>>::new();
        for attempt in self.current::<AcmeIssuanceAttempt>()? {
            acme.entry(attempt.value.hostname.0.clone())
                .or_default()
                .push(attempt);
        }
        let cluster = ClusterState {
            system_config,
            nodes: self.current::<Node>()?,
            network_policies: self.current::<NetworkPolicy>()?,
            space_domain_policies: self.current::<SpaceDomainPolicy>()?,
            node_access_policies: self.current::<NodeAccessPolicy>()?,
            grant_templates: self.current::<AuthzGrantTemplate>()?,
            grants: self.current::<AuthzGrant>()?,
            nix_store_resets: self.current::<NixStoreReset>()?,
            keyslots: self.current::<SecretKeyslot>()?,
            root_keys: self.current::<RootKey>()?,
            acme: acme
                .into_iter()
                .map(|(hostname, attempts)| AcmeHostnameState { hostname, attempts })
                .collect(),
            user_invites: self.current::<UserInvite>()?,
            user_recoveries: self.current::<UserRecovery>()?,
            node_invites: self.current::<NodeInvite>()?,
            node_profiles: self.current::<NodeProfile>()?,
            service_accounts: self.current::<ServiceAccount>()?,
            instance_sessions: self.current::<InstanceSession>()?,
        };
        let mut spaces = BTreeMap::new();
        for space in self.current::<Space>()? {
            spaces.insert(
                space.value.id,
                SpaceState {
                    space,
                    deployments: vec![],
                    secrets: vec![],
                    plain_values: vec![],
                    assets: vec![],
                    vault_directories: vec![],
                    asset_directories: vec![],
                },
            );
        }
        let mut deployments = vec![];
        for id in self.indexes().trees.ids(DEPLOYMENT) {
            let versions: Vec<_> = self
                .history::<Deployment>(id)?
                .into_iter()
                .map(deployment_version)
                .collect();
            let instances = self
                .indexes()
                .trees
                .instances_of(id)
                .map(|i| self.leaf::<Instance>(i))
                .collect::<Result<_>>()?;
            deployments.push(DeploymentState {
                id,
                versions,
                instances,
            });
        }
        // Counts outlive a space. Its deleted deployments are still
        // counted after the branch is removed from the tree.
        let counts = self.core_counts(&cluster, &deployments);
        for d in deployments {
            let space = d.versions[0].value.as_ref().unwrap().space_id;
            if let Some(owner) = spaces.get_mut(&space) {
                owner.deployments.push(d);
            }
        }
        for v in self.current::<VaultDirectory>()? {
            spaces
                .get_mut(&v.value.space_id)
                .unwrap()
                .vault_directories
                .push(v);
        }
        for v in self.current::<AssetDirectory>()? {
            spaces
                .get_mut(&v.value.space_id)
                .unwrap()
                .asset_directories
                .push(v);
        }
        for id in self.live(SECRET) {
            let versions = self.versions::<Secret>(id)?;
            spaces
                .get_mut(&versions[0].value.space_id)
                .unwrap()
                .secrets
                .push(SecretState { id, versions });
        }
        for id in self.live(PLAIN_VALUE) {
            let versions = self.versions::<PlainValue>(id)?;
            spaces
                .get_mut(&versions[0].value.space_id)
                .unwrap()
                .plain_values
                .push(PlainValueState { id, versions });
        }
        for id in self.live(ASSET) {
            let versions = self.versions::<Asset>(id)?;
            spaces
                .get_mut(&versions[0].value.space_id)
                .unwrap()
                .assets
                .push(AssetState { id, versions });
        }
        let mut sessions = BTreeMap::new();
        for v in self.current::<AgentSession>()? {
            user_sessions(&mut sessions, v.value.user_id)
                .agent_sessions
                .push(v);
        }
        for v in self.current::<UserSession>()? {
            user_sessions(&mut sessions, v.value.user_id)
                .user_sessions
                .push(v);
        }
        for v in self.current::<AgentSessionInvite>()? {
            user_sessions(&mut sessions, v.value.user_id)
                .agent_session_invites
                .push(v);
        }
        let spaces: Vec<_> = spaces.into_values().collect();
        Ok(CoreStateTree {
            cluster,
            spaces,
            users: self.current::<User>()?,
            sessions: sessions.into_values().collect(),
            counts,
        })
    }

    /// Reported history follows the core instance's deployment and space.
    pub fn reported_tree(&self) -> Result<ReportedStateTree> {
        let mut spaces = BTreeMap::<SpaceNumber, Vec<ReportedDeployment>>::new();
        for deployment_id in self.indexes().trees.ids(DEPLOYMENT) {
            let mut instance_statuses = vec![];
            for instance_id in self.indexes().trees.instances_of(deployment_id) {
                if self.indexes().trees.live(INSTANCE_STATUS, instance_id) {
                    let versions = self
                        .versions::<InstanceStatus>(instance_id)?
                        .into_iter()
                        .map(|v| v.value)
                        .collect();
                    instance_statuses.push(InstanceStatuses {
                        instance_id,
                        versions,
                    });
                }
            }
            if !instance_statuses.is_empty() {
                // Deployment space is immutable and version one survives deletion.
                let space = self
                    .version::<Deployment>(deployment_id, 1)?
                    .unwrap()
                    .value
                    .unwrap()
                    .space_id;
                spaces.entry(space).or_default().push(ReportedDeployment {
                    deployment_id,
                    instance_statuses,
                });
            }
        }
        let mut node_observed_statuses = vec![];
        for node_id in self.live(NODE_OBSERVED_STATUS) {
            let versions = self
                .versions::<NodeObservedStatus>(node_id)?
                .into_iter()
                .map(|v| v.value)
                .collect();
            node_observed_statuses.push(NodeObservedStatuses { node_id, versions });
        }
        let mut node_reported_statuses = vec![];
        for node_id in self.live(NODE_REPORTED_STATUS) {
            let versions = self
                .versions::<NodeReportedStatus>(node_id)?
                .into_iter()
                .map(|v| v.value)
                .collect();
            node_reported_statuses.push(NodeReportedStatuses { node_id, versions });
        }
        Ok(ReportedStateTree {
            spaces: spaces
                .into_iter()
                .map(|(space_id, deployments)| ReportedSpace {
                    space_id,
                    deployments,
                })
                .collect(),
            node_observed_statuses,
            node_reported_statuses,
            log_chunks: self
                .current::<LogChunk>()?
                .into_iter()
                .map(|v| v.value)
                .collect(),
            deployment_metrics_chunks: self
                .current::<DeploymentMetricsChunk>()?
                .into_iter()
                .map(|v| v.value)
                .collect(),
            node_metrics_chunks: self
                .current::<NodeMetricsChunk>()?
                .into_iter()
                .map(|v| v.value)
                .collect(),
            counts: self.reported_counts()?,
        })
    }
}

fn deployment_version(v: Version<Deployment>) -> Wrapper<Option<Deployment>> {
    Wrapper {
        metadata: v.metadata,
        value: v.value,
    }
}
fn user_sessions(sessions: &mut BTreeMap<u64, UserSessions>, user_id: u64) -> &mut UserSessions {
    sessions.entry(user_id).or_insert_with(|| UserSessions {
        user_id,
        agent_sessions: vec![],
        user_sessions: vec![],
        agent_session_invites: vec![],
    })
}

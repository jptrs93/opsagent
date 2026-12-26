//! Historical reads use the committed versions, including those that have
//! already left the viewer projection.
use crate::{Caller, Engine, Error, Result, series::DEPLOYMENT};
use datamodel::{
    entities::{
        core::{AuthzDeploymentPermission, Deployment, Instance},
        reported::InstanceStatus,
    },
    materialised::WriteMetadata,
    projections::Wrapper,
};
use std::cmp::Reverse;

#[derive(Debug, PartialEq, Eq)]
pub struct DeploymentChanges {
    pub entries: Vec<DeploymentChange>,
    pub instances: Vec<Instance>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DeploymentChange {
    Version(Box<Wrapper<Deployment>>),
    Status(Box<Wrapper<InstanceStatus>>),
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DeletedFilter {
    pub limit: u32,
    pub space_id: Option<u64>,
    pub offset: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DeletedPage {
    pub total: u32,
    pub items: Vec<DeletedDeployment>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DeletedDeployment {
    pub last: Wrapper<Deployment>,
    pub deleted: WriteMetadata,
}

// Preserve acceptance order across configuration and reports. A report can include
// several versions of the same instance, even with identical node clocks.
impl DeploymentChange {
    fn order(&self) -> impl Ord + use<> {
        let (m, instance) = match self {
            Self::Version(v) => (&v.metadata, None),
            Self::Status(s) => (&s.metadata, Some(s.value.unredacted.instance_id)),
        };
        (
            Reverse(m.acceptance.block_seq),
            Reverse(m.acceptance.write_seq),
            instance,
            Reverse(m.authorship.version),
        )
    }
}

impl Engine {
    // A deletion advances the version once and carries no body. Deployment
    // space is immutable, so the last body authorizes its entire history.
    pub(crate) fn last_deployment_view(
        &self,
        id: u64,
    ) -> Result<Wrapper<datamodel::views::core::DeploymentView>> {
        let index = &self.indexes().entities;
        let key = (DEPLOYMENT, id);
        let version = index.versions.get(&key).ok_or(Error::Denied)?
            - u32::from(index.deleted.contains(&key));
        let row = self.version_view::<Deployment>(id, version)?.unwrap();
        Ok(Wrapper {
            metadata: row.metadata,
            value: row.value.unwrap(),
        })
    }

    pub(crate) fn last_deployment(&self, id: u64) -> Result<Wrapper<Deployment>> {
        let row = self.last_deployment_view(id)?;
        Ok(Wrapper {
            metadata: row.metadata,
            value: row.value.to_owned_record()?,
        })
    }

    pub fn deployment_history(
        &self,
        caller: Caller,
        now: i64,
        id: u64,
    ) -> Result<DeploymentChanges> {
        let permissions = self.permissions(caller, now)?;
        let space = self.last_deployment_view(id)?.value.unredacted().space_id();
        if !permissions.deployment(AuthzDeploymentPermission::View, space.0, Some(id)) {
            return Err(Error::Denied);
        }
        let mut entries = Vec::new();
        for row in self.history::<Deployment>(id)? {
            if let Some(value) = row.value {
                entries.push(DeploymentChange::Version(Box::new(Wrapper {
                    metadata: row.metadata,
                    value,
                })));
            }
        }
        let mut instances = Vec::new();
        for instance in self.indexes().entities.instances_of(id) {
            instances.push(self.latest::<Instance>(instance)?.unwrap().value.unwrap());
            for row in self.history::<InstanceStatus>(instance)? {
                entries.push(DeploymentChange::Status(Box::new(Wrapper {
                    metadata: row.metadata,
                    value: row.value.unwrap(),
                })));
            }
        }
        entries.sort_unstable_by_key(DeploymentChange::order);
        Ok(DeploymentChanges { entries, instances })
    }

    pub fn recently_deleted(
        &self,
        caller: Caller,
        now: i64,
        filter: DeletedFilter,
    ) -> Result<DeletedPage> {
        let permissions = self.permissions(caller, now)?;
        let limit = match filter.limit {
            1..=200 => filter.limit as usize,
            _ => 25,
        };
        let mut total = 0;
        let mut items = Vec::new();
        for (&(_, id), &space) in &self.indexes().entities.deleted_deployments {
            if filter.space_id.is_some_and(|s| s != space)
                || !permissions.deployment(AuthzDeploymentPermission::View, space, Some(id))
            {
                continue;
            }
            total += 1;
            if total <= filter.offset || items.len() == limit {
                continue;
            }
            items.push(DeletedDeployment {
                last: self.last_deployment(id)?,
                deleted: self.latest_view::<Deployment>(id)?.unwrap().metadata,
            });
        }
        Ok(DeletedPage { total, items })
    }
}

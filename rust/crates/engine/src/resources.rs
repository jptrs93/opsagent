//! Resource access is the union of inputs required by this node's running
//! targets, including old deployment versions pinned during a rollout.
use crate::{Engine, Error, Result, deployments, series::*};
use datamodel::entities::core::*;
use std::collections::BTreeSet;

pub fn wants_running(state: InstanceTarget) -> bool {
    use InstanceTarget::*;
    matches!(state, RunServing | RunStandby | RunDraining)
}

pub(crate) fn member(node: &Node) -> Result<()> {
    use NodeLifecycleStatus::*;
    match node.status {
        MemberNormal | MemberMissing | MemberUnhealthy | MemberDraining => Ok(()),
        _ => Err(Error::Denied),
    }
}

#[derive(Debug, Clone, Default)]
pub struct InputRefs {
    pub secrets: Vec<SecretRef>,
    pub plain_values: Vec<PlainValueRef>,
}

#[derive(Debug)]
pub struct Inputs {
    pub secrets: Vec<(SecretRef, SealedSecret)>,
    pub plain_values: Vec<(PlainValueRef, String)>,
}

#[derive(Default)]
struct Resources {
    pins: BTreeSet<(u32, u64, PositiveU32)>,
    github: bool,
}

impl Engine {
    pub fn require_member(&self, node: u64) -> Result<()> {
        member(
            &self
                .latest::<Node>(node)?
                .and_then(|r| r.value)
                .ok_or(Error::Denied)?,
        )
    }

    /// Resume the statuses of the currently assigned instances at a single
    /// committed head. A missing watermark means the first version is a create.
    pub fn member_opening(&self, node: u64) -> Result<datamodel::wire::WriteStreamOpening> {
        use datamodel::{
            entities::reported::{InstanceStatus, NodeReportedStatus},
            wire::StatusWatermark,
        };
        self.require_member(node)?;
        let mut status_watermarks = Vec::new();
        for instance_id in self.indexes().laws.deployments.assigned(node) {
            if let Some(record) = self.latest::<InstanceStatus>(instance_id)? {
                status_watermarks.push(StatusWatermark {
                    instance_id,
                    version: record.metadata.authorship.version.0,
                });
            }
        }
        Ok(datamodel::wire::WriteStreamOpening {
            status_watermarks,
            node_status_version: self
                .latest::<NodeReportedStatus>(node)?
                .map_or(0, |r| r.metadata.authorship.version.0),
        })
    }

    fn resources(&self, node: u64) -> Result<Resources> {
        self.require_member(node)?;
        let mut result = Resources::default();
        let mut versions = BTreeSet::new();
        for id in self.indexes().laws.deployments.assigned(node) {
            let i = self.latest::<Instance>(id)?.unwrap().value.unwrap();
            let pin = i.deployment;
            if !wants_running(i.state) || !versions.insert((pin.deployment_id, pin.version)) {
                continue;
            }
            let d = self
                .version::<Deployment>(pin.deployment_id, pin.version.0)?
                .unwrap()
                .value
                .unwrap();
            deployments::pins(&d, |kind, id, v| {
                result.pins.insert((kind, id, v));
            });
            let DeploymentSpecWorkload::ContainerSpec(c) = d.spec.workload;
            result.github |= match c.source {
                ContainerSpecSource::NixImageBuild(_) => true,
                ContainerSpecSource::RemoteImage(image) => image
                    .image
                    .0
                    .split_once('/')
                    .is_some_and(|(registry, path)| {
                        registry.eq_ignore_ascii_case("ghcr.io") && !path.is_empty()
                    }),
            };
        }
        Ok(result)
    }

    pub fn node_inputs(&self, node: u64, refs: InputRefs) -> Result<Inputs> {
        if refs.secrets.is_empty() && refs.plain_values.is_empty() {
            return Err(Error::Invalid("empty input batch"));
        }
        let mut allowed = self.resources(node)?.pins;
        if !refs.secrets.is_empty() {
            self.published_certificates(node, |r| {
                allowed.insert((SECRET, r.secret_id, r.version));
            })?;
        }
        if refs
            .secrets
            .iter()
            .any(|r| !allowed.contains(&(SECRET, r.secret_id, r.version)))
            || refs
                .plain_values
                .iter()
                .any(|r| !allowed.contains(&(PLAIN_VALUE, r.plain_value_id, r.version)))
        {
            return Err(Error::Denied);
        }
        let mut inputs = Inputs {
            secrets: vec![],
            plain_values: vec![],
        };
        for r in refs.secrets {
            let sealed = self
                .version::<Secret>(r.secret_id, r.version.0)?
                .and_then(|s| s.value?.sealed)
                .ok_or(Error::Unavailable)?;
            inputs.secrets.push((r, sealed));
        }
        for r in refs.plain_values {
            let value = self
                .version::<PlainValue>(r.plain_value_id, r.version.0)?
                .and_then(|s| s.value)
                .ok_or(Error::Unavailable)?;
            inputs.plain_values.push((r, value.value));
        }
        Ok(inputs)
    }

    pub fn node_asset(&self, node: u64, r: AssetRef) -> Result<Asset> {
        if !self
            .resources(node)?
            .pins
            .contains(&(ASSET, r.asset_id, r.version))
        {
            return Err(Error::Denied);
        }
        self.version::<Asset>(r.asset_id, r.version.0)?
            .and_then(|s| s.value)
            .ok_or(Error::Unavailable)
    }

    pub fn node_github(&self, node: u64) -> Result<Option<(u64, SealedSecret, i64)>> {
        if !self.resources(node)?.github {
            return Err(Error::Denied);
        }
        let Some(r) = self
            .latest::<SystemConfig>(1)?
            .and_then(|v| v.value?.settings.repo.github_token)
        else {
            return Ok(None);
        };
        let row = self
            .version::<Secret>(r.secret_id, r.version.0)?
            .ok_or(Error::Unavailable)?;
        let sealed = row
            .value
            .filter(|s| !crate::permissions::internal_secret(s))
            .and_then(|s| s.sealed)
            .ok_or(Error::Denied)?;
        Ok(Some((r.secret_id, sealed, row.metadata.acceptance.time)))
    }
}

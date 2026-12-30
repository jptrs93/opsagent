//! Resolve a viewer's scope against committed history before contacting a node.
use crate::{Caller, Engine, Error, Permissions, Result, deployments, series};
use datamodel::entities::{core::*, reported::*};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
pub enum Component {
    Agent,
    Net,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct WorkloadFilter {
    pub deployment_id: Option<u64>,
    pub node_id: Option<u64>,
    pub version: Option<u32>,
    pub instance_id: Option<u64>,
    pub run: Option<u32>,
    pub component: Option<Component>,
}

#[derive(Debug)]
pub struct Report {
    pub deployment: DeploymentRef,
    pub node_id: u64,
    pub instance_ordinal: u32,
    pub run: u32,
    pub started_at: i64,
    pub stopped_at: Option<i64>,
    pub exit_code: Option<i32>,
    pub log_lines: Vec<String>,
    pub warnings: Vec<String>,
    pub status: RunningStatus,
    pub crash_reason: Option<CrashReason>,
}

impl Engine {
    fn observable_deployment(
        &self,
        p: &Permissions,
        id: u64,
        version: Option<u32>,
    ) -> Result<datamodel::views::core::DeploymentView> {
        let latest = self.last_deployment(id)?.value;
        if !p.deployment(
            AuthzDeploymentPermission::ViewLogs,
            latest.unredacted().space_id().0,
            Some(id),
        ) {
            return Err(Error::Denied);
        }
        match version {
            None => Ok(latest),
            Some(v) => self
                .version_view::<Deployment>(id, v)?
                .and_then(|r| r.value)
                .ok_or(Error::Denied),
        }
    }

    pub fn observable_nodes(&self, p: &Permissions, node: Option<u64>) -> Result<Vec<u64>> {
        let mut nodes = vec![];
        let held = p.node(AuthzNodePermission::ViewLogs);
        for id in self.live(series::NODE) {
            if held && node.is_none_or(|n| n == id) {
                let row = self.latest_view::<Node>(id)?.unwrap().value.unwrap();
                if crate::resources::member_status(row.unredacted().status()).is_ok() {
                    nodes.push(id)
                }
            }
        }
        if nodes.is_empty() {
            return Err(Error::Denied);
        }
        Ok(nodes)
    }

    pub fn workload_nodes(
        &self,
        p: &Permissions,
        scope: WorkloadFilter,
        metrics: bool,
    ) -> Result<Vec<u64>> {
        let invalid = Error::Request("invalid workload filter");
        if scope.run == Some(0) || scope.version == Some(0) {
            return Err(invalid);
        }
        if let Some(component) = scope.component {
            if scope.deployment_id.is_some()
                || scope.instance_id.is_some()
                || scope.version.is_some()
                || metrics && matches!(component, Component::Agent)
            {
                return Err(invalid);
            }
            return self.observable_nodes(p, Some(scope.node_id.ok_or(invalid)?));
        }
        let id = scope.deployment_id.ok_or(invalid)?;
        let deployment = self.observable_deployment(p, id, scope.version)?;
        let mut nodes = BTreeSet::new();
        if let Some(instance) = scope.instance_id {
            let i = self
                .latest_view::<Instance>(instance)?
                .and_then(|r| r.value)
                .ok_or(Error::Denied)?;
            let pin = i.deployment();
            if pin.deployment_id() != id || scope.version.is_some_and(|v| v != pin.version().0) {
                return Err(Error::Denied);
            }
            nodes.insert(i.node_id());
        } else {
            let dedicated = deployments::node(&deployment.unredacted());
            nodes.extend(dedicated);
            if dedicated.is_none() || metrics || scope.node_id.is_some() {
                for instance in self.indexes().entities.instances_of(id) {
                    let i = self
                        .latest_view::<Instance>(instance)?
                        .unwrap()
                        .value
                        .unwrap();
                    if scope
                        .version
                        .is_none_or(|v| v == i.deployment().version().0)
                    {
                        nodes.insert(i.node_id());
                    }
                }
            }
        }
        nodes.retain(|&n| n != 0 && scope.node_id.is_none_or(|id| id == n));
        if nodes.is_empty() {
            return Err(Error::Denied);
        }
        Ok(nodes.into_iter().collect())
    }

    pub fn run_report(&self, caller: Caller, now: i64, instance: u64, run: u32) -> Result<Report> {
        let p = self.permissions(caller, now)?;
        let restart = run.checked_sub(1).ok_or(Error::Request("invalid run"))?;
        let i = self
            .latest_view::<Instance>(instance)?
            .and_then(|r| r.value)
            .ok_or(Error::Denied)?;
        let pin = i.deployment();
        self.observable_deployment(&p, pin.deployment_id(), None)?;
        let mut report = None;
        for row in self.history_view::<InstanceStatus>(instance)? {
            let Some(status) = row.value else { continue };
            let public = status.unredacted();
            let Some(r) = public
                .runner()
                .filter(|r| r.number_of_restarts() == restart)
            else {
                continue;
            };
            let redacted = status.redacted();
            let details = redacted.runner().expect("runner partitions agree");
            let running = r.status();
            let result = report.get_or_insert_with(|| Report {
                deployment: DeploymentRef {
                    deployment_id: pin.deployment_id(),
                    version: pin.version(),
                },
                node_id: i.node_id(),
                instance_ordinal: i.instance_ordinal(),
                run,
                started_at: r.last_restart_at().unwrap_or(public.updated_at()),
                stopped_at: None,
                exit_code: None,
                log_lines: vec![],
                warnings: vec![],
                status: running,
                crash_reason: None,
            });
            if result.stopped_at.is_none() {
                result.status = running;
                if matches!(running, RunningStatus::Stopped | RunningStatus::Crashed) {
                    result.stopped_at = Some(public.updated_at());
                    result.exit_code = details.exit_code();
                }
            }
            if let Some(reason) = details.crash_reason() {
                result.crash_reason = Some(reason);
            }
        }
        report.ok_or(Error::Request("run not found"))
    }
}

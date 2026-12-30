use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use datamodel::entities::{core::ServiceAccountRef, reported::AgentSession};

use crate::bodies::{
    Asset, AuthzGrant, Deployment, EnvValue, Instance, InstanceStatus, Node, NodeInvite,
    NodeObservedStatus, NodeProfile, NodeReportedStatus, PlainValue, Secret, UserInvite,
};
use crate::types::EntityType;

pub(crate) const PRIMARY: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Reference {
    Secret(u64),
    PlainValue(u64),
    Asset(u64),
    Deployment(u64),
}

#[derive(Debug)]
pub(crate) struct Person {
    pub(crate) user: crate::bodies::User,
    pub(crate) admin: bool,
    pub(crate) spaces: Vec<u64>,
    pub(crate) session: Option<(u64, i64)>,
    pub(crate) offset_ms: i64,
    pub(crate) agent_invite: Option<u64>,
    pub(crate) agent: Option<AgentRun>,
}

#[derive(Debug)]
pub(crate) struct AgentRun {
    pub(crate) body: AgentSession,
    pub(crate) deadline: i64,
    pub(crate) steps_left: u32,
}

#[derive(Debug)]
pub(crate) struct NodeState {
    pub(crate) body: Node,
    pub(crate) observed: NodeObservedStatus,
    pub(crate) reported: NodeReportedStatus,
    pub(crate) up: bool,
    pub(crate) connected: bool,
    pub(crate) life: u64,
    pub(crate) instances: BTreeSet<u64>,
    pub(crate) log_chunks: VecDeque<(i64, u64)>,
    pub(crate) log_seq: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Assigned,
    Preparing(u32),
    Running,
    Crashed,
    Draining,
    Terminating,
    Stopping,
    Stopped,
}

#[derive(Debug)]
pub(crate) struct InstanceState {
    pub(crate) body: Instance,
    pub(crate) status: Option<InstanceStatus>,
    pub(crate) phase: Phase,
    pub(crate) life: u64,
    pub(crate) artifact: String,
    pub(crate) flaky: bool,
    pub(crate) service_account: Option<ServiceAccountRef>,
    pub(crate) session: Option<u64>,
}

#[derive(Debug)]
pub(crate) struct DeploymentState {
    pub(crate) body: Deployment,
    pub(crate) replicas: u32,
    pub(crate) flaky: bool,
    pub(crate) draining: bool,
    pub(crate) built: bool,
    pub(crate) serving: Vec<u64>,
    pub(crate) starting: Vec<u64>,
    pub(crate) build: u64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Operated {
    pub(crate) target: u64,
    pub(crate) operator: u64,
    pub(crate) rate: f64,
}

#[derive(Debug, Default)]
pub(crate) struct SpaceState {
    pub(crate) deployments: Vec<u64>,
    pub(crate) secrets: Vec<u64>,
    pub(crate) values: Vec<u64>,
    pub(crate) assets: Vec<u64>,
    pub(crate) service_accounts: Vec<u64>,
}

#[derive(Debug, Default)]
pub(crate) struct World {
    next_ids: HashMap<EntityType, u64>,
    pub(crate) spaces: BTreeMap<u64, SpaceState>,
    pub(crate) people: Vec<Person>,
    pub(crate) nodes: BTreeMap<u64, NodeState>,
    pub(crate) deployments: BTreeMap<u64, DeploymentState>,
    pub(crate) instances: HashMap<u64, InstanceState>,
    pub(crate) secrets: BTreeMap<u64, Secret>,
    pub(crate) values: BTreeMap<u64, PlainValue>,
    pub(crate) assets: BTreeMap<u64, Asset>,
    pub(crate) grants: Vec<AuthzGrant>,
    pub(crate) operated: Vec<Operated>,
    pub(crate) user_invites: BTreeMap<u64, UserInvite>,
    pub(crate) node_invites: BTreeMap<u64, NodeInvite>,
    pub(crate) profile: Option<NodeProfile>,
    pub(crate) release: u64,
    pub(crate) software_path: String,
}

impl World {
    pub(crate) fn id(&mut self, entity_type: EntityType) -> u64 {
        let next = self.next_ids.entry(entity_type).or_insert(1);
        let id = *next;
        *next += 1;
        id
    }

    pub(crate) fn software_version(&self) -> String {
        format!("v0.1.{}", self.release)
    }

    pub(crate) fn accepted_nodes(&self) -> Vec<u64> {
        self.nodes
            .iter()
            .filter(|(_, node)| node.body.status == crate::bodies::NODE_ACCEPTED)
            .map(|(id, _)| *id)
            .collect()
    }

    pub(crate) fn references(&self, space_id: u64) -> BTreeSet<Reference> {
        let mut references = BTreeSet::new();
        for id in &self.spaces[&space_id].deployments {
            for value in self.deployments[id].body.env.values() {
                let reference = match value {
                    EnvValue::Secret(id) => Reference::Secret(*id),
                    EnvValue::PlainValue(id) => Reference::PlainValue(*id),
                    EnvValue::Asset(id) => Reference::Asset(*id),
                    EnvValue::Address { deployment_id, .. } => {
                        Reference::Deployment(*deployment_id)
                    }
                    EnvValue::Literal(_) => continue,
                };
                references.insert(reference);
            }
        }
        references
    }
}

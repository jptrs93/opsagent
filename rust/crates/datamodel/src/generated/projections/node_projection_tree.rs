// @generated from datamodel/projections/node_projection_tree.dm. Do not edit.

use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PeerNode {
    pub underlay_address: Option<PeerNodeUnderlayAddress>,
    pub wg_public_key: [u8; 32],
    pub wg_listen_port: core::Port,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PeerNodeUnderlayAddress {
    IPv4Address(core::IPv4Address),
    IPv6Address(core::IPv6Address),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Peer {
    pub node_id: u64,
    pub peer_node: PeerNode,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Rule {
    pub source: RulePeer,
    pub destination: RulePeer,
    pub ports: Vec<core::NetPortMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RulePeer {
    pub space_id: core::SpaceNumber,
    pub deployment_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterULA {
    pub ula_prefix: [u8; 6],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Assignment {
    pub instance_id: u64,
    pub instance: core::Instance,
    pub config: core::Deployment,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LiveDeployment {
    pub deployment_id: u64,
    pub volume_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SelfNode {
    pub peer_node: PeerNode,
    pub ingress_publish: Vec<IngressPublish>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IngressPublish {
    pub address: Option<IngressPublishAddress>,
    pub port: core::Port,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IngressPublishAddress {
    IPv4Address(core::IPv4Address),
    IPv6Address(core::IPv6Address),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeEntityLeaf {
    pub node: core::Node,
    pub version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeIngress {
    pub ingress: core::Ingress,
    pub version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Placement {
    pub instance_id: u64,
    pub hosting_node_id: u64,
    pub ordinal: u32,
    pub deployment_version: core::PositiveU32,
    pub state: core::InstanceTarget,
    pub destinations: Vec<PermittedDestination>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PermittedDestination {
    pub space_id: core::SpaceNumber,
    pub deployment_id: u64,
    pub ports: Vec<core::NetPortMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssignedSource {
    pub instance_id: u64,
    pub definition: core::Source,
    pub version: core::PositiveU32,
    pub available: bool,
    pub current_credential: Option<core::SecretRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServingNode {
    pub node_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DnsService {
    pub deployment_id: u64,
    pub name: String,
    pub ordinals: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PolicyRule {
    pub policy_id: u64,
    pub rule: Rule,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAcmeAttempt {
    pub attempt: core::AcmeIssuanceAttempt,
    pub version: u32,
}

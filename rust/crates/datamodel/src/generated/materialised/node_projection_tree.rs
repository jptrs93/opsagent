// @generated from datamodel/materialised/node_projection_tree.dm. Do not edit.

use crate::generated::entities::core;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PeerNode {
    pub underlay_address: Option<PeerNodeUnderlayAddress>,
    pub wg_public_key: String,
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
pub struct NodeProjectionTree {
    pub cluster: ClusterULA,
    pub node_exclusive: Vec<NodeExclusive>,
    pub peers: Peers,
    pub routes: Vec<SpaceRoutes>,
    pub dns: Vec<SpaceDns>,
    pub rules: Rules,
    pub acme: Vec<AcmeHostname>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClusterULA {
    pub ula_prefix: [u8; 6],
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeExclusive {
    pub node_id: u64,
    pub assigned: Vec<Assignment>,
    pub live: Vec<LiveDeployment>,
    pub self_: SelfNode,
    pub entity: NodeEntityLeaf,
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
pub struct Peers {
    pub by_space: Vec<SpacePeers>,
    pub by_ingress: Vec<IngressPeers>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpacePeers {
    pub space_id: core::SpaceNumber,
    pub nodes: Vec<Peer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IngressPeers {
    pub deployment_id: u64,
    pub nodes: Vec<Peer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceRoutes {
    pub space_id: core::SpaceNumber,
    pub deployments: Vec<DeploymentRoutes>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentRoutes {
    pub deployment_id: u64,
    pub placements: Vec<Placement>,
    pub serving: Vec<ServingOrdinal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Placement {
    pub instance_id: u64,
    pub hosting_node_id: u64,
    pub ordinal: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServingOrdinal {
    pub ordinal: u32,
    pub nodes: Vec<ServingNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServingNode {
    pub node_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceDns {
    pub space_id: core::SpaceNumber,
    pub services: Vec<DnsService>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DnsService {
    pub deployment_id: u64,
    pub name: String,
    pub ordinals: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Rules {
    pub by_source: Vec<SpaceRules>,
    pub by_dest: Vec<SpaceRules>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpaceRules {
    pub space_id: core::SpaceNumber,
    pub targets: Vec<TargetRules>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TargetRules {
    pub deployment_id: u64,
    pub rules: Vec<PolicyRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PolicyRule {
    pub policy_id: u64,
    pub rule: Rule,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AcmeHostname {
    pub hostname: String,
    pub attempts: Vec<NodeAcmeAttempt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAcmeAttempt {
    pub attempt: core::AcmeIssuanceAttempt,
    pub version: u32,
}

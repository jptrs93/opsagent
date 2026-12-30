// @generated from datamodel/entities/core/network_policy.dm. Do not edit.

use super::{Port, SpaceNumber};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NetworkPolicy {
    pub id: u64,
    pub action: NetworkPolicyAction,
    pub source: NetworkPolicyPeer,
    pub destination: NetworkPolicyPeer,
    pub ports: Vec<NetPortMatch>,
    pub space_id: SpaceNumber,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NetworkPolicyAction {
    Allow = 1,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpacePeer {
    pub space_id: SpaceNumber,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeploymentPeer {
    pub deployment_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NetworkPolicyPeer {
    pub target: NetworkPolicyPeerTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NetworkPolicyPeerTarget {
    SpacePeer(SpacePeer),
    DeploymentPeer(DeploymentPeer),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum NetProtocol {
    Tcp = 1,
    Udp = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PortRange {
    pub start: Port,
    pub end: Port,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NetPortMatch {
    pub protocol: NetProtocol,
    pub range: PortRange,
}

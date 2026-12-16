// @generated from datamodel/reconciliator_contract/contract.dm. Do not edit.

use crate::generated::entities::core;
use crate::generated::entities::reported;
use crate::generated::projections;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DesiredState {
    pub block_seq: i64,
    pub snapshot: bool,
    pub stored: bool,
    pub node_id: u64,
    pub prefix: [u8; 6],
    pub instances: Vec<InstanceState>,
    pub live: Option<Vec<projections::LiveDeployment>>,
    pub net: Option<NodeNet>,
    pub acme: Option<DesiredAcme>,
    pub session_ended: bool,
    pub nix_store_resets: Vec<NixStoreReset>,
    pub evicted: bool,
    pub software: Option<core::NodeSoftware>,
    pub profile: Option<DesiredProfile>,
    pub node_version: u32,
    pub ingress: Vec<projections::NodeIngress>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceState {
    pub instance: core::Instance,
    pub config: core::Deployment,
    pub status: Option<reported::InstanceStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DesiredAcme {
    pub attempts: Vec<projections::NodeAcmeAttempt>,
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NixStoreReset {
    pub repo: String,
    pub requested_at: i64,
    pub version: core::PositiveU32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DesiredProfile {
    pub profile: core::NodeProfile,
    pub version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeNet {
    pub block_seq: i64,
    pub prefix: [u8; 6],
    pub local_wg_port: core::Port,
    pub peers: Vec<NodeNetPeer>,
    pub routes: Vec<NodeNetRoute>,
    pub rules: Vec<projections::Rule>,
    pub publish: Vec<NodeNetPublish>,
    pub services: Vec<NetService>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeNetPeer {
    pub node_id: u64,
    pub underlay_address: NodeNetPeerUnderlayAddress,
    pub wg_public_key: String,
    pub wg_listen_port: core::Port,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeNetPeerUnderlayAddress {
    IPv4Address(core::IPv4Address),
    IPv6Address(core::IPv6Address),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeNetRoute {
    pub prefix: NodeNetRoutePrefix,
    pub node_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeNetRoutePrefix {
    IPv4Prefix(core::IPv4Prefix),
    IPv6Prefix(core::IPv6Prefix),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeNetPublish {
    pub address: Option<NodeNetPublishAddress>,
    pub port: core::Port,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeNetPublishAddress {
    IPv4Address(core::IPv4Address),
    IPv6Address(core::IPv6Address),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NetService {
    pub name: String,
    pub space_id: core::SpaceNumber,
    pub deployment_id: u64,
    pub ordinals: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReconcilerStatus {
    pub value: ReconcilerStatusValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ReconcilerStatusValue {
    InstanceStatus(reported::InstanceStatus),
    NetApplied(NetApplied),
    NodeFacts(NodeFacts),
    NodeReportedStatus(reported::NodeReportedStatus),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NetApplied {
    pub block_seq: i64,
    pub err: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeFacts {
    pub underlay_address: Option<NodeFactsUnderlayAddress>,
    pub wg_public_key: String,
    pub host_addresses: Vec<NodeFactsHostAddresses>,
    pub host_addresses_unknown: bool,
    pub architecture: Option<core::CpuArchitecture>,
    pub capacity: Option<core::NodeCapacity>,
    pub agent: Option<core::RunningRelease>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeFactsUnderlayAddress {
    IPv4Address(core::IPv4Address),
    IPv6Address(core::IPv6Address),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeFactsHostAddresses {
    IPv4Address(core::IPv4Address),
    IPv6Address(core::IPv6Address),
}

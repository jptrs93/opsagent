import "entities/core"
import "entities/reported"
import "projections"

/// The contract of a node: what its core and its reconciler exchange.
///
/// - The core follows the primary, holds the projection, the statuses and the
/// keys, and derives from them what the machine runs. The reconciler acts
/// on the machine and reports what it does and what it reads.
/// - The core pushes a DesiredState and the reconciler pushes a
/// ReconcilerStatus. Neither asks the other for a result.
/// - Built on 2026-12-07 in one process, where no message crosses a wire.
/// The encoding is the protobuf of api-contract/model_node_contract.proto,
/// which a pipe between two processes carries.
/// - The reconciler reads no projection tree. The core hands it values:
/// instances, deployments, ingress, ACME attempts and the network it derived.
type DesiredState@M1 {
    block_seq@1: i64
    /// every instance of the node when set, otherwise the instances that
    /// changed, with an instance the node no longer runs as finalized
    snapshot@2: bool
    /// a snapshot the core read from the tree it stored after the boot
    /// timeout: it gives no live deployments and runs no ACME order
    stored@3: bool
    /// set on a snapshot
    node_id@4: core.Node.id
    prefix@5: [6]u8
    instances@6: []type InstanceState {
        instance@1: core.Instance
        config@2: core.Deployment
        /// the latest status the core holds of the instance
        status@3: ?reported.InstanceStatus
    }
    /// set when the frame changed them
    live@7: ?[]projections.NodeProjectionTree.NodeExclusive.LiveDeployment
    net@8: ?NodeNet
    acme@9: ?type DesiredAcme {
        attempts@1: []projections.NodeProjectionTree.AcmeHostname.NodeAcmeAttempt
        /// the attempts came over an open session, so the node runs their orders
        live@2: bool
    }
    session_ended@10: bool
    nix_store_resets@11: []type NixStoreReset {
        repo@1: string
        requested_at@2: i64
        /// Generations remain distinct when requests share a timestamp.
        version@3: core.PositiveU32
    }
    evicted@12: bool
    /// on a snapshot when the state holds it, otherwise when the frame
    /// changed it; a snapshot without it leaves what runs
    proxy@13: ?core.Node.NodeCapabilities.ContainerCapability.ProxyRelease
    /// the sections of the profile of the node, taken from the shared
    /// profile it references or as it states them inline; every desired
    /// state carries them, and they are absent when the node has no profile.
    /// node_version covers them.
    profile@14: ?core.Node.InlineNodeProfile
    /// the version of the node's own entity; every desired state the core
    /// derives from a projection carries it, and the status of the node
    /// names it
    node_version@15: u32
    /// Every desired state carries the complete current list. An empty
    /// list withdraws all publications without changing the instances.
    ingress@16: []projections.NodeProjectionTree.NodeExclusive.NodeIngress
}

/// The network of a node as its core derives it from the projection. Each
/// list is in a fixed order, so two networks that are the same are equal.
type NodeNet {
    block_seq@1: i64
    prefix@2: [6]u8
    local_wg_port@3: core.Port
    /// in ascending order of node
    peers@4: []type NodeNetPeer@C1 {
        node_id@1: core.Node.id
        underlay_address@2: oneof { core.IPv4Address@1 | core.IPv6Address@2 }
        wg_public_key@3: [32]u8
        wg_listen_port@4: core.Port
    }
    /// a whole instance or a whole placement, to the node that hosts it, in
    /// ascending order of prefix and then node
    routes@5: []type NodeNetRoute@C2 {
        prefix@1: oneof { core.IPv4Prefix@1 | core.IPv6Prefix@2 }
        node_id@2: core.Node.id
    }
    rules@6: []projections.Rule
    /// in ascending order of port and then address; an absent address is
    /// every address of the host
    publish@7: []type NodeNetPublish {
        address@1: ?oneof { core.IPv4Address@1 | core.IPv6Address@2 }
        port@2: core.Port
    }
    services@8: []type NetService@C3 {
        name@1: string
        space_id@2: core.Space.id
        deployment_id@3: core.Deployment.id
        ordinals@4: []u32
    }
}

/// node_status is the status of the reconciliation of the node, which the
/// reconciler reports once every part has an outcome against the last
/// desired state and whenever it is another one. Its node_id is not set.
type ReconcilerStatus@M {
    value@1: oneof {
        reported.InstanceStatus@1
        NetApplied@2
        NodeFacts@3
        reported.NodeReportedStatus@4
    }
}

type NetApplied {
    block_seq@1: i64
    /// why the network of the block was not programmed; empty when it was
    err@2: string
}

/// What the node reads of itself. A fact the reconciler fails to read keeps
/// the value it last read, and is absent until it has read one.
type NodeFacts {
    /// absent while the route to the primary has never resolved
    underlay_address@1: ?oneof { core.IPv4Address@1 | core.IPv6Address@2 }
    wg_public_key@2: [32]u8
    host_addresses@3: []oneof { core.IPv4Address@1 | core.IPv6Address@2 }
    host_addresses_unknown@4: bool
    architecture@5: ?core.Node.NodeReported.CpuArchitecture
    capacity@6: ?core.Node.NodeReported.NodeCapacity
    release@7: ?core.Node.NodeReported.RunningRelease
}

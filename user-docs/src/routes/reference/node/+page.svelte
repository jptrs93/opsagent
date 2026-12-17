<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';
  import { base } from '$app/paths';

  const typeDefinition = `type Node root {
    id: u64
    status: enum NodeLifecycleStatus {
        EnrollmentRequested
        EnrollmentCancelled
        MemberActive
        MemberDraining
        MemberEvicted
    }
    operator: type NodeOperator {
        name: Label
        enrolled_time: ?i64
    }
    reported: type NodeReported {
        identifier: string
        underlay_address: oneof { IPv4Address | IPv6Address }
        wg_public_key: string
        host_addresses: []oneof { IPv4Address | IPv6Address }
        architecture: ?enum CpuArchitecture {
            Amd64
            Arm64
        }
        capacity: ?type NodeCapacity {
            cpu_count: PositiveU32
            memory_bytes: PositiveU64
            disk_bytes: PositiveU64
            devices: []type NodeDevice {
                kind: DeviceKind
                id: NonEmptyString
                model: NonEmptyString
                memory_bytes: ?PositiveU64
            }
        }
        release: ?type RunningRelease {
            version: NonEmptyString
            sha256: [32]u8
            external_time: ?i64
        }
        key_material: ?type KeyMaterialStatus {
            machine_slots: []SecretKeyslot.id
            private_keys: []CustodialKey.id
            primary_shares: []CustodianPair.id
            custodian_shares: []CustodianPair.id
        }
    }
    invite: ?NodeInvite.id
    release: ?type NodeRelease {
        version: NonEmptyString
        agent_sha256: [32]u8
        reconciler_sha256: [32]u8
        time: i64
    }
    profile: ?oneof {
        type NodeProfileReference {
            profile_id: NodeProfile.id
            version: PositiveU32
        }
        type InlineNodeProfile {
            ssh: ?NodeProfile.SshServer
            sudo: ?NodeProfile.Sudo
        }
    }
    signing_public_key: NonEmptyBytes
    capabilities: type NodeCapabilities {
        containers: ?type ContainerCapability {
            proxy: ?type ProxyRelease {
                version: NonEmptyString
                sha256: [32]u8
            }
        }
    }
}
`;
</script>

<svelte:head>
  <title>Node — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Node</h1>

<section id="content" class="page">
<p>A node can host the primary, run workloads or do both. Every node runs the agent, which follows what the cluster states of the node.</p>

<CodeBlock code={typeDefinition} language="typedef" title="Target model · Node" />

<p><code>capabilities</code> states what the node runs beyond its agent, and is fixed when the node is admitted. A node with <code>containers</code> runs the container runtime, the proxy and the workloads placed on it. A node without it runs none of them and installs no container runtime.</p>
<p><code>release</code> pins the agent and its reconciler, which a node installs together and restarts into. Any node can state one, the node of the primary included. <code>time</code> is the time of the write that stated the release, and a write is accepted when it is within five minutes of the time of its block.</p>
<p>A node that was installed or upgraded on the machine states the time of that install as <code>reported.release.external_time</code>. The later time wins: the node installs a stated release with a later time, and keeps its own install over a release stated at the same time or earlier. A node that keeps its install has nothing left to do for its release, and the rest of the node is reconciled as usual.</p>
<p><code>capabilities.containers.proxy</code> is the release whose reconciler binary supplies the image of the proxy container. Its hash is the reconciler hash of that release for the architecture of the node. A change of the proxy alone replaces the proxy container and leaves the agent running. With no proxy release, the node runs the proxy of the release it runs.</p>
<p><code>profile</code> is a reference to a shared node profile at a version, or a profile the node holds inline. A reference always names the current version of the profile: a write that changes a shared profile also moves every node that references it to the new version. One version of a node therefore states everything the node applies, and the status a node reports of that version covers its profile.</p>
<p>The operator sets the name, release, proxy release and profile. <a href="{base}/reference/node-access-policy/">Node access policies</a> decide which spaces may run workloads on a worker. The node reports its identity, network addresses, WireGuard public key, capacity and running release. Connectivity and reconciliation progress have separate status records.</p>
<p><strong>Planned.</strong> In the target model <code>capabilities.containers</code> records workload participation. The <a href="{base}/design/cluster-state/#control">control record</a> names primary members and binds their signing keys. A control-only member receives no workloads or custody assignment. Remove a primary member from control before draining it. The Rust build still configures one primary.</p>
<p><code>reported.key_material</code> lists IDs of usable machine slots, Standard keys and TDH2a shares. An absent report makes no claim. Four empty lists mean the node checked and found nothing. Viewing the inventory also requires <code>cluster.view</code>. Use the report to check <a href="{base}/design/values-and-assets/#custody">custody</a> coverage. It cannot prove that a node is online or that a key was erased.</p>

<p><a href="{base}/guides/enrol-a-node/">Enrolment</a> links a worker to its invite. A worker can be active or draining. A disconnect leaves membership and assignments intact. The primary chooses the <a href="{base}/design/cluster-state/#members">subscription mode</a> on each connection.</p>
<p>Move or stop deployments pinned to the node before eviction. Eviction ends membership permanently. An offline worker learns of it on reconnect and then starts local cleanup. Rotate credentials that may have been exposed.</p>
</section>

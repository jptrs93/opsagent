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
        worker: bool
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
        agent: ?type RunningRelease {
            version: NonEmptyString
            sha256: [32]u8
        }
        key_material: ?type KeyMaterialStatus {
            machine_slots: []SecretKeyslot.id
            private_keys: []CustodialKey.id
            primary_shares: []CustodianPair.id
            custodian_shares: []CustodianPair.id
        }
    }
    invite: ?NodeInvite.id
    software: ?type NodeSoftware {
        agent: type SoftwareRelease {
            version: NonEmptyString
            sha256: ?[32]u8
        }
        reconciler: SoftwareRelease
    }
    profile: ?NodeProfile.id
    signing_public_key: NonEmptyBytes
}
`;
</script>

<svelte:head>
  <title>Node — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Node</h1>

<section id="content" class="page">
<p>A node can host the primary, run workloads as a worker or do both.</p>

<CodeBlock code={typeDefinition} language="typedef" title="Target model · Node" />

<p>The operator sets the name, software and profile. <a href="{base}/reference/node-access-policy/">Node access policies</a> decide which spaces may run workloads on a worker. The node reports its identity, network addresses, WireGuard public key, capacity and running agent. Connectivity and reconciliation progress have separate status records.</p>
<p><strong>Planned.</strong> In the target model <code>operator.worker</code> records workload participation. The <a href="{base}/design/cluster-state/#control">control record</a> names primary members and binds their signing keys. A control-only member receives no workloads or custody assignment. Remove a primary member from control before draining it. The Rust build still configures one primary.</p>
<p><code>reported.key_material</code> lists IDs of usable machine slots, Standard keys and TDH2a shares. An absent report makes no claim. Four empty lists mean the node checked and found nothing. Viewing the inventory also requires <code>cluster.view</code>. Use the report to check <a href="{base}/design/values-and-assets/#custody">custody</a> coverage. It cannot prove that a node is online or that a key was erased.</p>

<p><a href="{base}/guides/enrol-a-node/">Enrolment</a> links a worker to its invite. A worker can be active or draining. A disconnect leaves membership and assignments intact. The primary chooses the <a href="{base}/design/cluster-state/#members">subscription mode</a> on each connection.</p>
<p>Move or stop deployments pinned to the node before eviction. Eviction ends membership permanently. An offline worker learns of it on reconnect and then starts local cleanup. Rotate credentials that may have been exposed.</p>
</section>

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
        tls_key_fingerprint: [32]u8
        underlay_address: oneof { IPv4Address | IPv6Address }
        wg_public_key: [32]u8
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
                id: DeviceId
                model: DeviceModel
                memory_bytes: ?PositiveU64
            }
        }
        release: ?type RunningRelease {
            version: SoftwareVersion
            sha256: [32]u8
            external_time: ?i64
        }
        key_material: ?type KeyMaterialStatus {
            guard_keys: []GuardKey.id
            private_keys: []CustodialKey.id
            leader_shares: []CustodianPair.id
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
    signing_key: type NodeSigningKey {
        scheme: enum NodeSignatureScheme { Ed25519 }
        public_key: NonEmptyBytes
    }
    capabilities: type NodeCapabilities {
        containers: ?type ContainerCapability {
            proxy: ?type ProxyRelease {
                version: NonEmptyString
                sha256: [32]u8
            }
        }
    }
    enrollment_signature: ?[64]u8
    principal_id: ?ControlPrincipal.id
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
<p>The operator sets the name, release, proxy release and profile. <a href="{base}/reference/node-access-policy/">Node access policies</a> decide which spaces may run workloads on a worker. The node reports its TLS key fingerprint, network addresses, WireGuard public key, capacity and running release. Connectivity and reconciliation progress have separate status records.</p>
<p>What a node reports has a bounded form. A <code>SoftwareVersion</code> holds up to 64 ASCII letters, digits and the marks <code>+ . _ : ~ -</code>, and starts with a letter or a digit. A <code>DeviceId</code> is the UUID of an NVIDIA GPU, and a <code>DeviceModel</code> holds up to 64 printable ASCII characters. A node reports at most 256 host addresses and 64 devices. The node brings what its machine states into this form before it reports it. The status of its reconciliation holds a value for each part that failed and no text: the error is in the agent log of the node.</p>
<p><code>principal_id</code> binds a member to the <a href="{base}/design/cluster-state/#control">control principal</a> that has its signing key. The binding is one-to-one and follows the key: a control decision that creates, deletes or re-keys the principal updates the node in the same write. The field is absent while no principal has the key, which is the state of a worker after enrolment. Only a bound node can serve as the leader, as a standby or as a custodian for its principal.</p>
<p>The control state names the principals of the leader and the standbys. A member with no capability is the node of one of them. It receives no workloads, and its admission creates no entitlement. A node cannot be evicted while its principal is the leader, a standby or the holder of a custody entitlement. Remove the appointment or the entitlement by a control decision first. The self-hosted installation configures one leader and no standby.</p>
<p>A node keeps one secret, the seed in <code>node.seed</code> in its data directory, and derives its signing, TLS and WireGuard keys from it. <code>signing_key</code>, <code>reported.tls_key_fingerprint</code> and <code>reported.wg_public_key</code> are their public halves. All three are fixed for the life of the node, and a report that changes one is refused. Only a control decision that replaces the key of the node’s principal changes them. <code>reported.tls_key_fingerprint</code> is the SHA-256 of the TLS public key and serves to recognise a connection.</p>
<p><code>enrollment_signature</code> is present on a node that followed an invite. The signing key signs the cluster ID, the invite, the signing key, the TLS key fingerprint and the WireGuard public key. The approving client and every verifier check it. The fingerprint an operator compares at <a href="{base}/guides/enrol-a-node/#accept">enrolment</a> is the first 16 bytes of a SHA-256 over the signing key, shown as eight groups of four hexadecimal digits.</p>
<p>A worker verifies the control sequence from a trust pin that its operator supplies to <code>worker</code> or <code>install worker</code>. <code>--trusted-genesis</code> takes the cluster ID as 64 hexadecimal digits. <code>--trusted-checkpoint</code> takes a control checkpoint as <code>SEQ:HEX</code>, the sequence number of a decision and the 64 hexadecimal digits of its checkpoint digest. Enrolment with an invite needs one of the two. A checkpoint excludes <code>--verify-history</code>, which verifies from block 1. The worker stores its pin and refuses another cluster ID or another checkpoint on a later start.</p>
<p>The seed also derives the key that encrypts the node’s local key store. If the seed may have been copied, evict the worker and enrol it again, or <a href="{base}/guides/manage-secrets-and-config/#rotate-leader">replace the seed of the leader</a>. An evicted worker deletes its seed.</p>
<p><code>reported.key_material</code> lists IDs of the guard key versions, Standard keys and TDH2a shares the node holds. <code>leader_shares</code> names the pairs whose leader share the node holds. The leader and each standby need that share of every live pair. <code>custodian_shares</code> names the pairs whose custodian share the node holds under an entitlement. An absent report makes no claim. Four empty lists mean the node checked and found nothing. Viewing the inventory also requires <code>cluster.view</code>. The key reconciler compares the report with the <a href="{base}/design/values-and-assets/#entitlements">custody entitlements</a> to find the keys a node still lacks. The report cannot prove that a node is online or that a key was erased, and it entitles the node to nothing.</p>

<p><a href="{base}/guides/enrol-a-node/">Enrolment</a> links a worker to its invite and grants no control role and no custody. A worker can be active or draining. A disconnect leaves membership, workload assignments and entitlements intact. The primary chooses the <a href="{base}/design/cluster-state/#members">subscription mode</a> on each connection.</p>
<p>Move or stop deployments pinned to the node before eviction. Eviction ends membership permanently. An offline worker learns of it on reconnect and then starts local cleanup. Rotate credentials that may have been exposed.</p>
</section>

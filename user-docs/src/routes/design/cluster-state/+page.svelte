<script lang="ts">
  import CodeBlock from '$lib/CodeBlock.svelte';

  const blockType = `type Block root {
    block_seq: u64
    epoch: u64
    core: ?type StreamBlock {
        events: []type WriteEvent {
            time: i64
            author: i64
            author_time: i64
            mutations: []type Mutation {
                entity_type: u32
                change: type Create {
                    entity_id: u64
                    payload: bytes
                } | type Update {
                    entity_id: u64
                    version: ?u32
                    payload: bytes
                } | type Delete {
                    entity_id: u64
                    version: ?u32
                } | type Append {
                    payload: bytes
                } | type Clone {
                    entity_id: u64
                    source_id: u64
                    payload: bytes
                }
                author_signature: ?bytes
            }
        }
    }
    reported: ?StreamBlock
    sessions: ?StreamBlock
    seal: type BlockSeal {
        core: type CoreHead {
            write_seq: u64
            hash: [32]u8
            state_root: [32]u8
            node_state_root: [32]u8
        }
        reported: type StreamHead {
            write_seq: u64
            hash: [32]u8
            state_root: [32]u8
        }
        sessions: StreamHead
        signature: bytes
    }
}
`;
</script>

<svelte:head>
  <title>Cluster state — OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Cluster state</h1>
<p class="lead">How changes to the cluster state are written and stored. <span class="pill p-plan">planned</span></p>

<section id="blocks" class="page">
<h2>Blocks</h2>

<p>Identities produce write events, each with one or more mutations to entities. Write events are grouped in batches and written as atomic blocks to an append-only log on disk. The structure of a block is shown below.</p>

<CodeBlock code={blockType} language="typedef" title="Block" />
</section>

<section id="disk-layout" class="page">
<h2>Disk layout</h2>

<p>A block is binary encoded and written to the log as the payload of one record, with the following layout:</p>

<figure>
<svg viewBox="0 0 880 132" role="img" aria-label="Block layout on disk: a 2-byte version, a 4-byte payload length, a 4-byte header checksum, the block payload, and a 4-byte payload checksum.">
  <rect x="20"  y="30" width="105" height="48" fill="var(--accent-soft)" stroke="var(--accent-line)" stroke-width="1.5"/>
  <rect x="125" y="30" width="105" height="48" fill="var(--accent-soft)" stroke="var(--accent-line)" stroke-width="1.5"/>
  <rect x="230" y="30" width="130" height="48" fill="var(--warn-bg)" stroke="var(--warn-line)" stroke-width="1.5"/>
  <rect x="360" y="30" width="370" height="48" fill="var(--ok-bg)" stroke="var(--ok-line)" stroke-width="1.5"/>
  <rect x="730" y="30" width="130" height="48" fill="var(--warn-bg)" stroke="var(--warn-line)" stroke-width="1.5"/>

  <text x="72.5"  y="50" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--accent)">version</text>
  <text x="72.5"  y="67" font-size="11" text-anchor="middle" class="m svg-sub">2 bytes</text>
  <text x="177.5" y="50" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--accent)">length</text>
  <text x="177.5" y="67" font-size="11" text-anchor="middle" class="m svg-sub">4 bytes</text>
  <text x="295"   y="50" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--warn)">header checksum</text>
  <text x="295"   y="67" font-size="11" text-anchor="middle" class="m svg-sub">4 bytes</text>
  <text x="545"   y="50" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--ok)">block payload</text>
  <text x="545"   y="67" font-size="11" text-anchor="middle" class="m svg-sub">length bytes</text>
  <text x="795"   y="50" font-size="12.5" font-weight="700" text-anchor="middle" fill="var(--warn)">payload checksum</text>
  <text x="795"   y="67" font-size="11" text-anchor="middle" class="m svg-sub">4 bytes</text>

  <g fill="none" stroke="var(--line)" stroke-width="1.5">
    <path d="M20 88 v8 h340 v-8"/>
    <path d="M360 88 v8 h500 v-8"/>
  </g>
  <text x="190" y="116" font-size="11" text-anchor="middle" class="svg-sub">header: read before the payload is decoded</text>
  <text x="610" y="116" font-size="11" text-anchor="middle" class="svg-sub">payload and its checksum</text>
</svg>
<figcaption>One block in the log. The widths are not to scale.</figcaption>
</figure>
</section>

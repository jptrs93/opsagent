<script lang="ts">
  import { base } from '$app/paths';
  import CodeBlock from '$lib/CodeBlock.svelte';
  import CodeTabs from '$lib/CodeTabs.svelte';
  import { logEventVariants } from '$lib/log-event';
  import {
    eventShape,
    walLayout,
    droppedMarker,
    archiveLayout,
    queryExamples,
  } from '$lib/logging-snippets';
</script>

<svelte:head>
  <title>Logging - OpenDeploy Docs</title>
</svelte:head>

<h1 class="page-title">Logging</h1>
<p class="lead">The built-in logging system keeps workload output on the worker that ran the container. You can search recent and compacted events together from the primary.</p>

<section class="page" id="goals">
<h2>Design overview</h2>
<p>Write application logs to stdout or stderr. A <a href="#capture">log consumer</a> splits the output into lines and records each event with a timestamp, sequence number and source. The deployment version, instance ordinal and run help distinguish a rollout from a container restart.</p>
<CodeBlock code={eventShape} language="json" title="Log event example" />

<h3 id="structure">Parsed payload</h3>
<p>A JSON object lets you search individual fields. Nested objects use dotted paths such as <code class="inl">request.status</code>. The worker extracts the level and uses <code class="inl">msg</code> or <code class="inl">message</code> for display. It treats a plain line as the message. Keep field names stable and put changing identifiers in their values.</p>
<p>The worker stores the original record and extracts searchable fields when it reads the event. The examples below show the same event in several formats.</p>
<CodeTabs variants={logEventVariants} title="LogEvent" />

<h3 id="storage">Write-ahead log</h3>
<p>Consumers append framed records to a local write-ahead log (WAL). Workloads on the same node share files by deployment. A new file starts each half hour in UTC.</p>
<CodeBlock code={walLayout} language="text" title="WAL layout" />
</section>

<section class="page" id="collector">
<h2>Log collector</h2>
<p>The Rust worker imports complete events into SQLite. It saves the file offset in the same transaction, so a restart can resume at the next record. An incomplete tail can wait for another read. Events become searchable on import.</p>
<p>The worker packs finished half-hour windows into immutable gzip chunks. A transaction replaces the original rows with the chunk. This lets a query span the change without losing or counting the same event twice.</p>
<CodeBlock code={archiveLayout} language="text" title="Example of a window after compaction" />
<p>Workers currently keep their chunks. Plan local disk capacity for the history you produce. The optional <a href="{base}/guides/back-up-and-restore/#archive">archive</a> copies chunks to object storage. A query still needs the worker that holds the local history.</p>
</section>

<section class="page" id="search">
<h2>Query engine</h2>
<p>The primary checks your permissions and sends the query to the relevant worker. Choose the deployment, time range and, when useful, a particular run. The worker reads both recent rows and compressed chunks. The histogram and match count can cover more events than fit in the returned rows.</p>
<p>Combine filters to narrow the results. Each line below is a separate query.</p>
<CodeBlock code={queryExamples} language="text" title="Query examples" />
<table>
  <thead><tr><th>Example</th><th>Matches</th></tr></thead>
  <tbody>
    <tr><td><code class="inl">timeout</code></td><td>A message containing that text.</td></tr>
    <tr><td><code class="inl">request.status:503</code></td><td>A nested status field equal to 503.</td></tr>
    <tr><td><code class="inl">err:*</code></td><td>Events with an error field named err.</td></tr>
    <tr><td><code class="inl">duration_ms&gt;=100</code></td><td>Values the worker can read as numbers at least 100.</td></tr>
    <tr><td><code class="inl">version:12</code></td><td>Output from deployment version 12.</td></tr>
  </tbody>
</table>
<p>Refresh to include new output. If you cannot find a startup failure, check preparation output before narrowing the container log further.</p>
</section>

<section class="page" id="system">
<h2>System logs</h2>
<p>For service startup and worker connection failures, inspect the systemd journal for <code class="inl">opendeploy-node.service</code> on the affected host. Node component queries require permission on the node. Workload queries require access to the deployment's logs.</p>
<p>Preparation output, such as a Nix build or an image pull, is a separate transcript for the deployment version on the node that prepared it.</p>
</section>

<section class="page" id="capture">
<h2>Log consumer</h2>
<p>The consumer keeps reading stdout and stderr while the worker imports earlier records. Several consumers can write to the same WAL, so file order can differ from timestamp order.</p>

<h3>WAL framing and recovery</h3>
<p>The WAL format is binary, with lengths and a checksum framing each record. Readers validate records and can recover after a partially written record in the middle of a file by locating the next valid frame.</p>

<h3>Edge cases</h3>
<ul>
  <li><strong>Long lines.</strong> Lines longer than 64 KiB are split into separate events, preserving UTF-8 boundaries where possible. Split JSON may no longer parse.</li>
  <li><strong>Final lines.</strong> A final line without a newline is emitted when the stream closes.</li>
  <li><strong>Invalid text.</strong> Non-UTF-8 bytes are preserved in the raw payload.</li>
  <li><strong>Dropped events.</strong> Failed appends are counted and dropped. The consumer continues reading and attempts to write a marker when writes recover.</li>
</ul>
<CodeBlock code={droppedMarker} language="text" title="Dropped log marker" />
<p>Drop markers are best-effort. WAL framing cannot recover lost bytes, and successful appends do not guarantee durability through power loss.</p>
</section>

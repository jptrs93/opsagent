# OpenDeploy Playwright Flows

This directory contains the Playwright specs and helpers used by the E2E harness.
The harness runs them in Docker against the Lima primary/secondary VM cluster.
For mock remote mode, start the persistent repo mirror first:

```sh
go run ./testing-vms/test-orchestrator repo-mirror-up
```

Then run the main harness:

```sh
bash testing-vms/run.sh
```

The harness copies this suite inside the Playwright Docker container, points it at
the HTTPS test origin, and writes `test-results` / `playwright-report` on the host.

Select one or more flow files with a comma-separated list:

```sh
FLOWS=bootstrap-enroll-nixdocker bash testing-vms/run.sh
```

`bootstrap-enroll-nixdocker` ends with the independent cases in
`cases/postgres-pgbackrest.js`. Those cases deliberately use dedicated resource
names and run serially after the baseline suite in the same authenticated browser
context.

The flow starts with the root key: the installer printed it, the first case
creates the first cluster admin with it on the root key page, rotates it when
the dashboard asks, and checks that the installer's key is refused from then
on. The later cases use the rotated key.

`cases/user-invites.js` runs right after the password round trip: the admin
creates an invite for one user from the Users page and takes the link, a fresh
browser context follows it (username and password on the landing page, passkey
offer skipped) and waits as a locked user, the used-up invite is refused, the
admin approves and the waiting page goes on by itself, and the invitee signs
in with the chosen password. A recovery link is revoked from the Invites tab
before use; a second one is followed, which ends the invitee's session,
refuses the old password and locks the account until the admin approves. A
last invite makes a user whom the admin rejects.

`cases/access-enforcement.js` runs mid-flow, after the asset-backed baseline
content exists. It opens a second browser context with its own virtual
authenticator, creates a second cluster admin with the rotated root key
(created with a password and signed in directly), revokes
that cluster_admin grant, and verifies the live state stream empties that
session. The admin then creates the `e2e-restricted` space and
grants space_admin bound to it, and the restricted session verifies scoped
visibility (its space, the node/user directory, no default-space content), the
cluster settings withheld on a fresh stream (the settings check reloads first,
because `config_snapshot` is only sent when the caller may view cluster state
and an already-delivered snapshot is not cleared by the live re-emit), the
full create/manage lifecycle for deployments, secrets, plain values, folders, and
assets inside its space, and access-denied errors on cluster-level actions
(space creation, grant management, node rename). The restricted deployment and
values are deleted before the flow continues; the extra user and space remain.
Right after that delete, `deleted-deployment-readable` opens the deployment
from the Deleted deployments dialog as the cluster admin, checks that its
history ends in the delete and offers no revert, and reads its last log lines
on the Logs page. The space admin then finds it in its own deleted list. The
case only reads.

`cases/https-headers.js`, `cases/proto-stream.js`, and `cases/websocket.js`
extend the HTTPS ingress coverage. The header cases drive the existing
`httpecho` backends (`/headers` and `/setheaders` endpoints) to verify
request/response header forwarding, multi-value headers, hop-by-hop
stripping, and X-Forwarded-For spoof protection. The proto-stream cases
deploy `testexamples/protostream` (a cleanproto service with unary,
server-stream, client-stream, and bidi RPCs) behind two hostnames — one
`backend = "h2c"`, one HTTP/1.1 — and verify frame ordering, incremental
delivery, upload digests, bidi ping-pong interleaving, server half-close,
and cancellation from both ends via the app's stream-report RPC
(`helpers/streamClient.js` hand-drives the framing over raw http1/http2
clients; regenerate its `helpers/protostreamgen` models with
`testexamples/protostream/generate.sh`). The websocket cases deploy
`testexamples/wsecho` (a dependency-free RFC 6455 server) and verify echo,
large frames, ping/pong, close-code propagation in both directions, and
abrupt-disconnect propagation via its `/state` endpoint
(`helpers/wsClient.js` implements the client side, including masking). All
three route groups are re-verified after the agent and opendeploy-net
upgrade rollouts.

`cases/ingress-listen.js` covers ingress `listen` selectors on worker-1, the
one node whose 443 publish set the cases own outright (on worker-2 every other
route publishes 443 on every address, and DNAT is per address and port, not
per hostname). The orchestrator opens a third tunnel, `127.0.0.1:18444` to
worker-1's own IPv4 address on 443 (`OPD_PLAYWRIGHT_LISTEN_INGRESS_PORT`), and
passes the node addresses as `OPD_WORKER_1_INGRESS_ADDRESS` and
`OPD_WORKER_2_INGRESS_ADDRESS`. The cases check the Machines page inventory, a
literal selector serving and round-tripping through HCL, an unmatched literal
leaving 443 dark, the default selector serving with the host-mode warning,
a listen node other than the hosting node refused in the editor, an
overlapping claim rejected, and the primary Web UI listener acting as a
reserved claim (literal rejected, wildcard accepted with a reported
exclusion).

`cases/space-moves.js` runs inside that window, while the restricted
deployment and values still pin references and the restricted session is a
live second observer. A move to another space is a clone: the object is
deleted and a new one is created in the destination under a new id, with
every reference rewritten, in one write. The cases go through the one move
dialog (`space-move-overlay`), which previews a move before it is sent.

- `space-move-value-cross-space` moves an unreferenced secret from global
  into the restricted space and back. Each move leaves a secret with a new id
  and one row. The restricted session sees the clone appear live, reveals its
  value, and sees it vanish on the way back.
- `space-move-blocked-by-references` checks that the dialog refuses to move a
  secret a global deployment pins into the restricted space
  (`move_references_outside_space`, Move disabled). It then moves the secret
  the restricted deployment pins into global and back: the dialog lists the
  deployment, the secret's usage names it again afterwards, and the deployment
  gains one config version for each move and keeps running.
- `space-move-toward-references` does the same for a global plain value that
  only a restricted-space deployment references.
- `space-move-asset` checks that a mounted asset refuses the move and the
  delete, and moves a fresh asset in and back.
- `space-move-deployment-volume` runs `testexamples/nixdockercrasher`, which
  keeps its crash count on the default volume. Running, it is refused the
  move (`deployment_move_not_stopped`). Stopped, it moves into the restricted
  space: the clone has a new id and is stopped, the old deployment is in the
  deleted list, and the restricted session sees the clone appear. The started
  clone logs `crash count=3; staying alive` and never counts again, which
  shows it runs on the volume of the old deployment. It then moves back and
  the restricted session sees it leave.
- `space-move-restricted-scope` checks that the restricted user's Move dialog
  offers only its visible spaces and that a folder Move dialog has no space
  picker.

`network-policy-follows-space-move` in `cases/network-policy-interactions.js`
covers the rewrite of a network policy peer by a deployment move.

`cases/network-policy.js`, `cases/network-policy-cross-node.js`, and
`cases/network-policy-interactions.js` cover the logical network policy
boundary. They deploy `testexamples/netprobe`, which acts as a server (several
TCP ports plus UDP, with `/bulk` and `/sse`) and as a client that reports DNS,
connect and request as separate stages — a dropped packet is silent, so a
policy denial can only look like a connect timeout, and an assertion that
accepted any error would also pass when the name never resolved or the server
never started. Every denial is paired with a positive control on the same path.
Cross-node cases target literal addresses read out of the server's own output
(`netprobe address … inbound=…`), because `.internal` names resolve only on the
node holding the deployment and an `address()` env ref cannot cross a space
boundary. Coverage and the reasoning behind each case are documented in
`docs/engineering/network-policy-e2e-coverage.md`.

Kernel-level policy assertions — anti-spoofing, the machine-local IPv4 close,
drop-counter attribution, netaudit divergence, and re-derivation after an agent
restart — run as an orchestrator step after all flows, not as Playwright cases:
they read nftables counters, enter workload network namespaces, restart the
agent, and deliberately break kernel state. `network-policy-kernel-check-state`
hands them the workloads' deployment ids through `test-results/netpolicy.env`,
and their output lands in `test-results/network-policy-checks/`.

`cases/archive.js` covers the log and metrics archive
(`docs/engineering/chunk-archive.md`). A metrics file is sealed only after its
UTC day ends, so nothing seals within a run on its own. The orchestrator
therefore copies today's metrics WAL to the day two days back
(`archivecheck.go`), and the next agent start compacts that day into sealed
files. It does this in two places:

- Before the flows, for the primary's node metrics. `archive-enabled` turns
  the archive on under Settings with its own bucket path, after the backup
  bucket is configured and before the agent upgrade. The upgrade restarts the
  primary, which seals the copied day and sends the file two minutes after it
  starts. `archive-status-verified`, the last case, waits for the Replication
  tab to count that file as held in the bucket.
- After the flows, as the `archive checks` step, for the run and node metrics
  of the primary and worker-1. It copies the WALs, restarts both agents, and
  waits until every sealed metrics file on each node is an object under the
  archive path with the same SHA-256, read back from MinIO with a signed
  `curl`. `archive-enabled` hands the step the bucket through
  `test-results/archive.env`, and its output lands in
  `test-results/archive-checks/`. The worker covers the cluster endpoints and
  an upload from a node that holds no bucket credentials.

## Volume owner and data roots

`non-root-container-user` (`cases/bootstrap-enroll-nixdocker.js`) edits the
crasher deployment on worker-1 twice through the code editor. With
`user = "nosuchuser"`, a name the image does not have, the instance must show
as crashed with the note that the agent could not start the container. With
`user = "1000:1000"` it must run again. The case then writes
`test-results/volume-owner.env`.

After the kernel checks, the `volume owner checks` step (`volumecheck.go`)
runs as root on the nodes and writes its output to
`test-results/volume-owner-checks/`:

- On every node the volume, asset and Nix store roots are `0700`,
  owned by root, and an unprivileged user cannot list them.
- On worker-1 the crasher process runs as `1000:1000`, `/data` inside the
  container and the volume directory on the node are owned by `1000:1000`, a
  host user with uid 1000 cannot reach the directory by path, and the same
  uid can create a file in it through an open handle, which is how a
  container reaches a mount.

Log chunks are not covered here: a log file is sealed 30 minutes after its
day ends and its day is a catalog column, so a copied file does not age it.
The unit tests in `lib/log/logmanager` and `lib/chunkarchive` cover them.

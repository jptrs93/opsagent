# OpenDeploy Playwright Flows

This directory contains the Playwright specs and helpers used by the E2E harness.
The harness runs them in Docker against the Lima primary/secondary VM cluster.
For mock remote mode, start the persistent repo mirror first:

```sh
(cd testing-vms && go run ./test-orchestrator repo-mirror-up)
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
browser context sets credentials and stays signed out. The used invite and
a sign-in before approval are refused. After the admin approves, the
invitee signs in with the chosen password. A recovery link is revoked from the Invites tab
before use; a second one is followed, which ends the invitee's session,
refuses the old password and locks the account until the admin approves. A
last invite makes a user whom the admin rejects.

The invite and recovery browsers share the runner's IP with the admin.
The harness spaces their `/v1/auth` requests one second apart to match
the primary's refill rate. Discovery at `/v1/auth/methods` is exempt.
Invalid-link checks require the specific refusal message so a rate limit
response fails the test.

`cases/access-enforcement.js` runs mid-flow, after the asset-backed baseline
content exists. It opens a second browser context with its own virtual
authenticator, creates a second cluster admin with the rotated root key
(created with a password and signed in directly), revokes
that cluster_admin grant, and verifies the live state stream empties that
session. The admin then creates the `e2e-restricted` space and
grants space_admin bound to it, and the restricted session verifies scoped
visibility (its space, the node/user directory, no default-space content), the
cluster settings withheld on a fresh stream (the settings check reloads first
and reads the snapshot of a new stream, which holds the
`cluster / system_config` path only for a viewer with `cluster:view`), the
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
three route groups are re-verified after the upgrade rollouts of the
agents and of the proxies.

The upgrade cases use the Nodes page (`upgradeNodeSoftware` and
`expectNodeSoftware` in `helpers/ui.js`). The agent and the proxy of a node
are its software and no deployment: a rollout writes `Node.software` for
one node at a time from the upgrade overlay, workers first and the primary
last, and a node is done when its inspector shows the release in
`reported.software`. The agent rollout leaves every proxy on the install
version, the proxies are then upgraded in one rollout over every node, and
a later case moves the proxy of worker-1 alone to `v1.0.1`. The logs case
reads `opendeploy-agent` and `opendeploy-proxy` of the primary from the Logs
page, as components of the node. Accepting a worker
(`acceptWaitingWorker`) waits until its inspector shows its proxy at the
install version.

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

`cases/container-resources.js` runs after the metrics cases, which leave the
loadgen image built on worker-1. A loadgen that holds 300 MiB is deployed
with a memory of 96 MiB, a CPU reservation and a CPU limit: it crashes, and
the inspector states that it passed its memory limit. Lowered to 32 MiB it
runs, and the case leaves `container-resources.env` for the orchestrator,
which reads the cgroup of that container on the worker after the flows
(`test-orchestrator/resourcescheck.go`): the limit, the protection, the CPU
weight and quota, the group of a container that states no CPU, the sums on
the two groups, and the OOM scores of a container, the proxy and the agent.
Two deployments then reserve 3 GiB each on the 6 GiB worker: the second
reads *Waiting for memory* and runs once the first is stopped. No case
covers a device: the VMs have no GPU and no CDI spec.

`cases/archive.js` covers the log and metrics archive
(`docs/engineering/chunk-archive.md`). A metrics file is sealed only after its
UTC day ends, so nothing seals within a run on its own. The orchestrator
therefore copies today's metrics WAL to the day two days back
(`archivecheck.go`), and the next agent start compacts that day into sealed
files. It does this in two places:

- Before the flows, for the primary's node metrics. `archive-enabled` turns
  the archive on under Settings with its own bucket path, after the backup
  bucket is configured and before the agent upgrade. The upgrade of its agent restarts the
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

`node-profile-applied` (`cases/bootstrap-enroll-nixdocker.js`) writes the
node profile `e2e-ssh` as code in the editor tab that *Add profile* opens
on the Nodes page, in the mode `"Exact"` and with no password. Its SSH section has
two groups:

- The first lists the account Lima signs in to worker-1 as
  (`OPD_NODE_PROFILE_USER`) and `e2e-nobody`, an account the machine does
  not have, with a key made for the run, `.tmp/node-profile-key`.
- The second lists the Lima account alone, with the key Lima signs in to
  every VM with (`~/.lima/_config/user.pub`). An `EXACT` profile on a VM
  must keep that key or the orchestrator loses the machine.

Its sudo section lists both accounts. The case checks that the code of a new
profile names what it needs before it can be saved, saves the profile, and
opens it again to see that the code reads back. It then sets the profile on
worker-1 from the inspector, waits until the node states it applied version
1 and that the machine has no account `e2e-nobody`, checks that a delete of
the profile is refused while worker-1 references it, and writes
`test-results/node-profile.env`.

After the volume owner checks, the `node profile checks` step
(`nodeprofilecheck.go`) checks worker-1:

- `sshd -T` shows `passwordauthentication no`,
  `authorizedkeysfile /etc/ssh/opendeploy_authorized_keys/%u` and
  `authorizedkeyscommand none`.
- `/etc/ssh/opendeploy_authorized_keys/` holds a file of two keys for the
  Lima account, one from each group, and of one key for `e2e-nobody`, and no
  other.
- An SSH connection of its own, with the test key alone, signs in.
- A key added to the `~/.ssh/authorized_keys` of the Lima user, and not in
  the profile, is refused. The step removes that key again.
- `/etc/sudoers.d/zz-opendeploy` is owned by root with mode `0440`, holds a
  rule for each of the two accounts, and `visudo -c` takes the configuration
  of the machine. The Lima account has passwordless sudo from Lima itself,
  so the step does not show that the rule is what grants it.

The `ADDED` mode is covered by the unit tests of the reconciler
(`app/secondary/reconciler/profile_test.go`) and not on a VM.

The `service-account-*` cases (`cases/service-accounts.js`) run after the
node profile case. They use the workload `testexamples/sessionclient`, which
asks the session socket of its instance for a session and then tries, every
3 seconds, to create a space through `POST /v1/write`. It logs one line for
each change of its result.

- `service-account-created` creates the account `e2e-runner` on Users &
  access › Service accounts, renames it to `e2e-session-runner`, and checks
  that the dialog refuses a second account of that name.
- `service-account-session-refused-without-grant` creates the deployment
  `sessionclient` on worker-1 with *Runs as* set to the account. It waits
  for `session result=granted origin=https://` and for `write result=refused
  class=access` in the output of the deployment: the node made the session,
  and the account holds no grant. It checks that the row of the account
  lists the deployment and that a delete of the account is refused.
- `service-account-writes-with-grant` grants the account the template
  `cluster_admin` from its row, checks that the Grants tab names the service
  account, waits for `write result=made`, and finds the space
  `e2e-made-by-account` on the Spaces page.
- `service-account-session-on-primary-node` creates a second deployment,
  `sessionclient-primary`, on the node of the primary. The core of that
  node runs in the process of the primary and serves the session socket of
  the instance, and the container creates the space `e2e-made-on-primary`.
- `service-account-session-renewed` waits for the second session of the
  container on worker-1, which the workload asks for every 75 seconds, and
  for a write that states it. The space exists by then, so the write is
  refused by the law of the name of a space.
- `service-account-run-as-required` runs among the access cases, while the
  session of the restricted user is open. The cluster admin creates a
  deployment that runs as the account in the space that user administers.
  The user sees no service account and is refused a stop of the deployment.
  Once it is granted `run_as` and `view` on the one account it sees the
  account, and stops and deletes the deployment.
- `service-account-session-after-agent-upgrade` runs after the upgrade of
  the agents. The containers on worker-1 and on the node of the primary
  were not restarted, and each obtains another session over the socket the
  upgraded core made again.
- `service-account-session-ends-with-its-instance` reads the token of the
  last session of the container on worker-1 from its output. From outside
  the container the token reads the state of the cluster and is refused a
  route that takes no session of an instance. Once the deployment is
  stopped the same token is no session.

No space of the suite has `node` in its name: the helper that fills the
create dialog finds the Node select by a label that holds the text Node,
and the label of the Space select holds the name of every space.

A container of the harness does not resolve `primary.opendeploy.test`,
which the VMs hold in `/etc/hosts`, and the certificate of the Web UI is a
bundle the harness supplies, so a session states no CA. The workload is
given the address to dial (`SESSION_API_ADDR`, from `OPD_PRIMARY_ADDRESS`)
and the CA (`SESSION_API_CA_B64`) in its environment. It still sends its
requests to the origin the session states and checks the certificate for
that hostname. Not covered on a VM: the end of a session by its age, 12
hours after it was made
([service-accounts.md](../../docs/future-work/service-accounts.md)).

Log chunks are not covered here: a log file is sealed 30 minutes after its
day ends and its day is a catalog column, so a copied file does not age it.
The unit tests in `lib/log/logmanager` and `lib/chunkarchive` cover them.

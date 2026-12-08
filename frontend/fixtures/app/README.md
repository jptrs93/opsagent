# App fixture

The whole web UI running in the browser with no backend. It mounts the real
`dashboard()` and every page, plus the login page, the root key page, the
landing pages of an invite and of a recovery link and the page of a locked user,
over an in-memory cluster with realistic data. Use it to look at any page under
any theme, and to take screenshots.

## Run it

```bash
cd frontend
pnpm install
pnpm run dev:app
```

This opens `/fixtures/app/`. The URL takes two parameters:

- `view`: `app` (default, signed in as `joss`), `login`, `rootKey`, `invite`, `recover` or `locked`.
- `chrome=0`: hides the small view switcher in the top-right corner.

The theme comes from the cog in the sidebar footer. It is stored in
localStorage under `opsagent_theme` (`slate`, `graphite` or `classic`) and set
as `data-theme` on `<html>`.

`window.__fixture` holds the in-memory store and the list of API methods
called that the fixture does not mock.

## Take screenshots

```bash
cd frontend
node fixtures/app/shots.mjs --theme classic
node fixtures/app/shots.mjs --theme all --shots status,secrets,cluster-inspector
```

Options:

- `--theme`: `slate`, `graphite`, `classic`, a comma list, or `all`. Default `all`.
- `--shots`: comma list of shot names. Default every shot.
- `--out`: output folder. Default `<os tmpdir>/shots`. Files go to `<out>/<theme>/<shot>.png`.
- `--port`: dev server port. Default 5199.
- `--width`, `--height`, `--scale`: viewport size and device scale. Default 1440x900 at 1.

The script uses Playwright from `testing-vms/e2e/node_modules`, so run
`pnpm install` there once. It starts Vite on the port only if nothing listens
there yet, and stops only the server it started. A failing shot is reported
and the others still run. The script prints a summary with any browser console
errors, and exits non-zero if a shot failed.

Shots:

- `status`, `status-inspector`, `status-history`, `status-editor`, `status-create`,
  `dialog-deleted-deployments` and `dialog-run-report` are the Deployments page.
  `dialog-deleted-deployments-space` is the deleted list filtered to one space on its second page.
  `status-deleted` and `status-deleted-history` open the deleted `checkout-v1` from that list,
  `dialog-deleted-run-report` opens the run report of its last instance,
  and `logs-deleted` and `metrics-deleted` follow its links to the Logs and Metrics pages.
  `status-crash-reason` and `dialog-run-report-reason` open the staging `api`,
  whose rollover candidate the agent gave up on.
  `status-pending` opens the dev `trainer`, whose instance waits for a GPU on `worker-b`,
  `status-devices` opens the prod `worker`, which holds one, and `status-editor-resources`
  opens the Resources pane of its editor.
- `dialog-move-deployment` and `dialog-move-deployment-refused` are the move dialog of a deployment:
  the stopped staging `reports` to global, with a referencing deployment, a network policy and grants that are not carried,
  and the running prod `postgres` to staging, which is refused.
  `dialog-move-value` and `dialog-move-value-refused` are the same dialog opened from Vault:
  the plain value `log_level` to global, and the secret `postgres_password` to global,
  refused because `worker` pins an older version.
- `secrets`, `secrets-inspector` and `dialog-secret-value` are Vault.
- `assets` and `assets-inspector` are Assets.
- `logs`, `metrics`, `metrics-info-tip`, `metrics-deployment`, `metrics-chart-expanded`, `metrics-three-columns`,
  `metrics-nodes` and `metrics-node` are Logs and Metrics.
- `users`, `users-grants`, `users-templates`, `users-invites`, `users-you`, `sessions` and `sessions-user` are
  Users & access and Sessions. `users-link-choice` is the choice the Invite or recover user button opens,
  `users-invite-dialog` the invite dialog, `users-recover-pick` and `users-recover-link` the recovery dialog
  before and after a user is picked, and `users-approve-dialog` the approval of nina.
- `spaces`, `spaces-domain`, `dialog-add-space` and `policies` are Spaces and network policies.
- `cluster`, `cluster-disk-loading`, `cluster-inspector`, `cluster-access`, `dialog-node-access-policy`,
  and `cluster-enrollments` are Nodes. `state-replication` is the Replication tab of State.
- `settings` is Settings.
- `shell-stream-card` (bottom-left crop) and `shell-theme-menu` are the sidebar footer.
- `space-filter`, `space-filter-presets` and `space-filter-search` are the space filter open: plain, with
  three presets saved through the menu and the name field showing, and on Vault with a query typed.
- `deployment-select` and `deployment-select-search` are the Logs page's deployment select open: with a
  deployment selected, and with a query typed.
- `login`, `root-key`, `root-key-choose`, `invite-landing`, `recover-landing` and `locked` are the pages outside the dashboard.

## Add a shot

Add an entry to `SHOTS` in `shots.mjs`. `steps` gets the page after the app
has loaded and must wait for something that shows the page is filled in, such
as a row's `data-testid`. `view` picks a signed-out view, and `clip` returns a
crop rectangle from the viewport width and height.

## What is mocked

`server.js` replaces the generated API client's methods. The stream and the
answers of the write methods are frames of the state trees, built with
`src/state/frames.js`, so the app folds them as it folds the primary's. The
event stream
sends an opening snapshot, a heartbeat every 3 seconds, and a small real change
every 20 seconds: billing-cron crashes and restarts, worker-a's node status
changes, and the backup status moves on. Writes such as creating or updating a
deployment, editing secrets, assets, policies, spaces, nodes, users and
settings are applied to the store and sent back through the stream. A new or
updated deployment goes through building, starting and running.

The data is built in `data.js`: spaces `_system`, global, prod, staging and
dev; five nodes (worker-c draining, edge-1 disconnected), a pending enrolment
and an evicted node; about 15 deployments in different states plus the system
deployments (the stopped staging `reports` is referenced by the staging `api`,
by network policy 5 and by the grant `reports_readers`); secrets, plain values and assets in folders with versions; seven users
(nina waiting for approval after an invite, sam after a recovery link), two invites, two recovery links, grant templates
and grants; agent and user sessions;
network, domain and node access policies; and backup, secrets and ingress status. Logs,
metrics, run reports, prepare output and version lists are generated.

A move to another space is mocked as the server does it. `postV1MovesPreview`
derives the referencing deployments and network policies, the grants that name
the object (with a count of hidden ones from `hiddenGrants` in `data.js`) and
the refusals: a deployment that is not stopped, a node that may not run the
destination space, a name that is taken, a referrer outside the destination, a
referrer that pins an older version, a value a cluster setting names. The write
of a move group answers the first refusal as an error, and a `409` when the
referrer lists of the request differ from the derived ones. Otherwise they
create the clone under a new id that no object has had, rewrite the
references, delete the old object (a deployment is added to the deleted list)
and return a receipt that holds the create alone. A move of a value or an
asset inside its space is still the directory move and keeps the id.

Asset content and uploads go through a patched `fetch` and `XMLHttpRequest`.

## What is not mocked

Any API method without a mock rejects with `not mocked in fixture: <method>`
and logs that to the console. Passkey sign-in and registration need a real
WebAuthn ceremony and fail. Sign-out goes to the login view. The stream card's
byte count stays at 0, because it measures the real network response.

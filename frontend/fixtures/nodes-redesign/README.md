# Nodes fixture

> The tabbed page with the inspector is what `src/pages/cluster.js` now
> ships. This fixture mounts that page over an in-memory node API so it can
> be exercised without a cluster. The design is described in
> `docs/engineering/frontend.md` (Nodes).

Nothing of the page is forked. It reads the real stores (`machinesS`,
`nodeAccessPoliciesS`, `enrollmentsS`, `nodeInvitesS`, `spacesS`,
`systemConfigS`, `deploymentsS`) and calls the real `capi` methods.

Run from `frontend/`:

```sh
pnpm run dev:nodes-redesign
```

The page renders inside a static replica of the dashboard shell (`shell.js`)
with Nodes active. The floating panel (bottom left) switches the dataset; it
persists in the URL hash, so `#data=busy` opens that state directly.

## Layout

A tab strip in the Users & access style with four pinned tabs:

- **Nodes** — one dense row per enrolled node: name (with a `primary` tag),
  status dot and word (`draining` replaces the word, the dot keeps the
  connection state), cluster address, host addresses, the spaces it may run,
  agent version, runtime
  versions, connected since. Lists collapse to a count (`3
  addresses`, `2 spaces`, `all`) and every cell truncates with an ellipsis;
  the full value rides on the cell's title. Clicking a row opens the
  inspector on the right (resizable, close with × or by clicking the row
  again): editable name, identifier, timestamps, every address with a copy
  button, the full transport key, agent and runtime versions, the spaces
  the node may run (read-only, with a link to the Space policies tab), and
  Drain / Evict for secondaries. Evicted nodes are hidden behind the
  `Evicted (n)` toggle in the toolbar and render muted at the bottom.
- **Space policies** — the node access policies: one row per policy with
  its effect, name, nodes, spaces and an enable switch. The two built-ins
  carry a `built-in` tag and have no Edit or Delete; the switch of
  `system_everywhere` is locked on. The toolbar checks one node against one
  space and names the deny that refuses it. Add and Edit open a dialog with
  the name, the effect, the nodes and spaces as "these" or "all except"
  chips, the enabled box and the sentence the policy reads as.
- **Enrollments** — the pending requests table (request id and machine id,
  remote IP, agent version, the invite the machine followed, requested, the
  accept-as name with Accept and Reject; Enter in the name field accepts)
  and, under its own band, the node invites (label, who made it, nodes
  requested against the limit, created, expires, status, Revoke). New node
  invite opens a dialog with a label, a limit and an expiry, and then shows
  the install command and the link once, each with a Copy button.

`mock.js` writes the datasets into the stores and replaces `postV1NodesRename`,
the three `postV1NodeAccessPolicies*` methods, `postV1NodesDrain` and
`postV1NodesExposure` with in-memory versions (with the backend's refusals:
duplicate names, the primary, a policy write that would leave a placed
deployment on a node that may no longer run it, an edit of a built-in), so
rename, policies and drain work end to end and the tables update live. The
evict dialog opens and lists what the node held, and the deployments that
keep its confirm disabled. The eviction, the answer to a request for enrolment
and the create and the revoke of a node invite go through the one write, which
this mock does not serve: the fixture under `fixtures/app` does. Each node's Spaces value is derived from the policies, as the server
derives it; disabling `all_spaces_everywhere` in `typical` is the quick way
to see a refusal.

## Scenarios

- `typical` — primary plus four secondaries (one draining, one disconnected,
  two narrowed by a deny policy, one more deny switched off), one evicted
  node, one pending enrollment, one open invite with a limit and one revoked.
- `busy` — twelve live nodes with several host addresses each, two evicted,
  three pending enrollments, invites in every state (open, used up, expired,
  revoked).
- `empty` — a fresh install: the primary alone, nothing pending.
- `trouble` — two disconnected secondaries, one draining on an old agent
  with no runtime and no host addresses, a stale enrollment, one invite
  with no label.

## Open questions

- With the inspector open the runtime column truncates to
  `containerd 2.0.4 · runc …`; shortening the label to the versions alone
  (`2.0.4 / 1.2.6`) would fit everywhere.
- The inspector rebuilds on every store update, so a rename error message
  does not survive one.

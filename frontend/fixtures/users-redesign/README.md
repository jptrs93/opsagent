# Users & access fixture

> The tabbed page with the rule explainer is what `src/pages/users.js` now
> ships, with the model in `src/lib/authzExplain.js` and the popover in
> `src/components/ruleExplainer.js`. This fixture mounts that page over an
> in-memory access API so it can be exercised without a cluster. The design
> is described in `docs/engineering/frontend.md` (Users & access).

Run from `frontend/`:

```sh
pnpm run dev:users-redesign
```

The page renders inside a static replica of the dashboard shell (`shell.js`)
so it is judged in situ. The floating panel (bottom left, inside the sidebar
column) switches the dataset and the signed-in user; both persist in the URL
hash, so `#data=busy&you=3` opens a specific state.

Nothing of the page is forked. It reads the real state stores (`usersMapS`,
`spacesS`, `authzTemplatesS`, `authzGrantsS`), renders
rules with the real `ruleDisplay`, and opens the real editor dialogs from
`src/components/accessEditors.js`. `mock.js` writes the datasets into those
stores and replaces the six `/v1/access/*` methods on the generated `capi`
object with in-memory ones (with the backend's refusal cases: built-in grant
templates, grant templates still granted, built-in grants, the last access-managing grant, a deny targeting access
control), so creating, editing, granting, revoking and deleting all work end
to end and the tables update live.

## Scenarios

- **Set** — `typical` (six users, the two built-in grant templates plus four custom
  ones including a cluster-level `node_operator`, a direct rule for
  `deploy-bot`, the built-in `default_user_visibility` grant, two deny grants
  that select all users, one agent-only, and a `dev_team` grant to two users),
  `busy` (sixteen users with several grants each, nine grant templates
  including a two-argument `release_manager`, seven spaces besides `_system`,
  five grants that select all users, one disabled: wrapping and the pill
  phrasing ladder under load), `empty` (a fresh install: one user, the built-in grant templates, its
  `cluster_admin` grant and the built-in `default_user_visibility` grant; the
  empty states).
- **You** — which user is signed in: the "you" badge and the padlock on your
  own `cluster_admin` grant.

## Open questions

- The Rules column clips the long built-in rules below about 1150px of
  viewport, as the previous page did; the Granted to column costs it roughly
  a tenth of the width. Dropping that column, or moving the holders into the
  grant template's explainer, would give it back.
- The card covers the rows beneath the rule. An inline expansion under the
  row (push, not overlay) is the alternative if that proves annoying while
  scanning a long grant template.
- Selecting a rule tab in the definition pane does not filter the access
  table; if that turns out to be wanted, the table can highlight the cells
  the selected rule contributes.

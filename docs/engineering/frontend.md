# Frontend (VanJS)

## Overview

The UI is a single-page app using VanJS (`vanjs-core`) and Vite. Rendering is done by composing DOM nodes with VanJS tag helpers. State is managed through VanJS reactive state. Styling uses Tailwind CSS with three dark themes the user picks between (see Styling).

Key files:
- `frontend/src/app.js` — bootstraps the app and dispatches routes.
- `frontend/src/lib/router.js` — `currentPath` / `navigate` helpers over `popstate` + `history.pushState`.
- `frontend/src/state/login.js` — authentication state management.
- `frontend/src/state/deployments.js` — live transport, reconnect and inactivity handling, and the connection statistics behind the sidebar's stream indicator.
- `frontend/src/state/theme.js` — the selected theme (`themeS`, `setTheme`), stored in `localStorage` and applied as `data-theme` on `<html>`.
- `frontend/src/state/tree.js` — the follower of the state trees: it applies the frames of `EventStreamMsg` to a trie of paths and keeps the per-entity maps the pages read. A frame carries the view state of the trees ([api.md](api.md#state-trees)) in the `block` of a message: a `BlockFrame` with the block, its time and a frame of changes for each tree, `core` and `reported`. The first block frame of a connection holds the whole part of the viewer, and the stream loop in `state/deployments.js` states it to `applyMessage` as the opening, which replaces the tree. No field of a frame says so. The follower reads the `write_seq` of no frame. A status arrives as a version of the statuses of its instance or its node, at `[..., <instance or node>, versions, <version>]`: the follower keeps the latest in `instanceStatuses` and `nodeStatuses`, and the removal of the version before, which a frame carries beside the new one, changes neither. The follower keeps the count of each descriptor of a list in `tree.descriptors`, by `descriptorKey(tree, path)`, and no page reads one: the history sidebar and the Recently deleted view request what a frame does not carry (`/v1/deployments/history`, `/v1/deployments/recently-deleted`). `state/frames.js` builds frames for the tests and the fixtures, with `status()` for the three leaves of a status. It also holds every entity whole with the version and the block of its last write (`entityOf`), which a write of the entity is built from. For a cluster admin it keeps three more things, which the State page reads: `tree.counts`, the count leaf of each entity type as `{tree, entities, versions}` with a map of prune class to count in each; `tree.head`, the block, the time and the `write_seq` of each stream of the last block frame; and `tree.wrote`, the last block that changed something of each entity type. A frame after the first names the block for every type it changes, and the first frame gives the block in the metadata of each leaf.
- `frontend/src/state/write.js` — the one write as the pages use it ([api.md](api.md)). `create`, `update` and `remove` build a mutation: the whole entity it leaves, and the version after the one the tree holds. `write` sends the mutations of one change as one `POST /v1/write` of the group of entity writes and returns the receipt. `writeGroup` sends a write of another operation group.
  - `update` receives a function that changes a copy of the held entity. An update that changes nothing is no mutation, and a write with no mutation sends nothing.
  - A page states an entity in normal form: a name trimmed, the lists of a policy sorted and without duplicates (`draftPolicy` in `lib/domainPolicies.js` and `lib/nodeAccessPolicies.js`). The primary refuses a body that is not.
  - The option `blockSeq` is a block the page had read the entity at when the user began the change. `update` and `remove` refuse an entity written after it, in the browser, with the message of a conflict.
  - The entities of a receipt are kept until the stream brings them to the tree, so a second write of an entity states the right version.
  - A plain value set states the value and each deployment that moves to its new version in one write (`repinEnv` in `lib/deployment.js`).
  - A move of a deployment, a plain value or an asset to another space is a write of its move group. `moveMutations` in `lib/spaceMove.js` builds it from the preview and the entities the tree holds: `clone` states the new entity with the id of its source, each referrer the preview lists is an `update` whose references name the clone by `PLACEHOLDER`, and `remove` states the delete. The move of a secret keeps `/v1/secrets/move`.
- `frontend/src/state/deploymentWrites.js` — the writes of a deployment. A create, a change of the spec, a restart, a version that starts the deployment, the running state and a delete are mutations of the one write that state the deployment whole. A create and a change of the spec state it in normal form, which `lib/deploymentNormal.js` computes by the rules of the primary ([api.md](api.md#entity-writes)). The primary refuses a deployment that is not in that form and rewrites nothing.
- `frontend/src/state/frames.js` — builds frames as the primary states them. The tests and the fixtures use it; the app never builds a frame.
- `frontend/src/state/derive.js` — VanJS view states derived after each whole message. Value pickers derive pins from the versions a value holds.
- `frontend/src/state/deploymentMerge.js` — deployment row derive, selecting live placements or the latest finalized incarnation per ordinal.
- `frontend/src/pages/` — page-level components.
- `frontend/src/components/` — reusable UI pieces.
- `frontend/src/capi/` — generated API client (`capi.js`, `model.js`) plus the stream decoder helper.

## Routing

Routing is handled by a small in-house module (`frontend/src/lib/router.js`)
exposing `currentPath` (a `van.state`) and `navigate(path)`. The route
table lives in `app.js`:
- `/invite/<token>` and `/recover/<token>` — where an invite or a recovery link lands (`pages/linkLanding.js`).
- `/root-key` — create or recover a cluster admin with the root key (`pages/rootKey.js`).
- `/` — dashboard (renders the login page when unauthenticated, and the awaiting-approval page, `pages/locked.js`, for a locked user).
- `renderRoute` matches the link and root key paths before it reads `loginS.val`, so those pages are not built again when they sign a user in.
- anything else — falls back to the login page.

On app load, `initLoginState()` restores the session token from `localStorage` and
validates it via `GET /v1/auth/current/session`; an invalid session is
cleared, so the user lands on the login page on the next render.

## Layout

The dashboard uses a split-pane layout:
- `components/sidebar.js` — left sidebar: the header, the grouped nav, and a footer row with the theme picker, the stream indicator and a sign-out icon button. The nav renders from the model in `components/nav.js`: four groups ordered by how often an operator visits them — Workloads (Deployments, Vault, Assets, Jobs, Policies, Charts), Observability (Logs, Metrics, Alerts), IAM (Users & access, Sessions, Approvals), Cluster (Spaces, Nodes, Settings, State). An item marked `admin` (State) is shown to a cluster admin alone. Items marked `future` in the model do not exist yet: the sidebar tags them "soon" and `pages/planned.js` renders each as a single centred "planned future feature" message. A `badge` key on an item names a pending count the dashboard can pass in (`sidebar(activePage, {badges})`); nothing supplies one yet.
- Groups show their title only when collapsed. An open group has a slim chevron-only handle and a hairline separates it from the next group; collapsing it replaces the handle with the title row, which is what you click to reopen. Collapsed groups are remembered in `localStorage` (`opsagent_sidebar_collapsed_groups`), navigating to a page inside a collapsed group opens it, and a collapsed group shows the sum of its items' pending badges so an inbox is never hidden. Test ids: `nav-<page key>` on items (the active one carries `aria-current="page"`), `nav-group-<group key>` on headers (with `aria-expanded`), `nav-sign-out` on the footer button.
- `components/themePicker.js` — the cog at the far left of the sidebar footer. It opens a menu of the three themes, each with a two-tone swatch (frame and surface) and a check on the current one. `themeCorner()` is the same control fixed to the bottom-left of the viewport, for the pages that have no sidebar (login, root key, link landing, awaiting approval). Test ids: `theme-button`, `theme-menu`, `theme-option-<theme>`.
- `components/streamStatus.js` — the stream indicator: a dot and one word (Connected, Connecting, Reconnecting, Offline). Hovering or focusing it shows a card with when the connection opened, the last heartbeat, the last update, the number of updates, the bytes received and the last block seen; while the stream is down the card also shows the reconnect attempt and the last error. The numbers live in a plain object (`deploymentsStreamStats`, kept by `lib/streamStats.js`) that the stream loop writes on every frame; nothing reactive depends on it. The card is built only while it is shown and reads the object off a one-second clock, so a frame never re-runs a binding. A frame with `heartbeat` set is a heartbeat only; every other frame also counts as an update. Bytes come from `lib/netBytes.js`, which wraps `fetch` for the event-stream path and counts the response body as it is read, because the generated client hands the body straight to its frame reader. The menu and the card are `position: fixed` and placed from the trigger's rectangle, since the sidebar clips its overflow. Test ids: `stream-status` (with `data-status`), `stream-status-card`, `stream-status-updates`.
- `components/tabs.js` — the one tab strip every tabbed page uses (Deployments, Metrics, Users & access, Sessions, Spaces, Policies, Nodes): `tabStrip({label}, ...tabs)`, `tabButton({id, activeTab, title, testid, count, icon, lead, trailing, mono, deep, dirty, onClose})` and `tabPanel(activeTab, id, content)`. A tab with `onClose` is closable by its × button, a middle click, or Delete/Backspace. The shape of a tab is the theme's (see Styling).
- `components/multiSelect.js` — the general multi-select: a trigger button over a popover with a search box, the options as checkable rows, and optional presets. It knows nothing about spaces.
  - `multiSelect({items, value, onChange, noun, ariaLabel, defaultValue, onReset, presets, buttonClass, labelClass, testid})`. `items()` returns `{id, label, lead, tail, keywords}` entries (`lead` is a function that returns a fresh node, since the trigger and the row each need one; `tail` is a string or such a function). `value()` returns the set of selected ids and `onChange(set)` receives the next one; the widget keeps no selection of its own.
  - The trigger shows the leads of the selected items (at most six), then the name of the preset the selection equals, or "N nouns" when it equals none.
  - Search matches every typed word against the label and `keywords`, and filters the presets by name. Enter in the search box toggles the first match. "Select all" and "Clear" act on the rows shown, so with a query they read "Select matching" and "Clear matching". "Reset to default" appears when `defaultValue` is given and the selection differs from it.
  - Each row has an "only" button on hover that selects that item alone.
  - Presets appear when a preset store is passed. "Save selection as preset…" turns into a name field; saving under an existing name replaces that preset (the button then reads "Replace"). A preset row applies it, shows a tick while the selection equals it, and has a delete button on hover (Delete or Backspace on a focused row). A preset names ids: applying one selects the ids that still exist among `items()` and nothing else.
  - Keyboard: the search box takes focus on open, Up and Down move through the search box, the rows and the footer buttons, Enter or Space toggles a row, Escape cancels the name field and then closes the popover and returns focus to the trigger. A click outside closes it without swallowing the click.
  - A row's tick and `aria-checked` are their own bindings, so toggling does not rebuild the list and focus stays on the row. Rows are `div`s with `role="menuitemcheckbox"` (presets `menuitemradio`), because Firefox does not deliver clicks to a button nested inside a button.
  - The popover is `position: fixed`, placed from the trigger's rectangle and kept inside the window; it opens upwards when there is too little room below. This, the trigger, the search box and the arrow-key movement come from `components/selectMenu.js`.
  - Test ids, from the `testid` option: `<id>` (trigger), `<id>-menu`, `<id>-search`, `<id>-row-<item id>`, `<id>-only-<item id>`, `<id>-all`, `<id>-clear`, `<id>-reset`, `<id>-preset` (with `data-preset` holding the name), `<id>-preset-delete`, `<id>-preset-add`, `<id>-preset-name`, `<id>-preset-save`.
- `lib/selectionPresets.js` and `state/selectionPresets.js` — presets for a multi-select. A preset is `{id, name, ids}`; names are unique whatever their case and at most 40 characters. `lib/selectionPresets.js` is the pure part (parse, save, remove, match, search) plus `createPresetStore({key, storage})`, which writes `{version: 1, presets}` under one storage key and keeps working from memory when the storage refuses. `state/selectionPresets.js` wraps a store as what the widget takes: `{list, save(name, ids), remove(id)}`, where `list` is a `van.state` of the presets. `localPresets(key)` backs it with `localStorage` and follows the `storage` event, so a preset saved in one tab shows in the others. Nothing is sent to the server; a server-backed store only has to offer the same three members.
- `components/selectMenu.js` — what `multiSelect` and `singleSelect` share: `anchoredMenu({width, onOpen, onClose})` places and closes the popover, `menuTrigger` and `menuSearch` build the button and the search box, and `roveFocus` moves focus over the elements marked `data-nav`. The shared look is the `.select-menu*` classes in `style.css`.
- `components/singleSelect.js` — the general single select, the replacement for a native `<select>` where a search box helps: `singleSelect({items, value, onChange, noun, placeholder, ariaLabel, buttonClass, labelClass, testid})`.
  - Items are `{id, label, detail, lead, tail, keywords}`. `detail` is muted text after the label. `value()` returns the selected id and `onChange(id)` receives a different one; choosing the current item only closes the menu.
  - The trigger shows the selected item as its row does, or the placeholder ("Select noun"). It carries the selected id in `data-value`, empty when nothing is selected, and its accessible name is the label and the selected item ("Deployment: api").
  - A click on a row, Enter or Space on it, or Enter in the search box (the first match) selects, closes the menu and returns focus to the trigger. Up, Down and Escape work as in `multiSelect`. Opening scrolls the selected row into view.
  - Rows are `role="menuitemradio"` with `aria-checked`. Test ids: `<id>` (trigger), `<id>-menu`, `<id>-search`, `<id>-row-<item id>`.
- `components/deploymentSelect.js` — `singleSelect` over deployments: `deploymentSelect({deployments, value, onChange, buttonClass, testid})`. A row is the deployment's name with its space on the right as a coloured dot and name (`spaceTag` from `components/spacesFilter.js`). `lib/deploymentChoices.js` builds the rows: ordered by name, then by space with `_system` last. It marks deployments that share a name within a space, which is the per-node `opendeploy` and `opendeploy-net` pair, and only those rows show their node, as the `detail`. The search also matches the space name and the node names of every row.
- `components/spacesFilter.js` — the space filter on Deployments, Vault, Assets, Logs and Metrics: `multiSelect` over the spaces with a coloured dot per space. Each page keeps the set of hidden space ids, so a space created later shows without anyone touching the filter; the wrapper turns that into the shown set and back. Pass `hiddenS` (a state the wrapper writes) or `hidden` (a getter) with `onChange(nextHidden)`; `spaces` narrows the list (Secrets and Assets leave out `_system`), `defaultHidden` is a set or a getter, `tail(space)` adds a note to a row (Secrets and Assets mark empty spaces). Space presets are one list shared by all five pages (`spacePresets`, storage key `opsagent_space_presets`); each page still keeps its own current selection. A preset holds the spaces shown, so applying one hides every space it does not name, including spaces created after it was saved.
- `components/infoTip.js` — a small info icon that explains something in a card: `infoTip({id, label, text, note, testid})`. `text` is a string or a list of paragraphs, `label` is the card's title and `note` is a muted last line in the monospace face.
  - Hovering the icon for 180 ms shows the card and leaving hides it. Keyboard focus shows it and moving on hides it. A click, Enter or Space pins it: a pinned card stays when the pointer leaves, its text can be selected, and it closes on a second click, a click elsewhere, Escape, a scroll or a window resize. Only one card is open at a time.
  - The card is one element for the whole page, added to `document.body` the first time a tip opens, `position: fixed`, placed under the icon (above it when there is too little room below) and kept inside the window. It is not a child of the icon, so it takes no styles from a table header and a click in it reaches nothing behind it.
  - The open card is tied to the tip's `id`, not to the icon element. An icon inside a reactive region is rebuilt with that region, and the card stays open as long as the new icon has the same `id`. Pass a stable `id` in that case; without one the tip gets a generated id.
  - The icon stops its click from reaching its parent, so it can sit in a header cell that sorts on click. It is 11px wide with a hit area 4px larger on each side.
- `components/columnGrip.js` — draggable column edges for a table, in two parts.
  - `columnGrip({label, min, max, width, onPreview, onCommit, onReset})` is one edge: a `.colgrip` separator in a header cell. A drag calls `onPreview(px)` on every move and `onCommit(px)` on release; a click that does not move commits nothing. Left and Right resize the focused edge by 16px, 48px with Shift. With `onReset`, a double-click or Enter calls it. `width()` gives the starting width; without it the grip measures its header cell. It uses pointer events with pointer capture, so it has no document listeners.
  - `fitColumns({storageKey, prefix, columns})` is the column model for a table whose columns take the width of their content. The table uses automatic layout (`table-auto`, `w-full`). Every cell carries `.fit-col` and `--w:var(--<prefix>-<key>)`; with that property unset the cell is as wide as its content, up to 14rem, and with it set the cell is exactly that wide and longer content ends in an ellipsis. The one column marked `flex` carries `.fit-col-flex` and takes the remaining width, never less than 6rem; when the columns need more than the panel has, the table scrolls sideways. It returns `tableStyle` (bind it to the table's `style`), `cellClass(key)`, `cellStyle(key)` and `grip(key)`.
  - A dragged width is a custom property on the table element, so a drag writes one style and rebuilds no row. Released widths are kept as `{key: px}` in `localStorage` under `storageKey`, only for the columns someone dragged; a double-click on an edge removes the entry and the column fits its content again. `lib/columnWidths.js` holds the pure parts (clamping, reading the saved value, the style string) and is unit tested.
  - The deployment history table is the one user. The Deployments table, the Vault explorer and the Assets explorer have their own older copies of the drag code over fixed pixel widths.
- `pages/policies.js` — the Policies page: one page for every cross-space exception, a tab per resource kind. Network is `pages/networkPolicies.js` unchanged (page key `policies`, tab test ids `policies-tab-<kind>`); Secrets is planned.
- `pages/spaces.js` — the Spaces page: Spaces (the space list) and Domain policies (`pages/domainPolicies.js`). Tab test ids `spaces-tab-spaces` and `spaces-tab-domain-policies`.
- The main pane is split horizontally with a draggable divider (width persisted to `localStorage`). The right-hand pane shows the deployment history sidebar when a card action opens one.
- The active page is tracked via a `van.state` value. Clicking a sidebar item swaps the main content.

## Pages

### Auth card (`components/authCard.js`)
- The shell shared by the login, root key, link landing and awaiting-approval pages: one centred card with a header line (mark, "OpenDeploy", the page title), a body, and a footer band. It mounts `themeCorner()` from `components/themePicker.js`, so the theme cog sits in the bottom-left corner of every page shown before sign-in.
- Colours, borders, radius and type live on `auth-*` classes in `styles/auth.css`, one block per theme; the JavaScript keeps only layout utilities. Classic is the card on a dot-grid backdrop with a brand glow. Slate is a flat card on the frame with a filled primary button and a quiet secondary one. Graphite is a square card with a 2px accent line across its top, uppercase micro labels, an outlined secondary button, and notices marked by a coloured left bar.
- It also exports the primary and secondary button classes (`authButtonClass`, `authSecondaryButtonClass`), the grouped field box with in-field captions and the password reveal toggle, the toned notices (error, warning, success), the "or" divider, and the transport footer row (plain HTTP, HTTPS, or HTTPS under the local CA, with the "Trust the CA" button that opens `components/caTrustHelp.js`).

### Login (`pages/login.js`)
- The auth card titled "Sign in": the sign-in controls in the body, the transport row and the root key link in the footer band.
- Controls follow `authMethodsS`: the username/password form (a grouped field box with in-field captions) comes first, then an "or" divider and the passkey button as the secondary action; with `requirePasskey` the passkey button stands alone and is the primary one. Discovery failure shows an amber notice with Retry and still offers the password form. One `busy` flag covers both methods so a slow failing password request can never land after a passkey login.
- The footer band shows the transport (plain HTTP, HTTPS, or HTTPS under the local CA) and the root key link. Under the local CA the transport row carries a "Trust the CA" button that opens `components/caTrustHelp.js`: a three-step overlay (get the certificate with download, copy and SHA-256 fingerprint; trust it per platform with the PEM inlined as a heredoc; restart).
- "No cluster admin can sign in? Use the root key" navigates to `/root-key`.

### Root key (`pages/rootKey.js`)
- The auth card titled "Root key" with the steps key, choice, form and passkey. The key is checked by listing the cluster admins (`POST /v1/root/admins/list`), kept in a variable of the page for the visit, and sent again with the create or the recover. It is never stored. A signed-in visitor is sent to `/` (the page reads `loginS.rawVal`, so it takes no dependency on the login).
- *Create a cluster admin* takes a username and a password; *Recover a cluster admin* lists the admins and takes a new password. Both answer with a session, which `setLoginFromResponse` stores, and go on to the passkey step.

### Link landing (`pages/linkLanding.js`)
- `linkLandingPage(kind, token)` asks `POST /v1/auth/link/info` whether the link can still be followed. An invite then asks for a username and a password and posts `/v1/auth/invite/accept`; a recovery names its user and asks for a new password and posts `/v1/auth/recovery/redeem`. A link that can no longer be followed shows the server's one answer for every such link (`401 link_invalid`, "This link is not valid any more"), tells the visitor to ask a cluster admin for a new link, and keeps the link to the login page in the footer.
- Both answer with the session of a locked user. After the passkey step the page navigates to `/`, which shows the awaiting-approval page.

### Credential steps (`components/credentialSteps.js`)
- Shared by the root key, link landing and awaiting-approval pages: `newPasswordInput`, `passwordRequired()` (false when the cluster requires a passkey), `offersPasskey()` and `passkeyStep`, which registers a passkey in the session the page just received or is skipped, and is not skippable when a passkey is required.

### Awaiting approval (`pages/locked.js`)
- What `/` shows a user whose login carries a status other than active (`isLocked` in `state/login.js`): the name, whether the account awaits its first approval or the approval of a recovery, a passkey button, and Sign out. A locked user has no event stream (`hasStateStreamAccess`), so the page polls `GET /v1/account` every 4 seconds, and when the status changes it reads `GET /v1/auth/current/session` and stores the login, which renders the dashboard. The poll uses the account route because the `/v1/auth` family is rate limited per address. A rejected user's poll answers 401, and the API client's error handler clears the login and shows the login page.

### Settings (`pages/settings.js`)
- A `.page` whose `.page-strip` is the toolbar on the 30px baseline (a search box that filters rows by label or section title, and once anything is dirty an amber "Unsaved changes" count with Reset and Save changes), a status line (the one line of help, or an amber warning when the cluster settings changed elsewhere while the draft is dirty), then one dense table per group — Web UI, Authentication, Cluster, Repository credentials, Backup, Root key and recovery. Slate and Graphite head each group with a `.band` (title and row count). Classic puts the group name in a cell down the left, centred beside its rows, with a single rule between one group and the next. Nothing collapses and there are no lines between rows. Columns are label, source, value. Rows are `tr`s with `data-testid="setting-row-<KEY>"`. Rows a bool hides (the HTTP listen without HTTP, the backup S3 fields without backups, the separate large-asset S3 fields) stay mounted under `hidden` so a typed draft survives; a group whose rows a search leaves empty hides with them, and the first group still showing carries no rule above it.
- Source is a Value / Plain value select (a secret setting is always a reference and shows a secret badge instead); the value cell holds the typed text or a toggle under Value and the plain value picker under Plain value, capped at 26rem. A dirty row gets an amber dot before its label, an amber tint, and a "was …" hint after its control; a clean row following a plain value shows what it resolves to ("→ …") instead, since that is what decides the dependent rows' visibility. Secret rows carry icon buttons to open the secret editor, clear the reference, and create a secret (the `valueOverlay` dialogs).
- Save changes sends the settings as one update of the `SystemConfig` entity through the write, with every setting stated. A setting the stored settings do not state is stated at its default (`statedSettings`), and the draft shows that default.
- A row whose setting has a default that does not depend on the install (Authentication, Backup, large assets, the archive) shows a Default button (`data-testid="setting-default-<KEY>"`) while its draft is not that default. It sets the draft to the default as a literal value, and the save writes it.
- Root key and recovery has the root key row — status from the stream's `secretsStatusS` (`rootKeyConfigured`, `rootKeyRotationDue`), which the rotate and unlock handlers publish, so nothing is fetched — and the restore command as a collapsible `codeBlock` filled from the current settings: the copy of the block files with the AWS CLI, then `restore_primary.sh` with `--restore-blocks` ([backup.md](backup.md#restore)). It holds no secret access key and no root key. Rotate posts `/v1/root-key/rotate`; the new key opens `rootKeyDialog` (`components/rootKeyRotate.js`), which is dismissed with "I've saved it". The key is shown once and stored nowhere.
- `rootKeyRotatePrompt` in the same file is mounted by the dashboard: while the secrets are unlocked, the viewer is a cluster admin, and `rootKeyRotationDue` is true or `rootKeyConfigured` is false, it shows a dialog that asks to rotate the root key, or to make one when the cluster has none, with Rotate now and Later. Later hides it until the page is loaded again.

### Users & access (`pages/users.js`)
- Three pinned tabs in the Deployments page's strip, each with its own search and toolbar. **Users** is the roster with a chip for each grant that lists the user in `exact_users`, a revoke × or a padlock where `grantRevokeBlock` refuses, and a dashed + that opens the grant dialog with that user picked. **Grants** is every grant the viewer receives with its name, users, what it grants and a status badge that enables or disables it on click. A grant for all users is on no user's row. The revoke × takes the one user out of a grant that lists several and deletes a grant that lists only that user. A built-in grant is always enabled: its status badge is not a switch, and it has no edit or delete control. **Grant templates** is the table of grant templates with their arguments, rules and a Granted to column.
- A grant template is the `AuthzGrantTemplate` entity.
- The grant dialog (`grantOverlay` in `components/accessEditors.js`) creates or edits a grant: an optional name, Enabled or Disabled, the user selector (Selected users, or All users with the picked users left out) and what it grants, a grant template with its arguments or one direct rule with Allow or Deny. An edit keeps what the grant grants unless "Replace what it grants" is pressed, because the rule editor cannot show every selector a stored rule may carry. It sends the grant's `blockSeq` as `expectedBlockSeq`. The editor dialogs are `components/accessEditors.js`; rule pills are `components/ruleDisplay.js`, built with `titles: false` here because the explainer replaces the native tooltips.
- Every rule pill, grant template name and grant chip opens the **rule explainer** (`components/ruleExplainer.js`) on click. Hover and keyboard focus only colour the border of the trigger (`.explain-trigger` in `style.css`, added by `explainable`), which is how a trigger reads as something to open. The card stays until the × in its corner, Esc, a click elsewhere or a second click on its trigger; one card at a time; it follows its row while the table scrolls and rings its trigger (`.explain-open`). The card sits below the modal overlays and closes whenever the page opens one or changes tab. The layer is appended to `document.body` once by `mountExplainerLayer()`, which the page calls on mount.
- The card is split under a one-line header naming the subject ("Rule 2 of space_admin", "Grant template space_admin", or the grant with its bound arguments). **Definition** (left) shows the rule as written: Effect, then Actions, Resources, Instances, Spaces as tokens over each position's universe (covered in blue, everything else dimmed) or the open argument, and Sessions as Users and Agents badges. A grant template, or a grant of one, with several rules gets a Rule 1, 2, 3 strip over the pane. **Access table** (right; "Access table (All rules)" when it is the union of several) has one tab per space, spaces with identical tables sharing one ("Any space" when that is every real space), a System tab first for anything checked in `_system`, and for a grant template whose spaces are an open argument a `${spaces}` tab plus a System tab led by "Only applies when `_system` is one of the `${spaces}` arguments." Each tab lists only the action × resource pairs that can apply there; a cell shows a person icon (allowed in person sessions), an agent icon (allowed in agent sessions), both, a dot (not affected), grey (never applies there) or `?` (depends on an argument), red for a deny rule. Instance-scoped rules carry a numbered marker into a legend; a readout line under the table names the hovered pair, what the permission grants and the cell's state; a key lists the glyphs; System tabs describe the space under the key.
- The model is `lib/authzExplain.js`, pure and unit tested: `resolveSelector` and `ruleDefinition` for the definition pane; `explainMatrix` and `mergeGrid` for the tables; `APPLICABLE`, `SYSTEM_APPLICABLE` and `SPACE_APPLICABLE` name the pairs the API checks and where (see [auth.md](auth.md)); `PAIR_GLOSS` says what each pair grants. The fixture in `fixtures/users-redesign/` mounts the page over an in-memory access API.
- **Invites, approval and recovery** (`components/userLinks.js`, with the pure helpers in `lib/userLinks.js`). The controls are shown to a cluster admin, which the page learns from `AccountView.clusterAdmin` (`usersPage({isAdmin})`, read by the dashboard at mount). *Invite or recover user*, in the toolbar of the Users tab and of the Invites tab, opens `linkChoiceOverlay`: two cards that lead to an invite or to a recovery, whose dialogs then have Back to the choice in place of Cancel. The invite card opens `inviteOverlay`: a label, an optional limit of users, the days the invite lasts and the grants it offers, built with the grant picker; the link is shown once with a Copy button. A user row carries a tag, "awaiting approval" or "recovering", and its actions: Approve opens `approveOverlay`, which fills the grants in from the invite the user followed for the admin to change and offers none for a recovering user; Reject asks for confirmation and deletes an unapproved user; Recover opens `recoveryOverlay` for that user, which makes a recovery link. Opened from the recovery card, the same dialog first asks which user, in a select that starts with none chosen and leaves out the users awaiting approval. The **Invites** tab, shown to a cluster admin, lists the invites (label, uses, expiry, status Open, Used up, Expired or Revoked, who made it) and the recovery links (user, status Unused, Used, Revoked or Expired), each with Revoke while it is open. The lists are `userInvitesS` and `userRecoveriesS` in `state/derive.js`, from the `user_invites` and `user_recoveries` branches of the core tree.
- **You** (`components/accountPanel.js`, over `state/account.js`) is the last tab, which the page shows when given `account` (the fourth, or the fifth for a cluster admin): the signed-in user's own account in three blocks. *Identity* renames with the `inlineEditableInput` (Enter saves, Escape discards, a collision with another user's name warns and blocks). *Sign in* has the password row (Set or Not set, with a Change or Set dialog that asks for the current password only when one exists and can generate the new one), the passkey list with add and remove (the remove control locks on the only passkey of an account with no password, so nobody strips their last way in), and a Manage sessions hand-off to the Sessions page. *Your access* lists the user's grants as explainable chips, read-only. The same fixture drives it, with a "You" switch for the signed-in user.

### The State page

`pages/state.js` is for a cluster admin and has two tabs. **Breakdown**
shows the head of the write log and how much the state trees hold. It makes
no request: everything it shows comes from the state stream.
**Replication** (`pages/replication.js`) shows the backup of the write log
and the archive of the log and metrics files.

- **Who sees it.** The nav item (`state`, last in the Cluster group) has
  `admin: true`, and the sidebar shows such an item when
  `accountS.clusterAdmin` is set. Any other viewer who reaches the page
  sees one sentence that it is for cluster admins.
- **What it reads.** `stateStatsS` (`state/derive.js`), which
  `lib/stateStats.js` builds from the follower: `head` from `tree.head`, a
  row for each entity table from `tree.counts`, and `changedTables` from
  `tree.wrote`. It is null for a viewer who holds no count. The primary
  sends the counts and the block frame of every block to a cluster admin
  alone ([api.md](api.md#state-trees)).
- **Header.** Tiles: the block, the age and the time of the last block,
  the `write_seq` of the core and of the reported stream in one tile, the
  rows of all tables, the rows that are reconciling, and the size of the
  log. The size is `log_size_bytes` of the last block frame: the blocks of
  the write log before compression, with the mean size of a block under it
  ([api.md](api.md#the-write-log)).
- **The Replication tab** reads the backup status sidecar
  ([backup.md](backup.md#settings-and-status)): the last block, the last
  block the bucket holds, the lag in blocks, the time of the last sync and
  the size of the database (`lib/backupStatus.js`). Its label reads in
  sync while the bucket holds every block, or while the last sync is not
  older than 30 seconds, and the dot on the tab has the tone of the label.
  Under it is the archive of each node
  ([chunk-archive.md](chunk-archive.md)), which the tab requests from
  `/v1/archive/status` when it is shown and what it holds is older than 10
  seconds. The tab was on the Nodes page until v0.0.642.
- **Bars.** For each tree shown, a bar for each entity table, longest
  first, split by the states of its rows. The count sits inside the bar, or
  to its right when the bar is too short. The tables the last block wrote
  flash once. Hovering a row shows its counts by state, the block that last
  wrote it and a note.
- **Pairs.** A versioned entity and its versions are one group:
  `deployments` and `deployment_versions`, `secrets` and `secret_versions`,
  `configs` and `config_versions`, `assets` and `asset_versions`. Both rows
  of a pair come from the count leaf of one entity type: its fields, and
  its fields named `versions`. A status is a row of its own
  (`instance_status`, `node_status`).
- **States.** A row is the `total` of its count leaf. Each field of the
  leaf is a state, what the fields leave of the total is one more, and
  `pruned` is drawn with `deleted`: both are gone for whoever reads the
  page (`tableOf` in `lib/stateStats.js`). `TABLES` names the leftover
  state of each table.

  | State | Drawn | Tables |
  |---|---|---|
  | reconciling, latest | solid | The field of the leaf |
  | history | hatched | Leftover of `deployment_versions`, `instance_status`, `node_status` |
  | unreferenced | hatched | Leftover of the values and their versions |
  | disabled, unused | hatched | Leftover of `grants` and of `grant_templates` |
  | not reconciling | hatched | Leftover of every other table |
  | finalised | hatched | The field of the leaf |
  | evicted | grey | The field of the leaf |
  | deleted | red | The fields `deleted` and `pruned` |
- **Controls.** A checkbox for each tree (the last one checked cannot be
  cleared), the scale (Linear, Log), a menu of what the bars count: All
  state, All non deleted (every state but deleted) and Reconciling only
  (the solid parts; a table with none is left out), and the checkbox Hide
  minor tables. It is checked at first and leaves these tables out of the
  core tree: `system_config`, `nix_store_resets`,
  `acme_issuance_attempts`, `user_invites`, `user_recoveries`,
  `vault_directories` and `asset_directories` (`MINOR` in
  `pages/state.js`). The line of the tree says how many are hidden. The
  tiles of the header count every table.
- The bar layout and the number formats are in `lib/stateBars.js`, and the
  styles in `styles/state.css`.
- `fixtures/app/` has the page, fed by frames with count leaves as the app
  is. `fixtures/state-page/` (`pnpm run dev:state-page`) runs the page over
  an in-memory cluster of a chosen size and hands it the stats directly. It
  fills the backup status, the nodes and the archive status for the
  Replication tab.

### Sessions (`pages/sessions.js`)

- Two tabs, Agent sessions and User sessions, each one table from `agentSessionsS` or `userSessionsS`. Both name the client address column "IP address"; it is the same server field, `requestingAddress`.
- Rows are one height in a theme (25px, 26px in Graphite), set on `.access-td`, so a row with buttons is no taller than one without.
- The last cell holds the row's actions as small text buttons (`.access-action`). A row that can no longer be acted on has none. The word follows the status it leads to: Revoke on a live session, Reject beside Approve on a pending agent request, Sign out on the row for this browser. Each keeps the longer accessible name ("Revoke this session", "Reject this request", "Sign out this browser"), which the e2e cases find it by.
- Above the agent table, one sentence and the prompt to hand to an agent: plain text in a single tinted block with a Copy button (`.access-copyable`). A click on the text selects all of it. It is not a `codeBlock`, so it has no title and does not collapse.
- The table, action and prompt styles are in `styles/access.css`.

## Deployment editor

- `components/deploymentEditorWidget.js` owns the editor shell (`layout: 'page'` fills its host; the default frames a fixed-width card), API actions, submission, the footer, and an optional `dirty` state the page reads for its tab marker. A blank create seeds `deployment-<6 chars>` and the first visible space/node pair the node access policies permit (`lib/nodeSpaces.js`), global space first.
- `components/deploymentUiWidget.js` and `components/deploymentCodeWidget.js` are independent middle surfaces. The UI surface renders the version as a read-only summary (branch · short id · message · date once the list entry is loaded, else the bare version); selection lives in the footer. The code surface's colour theme, font size, and keyword weight come from `components/deploymentHclTheme.js` (overridable through `theme`); layout stays in the widget. Syntax errors are ordinary diagnostics reading `Syntax invalid near "…"`.
- `DeploymentCreationUpdate.document` is their shared API-shaped authoring boundary: `read()` returns identity, placement, spec, version, and desired state; `replace()` atomically applies a valid document.
- Source validation is layered and human-triggered (`components/deploymentCreationUpdate.js`). The source tuple (type, repository, flake path, flake target, image) has one layer per field: repository, flake path, and target for Nix; image for images. Each layer is `trusted` (tuple unchanged from the saved deployment, whatever its running state), `unvalidated`, `checking`, `ok`, or `error`, and the overall state is their union. Typing never issues a request: every tuple change resets the layers and drops the version lists, and a repository, image, or source-type change also clears the selected version. The footer (`components/deploymentSourceFooter.js`) shows the overall state, a per-layer panel, and Validate; a version button opens a filterable dropdown (branch select plus commit rows for Nix, tag rows for images; the deployed version carries a "current" badge) beside Refresh. Validate checks image access and lists tags, or checks repository access, lists branches, and lists the commits of the selected branch (main, or the first branch, when none is selected; two requests the first time, one combined request once a branch is known), then checks the flake file at the selected commit. Picking a commit checks the flake file at it; the target layer applies local rules only (`.#` selector or empty), since the validate endpoint has no target check. A trusted source lists lazily on first dropdown open through `POST /v1/deployments/versions`, which also names the branch carrying the deployed commit. Validate and list requests are sequenced per kind and keyed on the tuple they were issued for; stale responses are dropped. `components/deploymentSource.js` defines the request builders, response attestation, and local flake-path rules.
- Save gating: a rejected layer blocks any save; running additionally requires the overall state to be valid or trusted and a selected version (a full 40-character commit for Nix); stopped saves need only structurally valid fields, and a stopped deployment may retarget its version (sent as a spec update with `running = false`, since the version-only update always starts the workload). The backend still verifies running Nix transitions before persistence.
- The Code-mode completion for the Nix `version = "…"` string, and for the tag typed after `image = "repository:`, lists the loaded versions; a footer pick in Code mode rewrites only that string or tag in the text. The source tuple keys the image on its repository with any tag stripped (the form stores the bare repository and a typed tag becomes the selected version), and the backend's same-source check compares repositories the same way, so a tag change is a version change and never invalidates a trusted source.
- `components/deploymentHcl.js` implements the bounded HCL serializer/parser and resolves symbolic catalog references to API IDs. It does not evaluate general HCL expressions or interpolation.
- `dsl/` is the formal two-layer model the editor is meant to converge on. The type definition language is the e2edesign domain model language minus tags, laws, and field metadata (`typeParser.js`, `schema.js`); `deployment.js` holds the Deployment type ported from `e2edesign/examples/opendeploy/deployment.dm` and must be kept in step with it. The code language is a projection of the type (nested types are blocks, unions hold one alternative, scalars are attributes); `evaluate.js` runs the functions declared with `defineFunctions` on submission to produce a dense instance, `print.js` renders it back with zero-valued fields left out, and the laws and constraints the type language drops live in `deploymentRules`. The user-facing description is the docs site page Design › Configuration code, and `src/dsl/README.md` maps the code. Not yet wired into the editor.
- HCL places `name = "…"` and `space = space("name")` directly in the root `deployment` block, with no identity wrapper. Placement and desired state form a `scheduling { running = true  dedicated_nodes { nodes = [node("name")] } }` block that mirrors the API's `Scheduling` message. The workload version sits with its source: `nix_docker_build { … version = "<commit>" }`, while a container image is versioned by its reference alone, `container_image { image = "repository:tag" }` or `"repository@sha256:…"`, with no separate attribute. The parser splits the reference into the stored bare repository and the version, and the serializer joins them back, so a stored reference that still carries a tag renders the version once. A tagless image is valid only while `running` is false. The API-shaped authoring document exposes the name and space as `identity`, the resolved placement and running state as `scheduling`, and the version on the container spec. A `node` or `desired_running` attribute from the earlier dialect, a container-level `version`, or a `version` inside `container_image`, yields a diagnostic naming the new location.
- `secret("space", "folder/name"[, version])`, `plain_value("space", "folder/name"[, version])`, and `asset("space", "folder/key"[, version])` are fully qualified: the space is positional and required (the deployment's own space or the global space; anything else is a diagnostic), the second argument is the item's folder path within that space (names are unique per folder, so the path is the identity; a root-level item is its bare name), and the trailing integer pins a version, with an omitted version selecting the latest. Keyword arguments are not HCL, so the version stays positional. Code mode always emits pinned versions for existing deployments; create mode may omit the version for a latest reference. The previous `{ version, space }` options object yields a diagnostic naming the new shape. Completions offer spaces for the first argument, folder paths in that space for the second, and that item's versions for the third. The UI reference pickers apply the same own-or-global scoping and label every option `space / name`.
- HCL deployment references are globally addressable and always explicitly space-qualified: `address("space", "deployment")` resolves the target's stable inbound virtual-network address `I` and `deployment("space", "deployment")` resolves another deployment's default volume. The run-scoped preferred outbound address `O` is runtime-only and is never an authoring reference.
- The `network` section is block-form: `ingress { https { ... } tls_passthrough { ... } port_forward { ... } }`, every block naming ports as `container_port` / `host_port` (`port_forward` defaults `host_port` to `container_port`; `https` rejects it). Routes take repeated `listen { node = scheduled_node() | node("name") | any_node()  address = "ip" | ["ip", "cidr"] | ipv4() | ipv6() | any_address() }` blocks whose attributes default to the scheduled node and any address (`node("name")` must be the deployment's own node; another node is a diagnostic). The serializer omits defaults and emits `listen` only when set; the old call form yields one diagnostic naming the block form.
- Code mode commits only valid documents. Invalid source remains private to Code mode, allowing UI mode to continue from the last valid shared document.
- CodeMirror is dynamically imported on first use so the normal form path does not include it in the initial bundle.

## Rendering pattern

Components are plain functions returning DOM nodes created with `van.tags`. Reactive values are created with `van.state(...)` and read in closures.

```js
const msg = van.state("")
return div(
  { class: () => (msg.val ? "visible" : "hidden") },
  () => msg.val
)
```

VanJS ties every `van.derive` created while a reactive child or property
binding is being evaluated to the DOM that binding produces, and its garbage
collector drops those derives once that DOM leaves the document. A page that
must stay live while hidden (the deployments page behind the dashboard's page
switch) is therefore built outside the switching binding and only hidden with
a class; building it inside the binding would freeze its tables the first
time the user navigated away. The settings page is mounted the same way, for
two reasons: it reads its draft while building its rows, so inside the switch
every edit would rebuild the page and reset the draft; and caching a detached
node instead (as it once did) lost its derives to the collector, leaving the
page stuck on "Loading..." after a sign-out.

## API usage

- API calls are centralized in `frontend/src/capi/capi.js` (generated).
- Pages import `capi` from `frontend/src/capi/index.js` and call methods with plain JS objects.
- The auth header is injected automatically from `loginS` state.

## Styling

- Tailwind CSS 4 via `@tailwindcss/vite`. `frontend/src/style.css` holds the tokens, the themes and the shared component classes; `frontend/src/styles/<area>.css` holds the classes of one area (deployments, editor, explorer, logs, metrics, access, cluster, auth) and is imported by `style.css`.

### Themes

There are three themes: Slate (the default), Graphite and Classic. `state/theme.js` keeps the choice in `localStorage` under `opsagent_theme` and sets `data-theme` on `<html>`. `public/theme-init.js` sets the same attribute before the stylesheet loads, so the first paint is already in the chosen theme; it is a separate same-origin file because the Web UI's Content-Security-Policy forbids inline scripts. Without the attribute a page renders as Classic.

Switching a theme changes only CSS. No component reads the theme, so nothing re-renders and nothing may branch on it in JavaScript.

- **Slate**: the sidebar and the strip above a page share one dark tone. A hairline runs down the sidebar's right edge for the full height and another runs under the strip, and the page content below it is a lighter panel. The strip and the panel's toolbar share one left inset, so a tab, a search field and the first column line up. Tabs are pills on the frame. A group heading is a lightly tinted row. Rows carry a hairline.
- **Graphite**: neutral greys with an indigo accent. The content is the darkest surface and the frame is lighter. Tabs are cut into the content with an accent line on the active one. A group heading is a label followed by a rule. Rows carry no hairline. Amber is kept for things that need attention.
- **Classic**: the look the app had before themes, with every tabbed page on the Deployments page's folder tabs.

A theme is built from four things:

1. **Palette.** Each theme redefines Tailwind's gray scale (`--color-gray-*`), and Graphite also the blue scale and `--color-brand`, so existing utilities such as `text-gray-400`, `border-gray-700` and `bg-brand` follow the theme. Graphite also tightens the radius scale.
2. **Semantic tokens**, each with utilities: `frame` (sidebar and strip), `surface` (page content), `surface-hover`, `raised` (menus, cards and dialogs that sit on top of either), `field` (inputs), `line` (the default hairline), `code` (code and preformatted output), `brand`, `asset`. The surface is lighter than the frame in Slate and darker in Graphite, so a tint that reads as recessed in one theme has to be checked in the others.
3. **Variants** `slate:`, `graphite:` and `classic:` for a utility that applies in one theme only: `"border-b border-gray-800 slate:border-line graphite:border-0"`.
4. **Component classes** for what a remap cannot express. They are in the `components` cascade layer, so a utility on the same element always wins.
   - A page is `.page` with a strip and a `.page-body`. The strip is `.page-tabs` on a tabbed page and `.page-strip`, holding the page's toolbar, on a page without tabs. `.page-toolbar` is a toolbar row inside a body.
   - `.tab` and its parts, used only through `components/tabs.js`.
   - `.band` is a group heading row (`.band-bg` and `.band-label` are its two halves inside a table, where the background belongs on the row), with `.band-title`, `.band-count` and a trailing `.band-rule` that only Graphite shows. `explorerBand` in `components/sectionBand.js` is the reference markup.
   - `.col-head`, `.data-row`, `.status-line`, `.menu`, `.menu-item`, `.dialog`, `.icon-button`, and the sidebar's `.sidebar*` and `.nav-*` classes.
   - `.text-input`, `.input`, `.toolbar-input`, `.toolbar-button`, `.btn-primary`, `.btn-secondary` and `.card` are not layered. Their padding therefore beats a padding utility on the same element, which is why `.toolbar-input` sets a height and `.search-input-iconed` sets its own left padding. For the same reason a layered rule cannot restyle them: the Slate and Graphite looks of inputs and of the controls inside `.page-strip` and `.page-toolbar` are un-layered rules at the end of `style.css`, and an area that needs its own variant writes it un-layered too.

Colours used from JavaScript (chart series, CodeMirror themes, log levels) are CSS variables defined per theme in the area stylesheets, so they follow a theme switch without a reload. `var()` works in a `style` attribute and in a CodeMirror theme spec, but not in an SVG presentation attribute.

### Looking at every page

`frontend/fixtures/app/` runs the real dashboard, login, root key, link landing and awaiting-approval pages over an in-memory event stream and API. Its `shots.mjs` takes a named set of screenshots in each theme; see the README there.

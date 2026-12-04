# State page fixture

The State page of the app (`src/pages/state.js`) inside the real sidebar,
over an in-memory cluster of a chosen size, with no backend. The page, the
counts it reads and the stream that carries them are documented in
[docs/engineering/frontend.md](../../../docs/engineering/frontend.md) and
[docs/engineering/api.md](../../../docs/engineering/api.md).

```sh
cd frontend
pnpm run dev:state-page
```

The fixture app (`pnpm run dev:app`) also has the page, fed by frames of the
state stream as the app is. This fixture hands the page its stats directly
(`statsOf` in `mock.js`), so it can show a cluster of any size.

The floating panel (bottom right) picks the dataset, the viewer and the
clock. It persists in the URL hash, so `#data=large&viewer=user&live=off`
opens that state directly.

- **Data**: `typical` (4 spaces, 5 nodes, 9 users, block 48,213), `large`
  (22 spaces, ~560 deployments, 40 nodes, 220 users, block 1.8M) and `fresh`
  (a cluster just installed, block 9).
- **Viewer**: `cluster admin`, or `user (not admin)`, for whom the sidebar has
  no State item and who has no stats.
- **Blocks**: the clock writes a block every 1, 3 or 10 seconds: a node
  status, an instance status, chunk records, a deployment write (a version, an
  instance and a status) or a new user session. `+1 block` writes one now.

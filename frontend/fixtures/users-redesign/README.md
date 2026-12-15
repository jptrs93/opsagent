# Users & access fixture

Run `pnpm run dev:users-redesign` from `frontend/`. The dashboard shell
mounts the Users & access page and the [shared access editor](../../src/access)
over an in-memory store. The floating panel changes the dataset and signed-in
user. Try `#data=busy&you=3`. Reloading resets the edits.

Use the [access preview](../access/README.md) for a browser-local store
that keeps changes across reloads and for examples of creating rules,
binding template inputs and inspecting effective permissions.

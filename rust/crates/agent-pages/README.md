# Agent pages

An agent that holds an agent link has no source tree. The primary serves
it what it needs from this crate: an index, guides, a Python module, and
a page for each operation and each type of the data model. The pages are
information for a reader. No code of the primary reads a description,
and the crate depends on no other crate of the workspace.

## What is served

[`page`](src/lib.rs) answers every path. The [edge](../edge/README.md)
asks it before it looks for a file of the browser build.

| Path | Holds | Source |
| --- | --- | --- |
| `/agent-instructions.txt` | The index: the rules, a quick start, and the list of guides, operations and entities | [`pages/index.txt`](pages/index.txt), with the lists added |
| `/agent/guide/<name>.txt` | A task: the session, the state, a write, deployments, nodes, transfers, the encoding | [`pages/guide/`](pages/guide/), by hand |
| `/agent/opendeploy.py` | A Python client with Ed25519 support through `cryptography` | [`pages/opendeploy.py`](pages/opendeploy.py), by hand |
| `/agent/schema.json` | Every type, operation, tree path and law name, which the module reads | generated |
| `/agent/operation/<name>.txt` | One operation: what it does, its sequence of messages, its access rule, the call in Python, its types | generated |
| `/agent/type/<name>.txt` | One type with the types it holds and its laws | generated |
| `/agent/all.zip` | All of the above at the same paths | built at the first request |

An operation or an entity is also found by its number, as
`/agent/operation/28.txt`.

The description of a type is its definition alone. The page of a type or
an operation adds the description of each type it names, and so on down.
It stops at an entity and at `BlockFrame`, `OperationError` and
`ViewerMessage`, which many operations answer with: those are named with
their path and described on their own page.

## What is written by hand

A guide holds what no operation states: a restart is one more
`restart_generation` on a deployment that runs, and an upgrade of a node
is a write of its release. A guide shows the Python for the task and
names the operation pages for the messages. Add a guide to
[`FILES`](src/lib.rs) with the line the index gives it.

The text of an operation page is the doc comment of the operation in
[`datamodel/protocols/client`](../../../datamodel/protocols/client),
its transitions and the prose of its access laws. A note an agent needs
about an operation goes in that doc comment. The generator refuses an
operation without one.

## Regeneration

[`src/reference.rs`](src/reference.rs) and `pages/schema.json` are
written by the [generator](generate.py). Run it from the repository root
after a change of a type, an operation or a law under `datamodel`, and
commit what it writes:

```sh
bunait inspect datamodel | python3 rust/crates/agent-pages/generate.py
```

The generator encodes a sample request of each operation with the
module, so a schema the module cannot use stops it. It covers the forms
the data model uses today and is no general tool. A page states a law in
prose where the data model does, and by name alone otherwise.

## Limits

The module covers the session steps, reading and following the state,
ordinary signed writes, any operation with one reply and the download
of an asset. It requires Python 3.9 or later and `cryptography>=40`.
Use the Rust client for signed secret releases. Upload and secret
preparation have no Python helper.

Both trust modes require an agent-generated public key in new requests.
Approval and collection each change just the key. A separate leader
write records the corresponding read-session transition.

## Tests

Run `python3 -B -m unittest discover -s tests` from this crate to check
the signing vector and both agent flows without a running cluster.

The [host browser test](../../../testing-vms-rust/e2e/flows/self-hosted.spec.js)
fetches the archive from the primary and runs the module in it: a
request with a signing key, approval by the temporary user key, the state
decoded and encoded back to the same bytes, a write and a refusal named
by its law.

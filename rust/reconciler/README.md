# Go reconciler for the Rust worker

This independent Go module builds `opendeploy-reconciler`. Its source
was forked from the original Go implementation. Changes in that tree,
including schema generation, do not update this module.

The [Rust worker](../crates/worker/README.md) owns enrollment, authority,
cluster connections and persistent state. The [bridge](cmd/reconciler/)
exchanges JSON frames with the worker over standard input and output.
The worker starts the binary in two modes:

- `host` runs on every node. It reads the facts of the machine, applies
  the profile of the node, samples the node metrics and installs the
  pinned container runtime when the node holds the containers capability.
  It reports one status of each version of the node, which says whether
  the machine is ready for containers.
- `containers` runs on a node that holds the capability, once the host
  half reports the machine ready. It applies desired state, operates
  containerd, runs the network proxy, collects samples and seals cached
  workload inputs.

The local `apigen` package contains
the types and codecs needed by the child, including the session socket
and proxy state formats. Maintain them here alongside their consumers.

Run `go test ./...` from this directory. Changes to the pipe contract must
also pass the Rust worker tests. Both sides read the same
[desired state fixture](cmd/reconciler/testdata/desired.json). Use the
[Linux build](../scripts/build-linux.sh) to produce the matched release.

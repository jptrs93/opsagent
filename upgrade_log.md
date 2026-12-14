# Upgrade log

Notes for operators upgrading a cluster, newest release first. Each entry
covers what changes on disk and on the wire, what to check before upgrading,
and what to expect during and after the rollout.

v0.0.654 is the first release of this log. Every cluster runs it on every
node, the proxy of each node included, and no earlier release is published.
A release after it reads the databases and speaks the cluster protocol of
v0.0.654, and of no release before it.

## v0.0.654 (released 2026-12-14)

The storage formats of the primary and of a node and the cluster protocol
are unchanged.

### What changes

- **A stop that arrives while the agent starts stops the container.** At
  its start the agent looks for the container each instance left running.
  A stop of the instance that arrived before the container was found sent
  no signal, and the agent reported the instance stopped while its
  container kept running without its network. The stop now waits until
  the container is found, and stops it.
- **A container listing that fails at agent start is asked again.** The
  agent asks containerd every 5 seconds until it answers, with a warning
  in its log each time.
- **A Nix build reports its image ready before the store is measured.**
  The walk of the store and the garbage collection above the size cap run
  afterwards, so a deployment starts without waiting for them. The next
  build of the same repository waits for them, as before.
- **The store size is in the agent's log.** The lines for the size of the
  store, its number of paths and a garbage collection are no longer in the
  build output. They are in the log of the agent of the node, under the
  `NixStore` tag, with the time the walk took.

### What to expect

- While containerd does not answer at agent start, an instance of the
  node keeps the status it had and a stop of it waits. Nothing bounds
  that wait.

### Not checked

- The end to end suite on the VMs was not run on this release.
- The stop during agent start is covered by unit tests with a stand-in
  for containerd, not on a node with containerd.
- The measurement after a build was not run on a node with a Nix build.

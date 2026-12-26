# Service accounts and future runtimes

Start with [access control](../../user-docs/src/routes/design/access-control/+page.svelte),
the [service account model](../../datamodel/entities/core/service_account.dm)
and [instance authentication](../engineering/auth.md#the-session-of-an-instance).
The [client access gap](rust-primary-remaining-work.md#access-for-agents-and-service-account-workloads)
affects workloads that cannot use the Rust library.

Both modes require a fresh Ed25519 public key in the [session request](../../datamodel/wire/instance_session.dm).
The node signs the session binding to the instance and service account.
The workload signs subsequent writes with its private key. A bearer
alone suffices for authorised reads.

## Open questions

- How should a workload discover an API origin reachable under its DNS
  and network policy? What should a client do after an undecodable reply?
- Review whether a workload should be able to change grants, reveal
  secrets or see unrelated space names through a cluster-wide rule.
  Test delegation and revocation while a session is open.
- Decide on renewal limits, issuance rate and pruning. Should a node
  access policy restrict where an account can run?
- How should an external machine establish an identity? Consider
  federation and how a workload would sign a write in its own language.

## A runtime in a virtual machine

A Unix socket does not cross the boundary of a virtual machine
([VM networking](../engineering/networking.md#workload-attachments-and-vm-runtimes) records the same limit for the
readiness socket). The worker can choose the transport for each runtime.

What stays the same for every runtime is the request and its reply, and the
write the core states to the primary. The transport can differ. Candidates:

| Form | The workload | The node agent |
|---|---|---|
| A forwarder in the guest | Connects to a Unix socket at the usual path | Unchanged: Cloud Hypervisor presents a vsock connection of a guest as a connection to a Unix socket on the host, at a path it names |
| vsock from the workload | Opens a vsock connection to the host. A client such as `curl` cannot | Listens for each virtual machine and knows the instance by the machine |
| A local address | Makes an HTTP request, as any client can | Listens on an address the attachment reaches and knows the instance by its source address, which the anti-spoofing rules of the node guarantee |

A forwarder puts a process in every guest, in an image the user owns. The
other two put the difference in the node agent. A virtual machine always
has a network attachment of its own, so the objection to an address for a
container in host networking does not hold for it.

The behaviour of Cloud Hypervisor is stated from memory and is to be
checked against Kata, which owns the vsock device of its sandbox.

Two rules keep the first version open to each form:

- The protocol is bytes on a stream. It uses no credential of the peer, no
  passed file descriptor and no permission of the socket file.
- The container reads where to connect from an environment variable.

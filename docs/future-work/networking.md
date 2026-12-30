# Devices on the virtual network

**Open design.** The first use case to consider is a developer reaching
a private service from a laptop without publishing a host port or running
a worker on the laptop. The current [workload network](../../user-docs/src/routes/design/networking/+page.svelte)
has no device enrolment, device addresses or device grants.

For the wider design review, see [personal spaces, device access and
the role of a bridge](spaces-and-scoped-subscriptions.md#5-personal-spaces-and-devices).

The Tailscale-like direction here is private access from enrolled devices.
Start with the access decision. Service balancing and multi-node ingress
already have a [workload implementation plan](../engineering/networking.md#planned-workload-networking).

## First connection to design

A developer signs in on a laptop and requests access to the staging API
on TCP port 443. After approval, the developer can resolve its internal
name and connect over the private network. The API can be replaced while
the laptop is connected. The grant should say what happens when the
developer loses access, the laptop goes offline or its key is revoked.

A useful test is to put two services on the same worker. Grant the
laptop access to one service and one port, then move that service to a
different worker. The grant should follow the service. The other service
should stay private throughout. Repeat after revoking the laptop.

Keep the first example narrow. Running workloads, administering the
cluster, accepting connections from other devices, advertising subnets
and routing internet traffic are separate capabilities. Decide explicitly
which of those, if any, should follow.

## Decisions before modelling

| Question | What the design needs to establish |
| --- | --- |
| Who joins? | Distinguish the user, the device and its key. Decide who can enrol, approve, rotate, expire and revoke a device. Consider shared and unattended devices separately. |
| What may it reach? | Decide whether access follows the user, a device grant or both. Define the effect of a change on new and established flows. Decide whether a device can initiate traffic only or can also receive it. |
| What identifies it on the wire? | Choose an address and a way to bind it to the authenticated peer. Preserve attribution at the destination. A workload prefix carries space and deployment meaning today. Reusing it for a laptop could grant unintended access. |
| What can it learn? | Define which peer keys, names and routes a device receives. Consider split DNS, conflicting local names and multiple clusters. Test what an unauthorised lookup reveals. |
| How does it connect? | Compare direct peers with access through a gateway. Account for roaming, changes of underlay address, NAT traversal and relay fallback. Specify who can read traffic and who enforces policy on each path. |
| When does access end? | Decide how long cached access remains valid during a control-plane outage and how peers learn of revocation. Test a lost laptop, a disconnected worker and a device returning with stale state. |

## Where a decision would land

- [Node membership](../../datamodel/entities/core/node.dm) currently brings
  machine responsibilities. Decide which identity and key operations a
  device can share without acquiring those responsibilities.
- [Network policy](../../datamodel/entities/core/network_policy.dm) names
  spaces and deployments. A device cannot be a peer in that model today.
  Compare a new peer type with a separate grant for device access.
- [Node projections](../../datamodel/projections/node_projection_tree.dm)
  include assignments and machine configuration. Specify the minimum
  information a device needs and the corresponding updates to workers.
- Record agreed behaviour in the networking article and the required
  data and transitions in the specification once those choices are made.

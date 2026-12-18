# External exchanges

The [model](../../../datamodel/protocols/) defines the messages and transitions
for each external operation. The [catalog](src/catalog.rs) selects the local
message union by operation ID. The same graph checks both directions at
both ends of a tunnel. Client openings use odd exchange IDs and primary
openings use even IDs. A live exchange keeps its operation until the final
message. The client allocates monotonically on each fresh connection.

The Rust frame consists of an unsigned varint exchange ID, an unsigned
varint operation ID, and a length-prefixed encoded message union. The
selected message tag is local to that operation. The [outer transport](src/framing.rs) prefixes the frame with its
byte length as a big-endian u32 and splits it across WebSocket binary
messages of at most 16 KiB. All non-final chunks are full. A chunk cannot
contain bytes from another frame. The decoder rejects trailing bytes, malformed
values and unknown operations. System and internal operations have no
external message types. The application thread owns its separate request
IDs.

The Rust codec uses wire type 3 for an absent optional union arm. Optional
list elements carry a 0 or 1 presence byte followed by the value when
present. Floating-point samples use little-endian IEEE 754 binary64. The
recursive projection node decoder permits up to 64 levels. Frame layout
and ID parity are choices for the Rust transport.

## Regeneration

Run these from the repository root using the E2E CLI with protocol support.

```sh
e2e check datamodel
e2e inspect datamodel | python3 rust/crates/datamodel/generate_operations.py
e2e inspect datamodel | python3 rust/crates/protocol/generate.py
e2e inspect datamodel | python3 rust/crates/agent-pages/generate.py
```

The first generator emits operation IDs and the typed entity and mutation
unions. The second emits external payloads, message unions, record field
tables, the exchange catalog and [client methods](../client/src/operations.rs).
The third emits the [pages an agent reads](../agent-pages/README.md).
Operation behaviour and the [runtime translation](../runtime/src/tunnel.rs)
remain handwritten. Test a new operation against its application path.

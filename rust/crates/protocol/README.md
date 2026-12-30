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

The exchange ID, the operation ID and the tag of the selected message
are the header of a frame. `Frame::split` reads the header and leaves the
message undecoded. `Exchanges::admit` checks the transition from the
header alone, so a receiver can refuse a message before it decodes it.
`Exchanges::advance` does the same for a decoded frame. The catalog lists
the tag of each arm beside its transitions.

The primary does not decode a frame of a peer into owned records.
`Received::validate` validates the body of an operation that a peer
opens or answers and returns a [view](../../../docs/engineering/encoded-entity-views.md)
of the message over the bytes of the frame, with an accessor for each
field. A handler copies the fields it keeps. A frame that the primary
sends on unchanged is a `Forwarded`: a header and the validated bytes of
the value. `Sent` is either that or a `Frame`, and encodes both the same
way. `Frame::decode` builds owned records. The client, the browser, the
worker and a standby use it. They decode what the primary encoded, and
they trust the primary.

The Rust codec uses wire type 3 for an absent optional union arm. Optional
list elements carry a 0 or 1 presence byte followed by the value when
present. Floating-point samples use little-endian IEEE 754 binary64. The
recursive projection node decoder permits up to 64 levels. Frame layout
and ID parity are choices for the Rust transport.

## Regeneration

Run these from the repository root using the Bunait CLI with protocol support.

```sh
bunait check datamodel
bunait inspect datamodel | python3 rust/crates/datamodel/generate_operations.py
bunait inspect datamodel | python3 rust/crates/protocol/generate.py
bunait inspect datamodel | python3 rust/crates/agent-pages/generate.py
```

The first generator emits operation IDs and the typed entity and mutation
unions. The second emits external payloads, message unions, record field
tables, the exchange catalog and [client methods](../client/src/operations.rs).
The third emits the [pages an agent reads](../agent-pages/README.md).
Operation behaviour and the [runtime translation](../runtime/src/tunnel.rs)
remain handwritten. Test a new operation against its application path.

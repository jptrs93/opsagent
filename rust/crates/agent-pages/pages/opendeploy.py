#!/usr/bin/env python3
"""OpenDeploy client for an agent. Python 3.9 or later with cryptography >= 40.

Read /agent-instructions.txt on the primary first. This file holds the
encoding, the tunnel and the session steps. It reads the types from
schema.json, which it fetches from the same primary once and keeps beside
the session files.

    python3 opendeploy.py request '<the URL the user gave you>'
    python3 opendeploy.py collect https://<host>
    python3 opendeploy.py list https://<host> Deployment
    python3 opendeploy.py get https://<host> Deployment 35

    import opendeploy as od
    c = od.Client("https://<host>").resume()
    d = c.state().get("Deployment", 35)
    d.value["scheduling"]["restart_generation"] += 1
    c.update(d)

The session files are in ~/.opendeploy/<host>/, readable by you alone.
Never print them.
"""
import base64
import hashlib
import json
import os
import pathlib
import socket
import ssl
import struct
import sys
import time
import urllib.parse
import urllib.request

INTS = {"u8", "u32", "u64", "i32", "i64", "bool"}
CHUNK = 16384


class Refused(Exception):
    """The primary answered with a refusal. `value` is the decoded reply.

    `laws` names each law a write broke, such as
    Deployment.Scheduling.restart_needs_running.
    """

    def __init__(self, operation, value, laws=()):
        names = f" (laws: {', '.join(laws)})" if laws else ""
        super().__init__(f"{operation} refused{names}: {dumps(value)}")
        self.operation, self.value, self.laws = operation, value, list(laws)


def V(n):
    out = bytearray()
    while n > 0x7F:
        out.append(n & 0x7F | 0x80)
        n >>= 7
    out.append(n)
    return bytes(out)


def L(b):
    return V(len(b)) + b


class Reader:
    def __init__(self, data):
        self.data, self.pos = data, 0

    def more(self):
        return self.pos < len(self.data)

    def take(self, n):
        if self.pos + n > len(self.data):
            raise ValueError("truncated")
        self.pos += n
        return self.data[self.pos - n:self.pos]

    def varint(self):
        n = shift = 0
        while True:
            byte = self.take(1)[0]
            n |= (byte & 0x7F) << shift
            shift += 7
            if byte < 0x80:
                return n


class Codec:
    """Encode and decode a value of a type of the schema.

    A record is a dict with every field. An enum is the name of its case.
    A union is a dict with one key, the name of the case. An optional
    value is None when absent. Bytes are bytes. A map is a dict.
    """

    def __init__(self, schema):
        self.types = schema["types"]
        self.split = {e["type"] for e in schema["entities"].values() if e["split"]}
        self._sides = {}

    def wire(self, t):
        if isinstance(t, str):
            if t in INTS or self.types.get(t, {}).get("k") == "enum":
                return 0
            return 1 if t == "f64" else 2
        return self.wire(t[1]) if t[0] == "opt" else 2

    def number(self, t, v):
        if t in ("i32", "i64"):
            return 2 * v if v >= 0 else -2 * v - 1
        if t in INTS:
            return int(v)
        return v if isinstance(v, int) else self.types[t]["c"][v]

    def value(self, t, v):
        """A value without a field key: a list item, a map key or a map value."""
        if isinstance(t, list) and t[0] == "opt":
            return b"\x00" if v is None else b"\x01" + self.value(t[1], v)
        w = self.wire(t)
        if w == 0:
            return V(self.number(t, v))
        return struct.pack("<d", v) if w == 1 else L(self.payload(t, v))

    def field(self, tag, t, v, always=False):
        if isinstance(t, list) and t[0] == "opt":
            return b"" if v is None else self.field(tag, t[1], v, True)
        w = self.wire(t)
        if w == 0:
            n = self.number(t, v)
            return V(tag << 3) + V(n) if n or always else b""
        if w == 1:
            return V(tag << 3 | 1) + struct.pack("<d", v) if v or always else b""
        p = self.payload(t, v)
        always = always or (isinstance(t, list) and t[0] == "union")
        if not always and not p.strip(b"\x00" if isinstance(t, list) and t[0] == "fixed" else b""):
            return b""
        return V(tag << 3 | 2) + L(p)

    def case(self, t, v):
        (label, inner), = v.items()
        for tag, name, ct in t[1]:
            if name == label:
                return tag, ct, inner
        raise ValueError(f"no case {label}")

    def payload(self, t, v):
        if t == "string":
            return v.encode()
        if t == "bytes":
            return bytes(v)
        if isinstance(t, list):
            if t[0] == "fixed":
                if len(v) != t[1]:
                    raise ValueError(f"expected {t[1]} bytes")
                return bytes(v)
            if t[0] == "list":
                return b"".join(self.value(t[1], x) for x in v)
            if t[0] == "map":
                key = (lambda k: k.encode()) if t[1] == "string" else (lambda k: k)
                return b"".join(self.value(t[1], k) + self.value(t[2], v[k]) for k in sorted(v, key=key))
            tag, ct, inner = self.case(t, v)
            if isinstance(ct, list) and ct[0] == "opt" and inner is None:
                return V(tag << 3 | 3)
            return self.field(tag, ct, inner, True)
        if t in self.split:
            return V(2 << 3 | 2) + L(self.part(t, v, "r", "u")) + V(3 << 3 | 2) + L(self.part(t, v, "u", "u"))
        return b"".join(self.field(f[0], f[2], v[f[1]]) for f in self.types[t]["f"])

    # The two partitions of a split entity. A field sits in the partition
    # of the nearest annotation above it. A record, an optional or a union
    # with fields in both partitions keeps its structure in both.

    def sides(self, t, side):
        key = (json.dumps(t), side)
        if key not in self._sides:
            self._sides[key] = frozenset()
            if isinstance(t, list) and t[0] == "opt":
                out = self.sides(t[1], side)
            elif isinstance(t, list) and t[0] == "union":
                out = frozenset().union(*(self.sides(c[2], side) for c in t[1]))
            elif isinstance(t, str) and self.types.get(t, {}).get("k") == "record":
                out = frozenset().union(*(self.sides(f[2], f[3] if len(f) > 3 else side) for f in self.types[t]["f"])) or frozenset(side)
            else:
                out = frozenset(side)
            self._sides[key] = out
        return self._sides[key]

    def owner(self, t, side):
        found = self.sides(t, side)
        return None if len(found) == 2 else next(iter(found), side)

    def part(self, t, v, want, side):
        out = []
        for f in self.types[t]["f"]:
            at = f[3] if len(f) > 3 else side
            owner = self.owner(f[2], at)
            if owner is None:
                out.append(self.shared(f[0], f[2], v[f[1]], want, at))
            elif owner == want:
                out.append(self.field(f[0], f[2], v[f[1]]))
        return b"".join(out)

    def shared(self, tag, t, v, want, side, always=False):
        if isinstance(t, list) and t[0] == "opt":
            return b"" if v is None else self.shared(tag, t[1], v, want, side, True)
        if isinstance(t, list):
            ctag, ct, inner = self.case(t, v)
            owner = self.owner(ct, side)
            if owner is None:
                p = self.shared(ctag, ct, inner, want, side, True)
            elif owner == want:
                p = self.field(ctag, ct, inner, True)
            else:
                p = V(ctag << 3 | 2) + b"\x00"
            return V(tag << 3 | 2) + L(p)
        p = self.part(t, v, want, side)
        return V(tag << 3 | 2) + L(p) if p or always else b""

    def default(self, t):
        if isinstance(t, list):
            return {"fixed": bytes(t[1]) if t[0] == "fixed" else None, "list": [], "map": {}}.get(t[0])
        if t in INTS:
            return False if t == "bool" else 0
        if t in ("string", "bytes", "f64"):
            return {"string": "", "bytes": b"", "f64": 0.0}[t]
        return None if self.types[t]["k"] == "enum" else self.decode(t, b"")

    def read(self, t, r):
        """The inverse of `value`."""
        if isinstance(t, list) and t[0] == "opt":
            return self.read(t[1], r) if r.take(1)[0] else None
        return self.scalar(t, r, self.wire(t))

    def scalar(self, t, r, w):
        if isinstance(t, list) and t[0] == "opt":
            t = t[1]
        if w != self.wire(t):
            raise ValueError(f"wire type {w} for {t}")
        if w == 2:
            return self.decode(t, r.take(r.varint()))
        if w == 1:
            return struct.unpack("<d", r.take(8))[0]
        n = r.varint()
        if t in ("i32", "i64"):
            return (n >> 1) ^ -(n & 1)
        if t == "bool":
            return bool(n)
        if t in INTS:
            return n
        return next((name for name, tag in self.types[t]["c"].items() if tag == n), n)

    def decode(self, t, b):
        if t == "string":
            return b.decode()
        if t == "bytes":
            return bytes(b)
        r = Reader(b)
        if isinstance(t, list):
            if t[0] == "fixed":
                return bytes(b)
            if t[0] == "list":
                out = []
                while r.more():
                    out.append(self.read(t[1], r))
                return out
            if t[0] == "map":
                out = {}
                while r.more():
                    key = self.read(t[1], r)
                    out[key] = self.read(t[2], r)
                return out
            key = r.varint()
            for tag, name, ct in t[1]:
                if tag == key >> 3:
                    return {name: None if key & 7 == 3 else self.scalar(ct, r, key & 7)}
            raise ValueError(f"unknown case {key >> 3}")
        if t in self.split:
            parts = {}
            while r.more():
                key = r.varint()
                parts[key >> 3] = r.take(r.varint())
            if set(parts) != {2, 3}:
                raise ValueError(f"{t}: partitions {sorted(parts)}")
            return merge(self.unpart(t, parts[2], "r", "u"), self.unpart(t, parts[3], "u", "u"))
        fields = {f[0]: f for f in self.types[t]["f"]}
        out = {f[1]: None for f in fields.values()}
        seen = set()
        while r.more():
            key = r.varint()
            if key >> 3 not in fields:
                raise ValueError(f"{t}: unknown tag {key >> 3}")
            f = fields[key >> 3]
            seen.add(f[0])
            out[f[1]] = self.scalar(f[2], r, key & 7)
        for f in fields.values():
            if f[0] not in seen and not (isinstance(f[2], list) and f[2][0] in ("opt", "union")):
                out[f[1]] = self.default(f[2])
        return out

    def unpart(self, t, b, want, side):
        fields = {f[0]: f for f in self.types[t]["f"]}
        r, out = Reader(b), {}
        while r.more():
            key = r.varint()
            if key >> 3 not in fields:
                raise ValueError(f"{t}: unknown tag {key >> 3}")
            f = fields[key >> 3]
            at = f[3] if len(f) > 3 else side
            owner = self.owner(f[2], at)
            if owner is None:
                out[f[1]] = self.unshared(f[2], r.take(r.varint()), want, at)
            elif owner == want:
                out[f[1]] = self.scalar(f[2], r, key & 7)
            else:
                raise ValueError(f"{t}.{f[1]} in the wrong partition")
        for f in fields.values():
            if f[1] in out:
                continue
            at = f[3] if len(f) > 3 else side
            owner = self.owner(f[2], at)
            optional = isinstance(f[2], list) and f[2][0] in ("opt", "union")
            if owner is None:
                out[f[1]] = None if optional else self.unpart(f[2], b"", want, at)
            elif owner == want:
                out[f[1]] = None if optional else self.default(f[2])
        return out

    def unshared(self, t, b, want, side):
        if isinstance(t, list) and t[0] == "opt":
            t = t[1]
        if isinstance(t, str):
            return self.unpart(t, b, want, side)
        r = Reader(b)
        key = r.varint()
        for tag, name, ct in t[1]:
            if tag == key >> 3:
                owner = self.owner(ct, side)
                if owner is None:
                    return {name: self.unshared(ct, r.take(r.varint()), want, side)}
                if owner == want:
                    return {name: self.scalar(ct, r, key & 7)}
                r.take(r.varint())
                return {name: {}}
        raise ValueError(f"unknown case {key >> 3}")


def merge(a, b):
    if isinstance(a, dict) and isinstance(b, dict):
        return {k: merge(a[k], b[k]) if k in a and k in b else a.get(k, b.get(k)) for k in {**a, **b}}
    return b if a is None or a == {} else a


def dumps(value):
    """JSON for reading. Bytes are shown as hex."""
    return json.dumps(value, indent=2, default=lambda b: b.hex(), sort_keys=True)


class Tunnel:
    """One WebSocket to /tunnel, carrying length-prefixed frames."""

    def __init__(self, origin):
        url = urllib.parse.urlsplit(origin)
        port = url.port or (443 if url.scheme == "https" else 80)
        raw = socket.create_connection((url.hostname, port), timeout=60)
        if url.scheme == "https":
            raw = ssl.create_default_context().wrap_socket(raw, server_hostname=url.hostname)
        self.sock, self.buffer, self.frames = raw, b"", b""
        key = base64.b64encode(os.urandom(16)).decode()
        self.sock.sendall((
            f"GET /tunnel HTTP/1.1\r\nHost: {url.netloc}\r\nOrigin: {url.scheme}://{url.netloc}\r\n"
            f"Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n"
            "Sec-WebSocket-Version: 13\r\n\r\n").encode())
        head = b""
        while b"\r\n\r\n" not in head:
            head += self._recv()
        head, self.buffer = head.split(b"\r\n\r\n", 1)
        if b" 101 " not in head.split(b"\r\n")[0]:
            raise ConnectionError(head.split(b"\r\n")[0].decode())

    def _recv(self):
        data = self.sock.recv(65536)
        if not data:
            raise ConnectionError("the primary closed the tunnel")
        return data

    def _take(self, n):
        while len(self.buffer) < n:
            self.buffer += self._recv()
        out, self.buffer = self.buffer[:n], self.buffer[n:]
        return out

    def _message(self, opcode, data):
        mask = os.urandom(4)
        size = len(data)
        head = bytes([0x80 | opcode]) + (
            bytes([0x80 | size]) if size < 126 else
            bytes([0x80 | 126]) + struct.pack(">H", size) if size < 65536 else
            bytes([0x80 | 127]) + struct.pack(">Q", size))
        self.sock.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    def send(self, frame):
        packet = struct.pack(">I", len(frame)) + frame
        for at in range(0, len(packet), CHUNK):
            self._message(2, packet[at:at + CHUNK])

    def receive(self):
        """The next frame, without its length prefix."""
        while len(self.frames) < 4 or len(self.frames) < 4 + struct.unpack(">I", self.frames[:4])[0]:
            first, size = self._take(2)
            size &= 0x7F
            if size == 126:
                size = struct.unpack(">H", self._take(2))[0]
            elif size == 127:
                size = struct.unpack(">Q", self._take(8))[0]
            data = self._take(size)
            if first & 0x0F == 9:
                self._message(10, data)
            elif first & 0x0F == 8:
                raise ConnectionError("the primary closed the tunnel")
            elif first & 0x0F in (0, 2):
                self.frames += data
        size = struct.unpack(">I", self.frames[:4])[0]
        frame, self.frames = self.frames[4:4 + size], self.frames[4 + size:]
        return frame

    def close(self):
        self.sock.close()


class Entity:
    """One version of an entity as the state shows it. Change `value`, then `Client.update`."""

    def __init__(self, kind, id, version, value, path):
        self.kind, self.id, self.version, self.value, self.path = kind, id, version, value, path

    def __repr__(self):
        return f"{self.kind} {self.id} v{self.version}"


class State:
    """The visible state at one block. `core` and `reported` map a path to a leaf."""

    def __init__(self, schema):
        self.schema, self.core, self.reported, self.block_seq = schema, {}, {}, None

    def apply(self, message):
        """Apply one ViewerMessage of StateSnapshot or SubscribeState."""
        frame = message.get("block")
        if not frame:
            return
        self.block_seq = frame["block"]["block_seq"]
        for name, leaves in (("core", self.core), ("reported", self.reported)):
            for change in (frame[name] or {"changes": []})["changes"]:
                path = tuple(change["path"])
                if change["leaf"]:
                    leaves[path] = change["leaf"]["value"]
                else:
                    for p in [p for p in leaves if p[:len(path)] == path]:
                        del leaves[p]

    def name(self, path, tree="core"):
        """A readable form of a path, such as spaces/3/deployments/35/versions/248."""
        out, node, at = [], self.schema["tree"][tree], 0
        while at < len(path) and node and str(path[at]) in node:
            entry = node[str(path[at])]
            out.append(entry["name"])
            at += 1
            if entry.get("list") and at < len(path):
                out.append(str(path[at]))
                at += 1
            node = entry.get("children")
        return "/".join(out + [str(p) for p in path[at:]])

    def entities(self, kind):
        """The latest visible version of every entity of a kind, by id."""
        out = {}
        for path, leaf in self.core.items():
            (label, wrapper), = leaf.items()
            if label not in (kind + "Wrapper", "Optional" + kind + "Wrapper", kind + "ViewWrapper"):
                continue
            value, version = wrapper["value"], wrapper["metadata"]["authorship"]["version"]
            if value is None:
                continue
            key = self.schema["entities"][kind]["key"]
            record = value["asset"] if label == "AssetViewWrapper" else value
            id = record[key] if key else 1
            if id not in out or out[id].version < version:
                out[id] = Entity(kind, id, version, value, path)
        return out

    def get(self, kind, id):
        return self.entities(kind)[id]

    def instances(self, deployment_id):
        """The instances of a deployment with the last status each one reported, by instance id."""
        out = {}
        for id, e in self.entities("Instance").items():
            if e.value["deployment"]["deployment_id"] == deployment_id:
                found = [(p[-1], leaf["InstanceStatus"]) for p, leaf in self.reported.items()
                         if "InstanceStatus" in leaf and p[5] == id]
                out[id] = (e.value, max(found, key=lambda v: v[0])[1] if found else None)
        return out


class Client:
    def __init__(self, origin, directory=None):
        url = urllib.parse.urlsplit(origin)
        self.origin = f"{url.scheme}://{url.netloc}"
        self.dir = pathlib.Path(directory or os.environ.get("OPENDEPLOY_DIR")
                                or pathlib.Path.home() / ".opendeploy" / url.netloc.replace(":", "_"))
        self.dir.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.schema = self._schema()
        self.codec = Codec(self.schema)
        self.tunnel, self.exchange, self.session = None, -1, None

    def _schema(self):
        beside = pathlib.Path(__file__).with_name("schema.json")
        kept = beside if beside.exists() else self.dir / "schema.json"
        if not kept.exists():
            with urllib.request.urlopen(self.origin + "/agent/schema.json", timeout=60) as reply:
                kept.write_bytes(reply.read())
        return json.loads(kept.read_text())

    def keep(self, name, data):
        path = self.dir / name
        path.touch(mode=0o600)
        path.chmod(0o600)
        path.write_bytes(data)

    def kept(self, name):
        return (self.dir / name).read_bytes()

    def open(self, operation, value=None, message="Request"):
        """Send the first message of an operation. Returns the exchange id."""
        if self.tunnel is None:
            self.tunnel = Tunnel(self.origin)
        self.exchange += 2
        self.send(operation, self.exchange, value, message)
        return self.exchange

    def send(self, operation, exchange, value=None, message="Request"):
        op = self.schema["operations"][operation]
        tag, t = op["messages"][message]
        body = self.codec.field(tag, t, self.codec.default(t) if value is None else value, True)
        self.tunnel.send(V(exchange) + V(op["id"]) + L(body))

    def next(self, operation, exchange):
        """The next message of an exchange, as (name, value)."""
        op = self.schema["operations"][operation]
        while True:
            r = Reader(self.tunnel.receive())
            if r.varint() != exchange or r.varint() != op["id"]:
                continue
            body = Reader(r.take(r.varint()))
            key = body.varint()
            for name, (tag, t) in op["messages"].items():
                if tag == key >> 3:
                    return name, self.codec.scalar(t, body, key & 7)
            raise ValueError(f"{operation}: unknown message {key >> 3}")

    def call(self, operation, value=None):
        """One request and its one reply. Raises Refused on a refusal."""
        return self.reply(operation, self.open(operation, value))

    def reply(self, operation, exchange):
        """The next message of an exchange. Raises Refused on Refused or Failed."""
        name, reply = self.next(operation, exchange)
        if name in ("Refused", "Failed"):
            raise Refused(operation, reply, self.laws(reply))
        return reply

    def laws(self, value):
        """The names of the laws a refusal states."""
        out = []
        if isinstance(value, dict):
            if {"module", "owner", "owner_n", "level", "n"} <= set(value):
                key = "{module}/{owner}/{owner_n}/{level}/{n}".format(**value)
                out.append(self.schema["laws"].get(key, key))
            for inner in value.values():
                out += self.laws(inner)
        elif isinstance(value, list):
            for inner in value:
                out += self.laws(inner)
        return out

    def request(self, link):
        """Spend one use of the link and return the approval code."""
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        private = Ed25519PrivateKey.generate()
        public = private.public_key().public_bytes_raw()
        encoded = link.removeprefix("ai_")
        if encoded == link or len(encoded) != 107:
            raise ValueError("expected a signed agent invitation")
        material = base64.b64decode(encoded + "=", altchars=b"-_", validate=True)
        invite = int.from_bytes(material[32:40], "big")
        key_id = int.from_bytes(material[40:48], "big")
        if not invite or not key_id or base64.urlsafe_b64encode(material) != (encoded + "=").encode():
            raise ValueError("invalid agent invitation")
        cluster = material[:32]
        issuer = Ed25519PrivateKey.from_private_bytes(material[48:])
        intent = {"invite": invite, "key_id": key_id, "signing_key": public,
                  "author_time": int(time.time() * 1000), "nonce": os.urandom(8)}
        message = b"OpenDeploy/agent-request/v1" + cluster + self.codec.payload("protocols.AgentAccessIntent", intent)
        reply = self.call("RequestAgentSession", {"intent": intent, "signature": issuer.sign(message)})
        self.keep("pending-cluster", cluster)
        (self.dir / "pending-approval").unlink(missing_ok=True)
        self.keep("pending-key", private.private_bytes_raw())
        self.keep("pending-token", reply["credential"]["secret"])
        self.keep("pickup", reply["pickup_secret"])
        return reply["approval_code"]

    def _proposal(self, operation, owner, now, mutations, cluster, key_id, private, heads=None):
        header = {
            "author_kind": "Agent", "author": owner, "session": None,
            "author_time": now, "operation_id": self.schema["operations"][operation]["id"],
            "nonce": os.urandom(8),
        }
        context = None
        if heads:
            previous = hashlib.sha256(b"OpenDeploy/predecessors/v1" + cluster)
            for scope, history in sorted(heads.items()):
                if not isinstance(history, bytes) or len(history) != 32:
                    raise ValueError("expected a 32-byte authorisation history")
                previous.update(scope.to_bytes(8, "big") + history)
            context = previous.digest()
        write = {"header": header, "mutations": mutations, "signature": None,
                 "signing_context_hint": context}
        if operation == "RevokeAgentSession":
            return write

        def digest(value):
            return hashlib.sha256(value).digest()

        # Ordinary proposals in §12. The Python client does not prepare secrets.
        encoded = self.codec.payload
        # EventHeader carries the nonce even when all eight bytes are zero.
        event_header = encoded("protocols.ProposalHeader", header)
        if header["nonce"] == bytes(8):
            event_header += self.codec.field(6, "bytes", header["nonce"])
        signed_context = bytes(2) if context is None else b"\x00\x01" + context
        message = (b"OpenDeploy/authored-write/v3" + cluster + key_id.to_bytes(8, "big")
                   + digest(event_header)
                   + signed_context + len(mutations).to_bytes(4, "big"))
        split = {e["id"] for e in self.schema["entities"].values() if e["split"]}
        for mutation in mutations:
            h = mutation["header"]
            payload = mutation["body"]["payload"]
            if payload is not None and h["entity_type"] in split:
                r = Reader(payload)
                hidden = self.codec.scalar("bytes", r, r.varint() & 7)
                visible = self.codec.scalar("bytes", r, r.varint() & 7)
                body = digest(b"OpenDeploy/parts/v2" + digest(b"\x0a" + L(visible)) + digest(hidden))
            else:
                body = digest(b"" if payload is None else b"\x0a" + L(payload))
            message += digest(digest(encoded("block.MutationHeader", h)) + body)
        signature = private.sign(digest(message))
        write["signature"] = b"\x08" + V(key_id) + b"\x12" + L(b"\x0a" + L(b"\x0a" + L(signature)))
        return write

    def _activation(self, offer):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        private = Ed25519PrivateKey.from_private_bytes(self.kept("pending-key"))
        key = offer["pending_key"]
        if (not key or key["status"] != "AwaitingCollection"
                or not 0 < key["lifetime"] <= 21_600_000
                or not key["id"] or not key["user_id"]
                or not key["user_key_id"] or offer["cluster"] != self.kept("pending-cluster")
                or key["public_key"] != private.public_key().public_bytes_raw()):
            raise ValueError("approval does not match the requested key")
        change = self.mutation("Update", "AgentSigningKey", dict(key, status="Active"), key["id"], 2)
        write = self._proposal("CollectAgentSession", key["user_id"], offer["issued_at"],
                               [change], offer["cluster"], key["id"], private)
        self.keep("pending-approval", self.codec.payload("protocols.AgentPickup", offer))
        return write

    def collect(self, wait=600):
        """Activate the key and read credential. Resume only after collection succeeds."""
        pickup = self.kept("pickup")
        token = self.kept("pending-token")
        until = time.time() + wait
        activation = None
        while True:
            try:
                reply = self.call("CollectAgentSession", {"pickup_secret": pickup, "activation": activation})
            except Refused as refusal:
                # A previous activation may have committed before its reply was lost.
                if refusal.value["reason"] != "Denied" or not (self.dir / "pending-approval").exists():
                    raise
                try:
                    session = self.call("ResumeSession", {"secret": token})
                except Refused:
                    raise refusal from None
                break
            if reply["status"] == "Active":
                session = self.call("ResumeSession", {"secret": token})
                break
            if reply["status"] == "Approved" and activation is None:
                activation = self._activation(reply)
                continue
            if reply["status"] != "Pending" or activation is not None:
                raise Refused("CollectAgentSession", reply["status"])
            if time.time() > until:
                raise TimeoutError("the request is still pending")
            time.sleep(3)
        offer = self.codec.decode("protocols.AgentPickup", self.kept("pending-approval"))
        if (session["kind"] != "Agent" or session["cluster"] != offer["cluster"]
                or session["principal_id"] != offer["pending_key"]["user_id"]):
            raise ValueError("resumed session does not match the approval")
        for name in ("approval", "key", "token"):
            (self.dir / ("pending-" + name)).replace(self.dir / name)
        (self.dir / "pending-cluster").unlink(missing_ok=True)
        (self.dir / "pickup").unlink(missing_ok=True)
        self.session = session
        return self

    def resume(self):
        """Authenticate this tunnel with the kept credential."""
        self.session = self.call("ResumeSession", {"secret": self.kept("token")})
        return self

    def state(self):
        """The visible state now."""
        state = State(self.schema)
        state.apply(self.call("StateSnapshot"))
        return state

    def follow(self):
        """Yield the state after the snapshot and after each update. Stop by closing the client."""
        state, exchange = State(self.schema), self.open("SubscribeState")
        while True:
            name, value = self.next("SubscribeState", exchange)
            if name == "Refused":
                raise Refused("SubscribeState", value)
            if name == "Stopped":
                return
            state.apply({"block": value} if name == "Snapshot" else value)
            if name != "Sidecars":
                yield state

    def input_digest(self, source):
        """Digest of a deployment's exact Nix or remote image input."""
        fields = self.codec.types["core.Deployment.ContainerSpec.Container"]["f"]
        kind = next(t for _, name, t in fields if name == "source")
        return hashlib.sha256(self.codec.payload(kind, source)).digest()

    def write(self, mutations, *, heads=None):
        """For authority changes supply the reviewed {scope: history} predecessors."""
        return self._write("EntityWrites", mutations, heads)

    def _write(self, operation, mutations, heads=None):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        private = Ed25519PrivateKey.from_private_bytes(self.kept("key"))
        offer = self.codec.decode("protocols.AgentPickup", self.kept("approval"))
        key = offer["pending_key"]
        if (self.session["kind"] != "Agent" or self.session["cluster"] != offer["cluster"]
                or self.session["principal_id"] != key["user_id"]
                or private.public_key().public_bytes_raw() != key["public_key"]):
            raise ValueError("signing key and connection do not match")
        write = self._proposal(operation, key["user_id"], int(time.time() * 1000),
                               mutations, offer["cluster"], key["id"], private, heads)
        return self.call(operation, write)

    def rotate_custodial_keys(self, scope):
        """Reserve the next epoch of a scope: a space number, "ingress" or "leader"."""
        kind = {"ingress": {"IngressScope": {}}, "leader": {"LeaderScope": {}}}.get(scope) or {"SpaceScope": {"id": scope}}
        scope = {"kind": kind}
        context = self.call("CustodialKey", {"scope": scope})
        key = context["key"]
        if context["cluster"] != self.session["cluster"] or key["scope"] != scope:
            raise ValueError("custodial key belongs to a different cluster or scope")
        if "Established" not in key["state"] or not 0 < key["epoch"] < 2**64 - 1:
            raise ValueError("no successor epoch available")
        pending = dict(id=0, scope=scope, epoch=key["epoch"] + 1, state={"Pending": {}})
        return self._write("RotateCustodialKeys", [self.mutation("Create", "CustodialKey", pending)])

    def revoke_signing_key(self):
        """Revoke the key activated at collection. Keep the read session."""
        offer = self.codec.decode("protocols.AgentPickup", self.kept("approval"))
        key = offer["pending_key"]
        # The only path to Active is approval (v1) followed by collection (v2).
        change = self.mutation("Update", "AgentSigningKey", dict(key, status="Revoked"), key["id"], 3)
        return self._write("RevokeAgentSigningKey", [change])

    def revoke_session(self):
        """Close this agent's read session without requiring a signing key."""
        s = self.session
        if s["kind"] != "Agent":
            raise ValueError("expected an agent session")
        row = self.state().get("AgentSession", s["session_id"])
        change = self.mutation("Update", row.kind, dict(row.value, status="Revoked"), row.id, row.version + 1)
        op = "RevokeAgentSession"
        write = self._proposal(op, s["principal_id"], int(time.time() * 1000),
                               [change], s["cluster"], None, None)
        receipt = self.call(op, write)
        self.close()
        self.session = None
        return receipt

    def mutation(self, kind, entity, value=None, id=0, version=1):
        """kind is Create, Update or Delete. An update states the next version."""
        if entity == "Secret" and kind != "Delete":
            raise ValueError("use SecretValue for content or update SecretPlacement for a rename")
        e = self.schema["entities"][entity]
        return {
            "header": {"kind": kind, "entity_type": e["id"], "entity_id": id, "version": version, "source_id": 0},
            "body": {"payload": None if kind == "Delete" else self.codec.payload(e["type"], value)},
        }

    def download(self, asset_id, version, path):
        """Write one version of an asset to a file. Returns its size in bytes."""
        exchange = self.open("DownloadAsset", {"asset_id": asset_id, "version": version})
        ticket = self.reply("DownloadAsset", exchange)
        request = urllib.request.Request(self.origin + "/transfer", headers={"Authorization": "Bearer " + ticket["token"]})
        with urllib.request.urlopen(request, timeout=600) as reply, open(path, "wb") as out:
            while chunk := reply.read(1 << 20):
                out.write(chunk)
        self.reply("DownloadAsset", exchange)
        return ticket["size_bytes"]

    def update(self, entity):
        """Write the changed value of an Entity as its next version."""
        return self.write([self.mutation("Update", entity.kind, entity.value, entity.id, entity.version + 1)])

    def close(self):
        if self.tunnel:
            self.tunnel.close()
            self.tunnel = None


def main(argv):
    if len(argv) < 2:
        raise SystemExit(__doc__)
    command, target = argv[0], argv[1]
    client = Client(target)
    if command == "request":
        link = urllib.parse.parse_qs(urllib.parse.urlsplit(target).fragment)["invite"][0]
        print("Approval code:", client.request(link))
    elif command == "collect":
        s = client.collect().session
        print(f"Session {s['session_id']} of kind {s['kind']}, expires at {s['expires_at']} ms")
    elif command == "list":
        for id, e in sorted(client.resume().state().entities(argv[2]).items()):
            print(id, f"v{e.version}", e.value.get("name", ""))
    elif command == "get":
        print(dumps(client.resume().state().get(argv[2], int(argv[3])).value))
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])

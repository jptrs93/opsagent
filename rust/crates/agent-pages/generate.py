"""bunait inspect datamodel | python3 rust/crates/agent-pages/generate.py

Writes `pages/schema.json`, which `pages/opendeploy.py` loads, and
`src/reference.rs`, the description of each type and operation. See the
README of this crate.
"""
import importlib.util
import json
import pathlib
import re
import subprocess
import sys
import textwrap

CRATE = pathlib.Path(__file__).resolve().parent
ALIAS = {"entities/core": "core", "entities/reported": "reported"}
SKIP_MODULES = {"proposed"}
# Types many operations answer with. As an entity, each is named on the page
# of another and described on its own.
LINKED = {"BlockFrame", "OperationError", "ViewerMessage"}


class Model:
    def __init__(self, docs):
        self.defs, self.module, self.members = {}, {}, {}
        self.docs = [d for d in docs if d["module"] not in SKIP_MODULES]
        for doc in self.docs:
            alias = ALIAS.get(doc["module"], doc["module"])
            for d in doc["definitions"]:
                self.defs[d["id"]] = d
                self.module[d["id"]] = alias
                if d["body"]["kind"] == "Record":
                    for m in d["body"]["members"]:
                        self.members[m["id"]] = m
        self.types, self.names = {}, {}

    def name(self, d):
        return f"{self.module[d['id']]}.{d['name']}"

    def label(self, ty):
        """The name of a union case, or of the argument of a wrapper."""
        kind, v = ty["kind"], ty.get("value")
        if kind == "Optional":
            return "Optional" + self.label(v)
        if kind == "Named":
            return self.defs[v["target"]]["name"].split(".")[-1]
        if kind == "Key":
            owner, field = v["name"].split(".")[-2:]
            return owner + field[0].upper() + field[1:]
        if kind == "Primitive":
            return v
        if kind == "List":
            return self.label(v) + "List"
        return kind

    def ty(self, ty):
        kind, v = ty["kind"], ty.get("value")
        if kind == "Primitive":
            return v
        if kind == "Array":
            assert v["inner"] == {"kind": "Primitive", "value": "u8"}, v
            return ["fixed", v["length"]]
        if kind == "List":
            return "bytes" if v == {"kind": "Primitive", "value": "u8"} else ["list", self.ty(v)]
        if kind == "Optional":
            return ["opt", self.ty(v)]
        if kind == "Map":
            return ["map", self.ty(v["key"]), self.ty(v["value"])]
        if kind == "Leaf":
            return self.ty(v)
        if kind == "Key":
            return self.ty(self.members[v["target"]]["ty"])
        if kind == "Union":
            cases, seen = [], set()
            for alt in v["alternatives"]:
                label = self.label(alt["ty"])
                if label in seen:
                    label = f"{label}{alt['tag']}"
                seen.add(label)
                cases.append([alt["tag"], label, self.ty(alt["ty"])])
            return ["union", cases]
        if kind == "Named":
            d = self.defs[v["target"]]
            if d["body"]["kind"] == "Scalar":
                return d["body"]["members"]
            return self.define(d)
        raise ValueError(kind)

    def define(self, d):
        name = self.name(d)
        if name in self.types:
            assert self.names[name] == d["id"], name
            return name
        self.names[name] = d["id"]
        body = d["body"]
        if body["kind"] == "Enum":
            self.types[name] = {"k": "enum", "c": {m["name"]: m["tag"] for m in body["members"]}}
        elif body["kind"] == "Record":
            self.types[name] = out = {"k": "record", "f": []}
            for m in sorted(body["members"], key=lambda m: m["tag"]):
                field = [m["tag"], m["name"], self.ty(m["ty"])]
                side = "r" if m["metadata"].get("redact") else "u" if m["metadata"].get("unredact") else ""
                if side:
                    field.append(side)
                out["f"].append(field)
        else:
            raise ValueError(f"{name}: {body['kind']}")
        return name

    def splits(self, ty, side="u", seen=()):
        """Whether a field of the type sits in the redacted partition."""
        if isinstance(ty, str):
            t = self.types.get(ty)
            if not t or t["k"] != "record" or ty in seen:
                return False
            return any((f[3] if len(f) > 3 else side) == "r" or self.splits(f[2], f[3] if len(f) > 3 else side, seen + (ty,))
                       for f in t["f"])
        if ty[0] == "opt":
            return self.splits(ty[1], side, seen)
        if ty[0] == "union":
            return any(self.splits(c[2], side, seen) for c in ty[1])
        return False


def laws(model):
    """The name of each law by the identity a refusal states."""
    out, groups, tags = {}, {}, {doc["module"]: doc["module_tag"] for doc in model.docs}
    for doc in model.docs:
        for d in doc["definitions"]:
            kind = d["body"]["kind"]
            if kind == "LawGroup":
                groups[d["id"]] = d
            owner = ("Root" if d.get("root") else "Mat" if d.get("mat") else
                     kind if kind in ("Scalar", "Enum") else "Child")
            for law in d.get("laws", []):
                if "tag" in d:
                    out[f"{doc['module_tag']}/{owner}/{d['tag']}/{law['level']}/{law['tag']}"] = f"{d['name']}.{law['name']}"
    for doc in model.docs:
        for d in doc["definitions"]:
            if d["body"]["kind"] == "Law":
                group = groups[d["law_group"]]
                out[f"{doc['module_tag']}/Group/{group['law_tag']}/{d['level']}/{d['law_tag']}"] = d["name"]
    return out


def tree(model, d):
    """The paths of a viewer tree: a tag, then an element id for a list."""
    out = {}
    for m in d["body"]["members"]:
        ty, entry = m["ty"], {"name": m["name"]}
        if ty["kind"] == "List":
            entry["list"], ty = True, ty["value"]
        if ty["kind"] == "Leaf":
            entry["leaf"] = model.label(ty["value"])
        else:
            entry["children"] = tree(model, model.defs[ty["value"]["target"]])
        out[str(m["tag"])] = entry
    return out


def short(model, name):
    return model.short[name]


def render_type(model, ty):
    if isinstance(ty, str):
        return short(model, ty) if ty in model.types else ty
    if ty[0] == "fixed":
        return f"[{ty[1]}]u8"
    if ty[0] == "list":
        return "[]" + render_type(model, ty[1])
    if ty[0] == "opt":
        return "?" + render_type(model, ty[1])
    if ty[0] == "map":
        return f"map<{render_type(model, ty[1])}, {render_type(model, ty[2])}>"
    return "oneof { " + " | ".join(f"{label}@{tag}: {render_type(model, t)}" for tag, label, t in ty[1]) + " }"


def holds(model, ty, out):
    """The types a type names directly."""
    if isinstance(ty, str):
        if ty in model.types and short(model, ty) not in out:
            out.append(short(model, ty))
    elif ty[0] == "union":
        for c in ty[1]:
            holds(model, c[2], out)
    elif ty[0] in ("list", "opt"):
        holds(model, ty[1], out)
    elif ty[0] == "map":
        holds(model, ty[1], out)
        holds(model, ty[2], out)
    return out


def comment(docs, indent=""):
    return [f"{indent}// {line}".rstrip() for line in docs.splitlines()]


def render_laws(laws, indent):
    lines = []
    for law in laws:
        rule = law["rule"]
        head = f"law {law['name']} ({law['level']})"
        lines += prose(rule["value"], indent, head + ": ") if rule["kind"] == "Prose" else [indent + head]
    return lines


def render(model, name):
    t, d = model.types[name], model.defs[model.names[name]]
    lines = [] if d.get("origin") else comment(d["docs"])
    if t["k"] == "enum":
        lines.append(f"enum {short(model, name)} {{ " + ", ".join(f"{n}={v}" for n, v in t["c"].items()) + " }")
    else:
        lines.append(f"type {short(model, name)} {{")
        by_tag = {m["tag"]: m for m in d["body"]["members"]}
        for f in t["f"]:
            note = {"r": "  [redacted partition]", "u": "  [unredacted partition]"}.get(f[3] if len(f) > 3 else "", "")
            lines += comment(by_tag[f[0]]["docs"], "    ")
            lines.append(f"    {f[1]}@{f[0]}: {render_type(model, f[2])}{note}")
        lines += render_laws(d.get("laws", []), "    ")
        lines.append("}")
    return "\n".join(lines) + "\n"


class Fixed:
    def __init__(self, n):
        self.n = n

    def __repr__(self):
        return f"bytes({self.n})"


def sample(model, ty):
    """A value of the type as the Python module takes it, with nothing set."""
    if isinstance(ty, str):
        if ty in model.types:
            t = model.types[ty]
            if t["k"] == "enum":
                return next(iter(t["c"]))
            return {f[1]: sample(model, f[2]) for f in t["f"]}
        return {"bool": False, "string": "", "bytes": b"", "f64": 0.0}.get(ty, 0)
    if ty[0] == "union":
        return {ty[1][0][1]: sample(model, ty[1][0][2])}
    return {"fixed": Fixed(ty[1]), "list": [], "map": {}, "opt": None}[ty[0]]


def literal(value, indent):
    """Python source of a sample, one field to a line where a line would be long."""
    if isinstance(value, dict):
        flat = "{" + ", ".join(f"{json.dumps(k)}: {literal(v, 0)}" for k, v in value.items()) + "}"
        if "\n" in flat or len(flat) + indent > 84:
            pad = " " * (indent + 4)
            return ("{\n" + "".join(f"{pad}{json.dumps(k)}: {literal(v, indent + 4)},\n" for k, v in value.items())
                    + " " * indent + "}")
        return flat
    return json.dumps(value) if isinstance(value, str) else repr(value)


def prose(text, indent, first=""):
    return textwrap.wrap(first + " ".join(text.split()), 78, initial_indent=indent,
                         subsequent_indent=indent + ("    " if first else ""))


def plain(value):
    if isinstance(value, dict):
        return {k: plain(v) for k, v in value.items()}
    return bytes(value.n) if isinstance(value, Fixed) else value


def python(model, codec, op):
    """How the Python module runs the operation."""
    name, messages = op["name"], {m["name"]: m for m in op["messages"]}
    first, = (t for t in op["transitions"] if t["from"] == "start")
    ty = model.ty(messages[first["message"]]["ty"])
    value = sample(model, ty)
    codec.field(messages[first["message"]]["tag"], ty, plain(value), True)
    if name == "CheckSignedLink":
        return [
            "    # The browser proves possession of the copy key before requesting",
            "    # a recovery profile. The link's private seed stays in the browser.",
        ]
    if name == "RequestAgentSession":
        return ["    print(c.request(link))", "    # Show the approval code to the owner. The module saves the private key and credential."]
    if name == "CollectAgentSession":
        return ["    c.collect()", "    # Poll for approval, activate the key and resume the session."]
    if name == "RotateCustodialKeys":
        return ["    c.rotate_custodial_keys(scope)", "    # Requires delegated custody.rotate. The scope is a space number, \"ingress\" or \"leader\". The receipt confirms reservation."]
    if name == "RevokeAgentSession":
        return ["    c.revoke_session()", "    # Closes this read session. The signing key is independent."]
    if name == "RevokeAgentSigningKey":
        return ["    c.revoke_signing_key()", "    # Revoke the collected key while the connection is still authenticated."]
    empty = value == {}
    text = literal(value, 4)
    one = (first["message"] == "Request" and all(t["sender"] == "server" and t["to"] == "end"
                                                   for t in op["transitions"] if t is not first))
    if one:
        call = [f'reply = c.call("{name}")' if empty else f'reply = c.call("{name}", {text})']
        after = ["Refused or Failed raises od.Refused."]
    else:
        args = "" if empty else f", {text}"
        named = "" if first["message"] == "Request" else f', message="{first["message"]}"'
        call = [f'exchange = c.open("{name}"{args}{named})', f'message, value = c.next("{name}", exchange)']
        after = ["c.next gives one message of the sequence at a time, as its name and value."]
        later = sorted({t["message"] for t in op["transitions"] if t["sender"] == "client" and t is not first})
        after += [f'c.send("{name}", exchange, value, message="{m}") sends {m}.' for m in later]
    return ["    " + line for line in call + ["# " + line for line in after]]


def operation(model, codec, op, number):
    messages = {m["name"]: m for m in op["messages"]}
    lines = [f"{op['name']}: operation {op['tag']}, {number} in a frame", ""]
    if op["docs"]:
        lines += prose(op["docs"], "") + [""]
    lines.append("Sequence: the state, who sends, the message, the state after")
    rows = []
    for t in op["transitions"]:
        m = messages[t["message"]]
        rows.append((t["from"], "you" if t["sender"] == "client" else "primary",
                     f"{m['name']}@{m['tag']}: {render_type(model, model.ty(m['ty']))}", t["to"]))
    widths = [max(len(r[i]) for r in rows) for i in range(3)]
    lines += ["    " + "  ".join(c.ljust(w) for c, w in zip(r, widths)) + "  " + r[3] for r in rows]
    for m in op["messages"]:
        if m["docs"]:
            lines += prose(m["docs"], "    ", m["name"] + ": ")
    if op.get("laws"):
        lines += ["", "Rules"]
        for law in op["laws"]:
            rule = law["rule"]
            assert rule["kind"] == "Prose", (op["name"], law["name"])
            lines += prose(rule["value"], "    ", f"{law['name']} ({law['level']}): ")
    lines += ["", "With the Python module"] + python(model, codec, op)
    held = []
    for m in op["messages"]:
        holds(model, model.ty(m["ty"]), held)
    return "\n".join(lines) + "\n", held


def raw(text):
    assert '"####' not in text
    return f'r####"{text}"####'


def names(items):
    return "&[" + ", ".join(json.dumps(n) for n in items) + "]"


def main():
    model = Model(json.load(sys.stdin))
    entities, operations, trees, pages = {}, {}, {}, []
    for doc in model.docs:
        for d in doc["definitions"]:
            if d.get("root") and doc["module"] in ALIAS:
                key = next((m["name"] for m in d["body"]["members"] if m["metadata"].get("key")), None)
                entities[d["name"]] = {"id": d["tag"], "type": model.define(d), "key": key}
            if d["name"] in ("ViewerCore", "ViewerReported"):
                trees["core" if d["name"] == "ViewerCore" else "reported"] = tree(model, d)
        for p in doc.get("protocols", []):
            if p["name"] != "Client":
                continue
            for op in p["operations"]:
                operations[op["name"]] = {
                    "id": p["partition"] * 65536 + op["tag"],
                    "messages": {m["name"]: [m["tag"], model.ty(m["ty"])] for m in op["messages"]},
                    "client": sorted({t["message"] for t in op["transitions"] if t["sender"] == "client"}),
                }
                pages.append(op)
    for e in entities.values():
        e["split"] = model.splits(e["type"])
    schema = {"types": model.types, "entities": entities, "operations": operations, "tree": trees,
              "laws": laws(model)}
    (CRATE / "pages" / "schema.json").write_text(json.dumps(schema, separators=(",", ":"), sort_keys=True) + "\n")

    counts = {}
    for name in model.types:
        counts.setdefault(name.split(".", 1)[1], []).append(name)
    model.short = {name: (rest if len(counts[rest]) == 1 else name)
                   for name in model.types for rest in [name.split(".", 1)[1]]}
    spec = importlib.util.spec_from_file_location("opendeploy", CRATE / "pages" / "opendeploy.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    codec = module.Codec(schema)

    root = {e["type"]: (name, e) for name, e in entities.items()}
    out = ["// @generated from datamodel by agent-pages/generate.py. Do not edit.",
           "use crate::{Operation, Type};", "", "pub(crate) const TYPES: &[Type] = &["]
    for name in sorted(model.types, key=lambda n: short(model, n)):
        t, held = model.types[name], []
        for f in t.get("f", []):
            holds(model, f[2], held)
        entity = root.get(name)
        assert not entity or entity[0] == short(model, name), name
        out.append(f"Type {{ name: {json.dumps(short(model, name))}, "
                   f"entity: {'Some(%d)' % entity[1]['id'] if entity else 'None'}, "
                   f"linked: {'true' if entity or short(model, name) in LINKED else 'false'}, "
                   f"split: {'true' if entity and entity[1]['split'] else 'false'}, "
                   f"text: {raw(render(model, name))}, holds: {names(held)} }},")
    out += ["];", "", "pub(crate) const OPERATIONS: &[Operation] = &["]
    index = ["Operations, each at /agent/operation/<name>.txt or <number>.txt", ""]
    for op in sorted(pages, key=lambda op: op["tag"]):
        text, held = operation(model, codec, op, operations[op["name"]]["id"])
        assert op["docs"], f"{op['name']} has no description"
        summary = re.split(r"(?<=\.)\s", " ".join(op["docs"].split()), maxsplit=1)[0]
        index += textwrap.wrap(f"{op['tag']:>3}  {op['name']:<21} {summary}", 78, initial_indent="    ",
                               subsequent_indent=" " * 31)
        out.append(f"Operation {{ name: {json.dumps(op['name'])}, number: {op['tag']}, "
                   f"text: {raw(text)}, holds: {names(held)} }},")
    index += ["", "Entities, each at /agent/type/<name>.txt or <number>.txt", ""]
    cells = [f"{e['id']:>2} {name}" for name, e in sorted(entities.items(), key=lambda i: i[1]["id"])]
    index += ["    " + "".join(cell.ljust(26) for cell in cells[i:i + 3]).rstrip() for i in range(0, len(cells), 3)]
    out += ["];", "", f"pub(crate) const INDEX: &str = {raw(chr(10).join(index) + chr(10))};"]
    path = CRATE / "src" / "reference.rs"
    path.write_text("\n".join(out) + "\n")
    subprocess.run(["rustfmt", "--edition", "2024", path], cwd=path.parent, check=True)
    print(f"{len(model.types)} types, {len(entities)} entities, {len(operations)} operations")


if __name__ == "__main__":
    main()

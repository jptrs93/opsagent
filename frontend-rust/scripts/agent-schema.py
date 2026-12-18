#!/usr/bin/env python3
"""Write the type files an agent reads from the primary.

Input is the output of `e2e inspect datamodel`. Output is
`public/agent/schema.json`, which `opendeploy.py` loads, and one readable
file for each entity under `public/agent/types/`. See the README of this
directory's parent for when to run it.
"""
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / "frontend-rust" / "public" / "agent"
ALIAS = {"entities/core": "core", "entities/reported": "reported"}
SKIP_MODULES = {"proposed"}


def load():
    tool = ROOT.parent / "e2edesign" / "target" / "debug" / "e2e"
    if len(sys.argv) > 1:
        return json.loads(pathlib.Path(sys.argv[1]).read_text())
    return json.loads(subprocess.run([str(tool), "inspect", str(ROOT / "datamodel")],
                                     check=True, capture_output=True, text=True).stdout)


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


def render_type(model, ty):
    if isinstance(ty, str):
        return ty.split(".", 1)[1] if ty in model.types else ty
    if ty[0] == "fixed":
        return f"[{ty[1]}]u8"
    if ty[0] == "list":
        return "[]" + render_type(model, ty[1])
    if ty[0] == "opt":
        return "?" + render_type(model, ty[1])
    if ty[0] == "map":
        return f"map<{render_type(model, ty[1])}, {render_type(model, ty[2])}>"
    return "oneof { " + " | ".join(f"{label}@{tag}: {render_type(model, t)}" for tag, label, t in ty[1]) + " }"


def closure(model, ty, seen):
    if isinstance(ty, str):
        if ty in model.types and ty not in seen:
            seen.append(ty)
            for f in model.types[ty].get("f", []):
                closure(model, f[2], seen)
    elif ty[0] == "union":
        for c in ty[1]:
            closure(model, c[2], seen)
    elif ty[0] in ("list", "opt"):
        closure(model, ty[1], seen)
    elif ty[0] == "map":
        closure(model, ty[1], seen)
        closure(model, ty[2], seen)
    return seen


def render(model, names):
    lines = []
    for name in names:
        t, d = model.types[name], model.defs[model.names[name]]
        docs = "" if d.get("origin") else d["docs"]
        for line in docs.splitlines():
            lines.append(f"// {line}".rstrip())
        short = name.split(".", 1)[1]
        if t["k"] == "enum":
            lines.append(f"enum {short} {{ " + ", ".join(f"{n}={v}" for n, v in t["c"].items()) + " }")
        else:
            lines.append(f"type {short} {{")
            by_tag = {m["tag"]: m for m in d["body"]["members"]}
            for f in t["f"]:
                note = {"r": "  [redacted partition]", "u": "  [unredacted partition]"}.get(f[3] if len(f) > 3 else "", "")
                for line in by_tag[f[0]]["docs"].splitlines():
                    lines.append(f"    // {line}".rstrip())
                lines.append(f"    {f[1]}@{f[0]}: {render_type(model, f[2])}{note}")
            if d.get("laws"):
                lines.append("    laws: " + ", ".join(law["name"] for law in d["laws"]))
            lines.append("}")
        lines.append("")
    return "\n".join(lines)


def main():
    model = Model(load())
    entities, operations, trees = {}, {}, {}
    for doc in model.docs:
        for d in doc["definitions"]:
            if d.get("root") and doc["module"] in ALIAS:
                entities[d["name"]] = {"id": d["tag"], "type": model.define(d)}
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
    for e in entities.values():
        e["split"] = model.splits(e["type"])
    schema = {"types": model.types, "entities": entities, "operations": operations, "tree": trees,
              "laws": laws(model)}
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "schema.json").write_text(json.dumps(schema, separators=(",", ":"), sort_keys=True) + "\n")
    types = OUT / "types"
    types.mkdir(exist_ok=True)
    for old in types.glob("*.txt"):
        old.unlink()
    for name, e in sorted(entities.items()):
        head = [f"{name}: entity type {e['id']}"]
        if e["split"]:
            head.append("Its payload is two partitions: B(2, redacted) then B(3, unredacted). See /agent/encoding.txt.")
        head.append("@N is the tag of a field. A type named here without a module is defined below.")
        text = "\n".join(head) + "\n\n" + render(model, closure(model, e["type"], []))
        (types / f"{name}.txt").write_text(re.sub(r"\n{3,}", "\n\n", text))
    print(f"{len(model.types)} types, {len(entities)} entities, {len(operations)} operations")


if __name__ == "__main__":
    main()

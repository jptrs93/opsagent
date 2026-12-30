"""bunait inspect datamodel | python3 rust/crates/datamodel/generate_partitions.py

Generate the two record shapes and their concrete split/merge code from the
same inspect output as generate_entities.py. --manifest FILE also writes a
field inventory for reviewers. The wire order is (redacted, unredacted).
"""
import argparse
import json
import re
import subprocess
import sys
from dataclasses import dataclass, replace
from pathlib import Path

SIDES = ("redacted", "unredacted")
MODULES = ("entities/core", "entities/reported", "control")


@dataclass(frozen=True)
class Shape:
    rust: str                    # Logical Rust type
    side: str                    # redacted, unredacted or both
    kind: str = "whole"
    children: tuple = ()         # (field or variant, original tag, shape)
    name: str = ""               # Generated name for a mixed type

    def projected(self, side):
        if self.side != "both":
            return self.rust if self.side == side else "Empty"
        if self.kind == "optional":
            return f"Option<{self.inner.projected(side)}>"
        return f"{side}::{self.name}"

    @property
    def inner(self):
        return self.children[0][2]

    @property
    def suffix(self):
        return re.sub("([a-z0-9])([A-Z])", r"\1_\2", self.name).lower()


def arm_name(ty):
    if ty["kind"] == "Primitive":
        return ty["value"].capitalize()
    words = ty["value"]["name"].split(".")
    return words[-2] + "Id" if ty["kind"] == "Key" else words[-1]


class Schema:
    def __init__(self, docs):
        self.defs = {}
        self.keys = {}
        self.mixed = {}
        self.roots = []
        self.control_roots = []
        self.singletons = set()
        entities = set()
        self.declared = {"core": entities, "reported": entities, "control": set()}
        for doc in docs:
            if doc["module"] not in MODULES:
                continue
            module = doc["module"].split("/")[-1]
            for decl in doc["definitions"]:
                self.defs[decl["id"]] = (module, decl)
                self.declared[module].add(decl["name"].split(".")[-1])
                if decl["root"]:
                    for f in decl["body"]["members"]:
                        if f["metadata"].get("key"):
                            self.keys[f["id"]] = f["ty"]
        for target, (module, decl) in self.defs.items():
            if decl["root"]:
                roots = self.control_roots if module == "control" else self.roots
                shape = self.named(target, "unredacted")
                roots.append((decl["tag"], shape))
                if decl.get("singleton"):
                    self.singletons.add(shape.rust)
        self.roots.sort()
        self.control_roots.sort()

    def named(self, target, side):
        module, decl = self.defs[target]
        name = decl["name"].split(".")[-1]
        rust = f"{module}::{name}"
        if decl["body"]["kind"] != "Record":
            return Shape(rust, side)
        children = []
        for field in decl["body"]["members"]:
            meta = field["metadata"]
            if meta.get("redact") and meta.get("unredact"):
                raise ValueError(f"{name}.{field['name']}: conflicting partition annotations")
            local = side
            if meta.get("redact"):
                local = "redacted"
            if meta.get("unredact"):
                if side != "redacted":
                    raise ValueError(f"{name}.{field['name']}: unredact requires a redacted ancestor")
                local = "unredacted"
            label = field["name"]
            union = rust + "".join(word.capitalize() for word in label.split("_"))
            # Node.profile would otherwise take the name of the NodeProfile root.
            if union.split("::")[-1] in self.declared[module]:
                union += "Choice"
            child = self.shape(field["ty"], local, union)
            children.append((label, field["tag"], child))
        return self.group(rust, side, "record", children, decl["root"])

    def shape(self, ty, side, union):
        kind, v = ty["kind"], ty["value"]
        if kind == "Named":
            return self.named(v["target"], side)
        if kind == "Key":
            return self.shape(self.keys[v["target"]], side, union)
        if kind == "Primitive":
            return Shape({"string": "String", "bytes": "Vec<u8>"}.get(v, v), side)
        if kind == "Union":
            arms = [(arm_name(a["ty"]), a["tag"], self.shape(a["ty"], side, union))
                    for a in v["alternatives"]]
            return self.group(union, side, "union", arms)
        if kind == "Optional":
            inner = self.shape(v, side, union)
            return Shape(f"Option<{inner.rust}>", inner.side, "optional", (("", 0, inner),))
        if kind in ("List", "Array", "Map"):
            # Collections are atomic until a protocol defines key/order disclosure.
            if kind == "List":
                item = self.shape(v, side, union)
                rust = f"Vec<{item.rust}>"
            elif kind == "Array":
                item = self.shape(v["inner"], side, union)
                rust = f"[{item.rust};{v['length']}]"
            else:
                key = self.shape(v["key"], side, union)
                item = self.shape(v["value"], side, union)
                rust = f"BTreeMap<{key.rust},{item.rust}>"
            if item.side != side or (kind == "Map" and key.side != side):
                raise ValueError(f"{union}: cannot partition through {kind}")
            return Shape(rust, side)
        raise ValueError(ty)

    def group(self, rust, side, kind, children, root=False):
        sides = {child.side for _, _, child in children} or {side}
        if len(sides) == 1 and "both" not in sides and not (root and "redacted" in sides):
            # Single-partition records still have mergeable children in a patch.
            return Shape(rust, sides.pop(), kind, tuple(children))
        name = rust.split("::")[-1]
        shape = Shape(rust, "both", kind, tuple(children), name)
        # A reusable type can inherit different defaults at different occurrences.
        if name in self.mixed and self.mixed[name] != shape:
            name += "In" + side.capitalize()
            shape = Shape(rust, "both", kind, tuple(children), name)
        if name in self.mixed and self.mixed[name] != shape:
            raise ValueError(f"incompatible projected types for {name}")
        self.mixed[name] = shape
        return shape

    def manifest(self):
        for tag, root in self.roots:
            module, name = root.rust.split("::")
            row = dict(module=module, name=name, tag=tag, redacted=[], unredacted=[], shared=[])

            def visit(shape, path):
                if shape.side != "both":
                    row[shape.side].append(path)
                    return
                if shape.kind in ("optional", "union") and path not in row["shared"]:
                    row["shared"].append(path)
                if shape.kind == "optional":
                    visit(shape.inner, path)
                else:
                    for field, _, item in shape.children:
                        visit(item, f"{path}.{field}" if path else field)

            if root.side == "both":
                visit(root, "")
            else:
                decl = next(t for m, t in self.defs.values()
                            if m == module and t["name"] == name)
                row[root.side] = [f["name"] for f in decl["body"]["members"]]
            yield row


def shape_declaration(shape, side):
    fields, tags = [], []
    for label, tag, item in shape.children:
        ty = item.projected(side)
        if shape.kind == "record":
            if ty == "Empty":
                continue
            fields.append(f"pub {label}: {ty},")
        else:
            fields.append(f"{label}({ty}),")
        tags.append(f"{label}: {tag}")
    keyword = "struct" if shape.kind == "record" else "enum"
    return f"""
        #[derive(Debug,Clone,PartialEq,Eq,Hash)]
        pub {keyword} {shape.name} {{ {''.join(fields)} }}
        {shape.kind}!({shape.name}, {', '.join(tags)});
    """


def split_expr(item, value):
    if item.side == "redacted":
        return f"({value},Empty{{}})"
    if item.side == "unredacted":
        return f"(Empty{{}},{value})"
    if item.kind == "optional":
        return f"""match {value} {{
            Some(inner) => {{let (a,b)={split_expr(item.inner, 'inner')}; (Some(a),Some(b))}},
            None => (None,None),
        }}"""
    return f"split_{item.suffix}({value})"


def merge_expr(item, hidden, visible):
    if item.side == "redacted":
        return hidden
    if item.side == "unredacted":
        return visible
    if item.kind == "optional":
        return f"""match ({hidden},{visible}) {{
            (Some(a),Some(b)) => Some({merge_expr(item.inner, 'a', 'b')}),
            (None,None) => None,
            _ => return Err(Malformed),
        }}"""
    return f"merge_{item.suffix}({hidden},{visible})?"


def record_body(shape):
    before, hidden, visible, after = [], [], [], []
    for name, _, item in shape.children:
        if item.side == "both":
            before.append(f"let (r_{name},u_{name}) = {split_expr(item, 'v.' + name)};")
            hidden.append(f"{name}: r_{name},")
            visible.append(f"{name}: u_{name},")
        elif item.side == "redacted":
            hidden.append(f"{name}: v.{name},")
        else:
            visible.append(f"{name}: v.{name},")
        after.append(f"{name}: {merge_expr(item, 'r.' + name, 'u.' + name)},")
    return (f"""{''.join(before)}
        (redacted::{shape.name}{{{''.join(hidden)}}},
        unredacted::{shape.name}{{{''.join(visible)}}})""",
            f"Ok({shape.rust}{{{''.join(after)}}})")


def union_body(shape):
    split, merge = [], []
    for label, _, item in shape.children:
        arm = f"{shape.rust}::{label}"
        hidden = f"redacted::{shape.name}::{label}"
        visible = f"unredacted::{shape.name}::{label}"
        split.append(f"""{arm}(value)=>{{
            let(a,b)={split_expr(item, 'value')}; ({hidden}(a),{visible}(b))
        }},""")
        a = "_" if item.side == "unredacted" else "a"
        b = "_" if item.side == "redacted" else "b"
        merge.append(f"({hidden}({a}),{visible}({b}))=>Ok({arm}({merge_expr(item,a,b)})),")
    if len(shape.children) > 1:
        merge.append("_ => Err(Malformed),")
    return "match v {" + "".join(split) + "}", "match (r,u) {" + "".join(merge) + "}"


def structural_check(item, r, u, views=False):
    """Check only shared structure. Do not allocate a logical copy on decode."""
    if item.side != "both":
        return ""
    if item.kind == "record":
        suffix = "()" if views else ""
        return "".join(structural_check(child, f"{r}.{field}{suffix}", f"{u}.{field}{suffix}", views)
                       for field, _, child in item.children)
    if item.kind == "optional":
        nested = structural_check(item.inner, "a", "b", views)
        if not nested:
            return f"if {r}.is_some() != {u}.is_some() {{return Err(Malformed);}}"
        return f"""match (&{r},&{u}) {{
            (Some(a),Some(b))=>{{{nested}}},(None,None)=>{{}},_=>return Err(Malformed),
        }}"""
    arms = []
    for name, _, child in item.children:
        nested = structural_check(child, "a", "b", views)
        a, b = ("a", "b") if nested else ("_", "_")
        choice = item.name + ("View" if views else "")
        arms.append(f"""(redacted::{choice}::{name}({a}),
                    unredacted::{choice}::{name}({b}))=>{{{nested}}},""")
    if len(arms) > 1:
        arms.append("_=>return Err(Malformed),")
    return f"match (&{r},&{u}) {{ {''.join(arms)} }}"


def native(shape):
    module, name = shape.rust.split("::")
    logical = f"{module}::Logical{name}"
    split, merge = record_body(replace(shape, rust=logical))
    check = structural_check(shape, "self.redacted", "self.unredacted")
    return f"""
    impl From<{logical}> for {shape.rust} {{
        fn from(v: {logical}) -> Self {{
            let (redacted, unredacted) = {{ {split} }};
            Self {{redacted, unredacted}}
        }}
    }}
    impl TryFrom<{shape.rust}> for {logical} {{
        type Error = Malformed;
        fn try_from(v: {shape.rust}) -> Result<Self,Malformed> {{
            let {shape.rust} {{redacted:r,unredacted:u}} = v;
            {merge}
        }}
    }}
    impl {shape.rust} {{
        pub fn validate_partitions(&self) -> Result<(),Malformed> {{
            {check}
            Ok(())
        }}
    }}
    impl Record for {shape.rust} {{
        fn encode(&self,out:&mut Vec<u8>) {{
            self.redacted.put(Present(2),out);
            self.unredacted.put(Present(3),out);
        }}
        fn decode(bytes:&[u8])->Result<Self,Malformed>{{
            let mut reader = Reader::new(bytes);
            let redacted: redacted::{name}=Value::get(Present(2),&mut reader)?;
            let unredacted: unredacted::{name}=Value::get(Present(3),&mut reader)?;
            reader.finish()?;
            let entity=Self{{redacted,unredacted}};
            entity.validate_partitions()?;
            Ok(entity)
        }}
    }}
    """


def emit(schema):
    yield """// @generated by generate_partitions.py from the entity field annotations.
//! Two ordinary records retain the logical field tags. Structural tags
//! shared across a split option or union must agree when merged.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Empty {}
record!(Empty,);
"""
    for side in SIDES:
        yield f"pub mod {side} {{ use super::*;"
        for shape in schema.mixed.values():
            yield shape_declaration(shape, side)
        for _, shape in schema.roots:
            if shape.side != "both":
                yield f"pub type {shape.rust.split('::')[-1]} = {shape.projected(side)};"
        yield "}"
    roots = {root.name for _, root in schema.roots if root.side == "both"}
    for shape in schema.mixed.values():
        if shape.name in roots:
            yield native(shape)
            continue
        split, merge = record_body(shape) if shape.kind == "record" else union_body(shape)
        yield f"""
        pub fn split_{shape.suffix}(v: {shape.rust}) -> (redacted::{shape.name}, unredacted::{shape.name}) {{
            {split}
        }}
        pub fn merge_{shape.suffix}(r:redacted::{shape.name},u:unredacted::{shape.name}) -> Result<{shape.rust},Malformed> {{
            {merge}
        }}"""
    tags = [str(tag) for tag, s in schema.roots if s.side != "unredacted"]
    yield "/// True when this entity type has a redacted partition, even if empty."
    yield "pub fn is_split(ty:u32)->bool {" + ("matches!(ty," + "|".join(tags) + ")" if tags else "false") + "}"
    yield """
    /// Validate before returning slices. This also rejects an opaque body in
    /// a simulator block, which must never be published as `unredacted`.
    pub fn split(ty:u32,bytes:&[u8])->Result<(&[u8],&[u8]),Malformed>{
        crate::views::validate_entity(ty, bytes)?;
        if !is_split(ty) { return Ok((&[],bytes)); }
        let mut reader=Reader::new(bytes);
        let hidden=Present(2).bytes(&mut reader)?;
        let visible=Present(3).bytes(&mut reader)?;
        reader.finish()?;
        Ok((hidden,visible))
    }
    /// Validate both partitions and their common structure as one native record.
    pub fn merge(ty:u32,hidden:&[u8],visible:&[u8])->Result<Vec<u8>,Malformed>{
        let mut out=Vec::new();
        if is_split(ty) {
            codec::put_len_field(&mut out,2,hidden);
            codec::put_len_field(&mut out,3,visible);
        } else {
            Empty::decode(hidden)?;
            out.extend_from_slice(visible);
        }
        crate::views::validate_entity(ty,&out)?;
        Ok(out)
    }"""


def generate(documents, manifest=None):
    schema = Schema(documents)
    if manifest:
        manifest.write_text(json.dumps(list(schema.manifest()), indent=2) + "\n")
    path = Path(__file__).resolve().parent / "src" / "partitions.rs"
    path.write_text("\n".join(emit(schema)) + "\n")
    subprocess.run(["rustfmt", "--edition", "2024", path], cwd=path.parent, check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path)
    args = parser.parse_args()
    generate(json.load(sys.stdin), args.manifest)

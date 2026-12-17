"""Run with 'e2e inspect datamodel | python3 rust/crates/datamodel/generate_operations.py'."""
import json
import re
import subprocess
import sys
from pathlib import Path

from generate_partitions import Schema

documents = json.load(sys.stdin)
split = {s.name: {field: child.side for field, _, child in s.children}
         for _, s in Schema(documents).roots if s.side == "both"}
core = set()
roots = []
for module in documents:
    if module["module"] not in ("entities/core", "entities/reported"):
        continue
    for record in module["definitions"]:
        if record["root"]:
            key, = (field for field in record["body"]["members"]
                    if field.get("metadata", {}).get("key"))
            roots.append((record["tag"], record["name"], key))
            if module["module"] == "entities/core":
                core.add(record["name"])

roots.sort()
out = [
    "// @generated from datamodel/model.root by generate_operations.py. Do not edit.",
    "use crate::{Record, codec::Malformed, entities::{core::*, reported::*}};",
    """
/// Typed submission only. The log uses block::Mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mutation {
    Create(Entity),
    Update { entity: Entity, version: u32 },
    Delete { entity_type: EntityType, id: u64, version: u32 },
    Clone { entity: Entity, source_id: u64 },
}

pub trait EntityRecord: Record + Clone + Into<Entity> {
    const TYPE: EntityType;
    fn borrow(entity: &Entity) -> &Self;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum EntityType {
""",
]
out.extend(f"{name} = {tag}," for tag, name, _ in roots)
out.append("}\nimpl EntityType {")
out.append(f"pub const ALL: [Self; {len(roots)}] = [")
out.extend(f"Self::{name}," for _, name, _ in roots)
out.append("];")
out.append("pub fn from_tag(tag: u32)->Option<Self> { match tag {")
out.extend(f"{tag}=>Some(Self::{name})," for tag, name, _ in roots)
out.append("_=>None } }")
reported = [str(tag) for tag, name, _ in roots if name not in core]
out.append("pub fn is_reported(tag: u32)->bool { matches!(tag, " + "|".join(reported) + ") } }")
out.append("#[derive(Debug, Clone, PartialEq, Eq)] pub enum Entity {")
out.extend(f"{name}(Box<{name}>)," for _, name, _ in roots)
out.append("}\nimpl Entity {")
out.append("pub fn validate_partitions(&self) -> Result<(),Malformed> {match self {")
out.extend(f"Self::{name}(v)=>v.validate_partitions()," for _, name, _ in roots if name in split)
out.append("_=>Ok(()) } }")
out.append("pub fn series(&self) -> u32 {self.entity_type() as u32}")
out.append("pub fn entity_type(&self) -> EntityType {match self {")
out.extend(f"Self::{name}(_) => EntityType::{name}," for _, name, _ in roots)
out.append("} }")


def key_path(name, key):
    field = key["name"]
    path = f"v.{split[name][field]}.{field}" if name in split else f"v.{field}"
    if key["ty"]["kind"] == "Named":
        path += ".0"
    return path


out.append("pub fn id(&self)->u64 {match self {")
for _, name, key in roots:
    expr = key_path(name, key)
    if name == "SystemConfig":
        expr = f"u64::from({expr})"
    out.append(f"Self::{name}(v)=>{expr},")
out.append("} }")
out.append("pub fn assign(&mut self,id:u64)->Result<(),Malformed> {match self {")
for _, name, key in roots:
    value = "u8::try_from(id).map_err(|_|Malformed)?" if name == "SystemConfig" else "id"
    out.append(f"Self::{name}(v)=>{key_path(name, key)}={value},")
out.append("} Ok(()) }")
out.append("pub fn encoded(&self)->Vec<u8> {match self {")
out.extend(f"Self::{name}(v)=>v.encoded()," for _, name, _ in roots)
out.append("} }")
out.append("pub fn decode(series:u32,bytes:&[u8])->Result<Self,Malformed>{match series {")
out.extend(f"{tag}=>Ok({name}::decode(bytes)?.into())," for tag, name, _ in roots)
out.append("_ => Err(Malformed), } } }")
for _, name, _ in roots:
    out.append(f"""
    impl From<{name}> for Entity {{
        fn from(v:{name})->Self {{Self::{name}(Box::new(v))}}
    }}
    impl EntityRecord for {name} {{
        const TYPE:EntityType=EntityType::{name};
        fn borrow(entity:&Entity)->&Self {{
            let Entity::{name}(v)=entity else {{ unreachable!("series and entity type agree") }};
            v
        }}
    }}""")

# Whole records use the same domain type and value laws in both readers.
visible = [(tag, name, key) for tag, name, key in roots if name in core and name in split]
out.append("""
/// The value decoded from `CoreMutation.unredacted`. Never synthesize redacted fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreValue {
    Whole(Entity),
""")
for _, name, _ in visible:
    out.append(f"{name}(Box<crate::partitions::unredacted::{name}>),")
out.append("} impl CoreValue { pub fn id(&self)->u64 { match self { Self::Whole(v)=>v.id(),")
for _, name, key in visible:
    if split[name][key["name"]] != "unredacted":
        raise ValueError(f"{name}: core replay needs the entity key")
    expr = key_path(name, key).replace("v.unredacted.", "v.")
    if name == "SystemConfig":
        expr = f"u64::from({expr})"
    out.append(f"Self::{name}(v)=>{expr},")
out.append("} } pub(crate) fn unassigned(&mut self)->Result<Vec<u8>,Malformed> { match self { Self::Whole(e)=>{ e.assign(0)?;Ok(e.encoded()) },")
for _, name, key in visible:
    expr = key_path(name, key).replace("v.unredacted.", "v.")
    out.append(f"Self::{name}(v)=>{{{expr}=0;Ok(v.encoded())}},")
out.append("} } pub fn decode(series:u32,bytes:&[u8])->Result<Self,Malformed>{match series {")
for tag, name, _ in visible:
    out.append(f"{tag}=>Ok(Self::{name}(Box::new(crate::partitions::unredacted::{name}::decode(bytes)?))),")
whole = [str(tag) for tag, name, _ in roots if name in core and name not in split]
out.append("|".join(whole) + "=>Ok(Self::Whole(Entity::decode(series, bytes)?)),")
out.append("_=>Err(Malformed), } } }")

path = Path(__file__).parent / "src" / "operations.rs"
path.write_text("\n".join(out) + "\n")
subprocess.run(["rustfmt", "--edition", "2024", path.resolve()], cwd=path.parent, check=True)


# The same numeric ID selects the operation in a request and identifies
# its write in an event header. Message tags are local to the graph.
enums = {d["name"]: d["body"]["members"] for doc in documents
         if doc["module"] == "wire" for d in doc["definitions"]
         if d["body"]["kind"] == "Enum"}
partitions = {v["name"]: v["tag"] for v in enums["OperationPartition"]}
members = {name: [] for name in partitions}
members["System"] = enums["SystemOperation"]
for doc in documents:
    for protocol in doc.get("protocols", []):
        name = protocol["name"]
        if partitions[name] != protocol["partition"] or name in ("Internal", "System"):
            raise ValueError(f"Unexpected protocol partition for {name}")
        members[name].extend(protocol["operations"])

out = ["// @generated from datamodel by generate_operations.py. Do not edit."]
names = []
for name, partition in partitions.items():
    if not 1 <= partition <= 0xffff:
        raise ValueError(f"Invalid operation partition {name}")
    if name in ("System", "Internal"):
        out.append(f"pub const {name.upper()}: u32 = 0x{partition:04x}_0000;")
    if name == "Internal":
        continue
    if name == "System":
        out.extend(["#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]",
                    "#[repr(u32)]", "pub enum SystemOperation {"])
        for op in members[name]:
            out.append(f"{op['name']} = {op['tag']},")
        out.append("}")
    if not members[name]:
        raise ValueError(f"Empty operation partition {name}")
    out.append(f"pub mod {name.lower()} {{")
    for op in sorted(members[name], key=lambda op: op["tag"]):
        tag = op["tag"]
        if not 1 <= tag <= 0xffff:
            raise ValueError(f"Invalid operation tag for {name}.{op['name']}")
        constant = re.sub(r"(?<!^)(?=[A-Z])", "_", op["name"]).upper()
        out.append(f"pub const {constant}: u32 = 0x{partition:04x}_{tag:04x};")
        names.append(f'0x{partition:04x}_{tag:04x} => Some("{name}.{op["name"]}"),')
    out.append("}")
out.append("/// The operation as the data model names it, for a log line.")
out.append("pub fn name(id: u32) -> Option<&'static str> { match id {")
out.extend(names)
out.append("_ => None } }")

path = path.with_name("operation_id.rs")
path.write_text("\n".join(out) + "\n")
subprocess.run(["rustfmt", "--edition", "2024", path.resolve()], cwd=path.parent, check=True)

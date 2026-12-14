"""Run with 'e2e inspect datamodel | python3 rust/crates/datamodel/generate_operations.py'."""
import json
import re
import subprocess
import sys
from pathlib import Path

documents = json.load(sys.stdin)
roots = []
for module in documents:
    if module["module"] not in ("entities/core", "entities/reported"):
        continue
    for record in module["definitions"]:
        if record["root"]:
            key, = (field for field in record["body"]["members"]
                    if field.get("metadata", {}).get("key"))
            roots.append((record["tag"], record["name"], key))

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
out.append("]; }")
out.append("#[derive(Debug, Clone, PartialEq, Eq)] pub enum Entity {")
out.extend(f"{name}(Box<{name}>)," for _, name, _ in roots)
out.append("}\nimpl Entity {")
out.append("pub fn series(&self) -> u32 {self.entity_type() as u32}")
out.append("pub fn entity_type(&self) -> EntityType {match self {")
out.extend(f"Self::{name}(_) => EntityType::{name}," for _, name, _ in roots)
out.append("} }")


def key_path(key):
    path = "v." + key["name"]
    if key["ty"]["kind"] == "Named":
        path += ".0"
    return path


out.append("pub fn id(&self)->u64 {match self {")
for _, name, key in roots:
    expr = key_path(key)
    if name == "SystemConfig":
        expr = f"u64::from({expr})"
    out.append(f"Self::{name}(v)=>{expr},")
out.append("} }")
out.append("pub fn assign(&mut self,id:u64)->Result<(),Malformed> {match self {")
for _, name, key in roots:
    value = "u8::try_from(id).map_err(|_|Malformed)?" if name == "SystemConfig" else "id"
    out.append(f"Self::{name}(v)=>{key_path(key)}={value},")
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
for doc in documents:
    for protocol in doc.get("protocols", []):
        name = protocol["name"]
        if partitions[name] != protocol["partition"] or name in ("Internal", "System"):
            raise ValueError(f"Unexpected protocol partition for {name}")
        members[name].extend(protocol["operations"])

out = ["// @generated from datamodel by generate_operations.py. Do not edit."]
for name, partition in partitions.items():
    if not 1 <= partition <= 0xffff:
        raise ValueError(f"Invalid operation partition {name}")
    if name in ("System", "Internal"):
        out.append(f"pub const {name.upper()}: u32 = 0x{partition:04x}_0000;")
        continue
    if not members[name]:
        raise ValueError(f"Empty external protocol {name}")
    out.append(f"pub mod {name.lower()} {{")
    for op in sorted(members[name], key=lambda op: op["tag"]):
        tag = op["tag"]
        if not 1 <= tag <= 0xffff:
            raise ValueError(f"Invalid operation tag for {name}.{op['name']}")
        constant = re.sub(r"(?<!^)(?=[A-Z])", "_", op["name"]).upper()
        out.append(f"pub const {constant}: u32 = 0x{partition:04x}_{tag:04x};")
    out.append("}")

path = path.with_name("operation_id.rs")
path.write_text("\n".join(out) + "\n")
subprocess.run(["rustfmt", "--edition", "2024", path.resolve()], cwd=path.parent, check=True)

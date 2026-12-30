"""Run with 'bunait inspect datamodel | python3 rust/crates/datamodel/generate_operations.py'."""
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
            keys = [field for field in record["body"]["members"]
                    if field.get("metadata", {}).get("key")]
            if record["singleton"]:
                key = None
                assert not keys, record["name"]
            else:
                key, = keys
            roots.append((record["tag"], record["name"], key))
            if module["module"] == "entities/core":
                core.add(record["name"])

roots.sort()
out = [
    "// @generated from datamodel/model.root by generate_operations.py. Do not edit.",
    "use crate::{Record, codec::Malformed, entities::{core::*, reported::*}, views::{self, Buffer, ViewRecord}};",
    """
/// Typed submission only. The log uses block::Mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mutation {
    Create(Entity),
    Update { entity: Entity, version: u32 },
    Delete { entity_type: EntityType, id: u64, version: u32 },
    Clone { entity: Entity, source_id: u64 },
}

/// A mutation as the canonical bytes of its entity: one form for the
/// validated write of a peer and for a write that this process authors.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Create(EntityView),
    Update { entity: EntityView, version: u32 },
    Delete { entity_type: EntityType, id: u64, version: u32 },
    Clone { entity: EntityView, source_id: u64 },
}

pub trait EntityRecord: Record + Clone + Into<Entity> + ViewRecord {
    const TYPE: EntityType;
    fn borrow(entity: &Entity) -> &Self;
    fn viewed(entity: &EntityView) -> &Self::View;
}

fn boxed<T: Record>(bytes: &[u8]) -> Result<Box<T>, Malformed> {
    Ok(Box::new(T::decode(bytes)?))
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
out.append("pub fn is_reported(tag: u32)->bool { matches!(tag, " + "|".join(reported) + ") }")
single = [str(tag) for tag, _, key in roots if key is None]
out.append("pub fn is_singleton(tag: u32)->bool { matches!(tag, " + "|".join(single) + ") } }")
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


def view_key(name, key):
    if name in split and split[name][key["name"]] != "unredacted":
        raise ValueError(f"{name}: redacted replay needs the entity key")
    expr = f"v.{key['name']}()"
    if key["ty"]["kind"] == "Named":
        expr += ".0"
    return expr


out.append("pub fn id(&self)->u64 {match self {")
for _, name, key in roots:
    out.append(f"Self::{name}(_)=>1," if key is None else f"Self::{name}(v)=>{key_path(name, key)},")
out.append("} }")
out.append("/// A singleton has no key to assign: only the ID 1 names it.")
out.append("pub fn assign(&mut self,id:u64)->Result<(),Malformed> {match self {")
for _, name, key in roots:
    if key is None:
        out.append(f"Self::{name}(_)=>if id!=1 {{return Err(Malformed)}},")
    else:
        out.append(f"Self::{name}(v)=>{key_path(name, key)}=id,")
out.append("} Ok(()) }")
out.append("pub fn encoded(&self)->Vec<u8> {match self {")
out.extend(f"Self::{name}(v)=>v.encoded()," for _, name, _ in roots)
out.append("} }")
out.append("pub fn decode(series:u32,bytes:&[u8])->Result<Self,Malformed>{match series {")
out.extend(f"{tag}=>Ok(Self::{name}(boxed(bytes)?))," for tag, name, _ in roots)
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
        fn viewed(entity:&EntityView)->&Self::View {{
            let EntityView::{name}(v)=entity else {{ unreachable!("series and entity type agree") }};
            v
        }}
    }}""")


def view_module(name):
    return "core" if name in core else "reported"


def assigned(name, key):
    value = "id"
    if key["ty"]["kind"] == "Named":
        value = key["ty"]["value"]["name"].split(".")[-1] + f"({value})"
    edit = "with_unredacted" if name in split else "with"
    return f"v.{edit}(|edit|edit.{key['name']}({value}))?"


out.append("""
/// An entity as its canonical bytes, by its type. The bytes are those of a
/// peer once validated, of the store or of a record that this process encoded.
#[derive(Debug, Clone, PartialEq)]
pub enum EntityView {""")
out.extend(f"{name}(views::{view_module(name)}::{name}View)," for _, name, _ in roots)
out.append("}\nimpl EntityView {")
out.append("/// The view of bytes of a peer, with the items of its lists and maps.")
out.append("pub fn validated(series:u32,bytes:Buffer)->Result<(Self,usize),Malformed>{match series {")
out.extend(f"{tag}=>{name}::validated(bytes).map(|(v,items)|(Self::{name}(v),items))," for tag, name, _ in roots)
out.append("_ => Err(Malformed), } }")
out.append("/// See [`ViewRecord::trusted`].")
out.append("pub fn trusted(series:u32,bytes:Buffer)->Result<Self,Malformed>{match series {")
out.extend(f"{tag}=>{name}::trusted(bytes).map(Self::{name})," for tag, name, _ in roots)
out.append("_ => Err(Malformed), } }")
out.append("pub fn series(&self) -> u32 {self.entity_type() as u32}")
out.append("pub fn entity_type(&self) -> EntityType {match self {")
out.extend(f"Self::{name}(_) => EntityType::{name}," for _, name, _ in roots)
out.append("} }")
out.append("pub fn id(&self)->u64 {match self {")
for _, name, key in roots:
    if key is None:
        out.append(f"Self::{name}(_)=>1,")
        continue
    expr = view_key(name, key)
    if name in split:
        expr = expr.replace("v.", "v.unredacted().", 1)
    out.append(f"Self::{name}(v)=>{expr},")
out.append("} }")
out.append("pub fn as_bytes(&self)->&[u8] {match self {")
out.extend(f"Self::{name}(v)=>v.as_bytes()," for _, name, _ in roots)
out.append("} }")
out.append("pub fn to_entity(&self)->Entity {match self {")
out.extend(f'Self::{name}(v)=>Entity::{name}(Box::new(v.to_owned_record().expect("validated entity"))),' for _, name, _ in roots)
out.append("} }")
out.append("/// See [`Entity::validate_partitions`].")
out.append("pub fn check_structure(&self)->Result<(),Malformed> {match self {")
out.extend(f"Self::{name}(v)=><{name} as views::ViewRecord>::check_structure(v)," for _, name, _ in roots if name in split)
out.append("_=>Ok(()) } }")
out.append("/// The entity moves to another ID. Only the key is encoded again. See [`Entity::assign`] for a singleton.")
out.append("pub fn assign(&mut self,id:u64)->Result<(),Malformed> {*self=match self {")
for _, name, key in roots:
    if key is None:
        out.append(f"Self::{name}(_)=>return if id==1 {{Ok(())}} else {{Err(Malformed)}},")
    else:
        out.append(f"Self::{name}(v)=>Self::{name}({assigned(name, key)}),")
out.append("}; Ok(()) } }")

# Whole records use the same domain type and value laws in both readers.
visible = [(tag, name, key) for tag, name, key in roots if name in core and name in split]
out.append("""
/// A core entity that this process writes, without its redacted partition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreValue {
    Whole(Entity),
""")
for _, name, _ in visible:
    out.append(f"{name}(Box<crate::partitions::unredacted::{name}>),")
out.append("} impl CoreValue {")
out.append("/// The bytes of `CoreMutation.unredacted`.")
out.append("pub fn encoded(&self)->Vec<u8> { match self { Self::Whole(v)=>v.encoded(),")
out.extend(f"Self::{name}(v)=>v.encoded()," for _, name, _ in visible)
out.append("} } }")
whole = [str(tag) for tag, name, _ in roots if name in core and name not in split]

out.append("""
/// A core entity as a core subscriber holds it, by its type: the bytes of
/// `CoreMutation.unredacted`. A split entity is its unredacted partition.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreView {
    Whole(EntityView),
""")
out.extend(f"{name}(views::unredacted::{name}View)," for _, name, _ in visible)
out.append("""
}
impl EntityView {
    /// The same visible fields a core subscriber holds, sharing the original
    /// allocation and field offsets. Reported entities have no core row.
    pub fn core(&self) -> Option<CoreView> {
        Some(match self {
""")
for _, name, _ in visible:
    out.append(f"Self::{name}(v)=>CoreView::{name}(v.unredacted().held(v.buffer())),")
out.append("""
            _ if EntityType::is_reported(self.series()) => return None,
            _ => CoreView::Whole(self.clone()),
        })
    }
}
impl CoreView {
""")
out.append("/// The view of bytes of a peer.")
out.append("pub fn validated(series:u32,bytes:Buffer)->Result<Self,Malformed>{match series {")
for tag, name, _ in visible:
    out.append(f"{tag}=>Ok(Self::{name}(crate::partitions::unredacted::{name}::validated(bytes)?.0)),")
out.append("|".join(whole) + "=>Ok(Self::Whole(EntityView::validated(series, bytes)?.0)),")
out.append("_=>Err(Malformed), } }")
out.append("pub fn id(&self)->u64 { match self { Self::Whole(v)=>v.id(),")
for _, name, key in visible:
    if key is not None and split[name][key["name"]] != "unredacted":
        raise ValueError(f"{name}: core replay needs the entity key")
    out.append(f"Self::{name}(_)=>1," if key is None else f"Self::{name}(v)=>{view_key(name, key)},")
out.append("} } pub fn as_bytes(&self)->&[u8] { match self { Self::Whole(v)=>v.as_bytes(),")
out.extend(f"Self::{name}(v)=>v.as_bytes()," for _, name, _ in visible)
out.append("} } }")

out.append("""
/// An entity that a core subscriber holds.
pub trait CoreRecord: EntityRecord {
    /// The record, or the unredacted partition of a split entity.
    type Visible<'a>;
    fn visible(view: &CoreView) -> Self::Visible<'_>;
    /// The view of bytes of a peer.
    fn validate_visible(bytes: &[u8]) -> Result<Self::Visible<'_>, Malformed>;
}
""")
for _, name, _ in roots:
    if name not in core:
        continue
    view = f"views::{'unredacted' if name in split else 'core'}::{name}View"
    held = f"CoreView::{name}(v)" if name in split else f"CoreView::Whole(EntityView::{name}(v))"
    out.append(f"""
    impl CoreRecord for {name} {{
        type Visible<'a>={view}<&'a [u8]>;
        fn visible(view:&CoreView)->Self::Visible<'_> {{
            let {held}=view else {{ unreachable!("series and entity type agree") }};
            v.as_ref()
        }}
        fn validate_visible(bytes:&[u8])->Result<Self::Visible<'_>,Malformed> {{
            {view}::validate(bytes)
        }}
    }}""")

out.append("""
/// Reconstruct the proposed create or clone without reading private data.
/// The operation determines whether the leader assigns the entity ID. A
/// singleton has no arm: its proposal states the ID 1.
pub(crate) fn unassigned(series:u32, id:u64, bytes:&[u8]) -> Result<Vec<u8>,Malformed> {
    match series {
""")
for tag, name, key in roots:
    if key is None:
        continue
    mod = 'unredacted' if name in split else ('core' if name in core else 'reported')
    field = key['name']
    expected = view_key(name, key)
    reset = "0"
    if key['ty']['kind'] == 'Named':
        reset = key['ty']['value']['name'].split('.')[-1] + "(0)"
    out.append(f"""{tag}=>{{
        let v=crate::views::{mod}::{name}View::validate(bytes)?;
        if {expected}!=id {{return Err(Malformed)}}
        Ok(v.with(|edit|edit.{field}({reset}))?.into_bytes())
    }},""")
out.append("_=>Err(Malformed), } }")

out.append("""
/// Decode the disclosed part of a reported mutation in a mixed write.
/// A core subscriber checks its key without retaining reported state.
pub fn reported_key(series:u32, bytes:&[u8]) -> Result<u64,Malformed> {
    match series {
""")
for tag, name, key in roots:
    if name in core:
        continue
    mod = "unredacted" if name in split else "reported"
    if key is None:
        raise ValueError(f"{name}: a reported singleton has no key to disclose")
    out.append(f"{tag}=>{{let v=crate::views::{mod}::{name}View::validate(bytes)?;Ok({view_key(name, key)})}},")
out.append("_=>Err(Malformed), } }")

path = Path(__file__).parent / "src" / "operations.rs"
path.write_text("\n".join(out) + "\n")
subprocess.run(["rustfmt", "--edition", "2024", path.resolve()], cwd=path.parent, check=True)


# The same numeric ID selects the operation in a request and identifies
# its write in an event header. Message tags are local to the graph.
enums = {d["name"]: d["body"]["members"] for doc in documents
         if doc["module"] in ("wire", "control") for d in doc["definitions"]
         if d["body"]["kind"] == "Enum"}
partitions = {v["name"]: v["tag"] for v in enums["OperationPartition"]}
members = {name: [] for name in partitions}
members["System"] = enums["SystemOperation"]
members["Control"] = enums["ControlOperation"]
members["Client"].extend(enums["RetiredClientOperation"])
members["Client"].extend(enums["LinkOperation"])
for doc in documents:
    for protocol in doc.get("protocols", []):
        name = protocol["name"]
        if partitions[name] != protocol["partition"] or name in ("Internal", "System", "Control"):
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
    if len({op["tag"] for op in members[name]}) != len(members[name]):
        raise ValueError(f"Duplicate operation tag in {name}")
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

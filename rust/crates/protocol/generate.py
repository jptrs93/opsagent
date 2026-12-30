"""bunait inspect datamodel | python3 rust/crates/protocol/generate.py"""
import json
import re
import subprocess
import sys
from pathlib import Path

crates = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(crates / "datamodel"))
from generate_partitions import Schema  # noqa: E402

docs = json.load(sys.stdin)
schema = Schema(docs)
header = "// @generated from datamodel by protocol/generate.py. Do not edit.\n"


def write(name, lines):
    path = crates / name
    path.write_text(header + "\n".join(lines) + "\n")
    subprocess.run(["rustfmt", "--edition", "2024", path], cwd=path.parent, check=True)


def snake(s):
    return re.sub(r"(?<!^)(?=[A-Z])", "_", s).lower()


def short(name):
    return name.rsplit(".", 1)[-1]


def local(name):
    # Flatten nested types, qualifying collisions.
    if short(name) in ("Latest", "Range", "Instance", "Result", "Kind"):
        return name.replace(".", "")
    return short(name)


def variant(t):
    if t["kind"] == "Key":
        return t["value"]["name"].split(".")[-2] + "Id"

    if t["kind"] == "Primitive":
        return t["value"].capitalize()
    return short(targets[t["value"]["target"]])


def qualified(ty):
    """A type of protocols.rs as the view module names it."""
    for module, alias in (("core", "c"), ("reported", "r"), ("block", "b"), ("control", "k"), ("wire", "w")):
        ty = ty.replace(module + "::", alias + "::")
    assert "::" not in re.sub(r"\b[crbkw]::", "", ty), ty
    plain = ("Vec", "Option", "BTreeMap", "String", "Box")
    return re.sub(r"(?<![:\w])([A-Z]\w*)", lambda m: m[1] if m[1] in plain else "p::" + m[1], ty)


def note_lists(ty):
    start = 0
    while (start := ty.find("Vec<", start)) >= 0:
        depth, end = 1, start + 4
        while depth:
            depth += {"<": 1, ">": -1}.get(ty[end], 0)
            end += 1
        item = ty[start + 4:end - 1].replace(" ", "")
        if item != "u8":
            listed.add(item)
        start += 4


def invocation(name, *args):
    # rustfmt leaves macro input containing generic field types untouched.
    return f"{name}!(\n" + "".join(f"        {arg},\n" for arg in args) + "    );"


ITEMS = "/// The items of every list and map of the value, at every depth."


def view_union(name, arms, union_types):
    if not viewing or name in viewed_unions:
        return
    viewed_unions.add(name)
    lines = [f"({a}, {qualified(ty)}, {tag})" for a, ty, tag in arms]
    for _, ty, _ in arms:
        note_lists(qualified(ty))
    views.append(invocation("union_view", name + "View", "p::" + name, *lines))
    counts = [(a, item_count(t, "v")) for (a, _, _), t in zip(arms, union_types)]
    if any(count for _, count in counts):
        views.append(f"impl {name}View<'_> {{\n{ITEMS}\npub fn items(&self) -> usize {{ match self {{"
                     + "".join(f"Self::{a}(v) => {count}," if count else f"Self::{a}(_) => 0," for a, count in counts)
                     + "}}}")


def reach(t):
    """Every definition that a value of type t can hold."""
    k, v = t["kind"], t["value"]
    if k in ("Optional", "List"):
        reach(v)
    elif k == "Map":
        reach(v["key"])
        reach(v["value"])
    elif k == "Union":
        for a in v["alternatives"]:
            reach(a["ty"])
    elif k == "Named" and v["target"] in definitions and v["target"] not in inbound:
        inbound.add(v["target"])
        m = definitions[v["target"]]
        if m["body"]["kind"] == "Record":
            for f in m["body"]["members"]:
                reach(f["ty"])


def is_bytes(t):
    return t["kind"] == "List" and t["value"] == {"kind": "Primitive", "value": "u8"}


def flat(t, seen=()):
    """Whether a value of type t holds no list or map, so its owned form has a fixed size."""
    k, v = t["kind"], t["value"]
    if k == "Optional":
        return flat(v, seen)
    if k == "List":
        return is_bytes(t)
    if k == "Map":
        return False
    if k == "Union":
        return all(flat(a["ty"], seen) for a in v["alternatives"])
    if k != "Named" or v["target"] not in definitions:
        return True
    m = definitions[v["target"]]
    if m["body"]["kind"] != "Record":
        return True
    return v["target"] not in seen and all(flat(f["ty"], (*seen, m["id"])) for f in m["body"]["members"])


def item_count(t, expr):
    """The items of every list and map within a view of type t, or None where it holds none."""
    k, v = t["kind"], t["value"]
    if flat(t):
        return None
    if k == "Optional":
        return f"{expr}.map_or(0, |v| {item_count(v, 'v')})"
    if k == "List":
        inner = item_count(v, "v")
        return f"{expr}.map(|v| 1 + {inner}).sum::<usize>()" if inner else f"{expr}.count()"
    if k == "Map":
        inner = item_count(v["value"], "v")
        return f"{expr}.map(|(_, v)| 1 + {inner}).sum::<usize>()" if inner else f"{expr}.count()"
    return f"{expr}.items()"


def view_path(target):
    """The module of the view of a definition, the name of its view and the owned type."""
    m = definitions[target]
    module = modules[target]
    if module == "protocols":
        name = local(m["name"])
        return "protocols", name + "View", "p::" + name
    alias = {"entities/core": ("core", "c"), "entities/reported": ("reported", "r"), "block": ("block", "b"),
             "control": ("control", "k"), "wire": ("wire", "w")}[module]
    return alias[0], short(m["name"]) + "View", alias[1] + "::" + short(m["name"])


def entity_unions(m, module):
    for f in m["body"]["members"]:
        t = f["ty"]
        while t["kind"] in ("Optional", "List"):
            t = t["value"]
        if t["kind"] != "Union" or flat(t):
            continue
        name = short(m["name"]) + "".join(w.capitalize() for w in f["name"].split("_"))
        if name in schema.declared[module]:
            name += "Choice"
        yield name, t["value"]["alternatives"]


def write_count(t, expr, seen=()):
    """The most mutations of one write within a view of type t, or None where it holds no write."""
    k, v = t["kind"], t["value"]
    if k == "Optional":
        inner = write_count(v, "v", seen)
        return inner and f"{expr}.map_or(0, |v| {inner})"
    if k == "List":
        inner = write_count(v, "v", seen)
        return inner and f"{expr}.map(|v| {inner}).max().unwrap_or(0)"
    if k != "Named" or v["target"] in seen or "args" in v:
        return None
    m = definitions.get(v["target"])
    if m is None or m["body"]["kind"] != "Record":
        return None
    if m["id"] == proposed_write:
        return f"{expr}.mutations().count()"
    parts = [count for f in m["body"]["members"]
             if (count := write_count(f["ty"], f"{expr}.{f['name']}()", (*seen, m["id"])))]
    if len(parts) > 1:
        return "[" + ", ".join(parts) + "].into_iter().max().unwrap_or(0)"
    return parts[0] if parts else None


def rust(t, name=""):
    k, v = t["kind"], t["value"]
    if k == "Key":
        key = keys[v["target"]]
        if key["kind"] == "Named" and "." not in key["value"]["name"]:
            return v["name"].split(".")[0] + "::" + key["value"]["name"]
        return rust(key)
    if k == "Primitive":
        return {"bytes": "Vec<u8>", "string": "String"}.get(v, v)
    if k == "Named":
        parts = v["name"].split(".")
        ty = (parts[0] + "::" + parts[-1] if parts[0] in imports
              else local(v["name"]))
        if "args" in v:
            ty += "<" + ",".join(rust(a) for a in v["args"]) + ">"
        return ty
    if k == "Array":
        return f"[{rust(v['inner'])};{v['length']}]"
    if k == "Map":
        return f"BTreeMap<{rust(v['key'])},{rust(v['value'])}>"
    if k in ("List", "Optional"):
        return ("Vec" if k == "List" else "Option") + "<" + rust(v, name) + ">"
    if k == "Union":
        if name == "RedemptionContextCopyKey":
            names = {"UserInviteKey": "Invite", "UserRecoveryKey": "Recovery",
                     "NodeInviteKey": "Node", "AgentSessionInviteKey": "Agent"}
            arms = [(names[variant(a["ty"])], rust(a["ty"]), a["tag"]) for a in v["alternatives"]]
            union("CopyKey", arms, alternatives=[a["ty"] for a in v["alternatives"]])
            return "CopyKey"
        if name == "ProposalHeaderSession":
            assert [(a["ty"]["value"]["name"], a["tag"]) for a in v["alternatives"]] == [
                ("reported.UserSession.id", 1), ("reported.AgentSession.id", 2), ("core.InstanceSession.id", 3)]
            return "block::EventHeaderSession"
        alts = v["alternatives"]
        union(name, [(variant(a["ty"]), rust(a["ty"]), a["tag"]) for a in alts], alternatives=[a["ty"] for a in alts])
        return name
    raise ValueError(t)


# Keep large payloads out of the shared frame and engine queues.
boxed_requests = {"SignedRootRotation", "ControlSubmission", "ReleaseRequest", "CertificateWrite", "ContributionRequest", "TransferRequest", "SecretWrite"}
boxed_results = {"ClusterBootstrap", "RecoveryInventory", "ControlStatusReport", "wire::ViewerMessage", "wire::BlockFrame", "JoinOffer"}


def union(name, arms, message=False, alternatives=()):
    output = messages if message else types
    if message:
        # Do not print secret bytes in packet or queue diagnostics.
        output.append(f"""impl std::fmt::Debug for {name} {{
            fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {{
                match self {{""" + "".join(f'Self::{a}(_) => f.write_str("{a}"),' for a, _, _ in arms) + "}}}")
    debug = "" if message else ", Debug"
    if name == "CopyKey":
        debug += ", Eq"
    if name == "CustodySourceHolder":
        debug += ", Copy, Eq, PartialOrd, Ord"
    if not message:
        view_union(name, arms, alternatives)
    output.append(f"#[derive(Clone, PartialEq{debug})] pub enum " + name + " {")
    for a, ty, _ in arms:
        if message and ty == name:
            ty = "super::" + ty
        if (name == "DeploymentChangesEntries" or ty in ("CustodialRelease", "LocalInput", "EntityUpdate")
                or (message and ty in ("MintOffer", "JoinOffer", "AcquisitionProof", "EnrollmentAccepted"))
                or (a == "Request" and ty in boxed_requests)
                or (a in ("Result", "Welcome") and ty in boxed_results)):
            ty = f"Box<{ty}>"
        if (name == "SubscribeState" and ty in ("wire::ViewerMessage", "wire::BlockFrame")
                or name == "ClusterSubscribe" and ty == "block::Block"):
            ty = f"std::sync::Arc<{ty}>"
        output.append(f"{a}({ty}),")
    output.append("}")
    prefix = "messages::" if message else "p::"
    fields.append(f"union!({prefix}{name}, " + ", ".join(f"{a}: {tag}" for a, _, tag in arms) + ");")


keys = {f["id"]: f["ty"] for d in docs for m in d["definitions"] if m["root"]
        for f in m["body"]["members"] if f["metadata"].get("key")}
targets = {m["id"]: m["name"] for d in docs for m in d["definitions"]}
definitions = {m["id"]: m for d in docs for m in d["definitions"]}
modules = {m["id"]: d["module"] for d in docs for m in d["definitions"]}
proposed_write = next(m["id"] for d in docs if d["module"] == "protocols"
                      for m in d["definitions"] if m["name"] == "ProposedWrite")
inbound = set()
for d in docs:
    for p in d.get("protocols", []):
        for op in p["operations"]:
            sent = {s["message"] for s in op["transitions"] if s["sender"] == "client"}
            for f in op["messages"]:
                if f["name"] in sent:
                    reach(f["ty"])
viewing = False
viewed_unions = set()
listed = set()
views = []
message_views = []
received = []
received_cases = []
write_counts = []
imports = {"core", "reported", "control", "wire", "materialised", "block", "projections"}
types = ["use crate::{control, entities::{core,reported}, wire, materialised, projections, block};",
         "use std::collections::BTreeMap;"]
fields = ["use super::*; use crate::{projections, wire, protocols::{self as p, messages}};"]
messages = ["pub mod messages { use super::*;"]
catalog = ["use super::*; use datamodel::views::messages as view;", "catalog! {"]
client = ["use super::*; use datamodel::{entities::core,wire,protocols::*};"]
refusals = ["impl Message { pub fn refused(operation: u32, error: payload::Failure) -> Option<Self> { match operation {"]
rejections = ["pub fn rejected(operation: u32, error: datamodel::wire::OperationError) -> Option<Self> { match operation {"]
ops = []
block_views = []
wire_views = []
agreement = []
wire_choices = ["use super::*; use crate::{entities::{core,reported}, projections};"]
for doc in docs:
    module = doc["module"]
    if module not in ("wire", "protocols", "block", "projections"):
        continue
    for m in doc["definitions"]:
        name = short(m["name"])
        if module == "projections" and not name.endswith("Counts") and name != "AssetView":
            continue
        if module == "projections" and name in ("CoreCounts", "ReportedCounts"):
            continue
        # The proposal and block codecs share the in-memory mutation
        # fields. block_codec handles the full block's split payload layout.
        if module == "protocols" and name == "ProposedMutation":
            types.append("pub type ProposedMutation = block::Mutation;")
            continue
        if module == "block" and name == "StoredMutation":
            name = "Mutation"
        if module == "block" and name not in ("Mutation", "MutationKind", "MutationHeader", "MutationBody"):
            continue
        if module == "wire" and name in ("OperationPartition", "RetiredClientOperation", "RetiredClusterOperation", "LinkOperation", "WriteProof", "CanonicalWriteProof",
                "Ed25519", "P256", "WebAuthnES256", "WebAuthnCommitment", "WebAuthnCompactV1",
                "InstanceSessionReply", "InstanceSessionError",
                "InstanceSessionTemporary", "InstanceSessionRefused", "ProjectionNode"):
            continue
        body = m["body"]
        members = sorted(body["members"], key=lambda f: f["tag"])
        declare = module == "protocols"
        if declare:
            name = local(m["name"])
        path = ("p" if declare else module) + "::" + name
        viewing = module == "block" or (declare or module == "wire") and m["id"] in inbound
        if body["kind"] == "Enum":
            if viewing:
                (wire_views if module == "wire" else views).append(
                    f"scalar_view!({path if declare else qualified(module + '::' + name)});")
            if declare:
                types.append("#[derive(Debug, Copy, Clone, PartialEq, Eq)] #[repr(u32)] pub enum " + name + " {")
                types.extend(f"{f['name']} = {f['tag']}," for f in members)
                types.append("}")
            fields.append(f"enumeration!({path}," + ",".join(f["name"] for f in members) + ");")
            continue
        lines = []
        viewed = []
        for f in members:
            t = f["ty"]
            union_name = name + "".join(w.capitalize() for w in f["name"].split("_"))
            if declare or viewing:
                if module == "wire" and "Union" in json.dumps(t):
                    raise ValueError(f"wire.{name}.{f['name']}: a union in a wire record of a message has no view")
                ty = rust(t, union_name)
                if viewing:
                    named = qualified(ty).replace("p::", "b::") if module == "block" else qualified(ty)
                    viewed.append(f"({f['name']}, {named}, Field({f['tag']}), {len(viewed)})")
                    note_lists(named)
            if declare:
                lines.append(f"pub {f['name']}: {ty},")
            elif t["kind"] == "Union":
                alts = t["value"]["alternatives"]
                if union_name in ("CoreStateLeafValue", "AccessRejectionItemPermission"):
                    wire_choices.append("#[derive(Debug, Clone, PartialEq, Eq, Hash)] pub enum " + union_name + " {")
                    wire_choices.extend(f"{variant(a['ty'])}({rust(a['ty'])})," for a in alts)
                    wire_choices.append("}")
                fields.append(f"union!({module}::{union_name}, " + ", ".join(
                    f"{variant(a['ty'])}: {a['tag']}" for a in alts) + ");")
        if declare:
            default = name in ("LogRecord", "LogResults", "Stats", "MetricSource", "Sample", "MetricResultsLatest")
            derives = ["Clone", "PartialEq"]
            if default:
                derives.append("Default")
            if name == "CustodySource":
                derives += ["Copy", "Eq", "PartialOrd", "Ord"]
            sensitive = name in ("ReplayBatch", "EntityEntry", "TransferTicket", "Credential", "PreparedRoot",
                "RootAdmin", "KeyAssertion", "CreatedLink", "SignedLinkCheck", "RecoveryPlan", "AgentRequest",
                "AcquireRequest", "CustodyTransfer", "DataKeyWrap", "PrimaryValue", "SecretValue", "Upload", "Enrollment", "ProposedWrite")
            if not sensitive:
                derives.append("Debug")
            types.extend(["#[derive(" + ", ".join(derives) + ")] pub struct " + name + " {", *lines, "}"])
            if sensitive:
                types.append(f"""impl std::fmt::Debug for {name} {{
                    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {{
                        f.write_str("{name}([redacted])")
                    }}
                }}""")
        fields.append(f"record!({path}, " + ", ".join(f"{f['name']}: {f['tag']}" for f in members) + ");")
        if viewing:
            owner = path if declare else qualified(module + "::" + name)
            (views if declare else block_views if module == "block" else wire_views).append(
                invocation("record_view", name + "View", owner, len(viewed), "independent", *viewed))
            agreement.append(f"agreement.record::<{owner}>();")
        viewing = False
    for p in doc.get("protocols", []):
        for op in p["operations"]:
            ops.append((p["name"].lower(), op))

for partition, op in sorted(ops, key=lambda pair: (pair[0], pair[1]["tag"])):
    name = op["name"]
    method = snake(name)
    op_id = partition + "::" + method.upper()
    if partition == "cluster" and name in ("PrepareOutput", "Subscribe"):
        name = "Cluster" + name
    arms = [(f["name"], rust(f["ty"]), f["tag"]) for f in op["messages"]]
    union(name, arms, True)
    sent = {s["message"] for s in op["transitions"] if s["sender"] == "client"}
    for f in op["messages"]:
        count = f["name"] in sent and write_count(f["ty"], "v")
        if count:
            write_counts.append(f"Self::{name}(view::{name}View::{f['name']}(v)) => {count},")
    if sent:
        for a, ty, _ in arms:
            if a in sent:
                note_lists(qualified(ty))
        message_views.append(invocation("message_view", name + "View", "p::messages::" + name, *[
            f"({a}, {qualified(ty)}, {tag})" for a, ty, tag in arms if a in sent]))
        agreement.append(f"agreement.message::<p::messages::{name}>();")
        received.append(f"{name}(view::{name}View<'a>),")
        received_cases.append(f"{op_id} => Ok(Self::{name}(view::{name}View::validate(body)?)),")
    for case, ty, _ in arms:
        if ty in ("Failure", "wire::OperationError"):
            table = refusals if ty == "Failure" else rejections
            table.append(f"{op_id} => Some(Self::{name}(msg::{name}::{case}(error))),")
    states = op["transitions"]
    tags = ", ".join(f"{case} = {tag}" for case, _, tag in arms)
    catalog.append(f"    {name} = {op_id} [{tags}] {{")
    for s in states:
        catalog.append(f"        {s['from']} {s['sender'].title()} {s['message']} => {s['to']},")
    catalog.append("    }")
    if states[0]["sender"] == "server":
        continue
    first = states[0]["message"]
    payload = next(t for a, t, _ in arms if a == first)
    args = "" if payload == "Empty" else f"input: {payload}"
    value = "Empty {}" if payload == "Empty" else "input"
    if first == "Request" and payload in boxed_requests:
        value = "Box::new(input)"
    opening = f"self.open(msg::{name}::{first}({value}))"
    if name in ("CustodialKey", "RevealSecret", "SecretValue", "RuntimeInputs", "SecretMove", "CheckCertificate", "DeploymentLogs"):
        method += "_wire"
    scope = "Client" if partition == "client" else "ClusterClient"
    client.append(f"impl {scope} {{")
    client.extend("/// " + line for line in op["docs"].splitlines())
    if len(states) == 3 and arms[-1][0] == "Refused" and all(s["to"] == "end" for s in states[1:]):
        result, ty, _ = arms[1]
        result_expr = "*v" if result in ("Result", "Welcome") and ty in boxed_results else "v"
        client.append(f"""pub async fn {method}(&self,{args}) -> Result<{ty}, Error> {{
            match {opening}?.next().await? {{
                msg::{name}::{result}(v) => Ok({result_expr}),
                msg::{name}::Refused(e) => Err(e.into()),
                _ => unreachable!("the graph permits only a result or refusal"),
            }}
        }}""")
    else:
        client.append(f"pub fn {method}(&self,{args}) -> Result<Exchange<msg::{name}>, Error> {{ {opening} }}")
    client.append("}")

write("datamodel/src/protocols.rs", types + messages + ["}"])
write("datamodel/src/records/external.rs", fields)
write("datamodel/src/generated/wire/choices.rs", wire_choices)
write("protocol/src/catalog.rs", catalog + ["}"] + refusals + ["_ => None, }}"] + rejections + ["_ => None, }}}"] + [
    "/// The message of a peer, read where it arrived. An operation that no peer",
    "/// sends a message of has no arm.",
    "#[derive(Clone, Debug)] pub enum Received<'a> {", *received, "}",
    "impl<'a> Received<'a> {",
    "/// Validate the message of the operation. The exchange graph has accepted its tag.",
    "pub fn validate(operation: u32, body: &'a [u8]) -> Result<Self, Error> { match operation {",
    *received_cases, "_ => Err(Error::UnknownOperation), }}",
    "/// The most mutations that one write of the message holds.",
    "pub fn largest_write(&self) -> usize { match self {", *write_counts, "_ => 0, }}}"])
bounds = ["impl Flat for b::Mutation {}"]
split = {s.rust.split("::")[-1] for _, s in schema.roots if s.side == "both"}
for target in sorted(inbound, key=lambda t: view_path(t)[2]):
    m = definitions[target]
    if m["body"]["kind"] != "Record" or view_path(target)[2] == "p::ProposedMutation":
        continue
    module, view, owned = view_path(target)
    named = {"kind": "Named", "value": {"target": target}}
    if flat(named):
        bounds.append(f"impl Flat for {owned} {{}}")
        continue
    within = f"""/// The owned record, where it holds no more items than a limit that the caller states.
        pub fn owned_within(&self, most: usize) -> Option<{owned}> {{
            (self.items() <= most).then(|| self.to_owned_record().expect("validated record"))
        }}"""
    if m["root"] and short(m["name"]) in split:
        bounds.append(f"impl {module}::{view}<&[u8]> {{ {within} }}")
        continue
    if modules[target] != "protocols":
        for name, alts in entity_unions(m, module):
            counts = [(variant(a["ty"]), item_count(a["ty"], "v")) for a in alts]
            bounds.append(f"impl {module}::{name}View<'_> {{\n{ITEMS}\npub fn items(&self) -> usize {{ match self {{"
                          + "".join(f"Self::{a}(v) => {count}," if count else f"Self::{a}(_) => 0," for a, count in counts)
                          + "}}}")
    counts = [count for f in m["body"]["members"] if (count := item_count(f["ty"], f"self.{f['name']}()"))]
    bounds.append(f"""impl {module}::{view}<&[u8]> {{
        {ITEMS}
        pub fn items(&self) -> usize {{ {" + ".join(counts)} }}
        {within}
    }}""")
# An entity record outside the messages of a peer is flat in the same sense: a
# law may hold it owned.
for target in sorted(set(definitions) - inbound, key=lambda t: definitions[t]["name"]):
    m = definitions[target]
    if modules[target] in ("entities/core", "entities/reported", "control") and m["body"]["kind"] == "Record" \
            and flat({"kind": "Named", "value": {"target": target}}):
        bounds.append(f"impl Flat for {view_path(target)[2]} {{}}")
# generate_entities.py runs first: it emits the views of the lists of entities.
existing = set(re.findall(r"^list_view!\((.+)\);$", (crates / "datamodel/src/views/generated.rs").read_text().replace(" ", ""), re.M))
write("datamodel/src/views/external.rs", [
    "use super::*; use crate::{block as b, protocols as p, wire as w};",
    "fn independent<T>(_: &T) -> Result<(), Malformed> { Ok(()) }",
    "scalar_view!(b::AuthorKind);",
    *[f"list_view!({item});" for item in sorted(listed - existing)],
    "pub mod block { use super::*;",
    invocation("union_view", "EventHeaderSessionView", "b::EventHeaderSession",
               "(UserSessionId, u64, 1)", "(AgentSessionId, u64, 2)", "(InstanceSessionId, u64, 3)"),
    *block_views, "}",
    "pub mod wire { use super::*;", *wire_views, "}",
    "pub mod protocols { use super::*;", *views, "}",
    "pub mod messages { use super::*;", *message_views, "}", *bounds,
    "#[cfg(test)] pub(super) fn each_view(agreement: &mut tests::Agreement) {", *agreement, "}"])
write("client/src/operations.rs", client)

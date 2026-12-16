"""e2e inspect datamodel | python3 rust/crates/protocol/generate.py"""
import json
import re
import subprocess
import sys
from pathlib import Path

docs = json.load(sys.stdin)
crates = Path(__file__).resolve().parents[1]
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


def rust(t, name=""):
    k, v = t["kind"], t["value"]
    if k == "Key":
        return rust(keys[v["target"]])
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
        if name == "AuthoredWriteSession":
            assert [(a["ty"]["value"]["name"], a["tag"]) for a in v["alternatives"]] == [
                ("reported.UserSession.id", 1), ("reported.AgentSession.id", 2), ("core.InstanceSession.id", 3)]
            return "block::EventHeaderSession"
        alts = v["alternatives"]
        if [variant(a["ty"]) for a in alts] == ["CustodyAssignmentId", "CustodianPairId"]:
            name = "CustodySource"
            if name in defined_unions:
                return name
        defined_unions.add(name)
        union(name, [(variant(a["ty"]), rust(a["ty"]), a["tag"]) for a in alts])
        return name
    raise ValueError(t)


# Keep large payloads out of the shared frame and engine queues.
boxed_requests = {"ReleaseRequest", "CertificateWrite", "ContributionRequest", "TransferRequest", "SecretWrite"}
boxed_results = {"wire::ViewerMessage", "wire::BlockFrame", "JoinOffer"}


def union(name, arms, message=False):
    output = messages if message else types
    if message:
        # Do not print secret bytes in packet or queue diagnostics.
        output.append(f"""impl std::fmt::Debug for {name} {{
            fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {{
                match self {{""" + "".join(f'Self::{a}(_) => f.write_str("{a}"),' for a, _, _ in arms) + "}}}")
    debug = "" if message else ", Debug"
    if name == "CustodySource":
        debug += ", Copy, Eq, PartialOrd, Ord"
    output.append(f"#[derive(Clone, PartialEq{debug})] pub enum " + name + " {")
    for a, ty, _ in arms:
        if message and ty == name:
            ty = "super::" + ty
        if (name == "DeploymentChangesEntries" or ty in ("CustodialRelease", "LocalInput", "NodeUpdate", "EntityUpdate")
                or (message and ty in ("MintOffer", "JoinOffer", "AcquisitionProof"))
                or (a == "Request" and ty in boxed_requests)
                or (a == "Result" and ty in boxed_results)):
            ty = f"Box<{ty}>"
        if (name == "SubscribeState" and ty in ("wire::ViewerMessage", "wire::BlockFrame")
                or name == "Connect" and ty == "block::Block"):
            ty = f"std::sync::Arc<{ty}>"
        output.append(f"{a}({ty}),")
    output.append("}")
    prefix = "messages::" if message else "p::"
    fields.append(f"union!({prefix}{name}, " + ", ".join(f"{a}: {tag}" for a, _, tag in arms) + ");")


defined_unions = set()
keys = {f["id"]: f["ty"] for d in docs for m in d["definitions"] if m["root"]
        for f in m["body"]["members"] if f["metadata"].get("key")}
targets = {m["id"]: m["name"] for d in docs for m in d["definitions"]}
imports = {"core", "reported", "wire", "materialised", "block", "projections"}
types = ["use crate::{entities::{core,reported}, wire, materialised, projections, block};",
         "use std::collections::BTreeMap;"]
fields = ["use super::*; use crate::{projections, wire, protocols::{self as p, messages}};"]
messages = ["pub mod messages { use super::*;"]
catalog = ["use super::*;", "catalog! {"]
client = ["use super::*; use datamodel::{entities::core,wire,protocols::*};"]
refusals = ["impl Message { pub fn refused(operation: u32, error: payload::Failure) -> Option<Self> { match operation {"]
rejections = ["pub fn rejected(operation: u32, error: datamodel::wire::OperationError) -> Option<Self> { match operation {"]
ops = []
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
        if module == "block" and name not in ("Mutation", "MutationKind", "MutationHeader", "MutationBody"):
            continue
        if module == "wire" and name in ("OperationPartition", "WriteProof", "WebAuthnAssertion", "InstanceSessionRequest",
                "InstanceSessionReply", "InstanceSessionGranted", "InstanceSessionError",
                "InstanceSessionTemporary", "InstanceSessionRefused", "ProjectionNode"):
            continue
        body = m["body"]
        members = sorted(body["members"], key=lambda f: f["tag"])
        declare = module == "protocols"
        if declare:
            name = local(m["name"])
            # The unsigned self-hosted flow still presents a recovery code.
            # Switch this and RotateRootKey together when root proofs are specified.
            if name == "RootProof":
                members = [dict(name="root_key", tag=1, ty=dict(kind="Primitive", value="string"))]
        path = ("p" if declare else module) + "::" + name
        if body["kind"] == "Enum":
            if declare:
                types.append("#[derive(Debug, Copy, Clone, PartialEq, Eq)] #[repr(u32)] pub enum " + name + " {")
                types.extend(f"{f['name']} = {f['tag']}," for f in members)
                types.append("}")
            fields.append(f"enumeration!({path}," + ",".join(f["name"] for f in members) + ");")
            continue
        lines = []
        for f in members:
            t = f["ty"]
            union_name = name + "".join(w.capitalize() for w in f["name"].split("_"))
            if declare:
                lines.append(f"pub {f['name']}: {rust(t, union_name)},")
            elif t["kind"] == "Union":
                alts = t["value"]["alternatives"]
                fields.append(f"union!({module}::{union_name}, " + ", ".join(
                    f"{variant(a['ty'])}: {a['tag']}" for a in alts) + ");")
        if declare:
            default = name in ("LogRecord", "LogResults", "Stats", "MetricSource", "Sample", "MetricResultsLatest")
            derives = ["Clone", "PartialEq"]
            if default:
                derives.append("Default")
            sensitive = name in ("ReplayBatch", "EntityEntry", "TransferTicket", "Credential", "PasswordCredentials", "PasswordChange", "RootProof",
                "NewAdmin", "AdminRecovery", "UserLink", "NewCredentials", "CreatedLink", "AgentRequest",
                "RepositoryCredential", "AcquireRequest", "CustodyTransfer", "DataKeyWrap", "PrimaryValue", "SecretValue", "Upload", "Enrollment", "AuthoredWrite")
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
    for p in doc.get("protocols", []):
        for op in p["operations"]:
            ops.append((p["name"].lower(), op))

for partition, op in sorted(ops, key=lambda pair: (pair[0], pair[1]["tag"])):
    name = op["name"]
    method = snake(name)
    op_id = partition + "::" + method.upper()
    if partition == "cluster" and name == "PrepareOutput":
        name = "ClusterPrepareOutput"
    arms = [(f["name"], rust(f["ty"]), f["tag"]) for f in op["messages"]]
    # The unsigned self-hosted bootstrap still exchanges a recovery code.
    # Switch to the model's challenge and staged rotation together.
    if name == "RotateRootKey":
        arms = [("Request", "Empty", 1), ("Result", "RootProof", 2), ("Refused", "Failure", 3)]
        op["transitions"] = [
            dict(sender="client", message="Request", **{"from":"start", "to":"Processing"}),
            dict(sender="server", message="Result", **{"from":"Processing","to":"end"}),
            dict(sender="server", message="Refused", **{"from":"Processing","to":"end"})]
    union(name, arms, True)
    for case, ty, _ in arms:
        if ty in ("Failure", "wire::OperationError"):
            table = refusals if ty == "Failure" else rejections
            table.append(f"{op_id} => Some(Self::{name}(msg::{name}::{case}(error))),")
    states = op["transitions"]
    catalog.append(f"    {name} = {op_id} {{")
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
    if name in ("RevealSecret", "SecretValue", "RuntimeInputs", "SecretMove", "CheckCertificate"):
        method += "_wire"
    scope = "Client" if partition == "client" else "ClusterClient"
    client.append(f"impl {scope} {{")
    client.extend("/// " + line for line in op["docs"].splitlines())
    if len(states) == 3 and arms[-1][0] == "Refused" and all(s["to"] == "end" for s in states[1:]):
        result, ty, _ = arms[1]
        result_expr = "*v" if result == "Result" and ty in boxed_results else "v"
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
write("protocol/src/catalog.rs", catalog + ["}"] + refusals + ["_ => None, }}"] + rejections + ["_ => None, }}}"])
write("client/src/operations.rs", client)

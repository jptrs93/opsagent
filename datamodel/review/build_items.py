#!/usr/bin/env python3
import hashlib
import json
import os
import re
import subprocess
import sys
import textwrap

HERE = os.path.dirname(os.path.abspath(__file__))
MODEL = os.path.dirname(HERE)
REPO = os.path.dirname(MODEL)
E2E = os.environ.get("E2E", os.path.join(REPO, "..", "e2edesign", "target", "debug", "e2e"))
REGISTER = os.path.join(REPO, "docs", "future-work", "rust-primary-law-register.md")

sys.dont_write_bytecode = True
sys.path.insert(0, HERE)
import asks
import codex
import replies
import notes
import purposes

LEVELS = "value|instance|entity|global|access"
IDENTITY = re.compile(rf"^(?P<module>.+?)\.(?P<level>{LEVELS})\.(?P<rest>.+)$")
OWNED = re.compile(r"^(?P<owner>[A-Za-z_][A-Za-z0-9_]*)@(?P<tag>[A-Z]\d+)\.(?P<law>.+)$")
OPERATION = re.compile(r"^(?P<protocol>[A-Z][A-Za-z]*)\.(?P<op>[A-Z][A-Za-z]*)@(?P<tag>\d+)\.(?P<law>A\d+)$")


def modules():
    names = []
    for line in open(os.path.join(MODEL, "model.root")):
        m = re.match(r"module\s+([^\s@]+)", line)
        if m:
            names.append(m.group(1))
    return sorted(names, key=len, reverse=True)


def code(line):
    out, quoted, i = [], False, 0
    while i < len(line):
        c = line[i]
        if quoted:
            if c == "\\":
                i += 1
            elif c == '"':
                quoted = False
        elif c == '"':
            quoted = True
        elif line.startswith("//", i):
            break
        else:
            out.append(c)
        i += 1
    return "".join(out)


class Source:
    def __init__(self):
        self.laws = {}
        self.fields = {}
        self.decls = {}
        self.transitions = {}
        self.operations = {}

    def scan(self, module, path):
        rel = os.path.relpath(path, REPO)
        lines = open(path).read().split("\n")
        stack = []
        capture = []
        for number, line in enumerate(lines, 1):
            bare = code(line)
            for c in capture:
                c["lines"].append(line)
            opens, closes = bare.count("{"), bare.count("}")
            head = bare.strip()
            if head.startswith("}") and opens:
                self.close(stack, capture)
                closes -= 1
                head = head[1:]
            owner = next((f["tag"] for f in reversed(stack) if f.get("tag")), None)
            operation = next((f["op"] for f in reversed(stack) if f.get("op")), None)
            protocol = next((f["protocol"] for f in reversed(stack) if f.get("protocol")), None)
            field = re.match(r"([a-z_][a-z0-9_]*)@(\d+):", head)
            if field and owner and not (stack and stack[-1].get("laws")):
                self.fields[(module, owner, field.group(1), field.group(2))] = (rel, number, line.strip())
            if opens > closes:
                frame = {}
                tag = re.search(r"@([A-Z]\d+)\b", head)
                if tag:
                    frame["tag"] = tag.group(1)
                    self.decls[(module, tag.group(1))] = (rel, number, head.rstrip("{ ").strip())
                m = re.match(r"protocol\s+(\w+)@", head)
                if m:
                    frame["protocol"] = m.group(1)
                m = re.match(r"operation\s+(\w+)@(\d+)", head)
                if m:
                    frame["op"] = f"{protocol}.{m.group(1)}@{m.group(2)}"
                    self.operations[frame["op"]] = (rel, number)
                if re.match(r"laws\b", head):
                    frame["laws"] = "A" if re.match(r"laws\s+access\b", head) else "S"
                block = None
                if head.startswith("transitions") and owner and not operation:
                    block = self.transitions.setdefault((module, owner), {"file": rel, "line": number, "lines": [line]})
                m = re.match(r"([a-z_][a-z0-9_]*)@(\d+)\b", head)
                if m and stack and stack[-1].get("laws"):
                    numbering = "A" if stack[-1]["laws"] == "A" else ""
                    key = (module, operation or owner, numbering + m.group(2))
                    assert key not in self.laws, key
                    block = self.laws[key] = {"file": rel, "line": number, "name": m.group(1), "lines": [line]}
                if block:
                    frame["capture"] = block
                    capture.append(block)
                stack.append(frame)
            elif closes > opens:
                self.close(stack, capture)

    @staticmethod
    def close(stack, capture):
        frame = stack.pop()
        if frame.get("capture"):
            capture.remove(frame["capture"])


def register():
    rows, section = {}, ""
    for line in open(REGISTER):
        if line.startswith("## "):
            section = line[3:].strip()
        if not line.startswith("| [`"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split(" | ")]
        ids, assessment, evidence, review = cells[0], cells[1], cells[2], " | ".join(cells[3:])
        refs = [f"{os.path.normpath(os.path.join('docs/future-work', p))}:{l}" for p, l in re.findall(r"\]\(([^)#]+)#L(\d+)\)", evidence)]
        review = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", review)
        for identity in re.findall(r"\[`([^`]+)`\]", ids):
            rows[identity.split(" ")[0]] = {
                "assessment": assessment.strip("* "),
                "review": review,
                "evidence": refs,
                "section": section,
            }
    return rows


def listing():
    out = subprocess.run([E2E, "laws", MODEL], check=True, capture_output=True, text=True).stdout
    laws, current = [], None
    for line in out.split("\n"):
        if not line.strip() or line.startswith("Implied by"):
            continue
        if line.startswith(" "):
            current["detail"].append(line.rstrip())
            continue
        parts = line.split("  ", 1)
        current = {"identity": parts[0], "summary": parts[1] if len(parts) > 1 else "", "detail": []}
        laws.append(current)
    return laws


def snippet(lines):
    return textwrap.dedent("\n".join(lines)).strip("\n")


def basis(key):
    for pattern, files, status in notes.BASIS:
        if re.search(pattern, key):
            return files, status
    raise AssertionError(key)


def purpose(item, module):
    key = f"{item['owner']}.{item['name']}"
    if item.get("implied"):
        return purposes.implied(item, module)
    if item["kind"] == "access":
        return purposes.ACCESS.get(key) or purposes.crud(item["owner"], item["name"])
    if key in purposes.LAW:
        return purposes.LAW[key]
    return next((text for pattern, text in purposes.LAW_PATTERNS if re.search(pattern, key)), None)


def digest(item):
    text = json.dumps([item["text"], item.get("claude"), item.get("audit")], sort_keys=True)
    return hashlib.sha256(text.encode()).hexdigest()[:12]


# A law that kept its tag and took a new name: new name -> the name its Codex note and reply were written under.
RENAMED = {
    "SelfHosted.a_web_listener_enabled": "ClusterSettings.a_web_listener_enabled",
    "SelfHosted.listen_addresses_valid": "ClusterSettings.listen_addresses_valid",
    "SelfHosted.web_listeners_differ": "ClusterSettings.web_listeners_differ",
    "NixTarget.local_selector": "NixImageBuild.target_is_local_selector",
    "NixCommit.full_hash": "ContainerSpec.nix_version_is_commit",
    "ExactNodes.max_256_values": "NodeSelector.max_256_values",
    "ExactNodes.sorted_unique": "NodeSelector.sorted_unique",
    "ExactDomains.max_256_values": "DomainSelector.max_256_values",
    "ExactDomains.sorted_unique": "DomainSelector.sorted_unique",
    "ExactNodePermissions.sorted_unique": "NodePermissionSelector.sorted_unique",
    "AuthzExactUsers.distinct": "AuthzUserSelector.users_distinct",
    "AuthzExactServiceAccounts.distinct": "AuthzUserSelector.service_accounts_distinct",
    "Client.ChangePassword.own_account": "Client.ChangePassword.proof",
    "Client.PasskeyRegister.own_account": "Client.PasskeyRegister.proof",
    "Client.DeploymentMove.cluster_admin": "Client.DeploymentMove.both_spaces",
    "Client.PlainValueMove.cluster_admin": "Client.PlainValueMove.both_spaces",
    "Client.AssetMove.cluster_admin": "Client.AssetMove.both_spaces",
    "Client.SecretMove.cluster_admin": "Client.SecretMove.both_spaces",
    "Client.ArchiveStatus.cluster_view": "Client.ArchiveStatus.node_logs",
}

RETIRED = {
    "AuthzSpaceSelector.one_or_the_other",
    "AuthzSpaceSelector.exact_spaces_not_empty",
    "AuthzUserSelector.one_or_the_other",
    "AuthzUserSelector.exact_users_not_empty",
    "AuthzUserSelector.exact_service_accounts_not_empty",
    "AuthzUserSelector.exact_users_approved",
    "NodeSelector.one_or_the_other",
    "NodeSelector.exact_nodes_not_empty",
    "NodePermissionSelector.one_or_the_other",
    "NodePermissionSelector.exact_permissions_not_empty",
    "NodePermissionSelector.max_256_values",
    "DomainSelector.one_or_the_other",
    "DomainSelector.exact_domains_not_empty",
    "AuthzServiceAccountRule.service_accounts_not_empty",
    "NixImageBuild.repo_not_empty",
    "RemoteImage.image_not_empty",
    "ContainerSpec.readiness_only_with_rollover",
    "NixStoreReset.repo_not_empty",
    "AuthzRule.no_system_space",
    "AuthzTemplateRule.no_system_space",
    "AuthzSpaceValues.no_system_space",
    "AuthzDeploymentRule.deployments_not_empty",
    "Deployment.not_in_space_zero",
    "Asset.not_in_system_space",
    "AssetDirectory.not_in_system_space",
    "PlainValue.not_in_system_space",
    "VaultDirectory.not_in_system_space",
    "Secret.system_space",
    "Secret.system_secret_key",
    "Client.ResumeSession.credential",
    "Client.Logout.session",
    "Client.PasskeyLogin.proof",
    "Client.PasswordLogin.proof",
    "Client.Head.session",
    "Client.Subscribe.session",
    "Client.StateSnapshot.session",
    "Client.SubscribeState.session",
    "Client.RecentlyDeleted.session",
    "Client.Releases.session",
    "Client.EntityWrites.author",
    "Client.SecretValue.author",
    "Client.SecretPlacement.author",
    "Client.ViewedUpdates.author",
    "Client.DeploymentMove.grant_edits",
    "Deployment.version_cleared_on_source_change",
    "Deployment.issued_addresses_are_own",
    "Deployment.issued_names_in_own_zone",
    "IssuedName.max_length",
    "IssuedName.not_empty",
    "IssuedName.plain",
    "IssuedTLSMount.extra_names_max",
    "IssuedTLSMount.no_extra_names_with_ca_only",
}

def main():
    subprocess.run([E2E, "check", MODEL], check=True, capture_output=True)
    source = Source()
    names = modules()
    for root, _, files in os.walk(MODEL):
        for f in sorted(files):
            if f.endswith(".dm"):
                path = os.path.join(root, f)
                rel = os.path.relpath(path, MODEL)
                module = next(m for m in names if rel.startswith(m + os.sep))
                source.scan(module, path)
    audit = register()
    used = set()
    items = []
    missing = []
    explained = set()
    for law in listing():
        m = IDENTITY.match(law["identity"])
        module, level, rest = m.group("module"), m.group("level"), m.group("rest")
        item = {"id": law["identity"], "identity": law["identity"], "level": level, "kind": "law", "facts": []}
        op = OPERATION.match(rest)
        owned = OWNED.match(rest)
        if op:
            where = source.laws[(module, f"{op['protocol']}.{op['op']}@{op['tag']}", op["law"])]
            item["owner"] = f"{op['protocol']}.{op['op']}"
            item["name"] = where["name"]
            item["text"] = snippet(where["lines"])
        else:
            assert owned, law["identity"]
            item["owner"] = owned["owner"]
            tail = owned["law"]
            if re.fullmatch(r"A?\d+", tail):
                where = source.laws[(module, owned["tag"], tail)]
                item["name"] = where["name"]
                item["text"] = snippet(where["lines"])
            else:
                item["implied"] = True
                item["name"] = tail
                item["text"] = snippet(law["detail"])
                decl = source.decls[(module, owned["tag"])]
                where = {"file": decl[0], "line": decl[1]}
                f = re.match(r"([a-z_][a-z0-9_]*)@(\d+)\.exists$", tail)
                if f:
                    hit = source.fields.get((module, owned["tag"], f.group(1), f.group(2)))
                    if hit:
                        where = {"file": hit[0], "line": hit[1]}
                        item["facts"].append({"label": "Field", "text": hit[2]})
                if tail == "transitions":
                    block = source.transitions[(module, owned["tag"])]
                    where = block
                    item["text"] = snippet(block["lines"])
        item["where"] = f"{where['file']}:{where['line']}"
        item["file"] = where["file"]
        if law["summary"]:
            item["facts"].append({"label": "Check", "text": law["summary"].split(": ")[-1]})
        if not item.get("implied") and law["detail"]:
            item["facts"].append({"label": "Reads", "text": "\n".join(d.strip() for d in law["detail"])})
        if level == "access":
            item["kind"] = "access"
            key = f"{item['owner']}.{item['name']}"
            used.add(key)
            files, status = basis(key)
            item["basis"] = {"files": files, "status": status}
            note = notes.ACCESS_NOTES.get(key)
            if note:
                item["claude"] = {"rec": note[0], "comment": note[1]}
        else:
            short = law["identity"].replace("entities/", "", 1)
            row = audit.get(short)
            if row:
                item["audit"] = row
            for pattern, rec, comment in notes.LAW_NOTES:
                if re.search(pattern, f"{item['owner']}.{item['name']}"):
                    item["claude"] = {"rec": rec, "comment": comment}
            if row and row["assessment"] == "Conflict" and "claude" not in item:
                item["claude"] = {"rec": notes.CONFLICT_NOTE[0], "comment": notes.CONFLICT_NOTE[1]}
        target = re.search(r"(\w+)\[\w+\] is present", item["text"])
        if target:
            item["target"] = target.group(1)
        item["purpose"] = purpose(item, module)
        if not item["purpose"]:
            missing.append(f"{item['kind']} {item['owner']}.{item['name']}")
        elif not item.get("implied"):
            explained.add((item["kind"], f"{item['owner']}.{item['name']}"))
        item.pop("target", None)
        items.append(item)

    assert not missing, missing
    unknown = set(notes.ACCESS_NOTES) - used
    assert not unknown, unknown
    stray = {k for k in purposes.LAW if ("law", k) not in explained} | {k for k in purposes.ACCESS if ("access", k) not in explained}
    assert not stray, stray

    def section(item):
        if item["kind"] == "access":
            if "." not in item["owner"]:
                return (1, "Access laws of entities", item["owner"])
            protocol = item["owner"].split(".")[0]
            title = "Access laws of client operations" if protocol == "Client" else "Access laws of node operations"
            return (2 if protocol == "Client" else 3, title, os.path.basename(item["file"])[:-3])
        row = item.get("audit")
        if not row:
            return (6, "Laws the audit does not list", item["owner"])
        if row["assessment"] in ("Gap", "Conflict", "Partial", "Outside"):
            order = ["Conflict", "Gap", "Partial", "Outside"].index(row["assessment"])
            return (4, "Laws the audit flags", f"{order + 1}. {row['assessment']}")
        return (5, "Laws the audit found implemented", row["section"])

    stack = []
    for point in notes.OPEN_POINTS:
        stack.append({
            "id": "open." + point["id"],
            "kind": "open",
            "category": point["category"],
            "name": point["title"],
            "text": point["text"],
            "facts": [],
            "refs": point["refs"],
            "claude": {"rec": point["rec"], "comment": point["comment"]},
            "section": "Open points",
            "group": {"missing": "1. Should exist and does not", "not access": "2. Access that should not be access", "remove": "3. To remove", "unclear": "4. Unclear"}[point["category"]],
            "order": 0,
        })
    for item in items:
        order, title, group = section(item)
        item["section"], item["group"], item["order"] = title, group, order
        stack.append(item)
    position = {id(item): n for n, item in enumerate(stack)}
    sections = list(dict.fromkeys(row["section"] for row in audit.values()))

    def group_order(item):
        if item["order"] in (0, 4):
            return item["group"]
        if item["order"] == 5:
            return f"{sections.index(item['group']):03}"
        return ""

    stack.sort(key=lambda i: (i["order"], group_order(i), position[id(i)]))
    seen = set()
    asked = set()
    reviewed = set()
    for item in stack:
        assert item["id"] not in seen, item["id"]
        seen.add(item["id"])
        item["hash"] = digest(item)
        key = item["id"] if item["kind"] == "open" else f"{item['owner']}.{item['name']}"
        if key in asks.ASKS:
            item["ask"] = asks.ASKS[key]
            asked.add(key)
        # A second opinion leaves the question and the saved answer intact.
        noted = RENAMED.get(key, key)
        if noted in codex.NOTES:
            rec, comment = codex.NOTES[noted]
            item["codex"] = {"rec": rec, "comment": comment}
            reviewed.add(noted)
        if noted in replies.REPLIES:
            verdict, comment = replies.REPLIES[noted]
            item["reply"] = {"verdict": verdict, "comment": comment}
        del item["order"]
    assert asked == set(asks.ASKS), set(asks.ASKS) - asked
    # A built-in existence law is gone since 2026-12-15: a comment on one has no card.
    retired = {k for k in codex.NOTES if k.endswith(".exists")} | RETIRED
    assert reviewed == set(codex.NOTES) - retired, set(codex.NOTES) - retired - reviewed
    assert set(replies.REPLIES) - retired <= reviewed, set(replies.REPLIES) - retired - reviewed
    with open(os.path.join(HERE, "items.json"), "w") as f:
        json.dump({"items": stack}, f, indent=1, ensure_ascii=False)
        f.write("\n")
    counts = {}
    for item in stack:
        counts[item["section"]] = counts.get(item["section"], 0) + 1
    for title, n in counts.items():
        print(f"{n:4}  {title}")
    print(f"{len(stack):4}  items")


if __name__ == "__main__":
    main()

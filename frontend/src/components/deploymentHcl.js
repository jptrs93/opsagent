import {FULL_GIT_COMMIT_RE, validateLocalFlakePath} from "./deploymentSource.js";

import {deploymentDeleted, deploymentId, deploymentOf, placementNodeId} from "../lib/deployment.js";
import {formatIpPrefix, IPV4_ANY_PREFIX, IPV6_ANY_PREFIX, parseIpPrefix} from "../lib/ipaddr.js";
import {imageReference, imageRepositoryFromReference, imageVersionFromReference} from "./deploymentSource.js";
import {MAX_U32, gpuCount, resourceProblems, resourcesOf} from "../lib/containerResources.js";
const NETWORK_VIRTUAL = 1;
const NETWORK_HOST = 2;
const PROTOCOL_TCP = 1;
const PROTOCOL_UDP = 2;
const IP_FILTER_ALLOW = 1;
const IP_FILTER_DENY = 2;
const HTTP_BACKEND_H2C = 1;
const HTTP_BACKEND_HTTP1 = 2;
const ACME_CHALLENGE_HTTP01 = 1;
const ACME_CHALLENGE_TLS_ALPN01 = 2;
const UPGRADE_RECREATE = 1;
const UPGRADE_ROLLOVER = 2;
const PERMISSION_READ_WRITE = 1;
const PERMISSION_READ_ONLY = 2;
const PERMISSION_READ_EXECUTE = 3;
const DEFAULT_DATA_PATH = "/data";
const GLOBAL_SPACE_ID = 1;

export const deploymentHclCompletionOptions = [
    {label: "deployment", type: "keyword", info: "Root deployment block"},
    {label: "container", type: "keyword", info: "Container workload"},
    {label: "source", type: "keyword", info: "Container source"},
    {label: "remote_image", type: "keyword", info: "Existing container image"},
    {label: "nix_image_build", type: "keyword", info: "Nix-built container image"},
    {label: "process", type: "keyword", info: "Container process settings"},
    {label: "env_vars", type: "keyword", info: "Environment variables"},
    {label: "resources", type: "keyword", info: "What an instance reserves and is limited to: memory, CPU, GPUs, /dev/shm and file descriptors"},
    {label: "upgrade", type: "keyword", info: "Container upgrade policy"},
    {label: "network", type: "keyword", info: "Deployment networking"},
    {label: "scheduling", type: "keyword", info: "Where and whether the deployment runs"},
    {label: "dedicated_nodes", type: "keyword", info: "Hand-picked placement: one instance per listed node"},
    {label: "nodes", type: "keyword", info: "Nodes the deployment runs on, e.g. [node(\"name\")]"},
    {label: "running", type: "keyword", info: "Desired running state for every scheduling variant"},
    {label: "ingress", type: "keyword", info: "Published routes and ports (virtual mode)"},
    {label: "https", type: "keyword", info: "Terminate HTTPS and route by hostname and path prefix"},
    {label: "tls_passthrough", type: "keyword", info: "Route TLS by SNI without termination"},
    {label: "port_forward", type: "keyword", info: "Publish a TCP or UDP port"},
    {label: "listen", type: "keyword", info: "Where a route is published: node and address selectors"},
    {label: "space", type: "function", info: "Resolve a space by name"},
    {label: "node", type: "function", info: "Resolve a node by name"},
    {label: "service_account", type: "function", info: "Resolve the service account the deployment runs as by name"},
    {label: "secret", type: "function", info: 'Resolve a secret: secret("space", "folder/name"[, version])'},
    {label: "plain_value", type: "function", info: 'Resolve a plain value: plain_value("space", "folder/name"[, version])'},
    {label: "asset", type: "function", info: 'Resolve an asset: asset("space", "folder/key"[, version])'},
    {label: "address", type: "function", info: "Resolve an address by space and deployment name"},
    {label: "mount", type: "function", info: "Mount a typed source"},
    {label: "default_volume", type: "function", info: "The deployment default volume"},
    {label: "deployment", type: "function", info: "Resolve a default volume by space and deployment name"},
    {label: "host_path", type: "function", info: "A host bind-mount path"},
    {label: "issued_tls", type: "function", info: "Platform-issued TLS cert/key files for this deployment; ca_only = true mounts only the workload CA certificate"},
    {label: "acme", type: "function", info: 'Obtain the route certificate via ACME: acme() answers HTTP-01, acme("tls-alpn-01") answers TLS-ALPN-01'},
    {label: "scheduled_node", type: "function", info: "listen node selector: the node the deployment is scheduled on (the default)"},
    {label: "any_node", type: "function", info: "listen node selector: every node that can reach the backend"},
    {label: "any_address", type: "function", info: "listen address selector: every host address"},
    {label: "ipv4", type: "function", info: "listen address selector: every IPv4 host address (0.0.0.0/0)"},
    {label: "ipv6", type: "function", info: "listen address selector: every IPv6 host address (::/0)"},
];

class ParseFailure extends Error {
    constructor(from, to, message) {
        super(message);
        this.from = from;
        this.to = to;
    }
}

function boundedRange(length, from, to) {
    const safeFrom = Math.max(0, Math.min(length, Number.isFinite(from) ? from : 0));
    const safeTo = Math.max(safeFrom, Math.min(length, Number.isFinite(to) ? to : safeFrom));
    return {from: safeFrom, to: safeTo};
}

function diagnostic(text, target, message, severity = "error") {
    const range = boundedRange(text.length, target?.from ?? 0, target?.to ?? Math.min(1, text.length));
    return {...range, severity, message};
}

function tokenize(text) {
    const tokens = [];
    let index = 0;
    const fail = (from, to, message) => { throw new ParseFailure(from, to, message); };

    while (index < text.length) {
        const char = text[index];
        if (/\s/.test(char)) {
            index++;
            continue;
        }
        if (char === "#" || (char === "/" && text[index + 1] === "/")) {
            const newline = text.indexOf("\n", index + 1);
            index = newline < 0 ? text.length : newline + 1;
            continue;
        }
        if (char === "/" && text[index + 1] === "*") {
            const end = text.indexOf("*/", index + 2);
            if (end < 0) fail(index, text.length, "Unclosed block comment.");
            index = end + 2;
            continue;
        }
        if (char === '"') {
            const from = index++;
            let closed = false;
            while (index < text.length) {
                if (text[index] === "\n" || text[index] === "\r") {
                    fail(from, index, "Quoted strings cannot contain a literal newline.");
                }
                if (text[index] === "\\") {
                    index += 2;
                    continue;
                }
                if (text[index] === '"') {
                    index++;
                    closed = true;
                    break;
                }
                index++;
            }
            if (!closed) fail(from, text.length, "Unclosed quoted string.");
            const raw = text.slice(from, index);
            let value;
            try {
                value = JSON.parse(raw);
            } catch {
                fail(from, index, "String must use valid JSON escaping.");
            }
            tokens.push({type: "string", value, from, to: index});
            continue;
        }
        if (/[A-Za-z_]/.test(char)) {
            const from = index++;
            while (index < text.length && /[A-Za-z0-9_-]/.test(text[index])) index++;
            tokens.push({type: "identifier", value: text.slice(from, index), from, to: index});
            continue;
        }
        if (/[0-9]/.test(char) || (char === "-" && /[0-9]/.test(text[index + 1] || ""))) {
            const from = index++;
            while (index < text.length && /[0-9]/.test(text[index])) index++;
            tokens.push({type: "number", value: text.slice(from, index), from, to: index});
            continue;
        }
        if ("{}[](),=".includes(char)) {
            tokens.push({type: char, value: char, from: index, to: index + 1});
            index++;
            continue;
        }
        fail(index, index + 1, `Unexpected character ${JSON.stringify(char)}.`);
    }
    tokens.push({type: "eof", value: "", from: text.length, to: text.length});
    return tokens;
}

class Parser {
    constructor(text) {
        this.text = text;
        this.tokens = tokenize(text);
        this.index = 0;
    }

    current() {
        return this.tokens[this.index];
    }

    take(type, message) {
        const token = this.current();
        if (token.type !== type) {
            throw new ParseFailure(token.from, token.to, message || `Expected ${type}.`);
        }
        this.index++;
        return token;
    }

    accept(type) {
        if (this.current().type !== type) return null;
        return this.tokens[this.index++];
    }

    parse() {
        const body = [];
        while (this.current().type !== "eof") body.push(this.statement());
        return {kind: "document", body, from: 0, to: this.text.length};
    }

    statement() {
        const name = this.take("identifier", "Expected an attribute or block name.");
        if (this.accept("=")) {
            const value = this.expression();
            return {kind: "attribute", name: name.value, nameToken: name, value, from: name.from, to: value.to};
        }
        if (this.accept("{")) return this.blockBody(name);
        const token = this.current();
        throw new ParseFailure(token.from, token.to, `Expected '=' or '{' after ${name.value}. Block labels are not supported.`);
    }

    blockBody(name) {
        const body = [];
        while (this.current().type !== "}" && this.current().type !== "eof") body.push(this.statement());
        const close = this.take("}", `Block ${name.value} is not closed.`);
        return {kind: "block", name: name.value, nameToken: name, body, from: name.from, to: close.to};
    }

    expression() {
        const token = this.current();
        if (token.type === "string") {
            this.index++;
            return {kind: "string", value: token.value, from: token.from, to: token.to};
        }
        if (token.type === "number") {
            this.index++;
            const value = Number(token.value);
            if (!Number.isSafeInteger(value)) throw new ParseFailure(token.from, token.to, "Number must be a safe integer.");
            return {kind: "number", value, from: token.from, to: token.to};
        }
        if (token.type === "identifier") {
            this.index++;
            if ((token.value === "true" || token.value === "false") && this.current().type !== "(") {
                return {kind: "boolean", value: token.value === "true", from: token.from, to: token.to};
            }
            this.take("(", `Expected '(' after ${token.value}.`);
            return this.call(token);
        }
        if (this.accept("[")) return this.list(token.from);
        if (this.accept("{")) return this.object(token.from);
        throw new ParseFailure(token.from, token.to, "Expected a string, integer, boolean, list, object, or function call.");
    }

    call(name) {
        const args = [];
        if (this.current().type !== ")") {
            while (true) {
                args.push(this.expression());
                if (!this.accept(",")) break;
                if (this.current().type === ")") break;
            }
        }
        const close = this.take(")", `Call to ${name.value} must separate arguments with commas and end with ')'.`);
        return {kind: "call", name: name.value, args, from: name.from, to: close.to};
    }

    list(from) {
        const items = [];
        if (this.current().type !== "]") {
            while (true) {
                items.push(this.expression());
                if (!this.accept(",")) break;
                if (this.current().type === "]") break;
            }
        }
        const close = this.take("]", "List items must be separated with commas and the list must end with ']'.");
        return {kind: "list", items, from, to: close.to};
    }

    object(from) {
        const entries = [];
        while (this.current().type !== "}" && this.current().type !== "eof") {
            const name = this.current().type === "string"
                ? this.take("string")
                : this.take("identifier", "Expected an option name or quoted key in the object.");
            this.take("=", `Expected '=' after option ${name.value}.`);
            const value = this.expression();
            entries.push({kind: "attribute", name: name.value, nameToken: name, value, from: name.from, to: value.to});
            this.accept(",");
        }
        const close = this.take("}", "Object is not closed.");
        return {kind: "object", entries, from, to: close.to};
    }
}

function unwrap(value) {
    let current = value;
    const seen = new Set();
    while (current && typeof current === "object" && !Array.isArray(current) && "val" in current && !seen.has(current)) {
        seen.add(current);
        current = current.val;
    }
    return current;
}

// The generic name+version resolvers want one catalog entry per referenceable
// asset version, but asset metas arrive one per asset with a version_refs
// index. Expand them so `stableId` and `version` form the pinnable AssetRef.
function expandAssetVersions(metas) {
    const out = [];
    for (const meta of metas) {
        for (const ref of meta.contentVersions || []) {
            if (!Number(ref?.version || 0)) continue;
            out.push({stableId: Number(meta.id), key: meta.key, spaceId: meta.spaceId, directoryId: Number(meta.directoryId || 0), version: Number(ref.version || 0)});
        }
    }
    return out;
}

function normalizedCatalogs(catalogs) {
    const source = unwrap(catalogs) || {};
    const list = name => {
        const value = unwrap(source[name]);
        return Array.isArray(value) ? value.filter(Boolean) : [];
    };
    return {
        spaces: list("spaces"),
        nodes: list("nodes"),
        assets: expandAssetVersions(list("assets")),
        secretRefs: list("secretRefs"),
        plainValueRefs: list("plainValueRefs"),
        deployments: list("deployments"),
        vaultDirectories: list("vaultDirectories"),
        assetDirectories: list("assetDirectories"),
        serviceAccounts: list("serviceAccounts"),
    };
}

// Deployment catalog entries are DeploymentRecords, bare or wrapped as the
// status rows' {config} items.
function recordOf(item) {
    return item?.config || item;
}

function itemSpace(item, type) {
    if (type === "deployment") return deploymentOf(recordOf(item))?.spaceId;
    return item?.spaceId;
}

function itemName(item, type) {
    if (type === "asset") return item?.key;
    if (type === "deployment") return deploymentOf(recordOf(item))?.name;
    return item?.name;
}

function itemID(item, type) {
    if (type === "deployment") return deploymentOf(recordOf(item))?.id;
    return item?.id;
}

function versionedCollection(catalogs, type) {
    return type === "asset" ? catalogs.assets
        : type === "secret" ? catalogs.secretRefs : catalogs.plainValueRefs;
}

// Values and assets are unique per folder, so a reference names an item by
// its folder path within a space. Directory ids are global; the walk stops
// at the space root (parent 0) or at a folder the catalog does not carry.
export function itemPath(catalogs, type, item) {
    const dirs = (type === "asset" ? catalogs.assetDirectories : catalogs.vaultDirectories) || [];
    const byId = new Map(dirs.map(dir => [Number(dir?.id), dir]));
    const segments = [itemName(item, type) || ""];
    const seen = new Set();
    let current = Number(item?.directoryId || 0);
    while (current && !seen.has(current)) {
        seen.add(current);
        const dir = byId.get(current);
        if (!dir) break;
        segments.unshift(dir.key || "");
        current = Number(dir.parentId || 0);
    }
    return segments.join("/");
}

function scopedItems(items, type, spaceId) {
    return items.filter(item => {
        if (item?.deleted || deploymentDeleted(recordOf(item))) return false;
        const candidateSpace = itemSpace(item, type);
        return candidateSpace === undefined || candidateSpace === null || spaceId === undefined || spaceId === null
            || Number(candidateSpace) === Number(spaceId);
    });
}

function uniqueByID(items, type) {
    const result = new Map();
    for (const item of items) result.set(String(itemID(item, type)), item);
    return [...result.values()];
}

function findByID(items, type, id, spaceId) {
    return scopedItems(items, type, spaceId).find(item => String(itemID(item, type)) === String(id));
}

const referenceFunction = type => type === "plainValue" ? "plain_value" : type;
const referenceLabel = type => type === "plainValue" ? "plain value" : type;

function placeholder(type, id) {
    const suffix = id === undefined || id === null || id === "" ? "missing" : String(id);
    return `__unresolved_${type}_${suffix}`;
}

function quote(value) {
    return JSON.stringify(String(value ?? ""));
}

function nameForID(catalogs, type, id, spaceId) {
    const collection = type === "space" ? catalogs.spaces
        : type === "node" ? catalogs.nodes
            : type === "service_account" ? catalogs.serviceAccounts
            : type === "asset" ? catalogs.assets
                : type === "secret" ? catalogs.secretRefs
                    : type === "plainValue" ? catalogs.plainValueRefs
                        : catalogs.deployments;
    const item = findByID(collection, type, id, type === "deployment" ? spaceId : undefined);
    return itemName(item, type) || placeholder(type, id);
}

// typedRef builds the SecretRef, PlainValueRef, or AssetRef pinning one catalog
// entry: the entity id under its typed key plus the value version.
function typedRef(type, item) {
    return {[`${type}Id`]: Number(item.stableId), version: Number(item.version || 0)};
}

// versionedReferenceForRef renders secret("space", "folder/name"[, version])
// and the plain_value and asset forms. The version is omitted only when it is the
// latest and the caller allows unpinned references.
function versionedReferenceForRef(catalogs, type, ref, pinVersions) {
    const collection = versionedCollection(catalogs, type);
    const id = Number(ref?.[`${type}Id`] || 0);
    const refVersion = Number(ref?.version || 0);
    const item = id && refVersion ? scopedItems(collection, type).find(candidate =>
        Number(candidate?.stableId) === id && Number(candidate?.version || 0) === refVersion) : undefined;
    const path = item ? itemPath(catalogs, type, item) : placeholder(referenceFunction(type), id ? `${id}_v${refVersion}` : "");
    const referenceSpaceId = itemSpace(item, type);
    const space = item ? nameForID(catalogs, "space", referenceSpaceId) : placeholder("space", "");
    const version = Number(item?.version || 0);
    const latestVersion = scopedItems(collection, type, referenceSpaceId)
        .filter(candidate => itemPath(catalogs, type, candidate) === path)
        .reduce((latest, candidate) => Math.max(latest, Number(candidate?.version || 0)), 0);
    const suffix = version > 0 && (pinVersions || version < latestVersion) ? `, ${version}` : "";
    return `${referenceFunction(type)}(${quote(space)}, ${quote(path)}${suffix})`;
}

function deploymentReferenceForID(catalogs, functionName, id) {
    const item = findByID(catalogs.deployments, "deployment", id);
    const name = itemName(item, "deployment") || placeholder("deployment", id);
    const referenceSpaceId = itemSpace(item, "deployment");
    const space = nameForID(catalogs, "space", referenceSpaceId);
    return `${functionName}(${quote(space)}, ${quote(name)})`;
}

function envValueToHcl(envVar, catalogs, pinVersions) {
    const value = envVar?.value || {};
    if (value.secret) {
        return versionedReferenceForRef(catalogs, "secret", value.secret.secret, pinVersions);
    }
    if (value.plainValue) {
        return versionedReferenceForRef(catalogs, "plainValue", value.plainValue.plainValue, pinVersions);
    }
    if (value.address) {
        return deploymentReferenceForID(catalogs, "address", value.address.deploymentId);
    }
    if (value.asset) {
        return versionedReferenceForRef(catalogs, "asset", value.asset.asset, pinVersions);
    }
    return quote(value.literal?.value ?? "");
}

function mountOption(name, value) {
    return value ? `, { ${name} = true }` : "";
}

// listenBlockLines renders one listen selector, omitting attributes at their
// default (scheduled node, any address). A whole-family prefix is the
// ipv4() / ipv6() selector.
function listenBlockLines(entry, catalogs) {
    const lines = [];
    const node = entry?.node?.value;
    if (node?.any) {
        lines.push("node = any_node()");
    } else if (node?.specific?.nodeId) {
        lines.push(`node = node(${quote(nameForID(catalogs, "node", node.specific.nodeId))})`);
    }
    const prefixes = (entry?.addresses || []).map(formatIpPrefix);
    if (prefixes.length === 1 && prefixes[0] === IPV4_ANY_PREFIX) {
        lines.push("address = ipv4()");
    } else if (prefixes.length === 1 && prefixes[0] === IPV6_ANY_PREFIX) {
        lines.push("address = ipv6()");
    } else if (prefixes.length === 1) {
        lines.push(`address = ${quote(prefixes[0])}`);
    } else if (prefixes.length > 1) {
        lines.push(`address = [${prefixes.map(quote).join(", ")}]`);
    }
    return lines;
}

function ipFilterPrefixes(ipFilter, mode) {
    return (ipFilter || []).filter(entry => Number(entry?.mode) === mode).map(entry => formatIpPrefix(entry.prefix));
}

export function deploymentDocumentToHcl(document, catalogs = {}, options = {}) {
    const refs = normalizedCatalogs(catalogs);
    const doc = document || {};
    const identity = doc.identity || {};
    const spec = doc.spec || {};
    const container = spec.workload?.value?.container || {};
    const source = container.source?.value || {};
    const runtime = container.runtime || {};
    const defaultVolume = runtime.defaultVolume || {};
    const networking = spec.networking || {};
    const spaceId = identity.spaceId;
    const pinVersions = Boolean(options.pinVersions);
    const lines = [];
    const add = (depth, line = "") => lines.push(`${"  ".repeat(depth)}${line}`);

    add(0, "deployment {");
    add(1, `name = ${quote(identity.name)}`);
    add(1, `space = space(${quote(nameForID(refs, "space", spaceId))})`);
    if (spec.serviceAccount) add(1, `service_account = service_account(${quote(nameForID(refs, "service_account", spec.serviceAccount))})`);
    add(0);
    add(1, "container {");
    add(2, "source {");
    if (source.nixImageBuild) {
        const nixSource = source.nixImageBuild;
        add(3, "nix_image_build {");
        add(4, `repo = ${quote(nixSource.repo)}`);
        add(4, `flake = ${quote(nixSource.flake)}`);
        if (nixSource.target) add(4, `target = ${quote(nixSource.target)}`);
        add(4, `version = ${quote(container.version)}`);
        add(3, "}");
    } else {
        add(3, "remote_image {");
        add(4, `image = ${quote(imageReference(source.remoteImage?.image, container.version))}`);
        add(3, "}");
    }
    add(2, "}");

    const hasProcess = Boolean(runtime.user || runtime.overrideWorkingDir || (runtime.overrideCommand || []).length);
    if (hasProcess) {
        add(0);
        add(2, "process {");
        if (runtime.user) add(3, `user = ${quote(runtime.user)}`);
        if ((runtime.overrideCommand || []).length) add(3, `command = [${runtime.overrideCommand.map(quote).join(", ")}]`);
        if (runtime.overrideWorkingDir) add(3, `working_dir = ${quote(runtime.overrideWorkingDir)}`);
        add(2, "}");
    }

    const envVars = runtime.envVars || {};
    const envNames = Object.keys(envVars).sort();
    if (envNames.length) {
        add(0);
        add(2, "env_vars = {");
        for (const name of envNames) add(3, `${quote(name)} = ${envValueToHcl(envVars[name], refs, pinVersions)}`);
        add(2, "}");
    }

    const mounts = [];
    if (!defaultVolume.disabled) {
        mounts.push(`mount(default_volume(), ${quote(defaultVolume.containerPath || DEFAULT_DATA_PATH)})`);
    }
    for (const mount of runtime.crossDeploymentMounts || []) {
        const mountSource = deploymentReferenceForID(refs, "deployment", mount?.deploymentId);
        mounts.push(`mount(${mountSource}, ${quote(mount?.containerPath)}${mountOption("read_only", mount?.permission === PERMISSION_READ_ONLY)})`);
    }
    for (const mount of runtime.mounts || []) {
        const mountSource = `host_path(${quote(mount?.hostPath)})`;
        mounts.push(`mount(${mountSource}, ${quote(mount?.containerPath)}${mountOption("read_only", mount?.permission === PERMISSION_READ_ONLY)})`);
    }
    for (const mount of runtime.assetMounts || []) {
        const mountSource = versionedReferenceForRef(refs, "asset", mount?.asset, pinVersions);
        mounts.push(`mount(${mountSource}, ${quote(mount?.containerPath)}${mountOption("executable", mount?.permission === PERMISSION_READ_EXECUTE)})`);
    }
    if (runtime.issuedTlsMount) {
        const extraNames = runtime.issuedTlsMount.extraNames || [];
        const issuedOptions = [];
        if (extraNames.length) issuedOptions.push(`extra_names = [${extraNames.map(quote).join(", ")}]`);
        if (runtime.issuedTlsMount.caOnly) issuedOptions.push("ca_only = true");
        const mountSource = issuedOptions.length
            ? `issued_tls({ ${issuedOptions.join(", ")} })`
            : "issued_tls()";
        mounts.push(`mount(${mountSource}, ${quote(runtime.issuedTlsMount.containerPath)})`);
    }
    if (mounts.length) {
        add(0);
        add(2, "mounts = [");
        for (const mount of mounts) add(3, `${mount},`);
        add(2, "]");
    }

    const resources = runtime.resources || {};
    const stated = value => value !== undefined && value !== null;
    if (stated(resources.memoryBytes) || stated(resources.cpuMillis) || stated(resources.cpuLimitMillis) || gpuCount(resources) || runtime.devShmSizeKb || runtime.fileDescriptorLimit) {
        add(0);
        add(2, "resources {");
        if (stated(resources.memoryBytes)) add(3, `memory_bytes = ${Number(resources.memoryBytes)}`);
        if (stated(resources.cpuMillis)) add(3, `cpu_millis = ${Number(resources.cpuMillis)}`);
        if (stated(resources.cpuLimitMillis)) add(3, `cpu_limit_millis = ${Number(resources.cpuLimitMillis)}`);
        if (gpuCount(resources)) add(3, `nvidia_gpus = ${gpuCount(resources)}`);
        if (runtime.devShmSizeKb) add(3, `dev_shm_size_kb = ${Number(runtime.devShmSizeKb)}`);
        if (runtime.fileDescriptorLimit) add(3, `file_descriptor_limit = ${Number(runtime.fileDescriptorLimit)}`);
        add(2, "}");
    }

    const readinessTimeout = container.readinessSignal?.timeoutSeconds;
    if (container.upgradeStrategy === UPGRADE_ROLLOVER || readinessTimeout) {
        add(0);
        add(2, "upgrade {");
        add(3, `strategy = ${quote(container.upgradeStrategy === UPGRADE_ROLLOVER ? "rollover" : "recreate")}`);
        if (readinessTimeout) add(3, `readiness_timeout_seconds = ${Number(readinessTimeout)}`);
        add(2, "}");
    }

    add(1, "}");
    // Virtual mode is the default, so the network block is rendered only when
    // it carries something: the host-mode opt-out or ingress routes.
    const networkLines = [];
    const addNetwork = (indent, line) => networkLines.push([indent, line]);
    if (networking.mode === NETWORK_HOST) {
        addNetwork(2, 'mode = "host"');
    } else if (networking.mode && networking.mode !== NETWORK_VIRTUAL) {
        addNetwork(2, `mode = ${quote(placeholder("network_mode", networking.mode))}`);
    }
    const routeBlocks = [];
    for (const route of networking.portForwarding || []) {
        const protocol = route?.protocol === PROTOCOL_UDP ? "udp" : "tcp";
        const containerPort = Number(route?.containerPort || 0);
        const hostPort = Number(route?.hostPort || 0);
        const lines = [`protocol = ${quote(protocol)}`, `container_port = ${containerPort}`];
        if (hostPort && hostPort !== containerPort) lines.push(`host_port = ${hostPort}`);
        const allow = ipFilterPrefixes(route?.ipFilter, IP_FILTER_ALLOW);
        if (allow.length) lines.push(`allow = [${allow.map(quote).join(", ")}]`);
        const deny = ipFilterPrefixes(route?.ipFilter, IP_FILTER_DENY);
        if (deny.length) lines.push(`deny = [${deny.map(quote).join(", ")}]`);
        routeBlocks.push({name: "port_forward", lines, listen: []});
    }
    for (const route of networking.ingress || []) {
        const routeConfig = route?.config?.value || {};
        if (routeConfig.https) {
            const config = routeConfig.https;
            const lines = [`hostname = ${quote(route?.hostname)}`, `container_port = ${Number(config.containerPort || 0)}`];
            if (config.pathPrefix && config.pathPrefix !== "/") lines.push(`path_prefix = ${quote(config.pathPrefix)}`);
            if (config.stripPrefix) lines.push("strip_prefix = true");
            if (config.backendProtocol === HTTP_BACKEND_H2C) lines.push('backend = "h2c"');
            if (config.maxRequestBodyBytes) lines.push(`max_request_body_bytes = ${Number(config.maxRequestBodyBytes)}`);
            if (config.flushIntervalMs) lines.push(`flush_interval_ms = ${Number(config.flushIntervalMs)}`);
            const certSource = config.certSource?.value || {};
            if (certSource.secret) {
                lines.push(`cert = ${versionedReferenceForRef(refs, "secret", certSource.secret.secret, pinVersions)}`);
            } else if (certSource.acme) {
                lines.push(certSource.acme.challenge === ACME_CHALLENGE_TLS_ALPN01 ? 'cert = acme("tls-alpn-01")' : "cert = acme()");
            }
            routeBlocks.push({name: "https", lines, listen: route?.listen || []});
            continue;
        }
        const config = routeConfig.tlsPassthrough || {};
        const lines = [`hostname = ${quote(route?.hostname)}`, `container_port = ${Number(config.containerPort || 0)}`];
        if (config.hostPort) lines.push(`host_port = ${Number(config.hostPort)}`);
        routeBlocks.push({name: "tls_passthrough", lines, listen: route?.listen || []});
    }
    if (routeBlocks.length) {
        if (networkLines.length) addNetwork(0);
        addNetwork(2, "ingress {");
        routeBlocks.forEach((block, index) => {
            if (index) addNetwork(0);
            addNetwork(3, `${block.name} {`);
            for (const line of block.lines) addNetwork(4, line);
            for (const entry of block.listen) {
                const listenLines = listenBlockLines(entry, refs);
                if (!listenLines.length) {
                    addNetwork(4, "listen {}");
                    continue;
                }
                addNetwork(4, "listen {");
                for (const line of listenLines) addNetwork(5, line);
                addNetwork(4, "}");
            }
            addNetwork(3, "}");
        });
        addNetwork(2, "}");
    }
    if (networkLines.length) {
        add(0);
        add(1, "network {");
        for (const [indent, line] of networkLines) add(indent, line);
        add(1, "}");
    }
    add(0);
    add(1, "scheduling {");
    add(2, `running = ${doc.scheduling?.running ? "true" : "false"}`);
    add(2, "dedicated_nodes {");
    // No placement yet reads as a placeholder the person is meant to replace,
    // not as an unresolved id.
    const nodeIds = (doc.scheduling?.placement?.value?.dedicatedNodes?.nodes || []).map(Number).filter(Boolean);
    const nodeRefs = nodeIds.length
        ? nodeIds.map(id => `node(${quote(nameForID(refs, "node", id))})`)
        : ['node("select-a-node")'];
    add(3, `nodes = [${nodeRefs.join(", ")}]`);
    add(2, "}");
    add(1, "}");
    add(0, "}");
    return `${lines.join("\n")}\n`;
}

function members(parent, kind, name) {
    return parent?.body?.filter(item => item.kind === kind && (!name || item.name === name)) || [];
}

function firstAttribute(parent, name) {
    return members(parent, "attribute", name)[0] || null;
}

function firstBlock(parent, name) {
    return members(parent, "block", name)[0] || null;
}

function validateMembers(text, diagnostics, parent, allowedAttributes, allowedBlocks, dynamicAttributes = false, repeatableBlocks = new Set()) {
    const seen = new Set();
    for (const item of parent?.body || []) {
        const key = `${item.kind}:${item.name}`;
        const repeatable = item.kind === "block" && repeatableBlocks.has(item.name);
        if (seen.has(key) && !repeatable) diagnostics.push(diagnostic(text, item.nameToken, `${item.name} is declared more than once.`));
        seen.add(key);
        if (item.kind === "attribute" && !dynamicAttributes && !allowedAttributes.has(item.name)) {
            diagnostics.push(diagnostic(text, item.nameToken, `Attribute ${item.name} is not valid in ${parent.name || "the document"}.`));
        }
        if (item.kind === "block" && !allowedBlocks.has(item.name)) {
            diagnostics.push(diagnostic(text, item.nameToken, `Block ${item.name} is not valid in ${parent.name || "the document"}.`));
        }
    }
}

function requireAttribute(text, diagnostics, parent, name) {
    const attr = firstAttribute(parent, name);
    if (!attr) diagnostics.push(diagnostic(text, parent, `Required attribute ${name} is missing.`));
    return attr;
}

function atMostOneBlock(text, diagnostics, parent, name) {
    const blocks = members(parent, "block", name);
    if (blocks.length > 1) diagnostics.push(diagnostic(text, blocks[1], `${parent.name || "Document"} allows at most one ${name} block.`));
    return blocks[0] || null;
}

function exactlyOneBlock(text, diagnostics, parent, name) {
    const blocks = members(parent, "block", name);
    if (blocks.length !== 1) diagnostics.push(diagnostic(text, blocks[1] || parent, `${parent.name || "Document"} requires exactly one ${name} block.`));
    return blocks[0] || null;
}

function stringValue(text, diagnostics, attr, description, {nonempty = false} = {}) {
    if (!attr) return null;
    if (attr.value.kind !== "string") {
        diagnostics.push(diagnostic(text, attr.value, `${description} must be a quoted string.`));
        return null;
    }
    if (nonempty && !attr.value.value) {
        diagnostics.push(diagnostic(text, attr.value, `${description} cannot be empty.`));
        return null;
    }
    return attr.value.value;
}

function booleanValue(text, diagnostics, attr, description) {
    if (!attr) return null;
    if (attr.value.kind !== "boolean") {
        diagnostics.push(diagnostic(text, attr.value, `${description} must be true or false.`));
        return null;
    }
    return attr.value.value;
}

function integerValue(text, diagnostics, attr, description, minimum = 0, maximum = Number.MAX_SAFE_INTEGER) {
    if (!attr) return null;
    if (attr.value.kind !== "number" || attr.value.value < minimum || attr.value.value > maximum) {
        diagnostics.push(diagnostic(text, attr.value, `${description} must be an integer from ${minimum} to ${maximum}.`));
        return null;
    }
    return attr.value.value;
}

function resolveNamed(text, diagnostics, expression, type, name, catalogs, spaceId, options = {}) {
    const collection = type === "space" ? catalogs.spaces
        : type === "node" ? catalogs.nodes
            : type === "service_account" ? catalogs.serviceAccounts
                : catalogs.deployments;
    let matches = scopedItems(collection, type, type === "deployment" ? spaceId : undefined)
        .filter(item => itemName(item, type) === name);
    if (type === "deployment" && options.nodeId !== undefined && options.nodeId !== null) {
        matches = matches.filter(item => placementNodeId(recordOf(item)) === Number(options.nodeId));
    }
    if (type === "deployment" && options.preferNodeId !== undefined && options.preferNodeId !== null) {
        // Same name may exist on several nodes; the local node shadows the
        // others, but a name unique to another node still resolves.
        const ownNode = matches.filter(item => placementNodeId(recordOf(item)) === Number(options.preferNodeId));
        if (ownNode.length > 0) matches = ownNode;
    }
    matches = uniqueByID(matches, type);
    if (matches.length === 0) {
        const scope = type === "node" ? " in the cluster"
            : type === "deployment" ? " in the selected space"
                : "";
        diagnostics.push(diagnostic(text, expression, `No ${type.replace("_", " ")} named ${quote(name)} exists${scope}.`));
        return null;
    }
    if (matches.length > 1) {
        diagnostics.push(diagnostic(text, expression, `${type[0].toUpperCase()}${type.slice(1)} reference ${quote(name)} is ambiguous.`));
        return null;
    }
    return matches[0];
}

function deploymentReference(text, diagnostics, expression, catalogs, nodeId, {anyNode = false} = {}) {
    if (expression.kind !== "call" || !["address", "deployment"].includes(expression.name)
        || expression.args.length !== 2
        || expression.args.some(argument => argument.kind !== "string" || !argument.value)) {
        diagnostics.push(diagnostic(text, expression, `${expression.name || "Deployment reference"} must use ${expression.name || "deployment"}("space", "deployment").`));
        return null;
    }
    const space = resolveNamed(text, diagnostics, expression.args[0], "space", expression.args[0].value, catalogs);
    if (!space) return null;
    return resolveNamed(text, diagnostics, expression, "deployment", expression.args[1].value, catalogs, Number(space.id),
        anyNode ? {preferNodeId: nodeId} : {nodeId});
}

function typedReference(text, diagnostics, attr, functionName, type, catalogs, spaceId) {
    if (!attr) return null;
    const expression = attr.value;
    if (expression.kind !== "call" || expression.name !== functionName || expression.args.length !== 1 || expression.args[0].kind !== "string" || !expression.args[0].value) {
        diagnostics.push(diagnostic(text, expression, `${attr.name} must use ${functionName}("name").`));
        return null;
    }
    return resolveNamed(text, diagnostics, expression, type, expression.args[0].value, catalogs, spaceId);
}

function validateObject(text, diagnostics, expression, allowed) {
    if (!expression || expression.kind !== "object") {
        diagnostics.push(diagnostic(text, expression, "Options must be an object."));
        return new Map();
    }
    const options = new Map();
    for (const entry of expression.entries) {
        if (options.has(entry.name)) diagnostics.push(diagnostic(text, entry.nameToken, `Option ${entry.name} is declared more than once.`));
        options.set(entry.name, entry);
        if (!allowed.has(entry.name)) diagnostics.push(diagnostic(text, entry.nameToken, `Option ${entry.name} is not valid here.`));
    }
    return options;
}

function optionBoolean(text, diagnostics, options, name) {
    const option = options.get(name);
    if (!option) return false;
    return booleanValue(text, diagnostics, option, `Option ${name}`) ?? false;
}

const capitalize = word => `${word[0].toUpperCase()}${word.slice(1)}`;

function referenceShape(type) {
    return `${referenceFunction(type)}("space", "${type === "asset" ? "folder/key" : "folder/name"}"[, version])`;
}

// versionedReference resolves secret("space", "folder/name"[, version]) and
// the plain_value and asset forms. The space is explicit and must be the
// deployment's own or the global space; the path is the item's folder path
// within that space; an omitted version selects the latest.
function versionedReference(text, diagnostics, expression, type, catalogs, spaceId) {
    const args = expression?.args || [];
    const label = `${capitalize(referenceLabel(type))} references`;
    if (args.length === 1 || (args.length === 2 && args[1].kind === "object")) {
        diagnostics.push(diagnostic(text, expression, `${label} are ${referenceShape(type)}; the { version, space } options object is gone.`));
        return null;
    }
    if (args.length < 2 || args.length > 3 || args[0].kind !== "string" || !args[0].value
        || args[1].kind !== "string" || !args[1].value) {
        diagnostics.push(diagnostic(text, expression, `${label} are ${referenceShape(type)}.`));
        return null;
    }
    let version = null;
    if (args.length === 3) {
        if (args[2].kind !== "number" || !Number.isInteger(args[2].value) || args[2].value < 1) {
            diagnostics.push(diagnostic(text, args[2], `${capitalize(referenceLabel(type))} version must be a positive integer.`));
            return null;
        }
        version = args[2].value;
    }
    const space = resolveNamed(text, diagnostics, args[0], "space", args[0].value, catalogs);
    if (!space) return null;
    // Reference locality: a deployment may pin secrets, plain values, and assets
    // only from its own space or the global space.
    if (spaceId !== undefined && spaceId !== null
        && Number(space.id) !== Number(spaceId) && Number(space.id) !== GLOBAL_SPACE_ID) {
        diagnostics.push(diagnostic(text, args[0], `${label} may only use the deployment's space or the global space.`));
        return null;
    }
    const path = args[1].value;
    let matches = scopedItems(versionedCollection(catalogs, type), type, Number(space.id))
        .filter(item => itemPath(catalogs, type, item) === path);
    if (version !== null) {
        matches = matches.filter(item => Number(item?.version || 0) === version);
    } else {
        const latest = matches.reduce((best, item) => Math.max(best, Number(item?.version || 0)), -1);
        if (latest >= 0) matches = matches.filter(item => Number(item?.version || 0) === latest);
    }
    matches = uniqueByID(matches, type);
    if (matches.length === 0) {
        const suffix = version !== null ? ` version ${version}` : "";
        diagnostics.push(diagnostic(text, expression, `No ${referenceLabel(type)} at ${quote(path)}${suffix} exists in space ${quote(args[0].value)}.`));
        return null;
    }
    if (matches.length > 1) {
        diagnostics.push(diagnostic(text, expression, `${capitalize(referenceLabel(type))} reference ${quote(path)} is ambiguous.`));
        return null;
    }
    return matches[0];
}

function parseMounts(text, diagnostics, attr, catalogs, spaceId, nodeId, runtime) {
    runtime.defaultVolume ||= {};
    runtime.defaultVolume.disabled = true;
    if (!attr) return;
    if (attr.value.kind !== "list") {
        diagnostics.push(diagnostic(text, attr.value, "mounts must be a list of mount(...) calls."));
        return;
    }
    let defaultVolumes = 0;
    const mounts = [];
    const assetMounts = [];
    for (const expression of attr.value.items) {
        if (expression.kind !== "call" || expression.name !== "mount" || expression.args.length < 2 || expression.args.length > 3) {
            diagnostics.push(diagnostic(text, expression, 'Each mount must use mount(source, "/container/path"[, options]).'));
            continue;
        }
        const [source, pathExpression, optionsExpression] = expression.args;
        if (pathExpression.kind !== "string") {
            diagnostics.push(diagnostic(text, pathExpression, "Mount container path must be a quoted string."));
            continue;
        }
        if (source.kind !== "call") {
            diagnostics.push(diagnostic(text, source, "Mount source must be a typed function call."));
            continue;
        }
        if (source.name === "default_volume" && source.args.length === 0) {
            defaultVolumes++;
            if (defaultVolumes > 1) diagnostics.push(diagnostic(text, source, "Only one default volume mount is allowed."));
            if (optionsExpression) diagnostics.push(diagnostic(text, optionsExpression, "Default volume mounts do not accept options."));
            runtime.defaultVolume.disabled = false;
            if (pathExpression.value !== DEFAULT_DATA_PATH) runtime.defaultVolume.containerPath = pathExpression.value;
            continue;
        }
        if (source.name === "asset") {
            const asset = versionedReference(text, diagnostics, source, "asset", catalogs, spaceId);
            const options = optionsExpression ? validateObject(text, diagnostics, optionsExpression, new Set(["executable"])) : new Map();
            if (asset) {
                assetMounts.push({
                    asset: typedRef("asset", asset),
                    containerPath: pathExpression.value,
                    permission: optionBoolean(text, diagnostics, options, "executable")
                        ? PERMISSION_READ_EXECUTE
                        : PERMISSION_READ_ONLY,
                });
            }
            continue;
        }
        if (source.name === "deployment") {
            const options = optionsExpression ? validateObject(text, diagnostics, optionsExpression, new Set(["read_only"])) : new Map();
            const deployment = deploymentReference(text, diagnostics, source, catalogs, nodeId);
            if (!deployment) continue;
            mounts.push({
                deploymentId: deploymentId(recordOf(deployment)),
                containerPath: pathExpression.value,
                permission: optionBoolean(text, diagnostics, options, "read_only")
                    ? PERMISSION_READ_ONLY
                    : PERMISSION_READ_WRITE,
            });
            continue;
        }
        if (source.name === "issued_tls" && source.args.length <= 1) {
            if (runtime.issuedTlsMount) {
                diagnostics.push(diagnostic(text, source, "Only one issued_tls mount is allowed."));
                continue;
            }
            if (optionsExpression) diagnostics.push(diagnostic(text, optionsExpression, "issued_tls mounts do not accept mount options."));
            let extraNames = [];
            let caOnly = false;
            if (source.args.length === 1) {
                const issuedOptions = validateObject(text, diagnostics, source.args[0], new Set(["extra_names", "ca_only"]));
                const namesAttr = issuedOptions.get("extra_names");
                if (namesAttr) {
                    const namesExpression = namesAttr.value;
                    if (namesExpression.kind !== "list" || namesExpression.items.some(item => item.kind !== "string")) {
                        diagnostics.push(diagnostic(text, namesExpression, "extra_names must be a list of quoted strings."));
                    } else {
                        extraNames = namesExpression.items.map(item => item.value);
                    }
                }
                caOnly = optionBoolean(text, diagnostics, issuedOptions, "ca_only");
                if (caOnly && extraNames.length) {
                    diagnostics.push(diagnostic(text, source.args[0], "extra_names are not allowed with ca_only."));
                }
            }
            runtime.issuedTlsMount = {
                containerPath: pathExpression.value,
                ...(extraNames.length ? {extraNames} : {}),
                ...(caOnly ? {caOnly} : {}),
            };
            continue;
        }
        if (source.name === "host_path" && source.args.length === 1 && source.args[0].kind === "string") {
            const options = optionsExpression ? validateObject(text, diagnostics, optionsExpression, new Set(["read_only"])) : new Map();
            mounts.push({
                hostPath: source.args[0].value,
                containerPath: pathExpression.value,
                permission: optionBoolean(text, diagnostics, options, "read_only")
                    ? PERMISSION_READ_ONLY
                    : PERMISSION_READ_WRITE,
            });
            continue;
        }
        diagnostics.push(diagnostic(text, source, 'Mount source must be default_volume(), asset("space", "folder/key"[, version]), deployment("space", "deployment"), host_path("/host"), or issued_tls([{ extra_names = [...] }]).'));
    }
    const crossDeploymentMounts = mounts.filter(mount => mount.deploymentId);
    const customMounts = mounts.filter(mount => mount.hostPath);
    if (crossDeploymentMounts.length) runtime.crossDeploymentMounts = crossDeploymentMounts;
    if (customMounts.length) runtime.mounts = customMounts;
    if (assetMounts.length) runtime.assetMounts = assetMounts;
}

function parseEnvVars(text, diagnostics, block, attr, catalogs, spaceId, nodeId, container) {
    if (!block && !attr) return;
    if (block && attr) diagnostics.push(diagnostic(text, attr, "env_vars must be declared only once."));
    if (block) validateMembers(text, diagnostics, block, new Set(), new Set(), true);
    if (attr && attr.value.kind !== "object") {
        diagnostics.push(diagnostic(text, attr.value, "env_vars must be an object."));
        return;
    }
    const envVars = {};
    const setEnv = (name, value) => Object.defineProperty(envVars, name, {
        value,
        enumerable: true,
        configurable: true,
        writable: true,
    });
    const entries = attr?.value?.entries || members(block, "attribute");
    for (const entry of entries) {
        if (Object.hasOwn(envVars, entry.name)) {
            diagnostics.push(diagnostic(text, entry.nameToken, `Environment variable ${quote(entry.name)} is declared more than once.`));
            continue;
        }
        const value = entry.value;
        if (value.kind === "string") {
            setEnv(entry.name, {value: {literal: {value: value.value}}});
            continue;
        }
        if (value.kind === "call" && value.name === "config") {
            diagnostics.push(diagnostic(text, value, PLAIN_VALUE_RENAME_HINT));
            continue;
        }
        if (value.kind !== "call" || !["secret", "plain_value", "asset", "address"].includes(value.name)) {
            diagnostics.push(diagnostic(text, value, 'Environment values must be strings or typed references such as secret("space", "folder/name", 1) or address("space", "deployment").'));
            continue;
        }
        const type = value.name === "address" ? "deployment" : value.name === "plain_value" ? "plainValue" : value.name;
        let item;
        if (value.name === "address") {
            // Address references may target deployments on any node, unlike
            // cross-deployment mounts which are node-local.
            item = deploymentReference(text, diagnostics, value, catalogs, nodeId, {anyNode: true});
        } else {
            item = versionedReference(text, diagnostics, value, type, catalogs, spaceId);
        }
        if (!item) continue;
        if (value.name === "secret") setEnv(entry.name, {value: {secret: {secret: typedRef("secret", item)}}});
        if (value.name === "plain_value") setEnv(entry.name, {value: {plainValue: {plainValue: typedRef("plainValue", item)}}});
        if (value.name === "asset") setEnv(entry.name, {value: {asset: {asset: typedRef("asset", item)}}});
        if (value.name === "address") {
            const record = recordOf(item);
            setEnv(entry.name, {value: {address: {deploymentId: deploymentId(record), spaceId: Number(deploymentOf(record)?.spaceId || 0)}}});
        }
    }
    container.envVars = envVars;
}

const PLAIN_VALUE_RENAME_HINT = 'Plain value references are plain_value("space", "folder/name"[, version]); config is the previous name of plain_value.';
const INGRESS_BLOCK_HINT = "Ingress routes are declared as blocks: ingress { https { ... } tls_passthrough { ... } port_forward { ... } }.";
const SCHEDULING_BLOCK_HINT = 'Placement and desired state live in the scheduling block: scheduling { running = true dedicated_nodes { nodes = [node("name")] } }.';
const SOURCE_VERSION_HINT = 'version is declared inside the source block: nix_image_build { version = "…" }, or the tag of remote_image { image = "repository:tag" }.';
const SOURCE_RENAME_HINT = 'Source blocks are remote_image { image = "repository:tag" } and nix_image_build { repo, flake, version }; container_image and nix_docker_build are their previous names.';
const IMAGE_VERSION_HINT = 'A container image is versioned by its reference: image = "repository:tag" or "repository@sha256:…"; there is no separate version attribute.';

function portValue(text, diagnostics, attr, description) {
    return integerValue(text, diagnostics, attr, description, 1, 65535);
}

// Ingress is served by the deployment's own node until netproxy can dial
// backends on other machines, so a node selector may only name that node.
function parseListenBlocks(text, diagnostics, parent, catalogs, nodeId) {
    const entries = [];
    for (const block of members(parent, "block", "listen")) {
        validateMembers(text, diagnostics, block, new Set(["node", "address"]), new Set());
        const entry = {};
        const nodeAttr = firstAttribute(block, "node");
        if (nodeAttr) {
            const value = nodeAttr.value;
            if (value.kind === "call" && value.name === "scheduled_node" && value.args.length === 0) {
                // The default: omitted from the stored selector.
            } else if (value.kind === "call" && value.name === "any_node" && value.args.length === 0) {
                entry.node = {value: {any: {}}};
            } else if (value.kind === "call" && value.name === "node" && value.args.length === 1 && value.args[0].kind === "string" && value.args[0].value) {
                const node = resolveNamed(text, diagnostics, value, "node", value.args[0].value, catalogs);
                if (node && nodeId !== null && nodeId !== undefined && Number(node.id) !== Number(nodeId)) {
                    diagnostics.push(diagnostic(text, value, "Ingress is served by the deployment's own node; listen node must be that node."));
                } else if (node) {
                    entry.node = {value: {specific: {nodeId: Number(node.id)}}};
                }
            } else {
                diagnostics.push(diagnostic(text, value, 'listen node must be scheduled_node(), node("name"), or any_node().'));
            }
        }
        const addressAttr = firstAttribute(block, "address");
        if (addressAttr) {
            const value = addressAttr.value;
            const literals = value.kind === "string" ? [value] : value.kind === "list" ? value.items : null;
            if (value.kind === "call" && value.name === "any_address" && value.args.length === 0) {
                // The default: an empty address list.
            } else if (value.kind === "call" && value.name === "ipv4" && value.args.length === 0) {
                entry.addresses = [parseIpPrefix(IPV4_ANY_PREFIX)];
            } else if (value.kind === "call" && value.name === "ipv6" && value.args.length === 0) {
                entry.addresses = [parseIpPrefix(IPV6_ANY_PREFIX)];
            } else if (literals && literals.length) {
                const prefixes = [];
                for (const item of literals) {
                    const prefix = item.kind === "string" ? parseIpPrefix(item.value) : null;
                    if (!prefix) {
                        diagnostics.push(diagnostic(text, item, "listen address entries must be quoted IP addresses or CIDR prefixes."));
                        continue;
                    }
                    prefixes.push(prefix);
                }
                if (prefixes.length) entry.addresses = prefixes;
            } else {
                diagnostics.push(diagnostic(text, value, 'listen address must be an IP or CIDR string, a list of them, ipv4(), ipv6(), or any_address().'));
            }
        }
        entries.push(entry);
    }
    return entries;
}

function parseIngressBlock(text, diagnostics, block, networking, catalogs, spaceId, nodeId) {
    if (!block) return 0;
    validateMembers(text, diagnostics, block, new Set(), new Set(["port_forward", "tls_passthrough", "https"]), false,
        new Set(["port_forward", "tls_passthrough", "https"]));
    const portForwarding = [];
    const ingress = [];
    let count = 0;
    for (const route of members(block, "block")) {
        if (route.name === "port_forward") {
            count++;
            validateMembers(text, diagnostics, route, new Set(["protocol", "container_port", "host_port", "allow", "deny"]), new Set());
            const protocolAttr = requireAttribute(text, diagnostics, route, "protocol");
            const protocol = stringValue(text, diagnostics, protocolAttr, "Port-forward protocol");
            if (protocolAttr && protocol !== null && protocol !== "tcp" && protocol !== "udp") {
                diagnostics.push(diagnostic(text, protocolAttr.value, 'Port-forward protocol must be "tcp" or "udp".'));
            }
            const containerPort = portValue(text, diagnostics, requireAttribute(text, diagnostics, route, "container_port"), "Port-forward container_port");
            const hostPortAttr = firstAttribute(route, "host_port");
            const hostPort = hostPortAttr ? portValue(text, diagnostics, hostPortAttr, "Port-forward host_port") : containerPort;
            if (protocol === null || containerPort === null || hostPort === null || (protocol !== "tcp" && protocol !== "udp")) continue;
            const forward = {
                protocol: protocol === "tcp" ? PROTOCOL_TCP : PROTOCOL_UDP,
                hostPort,
                containerPort,
            };
            const ipFilter = [];
            for (const [name, mode] of [["allow", IP_FILTER_ALLOW], ["deny", IP_FILTER_DENY]]) {
                const attr = firstAttribute(route, name);
                if (!attr) continue;
                for (const prefix of ipPrefixList(text, diagnostics, attr, `Port-forward ${name}`) || []) ipFilter.push({mode, prefix});
            }
            if (ipFilter.length) forward.ipFilter = ipFilter;
            portForwarding.push(forward);
            continue;
        }
        if (route.name === "tls_passthrough") {
            count++;
            validateMembers(text, diagnostics, route, new Set(["hostname", "container_port", "host_port"]), new Set(["listen"]), false, new Set(["listen"]));
            const hostname = stringValue(text, diagnostics, requireAttribute(text, diagnostics, route, "hostname"), "TLS passthrough hostname", {nonempty: true});
            const containerPort = portValue(text, diagnostics, requireAttribute(text, diagnostics, route, "container_port"), "TLS passthrough container_port");
            const hostPortAttr = firstAttribute(route, "host_port");
            const hostPort = hostPortAttr ? portValue(text, diagnostics, hostPortAttr, "TLS passthrough host_port") : 0;
            const listen = parseListenBlocks(text, diagnostics, route, catalogs, nodeId);
            if (hostname === null || containerPort === null || hostPort === null) continue;
            const tlsPassthrough = {containerPort};
            if (hostPort) tlsPassthrough.hostPort = hostPort;
            const entry = {hostname, config: {value: {tlsPassthrough}}};
            if (listen.length) entry.listen = listen;
            ingress.push(entry);
            continue;
        }
        if (route.name === "https") {
            count++;
            validateMembers(text, diagnostics, route,
                new Set(["hostname", "container_port", "host_port", "path_prefix", "strip_prefix", "backend", "max_request_body_bytes", "flush_interval_ms", "cert"]),
                new Set(["listen"]), false, new Set(["listen"]));
            const hostPortAttr = firstAttribute(route, "host_port");
            if (hostPortAttr) diagnostics.push(diagnostic(text, hostPortAttr.nameToken, "https is always published on 443; host_port is not configurable."));
            const hostname = stringValue(text, diagnostics, requireAttribute(text, diagnostics, route, "hostname"), "HTTPS hostname", {nonempty: true});
            const containerPort = portValue(text, diagnostics, requireAttribute(text, diagnostics, route, "container_port"), "HTTPS container_port");
            const httpsConfig = {containerPort, backendProtocol: HTTP_BACKEND_HTTP1};
            const pathPrefixAttr = firstAttribute(route, "path_prefix");
            if (pathPrefixAttr) {
                const prefix = stringValue(text, diagnostics, pathPrefixAttr, "HTTPS path_prefix", {nonempty: true});
                if (prefix !== null && !prefix.startsWith("/")) {
                    diagnostics.push(diagnostic(text, pathPrefixAttr.value, "HTTPS path_prefix must start with /."));
                } else if (prefix !== null) {
                    httpsConfig.pathPrefix = prefix;
                }
            }
            const stripAttr = firstAttribute(route, "strip_prefix");
            if (stripAttr && booleanValue(text, diagnostics, stripAttr, "HTTPS strip_prefix")) httpsConfig.stripPrefix = true;
            const backendAttr = firstAttribute(route, "backend");
            if (backendAttr) {
                const backend = stringValue(text, diagnostics, backendAttr, "HTTPS backend");
                if (backend !== null && backend !== "h2c" && backend !== "http1") {
                    diagnostics.push(diagnostic(text, backendAttr.value, 'HTTPS backend must be "http1" or "h2c".'));
                } else if (backend === "h2c") {
                    httpsConfig.backendProtocol = HTTP_BACKEND_H2C;
                }
            }
            const maxBodyAttr = firstAttribute(route, "max_request_body_bytes");
            if (maxBodyAttr) {
                const maxBody = integerValue(text, diagnostics, maxBodyAttr, "HTTPS max_request_body_bytes", 1);
                if (maxBody) httpsConfig.maxRequestBodyBytes = maxBody;
            }
            const flushAttr = firstAttribute(route, "flush_interval_ms");
            if (flushAttr) {
                const flush = integerValue(text, diagnostics, flushAttr, "HTTPS flush_interval_ms", 1, 60000);
                if (flush) httpsConfig.flushIntervalMs = flush;
            }
            const certAttr = firstAttribute(route, "cert");
            if (certAttr) {
                const value = certAttr.value;
                if (value.kind === "call" && value.name === "acme") {
                    const challenge = acmeChallenge(value.args);
                    if (challenge) {
                        httpsConfig.certSource = {value: {acme: {challenge}}};
                    } else {
                        diagnostics.push(diagnostic(text, value, 'HTTPS cert acme() takes one optional method: "http-01" or "tls-alpn-01".'));
                    }
                } else if (value.kind === "call" && value.name === "secret") {
                    const item = versionedReference(text, diagnostics, value, "secret", catalogs, spaceId);
                    if (item) httpsConfig.certSource = {value: {secret: {secret: typedRef("secret", item)}}};
                } else {
                    diagnostics.push(diagnostic(text, value, 'HTTPS cert must be acme([method]) or secret("space", "folder/name"[, version]).'));
                }
            }
            const listen = parseListenBlocks(text, diagnostics, route, catalogs, nodeId);
            if (hostname === null || containerPort === null) continue;
            const entry = {hostname, config: {value: {https: httpsConfig}}};
            if (listen.length) entry.listen = listen;
            ingress.push(entry);
        }
    }
    if (portForwarding.length) networking.portForwarding = portForwarding;
    if (ingress.length) networking.ingress = ingress;
    return count;
}

function acmeChallenge(args) {
    if (args.length === 0) return ACME_CHALLENGE_HTTP01;
    if (args.length !== 1 || args[0].kind !== "string") return 0;
    if (args[0].value === "http-01") return ACME_CHALLENGE_HTTP01;
    if (args[0].value === "tls-alpn-01") return ACME_CHALLENGE_TLS_ALPN01;
    return 0;
}

function ipPrefixList(text, diagnostics, entry, description) {
    if (entry.value.kind !== "list") {
        diagnostics.push(diagnostic(text, entry.value, `${description} must be a list of IP addresses or CIDR prefixes.`));
        return null;
    }
    const prefixes = [];
    for (const item of entry.value.items) {
        const prefix = item.kind === "string" ? parseIpPrefix(item.value) : null;
        if (!prefix) {
            diagnostics.push(diagnostic(text, item, `${description} entries must be quoted IP addresses or CIDR prefixes.`));
            continue;
        }
        prefixes.push(prefix);
    }
    return prefixes;
}

function parseValidatedDocument(text, ast, catalogs, constraints, diagnostics) {
    validateMembers(text, diagnostics, ast, new Set(), new Set(["deployment"]));
    const roots = members(ast, "block", "deployment");
    if (roots.length !== 1) diagnostics.push(diagnostic(text, roots[1] || ast, "Document requires exactly one deployment block."));
    const deployment = roots[0];
    if (!deployment) return null;
    // Identity (name, space) sits directly in the deployment block; placement
    // and desired state live in the scheduling block, mirroring the API's
    // Scheduling message. Attributes from the previous shapes are accepted by
    // validateMembers so the hint is their only diagnostic.
    for (const moved of ["node", "desired_running"]) {
        const attr = firstAttribute(deployment, moved);
        if (attr) diagnostics.push(diagnostic(text, attr.nameToken, SCHEDULING_BLOCK_HINT));
    }
    validateMembers(text, diagnostics, deployment, new Set(["name", "space", "service_account", "node", "desired_running"]), new Set(["container", "network", "scheduling"]));

    const nameAttr = requireAttribute(text, diagnostics, deployment, "name");
    const spaceAttr = requireAttribute(text, diagnostics, deployment, "space");
    const name = stringValue(text, diagnostics, nameAttr, "Deployment name", {nonempty: true});
    const space = typedReference(text, diagnostics, spaceAttr, "space", "space", catalogs);
    const spaceId = space ? Number(space.id) : null;
    const account = typedReference(text, diagnostics, firstAttribute(deployment, "service_account"), "service_account", "service_account", catalogs);

    const scheduling = exactlyOneBlock(text, diagnostics, deployment, "scheduling");
    let nodesAttr = null;
    let nodeId = null;
    let running = null;
    if (scheduling) {
        for (const moved of ["node", "desired_running"]) {
            const attr = firstAttribute(scheduling, moved);
            if (attr) diagnostics.push(diagnostic(text, attr.nameToken, SCHEDULING_BLOCK_HINT));
        }
        validateMembers(text, diagnostics, scheduling, new Set(["running", "node", "desired_running"]), new Set(["dedicated_nodes"]));
        running = booleanValue(text, diagnostics, requireAttribute(text, diagnostics, scheduling, "running"), "running");
        const dedicated = exactlyOneBlock(text, diagnostics, scheduling, "dedicated_nodes");
        if (dedicated) {
            validateMembers(text, diagnostics, dedicated, new Set(["nodes"]), new Set());
            nodesAttr = requireAttribute(text, diagnostics, dedicated, "nodes");
            nodeId = parseDedicatedNodes(text, diagnostics, nodesAttr, catalogs);
        }
    }

    const containers = members(deployment, "block", "container");
    if (containers.length !== 1) diagnostics.push(diagnostic(text, containers[1] || deployment, "Deployment requires exactly one container block."));
    const containerBlock = containers[0];
    const sourceValue = {};
    const runtime = {defaultVolume: {disabled: true}};
    const container = {source: {value: sourceValue}, runtime, upgradeStrategy: UPGRADE_RECREATE};
    let version = null;
    let versionAttr = null;
    if (containerBlock) {
        const movedVersion = firstAttribute(containerBlock, "version");
        if (movedVersion) diagnostics.push(diagnostic(text, movedVersion.nameToken, SOURCE_VERSION_HINT));
        validateMembers(text, diagnostics, containerBlock, new Set(["env_vars", "mounts", "version"]), new Set(["source", "process", "env_vars", "resources", "upgrade"]));
        const source = exactlyOneBlock(text, diagnostics, containerBlock, "source");
        if (source) {
            // The previous block names are accepted by validateMembers so the
            // rename hint is their only diagnostic.
            validateMembers(text, diagnostics, source, new Set(), new Set(["remote_image", "nix_image_build", "container_image", "nix_docker_build"]));
            const variants = source.body.filter(item => item.kind === "block");
            if (variants.length !== 1) {
                diagnostics.push(diagnostic(text, variants[1] || source, "Source requires exactly one remote_image or nix_image_build block."));
            }
            const variant = variants[0];
            if (variant?.name === "container_image" || variant?.name === "nix_docker_build") {
                diagnostics.push(diagnostic(text, variant.nameToken, SOURCE_RENAME_HINT));
            }
            if (variant?.name === "remote_image") {
                // The version is the reference's tag or digest; a separate
                // attribute is the previous shape and only earns the hint.
                const movedVersion = firstAttribute(variant, "version");
                if (movedVersion) diagnostics.push(diagnostic(text, movedVersion.nameToken, IMAGE_VERSION_HINT));
                validateMembers(text, diagnostics, variant, new Set(["image", "version"]), new Set());
                const imageAttr = requireAttribute(text, diagnostics, variant, "image");
                const reference = stringValue(text, diagnostics, imageAttr, "Container image", {nonempty: true});
                if (reference !== null) {
                    const repository = imageRepositoryFromReference(reference);
                    if (!repository) {
                        diagnostics.push(diagnostic(text, imageAttr.value, "Container image must name a repository before its tag."));
                    } else {
                        sourceValue.remoteImage = {image: repository};
                        versionAttr = imageAttr;
                        version = imageVersionFromReference(reference);
                    }
                }
            }
            if (variant?.name === "nix_image_build") {
                validateMembers(text, diagnostics, variant, new Set(["repo", "flake", "target", "version"]), new Set());
                const repo = stringValue(text, diagnostics, requireAttribute(text, diagnostics, variant, "repo"), "Nix repository", {nonempty: true});
                const flakeAttr = requireAttribute(text, diagnostics, variant, "flake");
                const flake = stringValue(text, diagnostics, flakeAttr, "Nix flake", {nonempty: true});
                if (flake !== null && !validateLocalFlakePath(flake).ok) {
                    diagnostics.push(diagnostic(text, flakeAttr?.value || flakeAttr, validateLocalFlakePath(flake).message));
                }
                const targetAttr = firstAttribute(variant, "target");
                const target = stringValue(text, diagnostics, targetAttr, "Nix target");
                if (target !== null && target !== "" && !target.startsWith(".#")) diagnostics.push(diagnostic(text, targetAttr.value, 'Nix target must begin with ".#".'));
                if (repo !== null && flake !== null) {
                    sourceValue.nixImageBuild = {repo, flake};
                    if (targetAttr && target !== null) sourceValue.nixImageBuild.target = target;
                }
            }
            if (variant?.name === "nix_image_build") {
                versionAttr = requireAttribute(text, diagnostics, variant, "version");
                version = stringValue(text, diagnostics, versionAttr, "Version");
            }
        }

        const process = firstBlock(containerBlock, "process");
        if (process) {
            validateMembers(text, diagnostics, process, new Set(["user", "command", "working_dir"]), new Set());
            const userAttr = firstAttribute(process, "user");
            const user = stringValue(text, diagnostics, userAttr, "Process user");
            if (userAttr && user !== null) runtime.user = user;
            const commandAttr = firstAttribute(process, "command");
            if (commandAttr) {
                if (commandAttr.value.kind !== "list" || commandAttr.value.items.some(item => item.kind !== "string")) {
                    diagnostics.push(diagnostic(text, commandAttr.value, "Process command must be a list of quoted strings."));
                } else {
                    runtime.overrideCommand = commandAttr.value.items.map(item => item.value);
                }
            }
            const workingDirAttr = firstAttribute(process, "working_dir");
            const workingDir = stringValue(text, diagnostics, workingDirAttr, "Process working_dir");
            if (workingDirAttr && workingDir !== null) runtime.overrideWorkingDir = workingDir;
        }

        parseEnvVars(text, diagnostics, firstBlock(containerBlock, "env_vars"), firstAttribute(containerBlock, "env_vars"), catalogs, spaceId, nodeId, runtime);
        parseMounts(text, diagnostics, firstAttribute(containerBlock, "mounts"), catalogs, spaceId, nodeId, runtime);

        const resources = firstBlock(containerBlock, "resources");
        const resourceAttrs = {};
        if (resources) {
            validateMembers(text, diagnostics, resources, new Set(["memory_bytes", "cpu_millis", "cpu_limit_millis", "nvidia_gpus", "dev_shm_size_kb", "file_descriptor_limit"]), new Set());
            resourceAttrs.memory = firstAttribute(resources, "memory_bytes");
            resourceAttrs.cpu = firstAttribute(resources, "cpu_millis");
            resourceAttrs.cpuLimit = firstAttribute(resources, "cpu_limit_millis");
            resourceAttrs.gpus = firstAttribute(resources, "nvidia_gpus");
            const statedResources = resourcesOf({
                memoryBytes: integerValue(text, diagnostics, resourceAttrs.memory, "memory_bytes", 1),
                cpuMillis: integerValue(text, diagnostics, resourceAttrs.cpu, "cpu_millis", 1, MAX_U32),
                cpuLimitMillis: integerValue(text, diagnostics, resourceAttrs.cpuLimit, "cpu_limit_millis", 1, MAX_U32),
                gpus: integerValue(text, diagnostics, resourceAttrs.gpus, "nvidia_gpus", 1, MAX_U32),
            });
            if (statedResources) runtime.resources = statedResources;
            const devShmAttr = firstAttribute(resources, "dev_shm_size_kb");
            const devShm = integerValue(text, diagnostics, devShmAttr, "dev_shm_size_kb", 1);
            if (devShmAttr && devShm !== null) runtime.devShmSizeKb = devShm;
            const limitAttr = firstAttribute(resources, "file_descriptor_limit");
            const limit = integerValue(text, diagnostics, limitAttr, "file_descriptor_limit", 1);
            if (limitAttr && limit !== null) runtime.fileDescriptorLimit = limit;
        }

        const upgrade = firstBlock(containerBlock, "upgrade");
        if (upgrade) {
            validateMembers(text, diagnostics, upgrade, new Set(["strategy", "readiness_timeout_seconds"]), new Set());
            const strategyAttr = firstAttribute(upgrade, "strategy");
            const strategy = stringValue(text, diagnostics, strategyAttr, "Upgrade strategy");
            if (strategyAttr && strategy !== "recreate" && strategy !== "rollover") {
                diagnostics.push(diagnostic(text, strategyAttr.value, 'Upgrade strategy must be "recreate" or "rollover".'));
            } else if (strategy === "rollover") {
                container.upgradeStrategy = UPGRADE_ROLLOVER;
            }
            const timeoutAttr = firstAttribute(upgrade, "readiness_timeout_seconds");
            const timeout = integerValue(text, diagnostics, timeoutAttr, "readiness_timeout_seconds", 1);
            if (timeoutAttr && timeout !== null) container.readinessSignal = {timeoutSeconds: timeout};
        }
        // Rollover needs a readiness signal; without a timeout the server
        // default applies.
        if (container.upgradeStrategy === UPGRADE_ROLLOVER && !container.readinessSignal) container.readinessSignal = {};
        const node = (catalogs.nodes || []).find(item => Number(item.id) === Number(nodeId));
        for (const problem of resourceProblems(runtime.resources, {rollover: container.upgradeStrategy === UPGRADE_ROLLOVER, capacity: node?.capacity, nodeName: node?.name || ''})) {
            diagnostics.push(diagnostic(text, resourceAttrs[problem.field]?.value || resources, problem.text));
        }
    }

    // The network block is optional: virtual mode is the default, and the block
    // exists to opt out with mode = "host" or to declare ingress routes.
    const network = atMostOneBlock(text, diagnostics, deployment, "network");
    const networking = {mode: NETWORK_VIRTUAL};
    if (network) {
        const ingressAttr = firstAttribute(network, "ingress");
        if (ingressAttr) diagnostics.push(diagnostic(text, ingressAttr.nameToken, INGRESS_BLOCK_HINT));
        validateMembers(text, diagnostics, network, new Set(["mode", "ingress"]), new Set(["ingress"]));
        const modeAttr = firstAttribute(network, "mode");
        const mode = stringValue(text, diagnostics, modeAttr, "Network mode");
        if (mode !== null && mode !== "virtual" && mode !== "host") {
            diagnostics.push(diagnostic(text, modeAttr.value, 'Network mode must be "virtual" or "host".'));
        } else if (mode === "host") {
            networking.mode = NETWORK_HOST;
        }
        const routeCount = parseIngressBlock(text, diagnostics, firstBlock(network, "ingress"), networking, catalogs, spaceId, nodeId);
        if (mode === "host" && routeCount) diagnostics.push(diagnostic(text, network, "Host networking cannot contain ingress routes."));
    }

    if (running && version !== null && !version) {
        diagnostics.push(diagnostic(text, versionAttr?.value || versionAttr, sourceValue.remoteImage
            ? 'Container image must include a tag or digest (image = "repository:tag") while running is true.'
            : "Version cannot be empty while running is true."));
    }
    if (sourceValue.nixImageBuild && version && !FULL_GIT_COMMIT_RE.test(version)) {
        diagnostics.push(diagnostic(text, versionAttr?.value || versionAttr, "Version must be a full 40-character commit sha."));
    }
    const immutableName = unwrap(constraints?.immutableName);
    if (immutableName !== undefined && immutableName !== null && name !== null && name !== String(immutableName)) {
        diagnostics.push(diagnostic(text, nameAttr?.value || nameAttr, `Deployment name is immutable and must remain ${quote(immutableName)}.`));
    }
    const immutableSpaceId = unwrap(constraints?.immutableSpaceId);
    if (immutableSpaceId !== undefined && immutableSpaceId !== null && spaceId !== null && Number(spaceId) !== Number(immutableSpaceId)) {
        const current = (catalogs.spaces || []).find(item => Number(item.id) === Number(immutableSpaceId));
        diagnostics.push(diagnostic(text, spaceAttr?.value || spaceAttr,
            `Deployment space is immutable and must remain ${quote(current?.name || `space ${immutableSpaceId}`)}. To move the deployment to another space, stop it and use Move in its inspector.`));
    }
    const immutableNodeId = unwrap(constraints?.immutableNodeId);
    if (immutableNodeId !== undefined && immutableNodeId !== null && nodeId !== null && Number(nodeId) !== Number(immutableNodeId)) {
        diagnostics.push(diagnostic(text, nodesAttr?.value || nodesAttr, "Deployment node placement is immutable."));
    }

    if (diagnostics.some(item => item.severity === "error")) return null;
    container.version = version;
    return {
        identity: {name, spaceId},
        scheduling: {running, placement: {value: {dedicatedNodes: {nodes: nodeId ? [nodeId] : []}}}},
        spec: {workload: {value: {container}}, ...(account ? {serviceAccount: Number(account.id)} : {}), networking},
    };
}

// parseDedicatedNodes resolves nodes = [node("name")] to the single node id the
// current scheduler supports.
function parseDedicatedNodes(text, diagnostics, attr, catalogs) {
    if (!attr) return null;
    const list = attr.value;
    if (list.kind !== "list") {
        diagnostics.push(diagnostic(text, list, 'nodes must be a list of node references: nodes = [node("name")].'));
        return null;
    }
    if (list.items.length !== 1) {
        diagnostics.push(diagnostic(text, list, list.items.length === 0
            ? "nodes must name the node the deployment runs on."
            : "Only one node is currently supported."));
        return null;
    }
    const expression = list.items[0];
    if (expression.kind !== "call" || expression.name !== "node" || expression.args.length !== 1 || expression.args[0].kind !== "string" || !expression.args[0].value) {
        diagnostics.push(diagnostic(text, expression, 'nodes entries must use node("name").'));
        return null;
    }
    const node = resolveNamed(text, diagnostics, expression, "node", expression.args[0].value, catalogs);
    return node ? Number(node.id) : null;
}

export function parseDeploymentHcl(text, catalogs = {}, constraints = {}) {
    const source = String(text ?? "");
    const diagnostics = [];
    let ast;
    try {
        ast = new Parser(source).parse();
    } catch (error) {
        if (error instanceof ParseFailure) {
            diagnostics.push(diagnostic(source, error, error.message));
            return {document: null, diagnostics};
        }
        throw error;
    }
    const document = parseValidatedDocument(source, ast, normalizedCatalogs(catalogs), unwrap(constraints) || {}, diagnostics);
    return {document, diagnostics};
}

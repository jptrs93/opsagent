import {readGrant, readTemplate} from "/src/access/records.js";
import {rulesOf} from "/src/access/model.js";
import * as model from "/src/capi/model.js";
import {Capi} from "/src/capi/capi.js";
import {AGENT_VERSION, CURRENT_SESSION_ID, NODE, SIGNED_IN_USER, SPACE, T, buildDataset, bytesOf, commitSha} from "./data.js";
import {runSpaces, writePolicies} from "/fixtures/nodeAccess.js";
import {CORE, REPORTED, counts, gone, goneElement, blockFrame, gonePath, metadataOf, put, status} from "/src/state/frames.js";

const NODE_ACCESS_INPUTS = new Set([T.NODE, T.SPACE, T.NODE_ACCESS_POLICY]);
const VERSIONED = new Set([T.DEPLOYMENT, T.SECRET, T.PLAIN_VALUE, T.ASSET]);
const VALUES = new Set([T.SECRET, T.PLAIN_VALUE, T.ASSET]);
const STATUSES = new Set([T.INSTANCE_STATUS, T.NODE_STATUS]);
const RECONCILING_WHOLE = new Set([T.SYSTEM_CONFIG, T.NETWORK_POLICY, T.SPACE_DOMAIN_POLICY, T.NODE_ACCESS_POLICY, T.SPACE]);
const MIN = 60e3, HOUR = 3600e3, DAY = 86400e3;

export const rt = (name, value) => model[`decode${name}`](model[`encode${name}`](value).buffer);
const clone = (value) => structuredClone(value);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const migration = {rootPrepared: false};
const migrationReadiness = () => {
    const nodes = [{nodeId: 2, name: "worker-a", keyStated: true}, {nodeId: 3, name: "worker-b", keyStated: false}];
    const blockers = [{kind: 1, id: 4, name: "priya"}, {kind: 4, id: 12, name: "edge-proxy"}];
    return {ready: false, rootPrepared: migration.rootPrepared, nodes, blockers};
};
const refuse = (status, displayErr) => Object.assign(new Error(displayErr), {status, apiErr: {displayErr}});
const abortError = () => new DOMException("The operation was aborted.", "AbortError");

const by = (user, agent = false) => ({user, agent});

// The store keeps the write of an entity as {createdTime, updatedTime,
// blockSeq, author} with version or valueVersion, author being {user, agent}
// as the pages read one. These state it as the wire does.
const LOG_BYTES_A_BLOCK = 2_350;
const writeOf = (meta) => ({blockSeq: meta.blockSeq, time: meta.updatedTime, author: meta.author.user, agentSession: meta.author.agent ? 1 : 0, createdTime: meta.createdTime, written: meta.written});
const versionOf = (type, meta) => type === T.DEPLOYMENT || STATUSES.has(type) ? Number(meta.version || 1) : VALUES.has(type) ? Number(meta.valueVersion || 1) : 0;
// wrapperOf is a version of a deployment in a history answer. With no entity
// it is the version that deletes.
const wrapperOf = (entity, meta, version = Number(meta.version || 1)) =>
    ({metadata: metadataOf({...writeOf(meta), version}), ...(entity ? {deployment: entity} : {})});
const entryTime = (e) => e.value.version ? Number(e.value.version.metadata.acceptance.time) : e.value.status.updatedAt.getTime();

// --- store ----------------------------------------------------------------------

class Store {
    constructor(dataset) {
        this.blockSeq = 0;
        this.entries = new Map();
        this.subscribers = new Set();
        this.sidecars = dataset.sidecars;
        this.deleted = dataset.deleted || [];
        this.counted = new Map();
        for (const row of dataset.rows) this.#record(row.type, row.id, row.entity, by(row.author, row.agent), row.at, row.meta);
        if (this.sidecars.backupStatus) Object.assign(this.sidecars.backupStatus, {localBlockSeq: this.blockSeq, remoteBlockSeq: this.blockSeq - 1});
    }

    key(type, id) { return `${type}:${id}`; }

    #record(type, id, entity, author, at, extra = {}) {
        const key = this.key(type, id);
        const list = this.entries.get(key) || [];
        const first = list[0]?.meta;
        // A status is a version of the statuses of its instance or its node.
        if (STATUSES.has(type)) extra = {...extra, version: Number(first?.version || 0) + 1};
        const meta = {createdTime: first ? first.createdTime : at, updatedTime: at, blockSeq: ++this.blockSeq, author, ...extra};
        this.lastTime = Math.max(this.lastTime || 0, Number(at) || 0);
        const item = {type, id, entity: clone(entity), meta};
        if (VERSIONED.has(type)) list.push(item);
        else list.splice(0, list.length, item);
        this.entries.set(key, list);
        return item;
    }

    latest(type, id) {
        const list = this.entries.get(this.key(type, id));
        return list ? list[list.length - 1] : undefined;
    }

    get(type, id) {
        const item = this.latest(type, id);
        return item ? clone(item.entity) : undefined;
    }

    all(type) {
        const out = [];
        for (const list of this.entries.values()) if (list[0].type === type) out.push(list[list.length - 1]);
        return out;
    }

    history(type, id) { return this.entries.get(this.key(type, id)) || []; }

    nextId(type) { return this.all(type).reduce((max, item) => Math.max(max, Number(item.id)), 0) + 1; }

    // where names what the path of an entity needs beside its id. An
    // instance or a status whose deployment is gone has no path, and neither
    // has a final instance or its status: the view state holds neither.
    where(type, entity, meta) {
        if (type === T.INSTANCE || type === T.INSTANCE_STATUS) {
            const instance = type === T.INSTANCE ? entity : this.latest(T.INSTANCE, entity.instanceId)?.entity;
            if (instance?.state === 2) return undefined;
            const deployment = this.latest(T.DEPLOYMENT, instance?.deployment?.deploymentId)?.entity;
            return deployment ? {space: Number(deployment.spaceId || 0), deployment: Number(deployment.id), version: versionOf(type, meta)} : undefined;
        }
        if (type === T.AGENT_SESSION || type === T.USER_SESSION || type === T.AGENT_SESSION_INVITE) return {user: Number(entity.userId || 0)};
        return {space: Number(entity.spaceId || 0), version: versionOf(type, meta)};
    }

    leaves(item) {
        const where = this.where(item.type, item.entity, item.meta);
        if (!where) return [];
        if (STATUSES.has(item.type)) return status(item.type, item.id, item.entity, where);
        return [put(item.type, item.id, item.entity, writeOf(item.meta), where)];
    }

    removal(type, id) {
        const item = this.latest(type, id);
        const where = item && this.where(type, item.entity, item.meta);
        if (!where) return [];
        if (type === T.SPACE) return [gonePath(CORE, [2, id]), gonePath(REPORTED, [1, id])];
        if (type === T.DEPLOYMENT) return [goneElement(type, id, where), gonePath(REPORTED, [1, where.space, 2, id])];
        if (STATUSES.has(type)) return [gonePath(REPORTED, status(type, id, item.entity, where)[0].path.slice(0, -1))];
        return [VERSIONED.has(type) ? goneElement(type, id, where) : gone(type, id, where)];
    }

    // counts is the count leaf of each entity type, which a cluster admin is
    // sent. The fixture counts what it holds, and the versions of the
    // deployments its dataset lists as deleted. It prunes nothing.
    counts() {
        const by = new Map();
        const add = (type, field, n = 1) => {
            const counted = by.get(type) || {};
            counted[field] = (counted[field] || 0) + n;
            by.set(type, counted);
        };
        const running = new Map();
        for (const item of this.all(T.INSTANCE)) {
            if (item.entity.state === 2) continue;
            const deployment = Number(item.entity.deployment?.deploymentId);
            running.set(deployment, (running.get(deployment) || new Set()).add(Number(item.entity.deployment.version)));
        }
        // A version of a value is reconciling while the current version of
        // a deployment pins it.
        const pinned = new Set();
        for (const item of this.all(T.DEPLOYMENT)) {
            for (const env of Object.values(item.entity?.spec?.workload?.value?.container?.runtime?.envVars || {})) {
                const secret = env.value?.secret?.secret, plain = env.value?.plainValue?.plainValue, asset = env.value?.asset?.asset;
                if (secret) pinned.add(`${T.SECRET}:${secret.secretId}:${secret.version}`);
                if (plain) pinned.add(`${T.PLAIN_VALUE}:${plain.plainValueId}:${plain.version}`);
                if (asset) pinned.add(`${T.ASSET}:${asset.assetId}:${asset.version}`);
            }
        }
        const applied = new Set(this.all(T.AUTHZ_GRANT).filter((item) => !item.entity.disabled).map((item) => Number(item.entity.grant?.value?.template?.templateId || 0)));
        for (const list of this.entries.values()) {
            const {type, id, entity, meta} = list[list.length - 1];
            const versions = Number(meta.version || 1);
            if (STATUSES.has(type)) {
                add(type, "total", versions);
                if (type === T.INSTANCE_STATUS && this.latest(T.INSTANCE, id)?.entity.state === 2) add(type, "finalised", versions);
                else add(type, "latest");
                continue;
            }
            add(type, "total");
            if (type === T.DEPLOYMENT) {
                add(type, "reconciling");
                add(type, "versionsTotal", list.length);
                add(type, "versionsReconciling", Math.min(list.length, new Set([versions, ...(running.get(Number(id)) || [])]).size));
            } else if (type === T.INSTANCE) add(type, entity.state === 2 ? "finalised" : "reconciling");
            else if (type === T.NODE) add(type, entity.status === 8 ? "evicted" : "reconciling");
            else if (VALUES.has(type)) {
                const held = new Set(list.map((item) => Number(item.meta.valueVersion || 1)));
                const reconciling = [...held].filter((v) => pinned.has(`${type}:${id}:${v}`)).length;
                add(type, "versionsTotal", held.size);
                add(type, "versionsReconciling", reconciling);
                add(type, "reconciling", reconciling ? 1 : 0);
            } else if (type === T.AUTHZ_GRANT) add(type, "reconciling", entity.disabled ? 0 : 1);
            else if (type === T.AUTHZ_GRANT_TEMPLATE) add(type, "reconciling", applied.has(Number(id)) ? 1 : 0);
            else if (RECONCILING_WHOLE.has(type)) add(type, "reconciling");
        }
        const deletedVersions = this.deleted.reduce((sum, d) => sum + Number(d.version || 1), 0);
        for (const [field, n] of [["total", this.deleted.length], ["deleted", this.deleted.length], ["versionsTotal", deletedVersions], ["versionsDeleted", deletedVersions]]) add(T.DEPLOYMENT, field, n);
        return [...by].map(([type, counted]) => counts(STATUSES.has(type) ? REPORTED : CORE, type, counted));
    }

    // countChanges is the count leaves that differ from the ones last sent.
    countChanges() {
        return this.counts().filter((change) => {
            const key = `${change.tree}/${change.path[1]}`, leaf = change.leaf.join(",");
            if (this.counted.get(key) === leaf) return false;
            this.counted.set(key, leaf);
            return true;
        });
    }

    snapshot() {
        const changes = [];
        for (const list of this.entries.values()) {
            for (const item of VERSIONED.has(list[0].type) ? list : [list[list.length - 1]]) changes.push(...this.leaves(item));
        }
        this.counted.clear();
        changes.push(...this.countChanges());
        return {...blockFrame(this.blockSeq, changes, {time: this.lastTime}), logSizeBytes: this.blockSeq * LOG_BYTES_A_BLOCK};
    }

    // receipt is the answer of a write endpoint: each entity whole, a
    // versioned one as the removal of its element and then every version.
    receipt(written) {
        const changes = [], seen = new Set();
        for (const {type, id} of written) {
            const list = this.entries.get(this.key(type, id)) || [];
            if (seen.has(this.key(type, id)) || !list.length) continue;
            seen.add(this.key(type, id));
            if (VERSIONED.has(type)) changes.push(goneElement(type, id, this.where(type, list[0].entity, list[0].meta)));
            for (const item of VERSIONED.has(type) ? list : list.slice(-1)) changes.push(...this.leaves(item));
        }
        return rt("BlockFrame", blockFrame(this.blockSeq, changes));
    }

    // ops: [{op: "create"|"update"|"delete", type, id, entity, valueChanged}]
    commit(user, ops) {
        const time = Date.now();
        const changes = [], written = [];
        for (const op of ops) {
            if (op.op === "delete") {
                changes.push(...this.removal(op.type, op.id));
                this.entries.delete(this.key(op.type, op.id));
                ++this.blockSeq;
                continue;
            }
            const prev = this.latest(op.type, op.id)?.meta || {};
            if (op.type === T.INSTANCE && op.entity.state === 2) {
                changes.push(...this.removal(T.INSTANCE_STATUS, op.id), ...this.removal(T.INSTANCE, op.id));
            }
            const extra = {};
            if (op.type === T.DEPLOYMENT) {
                extra.version = Number(prev.version || 0) + 1;
            }
            if (VALUES.has(op.type)) {
                extra.valueVersion = Number(prev.valueVersion || 0) + (op.valueChanged === false && prev.valueVersion ? 0 : 1);
            }
            const item = this.#record(op.type, op.id, op.entity, by(user), time, extra);
            const before = STATUSES.has(op.type) && prev.version && this.where(op.type, item.entity, prev);
            if (before) changes.push(gone(op.type, op.id, before));
            changes.push(...this.leaves(item));
            written.push(item);
        }
        this.lastTime = time;
        const message = {block: {...blockFrame(this.blockSeq, [...changes, ...this.countChanges()], {time}), logSizeBytes: this.blockSeq * LOG_BYTES_A_BLOCK}, blockSeq: this.blockSeq};
        if (ops.some((op) => NODE_ACCESS_INPUTS.has(op.type))) {
            this.sidecars.nodeAccess = this.nodeAccess();
            message.nodeAccess = this.sidecars.nodeAccess;
        }
        this.publish(message);
        return this.receipt(written);
    }

    nodeAccess() {
        const policies = this.all(T.NODE_ACCESS_POLICY).map((item) => item.entity);
        const spaceIds = this.all(T.SPACE).map((item) => Number(item.id));
        return {items: this.all(T.NODE).map((item) => ({nodeId: item.id, runDeploymentSpaces: runSpaces(policies, item.id, spaceIds)}))};
    }

    publish(message) {
        const decoded = rt("EventStreamMsg", message);
        for (const push of this.subscribers) push(decoded);
    }

    publishSidecar(name, value) {
        this.sidecars[name] = value;
        this.publish({[name]: value, blockSeq: this.blockSeq});
    }

    stream(signal) {
        const store = this;
        return (async function* () {
            const queue = [];
            let wake = null;
            const push = (message) => { queue.push(message); wake?.(); };
            store.subscribers.add(push);
            try {
                yield rt("EventStreamMsg", {block: store.snapshot(), blockSeq: store.blockSeq, ...store.sidecars});
                while (true) {
                    if (signal?.aborted) throw abortError();
                    if (!queue.length) {
                        await new Promise((resolve) => {
                            const timer = setTimeout(done, 3000);
                            function done() { clearTimeout(timer); signal?.removeEventListener("abort", done); wake = null; resolve(); }
                            wake = done;
                            signal?.addEventListener("abort", done, {once: true});
                        });
                    }
                    if (signal?.aborted) throw abortError();
                    yield queue.length ? queue.shift() : rt("EventStreamMsg", {heartbeat: true, blockSeq: store.blockSeq});
                }
            } finally {
                store.subscribers.delete(push);
            }
        })();
    }
}

// --- generated content ------------------------------------------------------------

const AUTHORS = ["alice", "bob", "priya", "joss", "deploy-bot"];
const MESSAGES = [
    "Bump nixpkgs to 24.11", "checkout: retry idempotent Stripe calls", "Add request id to access logs", "worker: drain queue on SIGTERM",
    "Fix N+1 in order history endpoint", "search: tune suggestion cutoff", "Move feature flags to config", "api: expose /healthz/ready",
    "Upgrade Go toolchain to 1.23.4", "billing: handle proration on downgrade", "Pin postgres client to 16", "Cache product images for 1h",
    "Drop legacy v1 cart endpoints", "web: lazy-load recommendations", "Add OpenTelemetry spans to checkout",
];

const commitsFor = (seed, current, now) => {
    const list = Array.from({length: 18}, (_, i) => ({
        id: i === 3 && current ? current : commitSha(`${seed}-c${i}`),
        label: MESSAGES[(i + seed.length) % MESSAGES.length],
        author: AUTHORS[(i * 3 + seed.length) % AUTHORS.length],
        time: new Date(now - (i * 7 + 2) * HOUR),
    }));
    if (current && !list.some((c) => c.id === current)) list[3].id = current;
    return list;
};

const tagsFor = (image, current, now) => {
    const known = {
        "ghcr.io/acme/storefront": ["1.15.0-rc.1", "1.14.2", "1.14.1", "1.14.0", "1.13.2", "1.13.0", "1.12.4"],
        "docker.io/library/postgres": ["17.2", "17.1", "16.6", "16.5", "16.4", "16.3", "15.10"],
        "docker.io/library/redis": ["7.4.2-alpine", "7.4.1-alpine", "7.4.0-alpine", "7.2.6-alpine", "7.2.5-alpine"],
        "docker.io/grafana/grafana": ["11.4.0", "11.3.1", "11.2.0", "11.1.0", "10.4.12"],
        "docker.io/prom/prometheus": ["v3.0.1", "v2.55.1", "v2.54.1", "v2.53.0"],
    }[image] || [current || "latest", "stable", "1.0.0"];
    const tags = known.includes(current) || !current ? known : [current, ...known];
    return tags.map((tag, i) => ({id: tag, label: tag, author: "", time: new Date(now - (i * 9 + 1) * DAY)}));
};

const releases = (now) => ["v0.0.621", "v0.0.620", "v0.0.619", "v0.0.618", "v0.0.617", "v0.0.616", "v0.0.615"]
    .map((tag, i) => ({id: tag, label: tag, author: "jptrs93", time: new Date(now - (i * 3 + 1) * DAY)}));

const LOG_MESSAGES = {
    INFO: [
        ["request completed", (r) => ({method: r.pick(["GET", "GET", "GET", "POST", "PUT"]), path: r.pick(["/api/v1/orders", "/api/v1/cart", "/api/v1/products", "/healthz", "/api/v1/checkout"]), status: r.pick(["200", "200", "200", "201", "204", "304"]), duration_ms: String(r.int(2, 180)), request_id: r.hex(12)})],
        ["job finished", (r) => ({job: r.pick(["send_receipt", "sync_inventory", "reindex_product", "expire_carts"]), duration_ms: String(r.int(20, 4000)), attempt: "1"})],
        ["cache refreshed", (r) => ({cache: r.pick(["products", "prices", "shipping_zones"]), entries: String(r.int(100, 9000))})],
        ["connected to database", () => ({host: "postgres.space-2.internal", pool_size: "20"})],
    ],
    DEBUG: [
        ["sql query", (r) => ({query: r.pick(["SELECT * FROM orders WHERE user_id = $1", "UPDATE carts SET updated_at = now() WHERE id = $1", "SELECT id, sku FROM products LIMIT 50"]), rows: String(r.int(0, 50)), duration_ms: String(r.int(1, 30))})],
        ["cache hit", (r) => ({key: `product:${r.int(1000, 9999)}`})],
    ],
    WARN: [
        ["slow request", (r) => ({path: "/api/v1/checkout", duration_ms: String(r.int(1200, 4800)), request_id: r.hex(12)})],
        ["retrying upstream call", (r) => ({upstream: "api.stripe.com", attempt: String(r.int(2, 4)), err: "context deadline exceeded"})],
        ["connection pool nearly exhausted", (r) => ({in_use: String(r.int(17, 19)), max: "20"})],
    ],
    ERROR: [
        ["payment intent failed", (r) => ({err: "card_declined", order_id: `ord_${r.hex(10)}`, request_id: r.hex(12)})],
        ["upstream returned 502", (r) => ({upstream: "search.space-3.internal:9200", path: "/products/_search"})],
        ["pool exhausted", () => ({err: "timeout acquiring connection after 5s"})],
    ],
};
const PLAIN_LINES = ["Listening on 0.0.0.0:8080", "Received SIGHUP, reloading configuration", "goroutine profile written to /tmp/pprof", "GC forced"];

const rng = (seed) => {
    let s = seed >>> 0 || 1;
    const next = () => { s = (Math.imul(s ^ (s >>> 15), 2246822519) + 1013904223) >>> 0; return s / 4294967296; };
    return {
        next,
        int: (a, b) => a + Math.floor(next() * (b - a + 1)),
        pick: (list) => list[Math.floor(next() * list.length)],
        hex: (n) => Array.from({length: n}, () => Math.floor(next() * 16).toString(16)).join(""),
    };
};

function buildLogs(store, req, deleted = null) {
    const rangeEnd = req.timeEnd instanceof Date ? req.timeEnd.getTime() : Date.now();
    const start = req.timeStart instanceof Date ? req.timeStart.getTime() : rangeEnd - 12 * HOUR;
    const end = deleted ? Math.min(rangeEnd, deleted.ended) : rangeEnd;
    const deploymentId = Number(req.deploymentId || 0);
    const r = rng(deploymentId * 7919 + 17);
    const latest = deleted ? {entity: deleted.record.deployment, meta: deleted.record.meta} : store.latest(T.DEPLOYMENT, deploymentId);
    const version = Number(latest?.meta.version || 1);
    const nodeId = Number(latest?.entity.scheduling?.placement?.value?.dedicatedNodes?.nodes?.[0] || req.targetNodeId || 1);
    const crashy = latest?.entity.name === "billing-cron";
    const total = end > start ? 420 : 0;
    const records = [];
    for (let i = 0; i < total; i++) {
        const t = start + (end - start) * Math.pow(i / total, 0.85) + r.int(0, 900);
        const roll = r.next();
        const level = crashy ? (roll < 0.35 ? "ERROR" : roll < 0.55 ? "WARN" : "INFO") : roll < 0.04 ? "ERROR" : roll < 0.13 ? "WARN" : roll < 0.38 ? "DEBUG" : roll < 0.97 ? "INFO" : "";
        let msg, fields = {};
        if (!level) msg = r.pick(PLAIN_LINES);
        else {
            const [text, make] = r.pick(LOG_MESSAGES[level]);
            msg = text;
            fields = make(r);
        }
        if (level === "ERROR" && r.next() < 0.3) msg += "\n    at handler (/app/internal/checkout/handler.go:142)\n    at serve (/app/internal/http/server.go:88)";
        const run = crashy ? 1 + Math.floor(i / 30) : i > total * 0.7 ? 2 : 1;
        records.push({
            time: BigInt(Math.round(t)) * 1000000n, level, msg, fields: {...fields, ...(level ? {logger: r.pick(["http", "db", "jobs", "main"])} : {})},
            version: i > total * 0.8 ? version : Math.max(1, version - 1), stream: level === "ERROR" ? 1 : 0, instanceOrdinal: 0, run, node: nodeId, seq: i + 1,
        });
    }
    const filters = req.filters || [];
    const matches = (rec) => filters.every((f) => {
        const value = f.field === "level" ? rec.level : f.field === "msg" || !f.field ? rec.msg : f.field === "run" ? String(rec.run) : f.field === "instance_ordinal" ? String(rec.instanceOrdinal) : rec.fields[f.field];
        const v = String(value ?? "").toLowerCase();
        switch (f.op) {
            case "eq": return v === String(f.value).toLowerCase();
            case "neq": return v !== String(f.value).toLowerCase();
            case "in": return (f.values || []).map((x) => x.toLowerCase()).includes(v);
            case "exists": return value != null && value !== "";
            case "not_exists": return value == null || value === "";
            case "contains": return v.includes(String(f.value).toLowerCase());
            case "not_contains": return !v.includes(String(f.value).toLowerCase());
            default: return true;
        }
    });
    const versionFilter = Number(req.deploymentVersion || 0);
    const matched = records.filter((rec) => (!versionFilter || rec.version === versionFilter) && matches(rec));
    const buckets = Number(req.histogramBuckets || 0);
    const bucketMs = buckets ? Math.ceil((rangeEnd - start) / buckets) : 0;
    const series = buckets ? ["DEBUG", "INFO", "WARN", "ERROR", "OTHER", ""].map((level) => ({level, counts: new Array(buckets).fill(0)})) : [];
    for (const rec of matched) {
        if (!buckets) break;
        const b = Math.min(buckets - 1, Math.floor((Number(rec.time / 1000000n) - start) / bucketMs));
        const s = series.find((x) => x.level === rec.level) || series.find((x) => x.level === "OTHER");
        s.counts[b] = (s.counts[b] || 0) * 1 + 1;
    }
    const fieldNames = [...new Set(matched.flatMap((rec) => Object.keys(rec.fields)))].sort();
    const fields = [...fieldNames, "run"].map((field) => {
        const counts = new Map();
        let present = 0;
        for (const rec of matched) {
            const value = field === "run" ? String(rec.run) : rec.fields[field];
            if (value == null) continue;
            present++;
            counts.set(value, (counts.get(value) || 0) + 1);
        }
        const top = [...counts.entries()].sort((a, b) => b[1] - a[1]).slice(0, 8).map(([value, count]) => ({value, count}));
        return {field, coverage: matched.length ? present / matched.length : 0, distinct: counts.size, top, other: present - top.reduce((n, t) => n + t.count, 0)};
    });
    const limit = Number(req.limit || 0);
    const kept = limit < 0 ? [] : matched.slice(-(limit || 10000)).reverse();
    return rt("LogQueryResponse", {
        stats: {timeStart: new Date(start), timeEnd: new Date(rangeEnd), scannedRows: total * 37, matchedRows: matched.length, returnedRows: kept.length, truncated: false, tookMs: 23 + (deploymentId % 9), sampledRows: matched.length},
        histogram: buckets ? {bucketMs, startTime: new Date(start), series} : undefined,
        fields,
        records: kept,
    });
}

const METRIC_SHAPES = {
    cpu_usage_usec: [0.32e6, 0.12e6], cpu_user_usec: [0.24e6, 0.09e6], cpu_system_usec: [0.07e6, 0.03e6], cpu_throttled_usec: [0.004e6, 0.006e6],
    mem_current: [412e6, 40e6], mem_anon: [298e6, 30e6], mem_file: [96e6, 12e6],
    net_rx_bytes: [184e3, 90e3], net_tx_bytes: [412e3, 160e3], io_read_bytes: [24e3, 30e3], io_write_bytes: [96e3, 70e3],
    pids: [34, 4], open_fds: [118, 12], tcp_established: [46, 14], tcp_time_wait: [12, 6], tcp_close_wait: [1, 1],
    psi_cpu_some_avg10: [2.1, 1.6], psi_mem_some_avg10: [0.3, 0.3], psi_io_some_avg10: [0.8, 0.7],
    mem_oom_kill: [0, 0], cpu_nr_throttled: [0.4, 0.5], net_rx_dropped: [0.01, 0.02], net_tx_dropped: [0, 0.005],
};
const GAUGES = new Set(["mem_current", "mem_anon", "mem_file", "pids", "open_fds", "tcp_established", "tcp_time_wait", "tcp_close_wait"]);
const KERNEL = new Set(["psi_cpu_some_avg10", "psi_mem_some_avg10", "psi_io_some_avg10"]);

function volumeBytes(dep, id) {
    if (!dep || Number(dep.entity.spaceId) === SPACE.system) return 0;
    if (dep.entity.spec?.workload?.value?.runtime?.defaultVolume?.disabled) return 0;
    const r = rng(id * 53 + 7);
    return Math.round(2 ** (20 + r.next() * 15));
}

function buildMetrics(store, req, deleted = null) {
    const end = req.timeEnd instanceof Date ? req.timeEnd.getTime() : Date.now();
    const start = req.timeStart instanceof Date ? req.timeStart.getTime() : end - HOUR;
    const stepMs = Math.max(30e3, Math.ceil((end - start) / 120 / 30e3) * 30e3);
    const buckets = Math.ceil((end - start) / stepMs);
    const id = Number(req.deploymentId || 0);
    const latest = deleted ? {entity: deleted.record.deployment, meta: deleted.record.meta} : store.latest(T.DEPLOYMENT, id);
    const version = Number(latest?.meta.version || 1);
    const nodeId = Number(latest?.entity.scheduling?.placement?.value?.dedicatedNodes?.nodes?.[0] || 1);
    const instances = deleted ? deleted.instances : store.all(T.INSTANCE).filter((i) => Number(i.entity.deployment?.deploymentId) === id);
    const instanceId = Number(instances.at(-1)?.id || 1);
    const scale = 0.6 + (id % 5) * 0.25;
    const live = deleted ? Math.max(0, Math.min(buckets, Math.floor((deleted.ended - start) / stepMs))) : buckets;
    const split = Math.floor(live * 0.58);
    const runs = live === 0 ? [] : [
        {run: 1, deploymentVersion: Math.max(1, version - 1), from: 0, to: split},
        {run: 2, deploymentVersion: version, from: split, to: live},
    ];
    const fields = req.fields?.length ? req.fields : Object.keys(METRIC_SHAPES);
    const series = [];
    for (const run of runs) {
        const r = rng(id * 131 + run.run * 17);
        for (const field of fields) {
            if (field === "volume_bytes") continue;
            const [base, jitter] = METRIC_SHAPES[field] || [1, 1];
            const values = Array.from({length: buckets}, (_, b) => {
                if (b < run.from || b >= run.to) return NaN;
                const wave = Math.sin((b + id * 3) / 9) * 0.5 + Math.sin(b / 3.1) * 0.2;
                const ramp = field.startsWith("mem") ? (b - run.from) / Math.max(1, run.to - run.from) * 0.35 : 0;
                const spike = field === "mem_oom_kill" ? (b === split - 1 ? 1 : 0) : 0;
                return Math.max(0, base * scale * (1 + ramp) + jitter * scale * (wave + (r.next() - 0.5))) + spike;
            });
            series.push({instanceId: instanceId, ordinal: 0, deploymentVersion: run.deploymentVersion, run: run.run, nodeId, field, kind: GAUGES.has(field) ? 1 : KERNEL.has(field) ? 2 : 0, values});
        }
    }
    const volumeNow = volumeBytes(latest, id);
    if (volumeNow && live > 0 && fields.includes("volume_bytes")) {
        const perReading = Math.max(1, Math.round(30 * 60e3 / stepMs));
        const values = Array.from({length: buckets}, (_, b) => {
            if (b >= live) return NaN;
            const readingsAgo = Math.floor((live - 1 - b) / perReading);
            return Math.round(volumeNow * (1 - Math.min(0.4, readingsAgo * 0.012)));
        });
        series.push({instanceId: 0, ordinal: 0, deploymentVersion: 0, run: 0, nodeId, field: "volume_bytes", kind: 3, values});
    }
    return rt("MetricsQueryResponse", {timeStart: new Date(start - (start % stepMs)), stepMs, buckets, series, scannedRows: buckets * runs.length * 6, tookMs: 18});
}

function buildLatest(store) {
    const now = Date.now();
    const entries = [];
    for (const inst of store.all(T.INSTANCE)) {
        const status = store.latest(T.INSTANCE_STATUS, inst.id)?.entity;
        if (!status?.runner || ![2, 4].includes(status.runner.status)) continue;
        const deploymentId = Number(inst.entity.deployment.deploymentId);
        const dep = store.latest(T.DEPLOYMENT, deploymentId);
        if (!dep || Number(dep.entity.spaceId) === SPACE.system) continue;
        const r = rng(deploymentId * 97 + inst.id);
        const scale = 0.4 + r.next() * 2.2;
        const nodeStatus = store.latest(T.NODE_STATUS, Number(inst.entity.nodeId))?.entity;
        const age = nodeStatus?.isConnected === false ? 9 * 60 + r.int(0, 50) : r.int(1, 9);
        entries.push({
            sample: {
                time: now - age * 1000, deploymentId, instanceId: inst.id, ordinal: 0, deploymentVersion: Number(inst.entity.deployment.version),
                run: 1 + (status.runner.numberOfRestarts || 0), nodeId: Number(inst.entity.nodeId),
                memCurrent: Math.round(METRIC_SHAPES.mem_current[0] * scale), memAnon: Math.round(METRIC_SHAPES.mem_anon[0] * scale),
                pids: r.int(6, 80), tcpEstablished: r.int(0, 120), openFds: r.int(20, 400),
            },
            rates: [
                {field: "cpu_usage_usec", perSecond: METRIC_SHAPES.cpu_usage_usec[0] * scale * (0.3 + r.next())},
                {field: "net_rx_bytes", perSecond: METRIC_SHAPES.net_rx_bytes[0] * scale * r.next() * 2},
                {field: "net_tx_bytes", perSecond: METRIC_SHAPES.net_tx_bytes[0] * scale * r.next() * 2},
                {field: "io_read_bytes", perSecond: METRIC_SHAPES.io_read_bytes[0] * scale * r.next()},
                {field: "io_write_bytes", perSecond: METRIC_SHAPES.io_write_bytes[0] * scale * r.next() * 3},
            ],
        });
    }
    const volumes = [];
    for (const dep of store.all(T.DEPLOYMENT)) {
        if (dep.meta?.deleted) continue;
        const bytes = volumeBytes(dep, Number(dep.id));
        const nodeId = Number(dep.entity.scheduling?.placement?.value?.dedicatedNodes?.nodes?.[0] || 0);
        if (!bytes || !nodeId) continue;
        const r = rng(Number(dep.id) * 29);
        volumes.push({deploymentId: Number(dep.id), nodeId, time: now - r.int(1, 29) * 60e3, bytes, inodes: Math.round(bytes / (20e3 + r.next() * 400e3)) + 2, walkMs: r.int(1, 240)});
    }
    return rt("MetricsLatestResponse", {entries, volumes, warnings: ["edge-1: no samples for 9m (node disconnected)"]});
}

const GIB = 1024 ** 3;
const NODE_PROFILES = {
    [NODE.primary]: {cpus: 8, mem: 32 * GIB, memUsed: 0.46, disk: 196 * GIB, diskUsed: 0.47, load: 0.24},
    [NODE.a]: {cpus: 16, mem: 64 * GIB, memUsed: 0.71, disk: 492 * GIB, diskUsed: 0.84, load: 0.52,
        extra: {"/var/lib/opendeploy-nix": {total: 984 * GIB, used: 0.38}}},
    [NODE.b]: {cpus: 16, mem: 64 * GIB, memUsed: 0.38, disk: 492 * GIB, diskUsed: 0.31, load: 0.18},
    [NODE.c]: {cpus: 4, mem: 16 * GIB, memUsed: 0.62, disk: 98 * GIB, diskUsed: 0.93, load: 0.35},
};
const NODE_GAUGES = new Set(["cpu_count", "mem_used", "mem_cached", "swap_used", "mem_total", "fs_data_used_bytes", "fs_data_total_bytes"]);

const reportingNodes = (store) => Object.keys(NODE_PROFILES).map(Number)
    .filter((id) => store.latest(T.NODE, id) && store.latest(T.NODE_STATUS, id)?.entity?.isConnected !== false);

function nodeFieldShape(profile, field) {
    const busy = profile.cpus * profile.load;
    switch (field) {
        case "cpu_usage_usec": return [busy * 1e6, busy * 0.3e6];
        case "cpu_user_usec": return [busy * 0.72e6, busy * 0.22e6];
        case "cpu_system_usec": return [busy * 0.22e6, busy * 0.08e6];
        case "cpu_iowait_usec": return [busy * 0.04e6, busy * 0.03e6];
        case "cpu_steal_usec": return [busy * 0.01e6, busy * 0.01e6];
        case "load1": return [busy * 1.1, busy * 0.4];
        case "load5": return [busy * 1.05, busy * 0.18];
        case "load15": return [busy, busy * 0.08];
        case "cpu_count": return [profile.cpus, 0];
        case "mem_used": return [profile.mem * profile.memUsed, profile.mem * 0.02];
        case "mem_cached": return [profile.mem * 0.22, profile.mem * 0.01];
        case "swap_used": return [profile.mem * 0.004, profile.mem * 0.001];
        case "mem_total": return [profile.mem, 0];
        case "fs_data_used_bytes": return [profile.disk * profile.diskUsed, 0];
        case "fs_data_total_bytes": return [profile.disk, 0];
        case "net_rx_bytes": return [busy * 0.9e6, busy * 0.5e6];
        case "net_tx_bytes": return [busy * 1.6e6, busy * 0.8e6];
        case "io_read_bytes": return [busy * 0.3e6, busy * 0.4e6];
        case "io_write_bytes": return [busy * 1.1e6, busy * 0.7e6];
        case "io_read_ops": return [busy * 14, busy * 12];
        case "io_write_ops": return [busy * 96, busy * 50];
        case "psi_cpu_some_avg10": return [profile.load * 9, profile.load * 6];
        case "psi_mem_some_avg10": return [profile.memUsed * 0.6, 0.4];
        case "psi_io_some_avg10": return [profile.load * 3, profile.load * 3];
        default: return [1, 1];
    }
}

function buildNodeMetrics(store, req) {
    const end = req.timeEnd instanceof Date ? req.timeEnd.getTime() : Date.now();
    const start = req.timeStart instanceof Date ? req.timeStart.getTime() : end - HOUR;
    const stepMs = Math.max(30e3, Math.ceil((end - start) / 120 / 30e3) * 30e3);
    const buckets = Math.ceil((end - start) / stepMs);
    const nodeId = Number(req.nodeId || 0);
    const profile = NODE_PROFILES[nodeId];
    if (!profile || !reportingNodes(store).includes(nodeId)) throw refuse(502, `Secondary node ${nodeId} is not connected`);
    const series = [];
    const r = rng(nodeId * 977);
    for (const field of req.fields || []) {
        const [base, jitter] = nodeFieldShape(profile, field);
        const values = Array.from({length: buckets}, (_, b) => {
            const wave = Math.sin((b + nodeId * 5) / 11) * 0.5 + Math.sin(b / 2.7) * 0.2;
            const growth = field === "fs_data_used_bytes" ? 1 - (buckets - b) / buckets * 0.012 : 1;
            return Math.max(0, base * growth + jitter * (wave + (r.next() - 0.5)));
        });
        series.push({nodeId, field, kind: NODE_GAUGES.has(field) ? 1 : field.startsWith("load") || field.startsWith("psi") ? 2 : 0, values});
    }
    return rt("NodeMetricsQueryResponse", {timeStart: new Date(start - (start % stepMs)), stepMs, buckets, series, scannedRows: buckets * 3, tookMs: 9});
}

function buildArchiveStatus(store) {
    const now = Date.now();
    const ids = reportingNodes(store);
    const counts = (chunks, each) => ({chunks, bytes: Math.round(chunks * each)});
    const kind = (total, each, behind) => ({
        local: counts(total, each),
        archived: counts(total - behind, each),
        pending: counts(behind, each),
        lastArchivedAt: now - (behind ? 26 : 1) * 3_600_000 - total * 1000,
    });
    const nodes = ids.map((nodeId, i) => {
        const behind = i === ids.length - 1 && ids.length > 1;
        const deployments = 4 + (nodeId * 3) % 7;
        return {
            nodeId,
            logs: kind(deployments * 30 + nodeId, 38 * 1e6, behind ? deployments * 2 : 0),
            deploymentMetrics: kind(deployments * 30, 410 * 1e3, behind ? deployments * 2 : 0),
            nodeMetrics: kind(30, 1.2 * 1e6, behind ? 2 : 0),
        };
    });
    return rt("ArchiveStatusResponse", {enabled: true, nodes});
}

function buildNodeLatest(store) {
    const now = Date.now();
    const entries = reportingNodes(store).map((nodeId) => {
        const profile = NODE_PROFILES[nodeId];
        const r = rng(nodeId * 613);
        const busy = profile.cpus * profile.load;
        const fs = (total, used) => ({totalBytes: Math.round(total), freeBytes: Math.round(total * (1 - used)), availBytes: Math.round(total * (1 - used) * 0.95), inodesTotal: 32e6, inodesFree: 30e6});
        const data = fs(profile.disk, profile.diskUsed);
        return {
            sample: {
                time: now - r.int(1, 9) * 1000, nodeId, cpuCount: profile.cpus, load1: busy * 1.1, load5: busy * 1.05, load15: busy,
                memTotal: profile.mem, memAvailable: Math.round(profile.mem * (1 - profile.memUsed)), memFree: Math.round(profile.mem * 0.08), memCached: Math.round(profile.mem * 0.22),
                swapTotal: 4 * GIB, swapFree: Math.round(3.9 * GIB),
                fsDataTotalBytes: data.totalBytes, fsDataFreeBytes: data.freeBytes, fsDataAvailBytes: data.availBytes, fsDataInodesTotal: data.inodesTotal, fsDataInodesFree: data.inodesFree,
                extraFilesystems: Object.fromEntries(Object.entries(profile.extra || {}).map(([mount, e]) => [mount, fs(e.total, e.used)])),
            },
            rates: [
                {field: "cpu_usage_usec", perSecond: busy * 1e6 * (0.8 + r.next() * 0.4)},
                {field: "net_rx_bytes", perSecond: busy * 0.9e6 * (0.5 + r.next())},
                {field: "net_tx_bytes", perSecond: busy * 1.6e6 * (0.5 + r.next())},
                {field: "io_read_bytes", perSecond: busy * 0.3e6 * r.next() * 2},
                {field: "io_write_bytes", perSecond: busy * 1.1e6 * (0.4 + r.next())},
            ],
        };
    });
    return rt("NodeMetricsLatestResponse", {entries, warnings: []});
}

const NIX_BUILD_LOG = (name, version) => [
    `building '/nix/store/${commitSha(`drv-${name}`).slice(0, 32)}-${name}-image.json.drv'...`,
    `fetching git input 'git+https://github.com/acme/platform?rev=${version}'`,
    "copying path '/nix/store/4x8kq2-go-1.23.4' from 'https://cache.nixos.org'...",
    "copying path '/nix/store/9pz1mf-cacert-3.101' from 'https://cache.nixos.org'...",
    `building '/nix/store/a7c2-${name}-vendor.drv'...`,
    `${name}-vendor> go: downloading github.com/jackc/pgx/v5 v5.7.1`,
    `${name}-vendor> go: downloading go.opentelemetry.io/otel v1.32.0`,
    `building '/nix/store/f1e9-${name}-0.1.0.drv'...`,
    `${name}> Running phase: unpackPhase`,
    `${name}> Running phase: buildPhase`,
    `${name}> Building subPackage ./cmd/${name}`,
    `${name}> Running phase: checkPhase`,
    `${name}> ok   github.com/acme/platform/internal/checkout   1.284s`,
    `${name}> ok   github.com/acme/platform/internal/orders     0.912s`,
    `${name}> Running phase: installPhase`,
    `building '/nix/store/0d3b-${name}-image.json.drv'...`,
    "nix2container: 4 layers, 38.2 MiB",
    "image ready: sha256:" + commitSha(`img-${name}`) + commitSha(`img2-${name}`).slice(0, 24),
];

// --- capi -------------------------------------------------------------------------

function deletedFromDataset(d) {
    const id = Number(d.entity.id);
    const nodeId = Number(d.entity.scheduling?.placement?.value?.dedicatedNodes?.nodes?.[0] || NODE.primary);
    const ended = d.stoppedAt || d.deletedAt - 10 * MIN;
    const span = ended - d.createdAt;
    const container = d.entity.spec.workload.value.container;
    const versionAt = (build) => build >= d.builds ? container.version
        : d.previousVersions?.[build - 1] || `${container.version}-${build}`;
    const entries = [];
    const instances = [];
    for (let version = 1; version <= d.version; version++) {
        const last = version === d.version;
        const build = Math.min(d.builds, version);
        const at = last ? ended : Math.round(d.createdAt + span * (version - 1) / d.version);
        const entity = clone(d.entity);
        entity.spec.workload.value.container.version = versionAt(build);
        entity.scheduling.running = !last;
        entries.push({value: {version: wrapperOf(entity, {
            createdTime: d.createdAt, updatedTime: at, blockSeq: 0, author: by(last ? d.author : 1 + (id + version) % 3), version,
        })}});
        if (version > d.builds) continue;
        const instanceId = id * 100 + build;
        const final = build === d.builds;
        const stopped = final ? ended : Math.round(d.createdAt + span * version / d.version);
        const artifact = `sha256:${commitSha(`art-${id}-${build}`)}`;
        const preparer = {artifact, inputs: 2, image: 4};
        const runner = {runningArtifact: artifact, runningPid: 4000 + instanceId, numberOfRestarts: 0};
        const restarts = final ? Number(d.restarts || 0) : 0;
        instances.push({id: instanceId, nodeId, instanceOrdinal: 0, state: 2, spaceId: d.entity.spaceId, deployment: {deploymentId: id, version}});
        entries.push({value: {status: {instanceId, updatedAt: new Date(at + 20e3), preparer: {...preparer, image: 1}}}});
        entries.push({value: {status: {instanceId, updatedAt: new Date(at + 65e3), preparer, runner: {...runner, status: 4}}}});
        entries.push({value: {status: {instanceId, updatedAt: new Date(at + 80e3), preparer, runner: {...runner, status: 2}}}});
        entries.push({value: {status: {instanceId, updatedAt: new Date(stopped + 4e3), preparer, runner: {
            ...runner, status: 3, exitCode: 0, numberOfRestarts: restarts,
            ...(restarts ? {lastRestartAt: new Date(stopped - 6 * MIN)} : {}),
        }}}});
    }
    entries.sort((a, b) => entryTime(b) - entryTime(a));
    return {
        record: {
            deployment: d.entity,
            meta: {createdTime: d.createdAt, updatedTime: d.deletedAt, blockSeq: 0, author: by(d.author), version: d.version, deleted: true},
        },
        last: {createdTime: d.createdAt, updatedTime: ended, blockSeq: 0, author: by(d.author), version: d.version},
        entries,
        instances,
        ended,
    };
}

export function installServer(capi, {log = console} = {}) {
    const now = Date.now();
    const dataset = buildDataset(now);
    const store = new Store(dataset);
    const assetContent = dataset.assetContent;
    const secretValues = new Map();
    const deletedDeployments = dataset.deleted
        .map((d) => deletedFromDataset(d))
        .sort((a, b) => b.record.meta.updatedTime - a.record.meta.updatedTime);
    const deletedOf = (id) => deletedDeployments.find((d) => Number(d.record.deployment.id) === Number(id)) || null;
    let account = {
        userId: SIGNED_IN_USER, name: "joss", email: "joss@example.net", hasPassword: true, status: 1, clusterAdmin: true,
        passkeys: [
            {id: bytesOf("pk1", 16), label: "MacBook Pro Touch ID", createdAt: new Date(now - 80 * DAY), lastUsedAt: new Date(now - DAY)},
            {id: bytesOf("pk2", 16), label: "YubiKey 5C", createdAt: new Date(now - 40 * DAY)},
        ],
    };

    const loginResponse = (userId = SIGNED_IN_USER, sessionId = CURRENT_SESSION_ID) => rt("LoginResponse", {
        token: `fixture-0-${userId}`, userId, name: store.get(T.USER, userId)?.name || "", expiry: new Date(Date.now() + 6 * DAY), sessionId,
        status: store.get(T.USER, userId)?.status || 1,
    });
    const linkKeyOf = (prefix, id) => commitSha(`tok${prefix}${id}`).slice(0, 32);
    const createdLink = (prefix, id, expiresAt) => rt("UserLinkCreated", {token: `${prefix}_${id}.${linkKeyOf(prefix, id)}`, id, expiresAt});

    const deploymentOf = (id) => {
        const item = store.latest(T.DEPLOYMENT, Number(id));
        if (!item) throw refuse(404, "Deployment not found");
        return item;
    };
    const readableDeployment = (id) => {
        const deleted = deletedOf(id);
        return deleted ? {id: Number(id), entity: deleted.record.deployment, meta: deleted.record.meta} : deploymentOf(id);
    };
    const instancesOf = (deploymentId) => store.all(T.INSTANCE).filter((i) => Number(i.entity.deployment?.deploymentId) === Number(deploymentId) && i.entity.state !== 2);
    const statusOf = (instanceId) => store.get(T.INSTANCE_STATUS, instanceId);

    const rollout = async (deploymentId) => {
        const dep = store.latest(T.DEPLOYMENT, deploymentId);
        if (!dep) return;
        const {version} = dep.meta;
        const running = Boolean(dep.entity.scheduling?.running);
        const nodeId = Number(dep.entity.scheduling?.placement?.value?.dedicatedNodes?.nodes?.[0] || NODE.primary);
        let instances = instancesOf(deploymentId);
        if (!instances.length && running) {
            const id = store.nextId(T.INSTANCE) + 1000;
            store.commit(0, [{op: "create", type: T.INSTANCE, id, entity: {id, nodeId, instanceOrdinal: 0, state: 0, deployment: {deploymentId, version}}}]);
            instances = instancesOf(deploymentId);
        }
        const artifact = `sha256:${commitSha(`art-${deploymentId}-${version}`)}`;
        const setStatus = (inst, preparer, runner) => store.commit(0, [{op: "update", type: T.INSTANCE_STATUS, id: inst.id, entity: {
            instanceId: inst.id, updatedAt: new Date(), preparer: {artifact, ...preparer},
            ...(runner ? {runner: {runningArtifact: artifact, runningPid: 5000 + inst.id, numberOfRestarts: 0, ...runner}} : {}),
        }}]);
        for (const inst of instances) {
            store.commit(0, [{op: "update", type: T.INSTANCE, id: inst.id, entity: {...inst.entity, deployment: {deploymentId, version}}}]);
            const previous = statusOf(inst.id);
            if (!running) {
                setStatus(inst, {inputs: 2, image: 4}, {...(previous?.runner || {}), status: 3});
                continue;
            }
            setStatus(inst, {inputs: 2, image: 1}, null);
            await sleep(1500);
            setStatus(inst, {inputs: 2, image: 4}, {status: 4});
            await sleep(2500);
            setStatus(inst, {inputs: 2, image: 4}, {status: 2});
        }
    };

    // The delete of a deployment is the version after its last, with no
    // document.
    const deletedVersion = (deleted) => wrapperOf(undefined, deleted.record.meta, Number(deleted.record.meta.version) + 1);

    const historyFor = (deploymentId) => {
        const deleted = deletedOf(deploymentId);
        if (deleted) {
            return rt("DeploymentHistory", {
                entries: [{value: {version: deletedVersion(deleted)}}, ...deleted.entries],
                instances: deleted.instances,
            });
        }
        const versions = store.history(T.DEPLOYMENT, deploymentId);
        if (!versions.length) throw refuse(404, "Deployment not found");
        const entries = versions.map((v) => ({value: {version: wrapperOf(v.entity, v.meta)}}));
        versions.forEach((v, i) => {
            const at = v.meta.updatedTime;
            const base = {instanceId: 1, preparer: {inputs: 2, image: 4}};
            entries.push({value: {status: {...base, updatedAt: new Date(at + 20e3), preparer: {inputs: 2, image: 1}}}});
            entries.push({value: {status: {...base, updatedAt: new Date(at + 65e3), runner: {status: 4}}}});
            if (i < versions.length - 1 || v.entity.scheduling?.running) {
                entries.push({value: {status: {...base, updatedAt: new Date(at + 80e3), runner: {status: 2, runningPid: 3100 + i}}}});
            }
        });
        for (const inst of instancesOf(deploymentId)) {
            const s = statusOf(inst.id);
            if (s) entries.push({value: {status: s}});
        }
        entries.sort((a, b) => entryTime(b) - entryTime(a));
        const instances = store.all(T.INSTANCE)
            .filter((i) => Number(i.entity.deployment?.deploymentId) === Number(deploymentId))
            .map((i) => i.entity)
            .sort((a, b) => Number(a.id) - Number(b.id));
        return rt("DeploymentHistory", {entries, instances});
    };

    const envRefs = (entity, kind, id) => Object.entries(entity.spec?.workload?.value?.container?.runtime?.envVars || {})
        .filter(([, env]) => Number(kind === "secret" ? env.value?.secret?.secret?.secretId : env.value?.plainValue?.plainValue?.plainValueId) === Number(id));

    const repointDeployments = (kind, id, version) => {
        const ops = [];
        for (const dep of store.all(T.DEPLOYMENT)) {
            const refs = envRefs(dep.entity, kind, id);
            if (!refs.length) continue;
            const entity = clone(dep.entity);
            for (const [name] of refs) {
                const env = entity.spec.workload.value.container.runtime.envVars[name];
                if (kind === "secret") env.value.secret.secret.version = version;
                else env.value.plainValue.plainValue.version = version;
            }
            ops.push({op: "update", type: T.DEPLOYMENT, id: dep.id, entity});
        }
        return ops;
    };

    const valueOps = (type, field) => ({
        create: (request, value) => {
            const id = store.nextId(type);
            const entity = {id, fs: {key: request.key, ...(request.vaultDirectoryId ? {directoryId: Number(request.vaultDirectoryId)} : {})}, spaceId: Number(request.spaceId || 0), ...(field ? {[field]: value} : {})};
            return {id, update: store.commit(SIGNED_IN_USER, [{op: "create", type, id, entity}])};
        },
        set: (id, value, repoint, kind) => {
            const entity = store.get(type, id);
            if (!entity) throw refuse(404, "Not found");
            if (field) entity[field] = value;
            const ops = [{op: "update", type, id, entity, valueChanged: true}];
            const nextVersion = Number(store.latest(type, id).meta.valueVersion || 0) + 1;
            if (repoint) ops.push(...repointDeployments(kind, id, nextVersion));
            return store.commit(SIGNED_IN_USER, ops);
        },
        rename: (id, newKey) => {
            const entity = store.get(type, id);
            entity.fs = {...entity.fs, key: newKey};
            return store.commit(SIGNED_IN_USER, [{op: "update", type, id, entity, valueChanged: false}]);
        },
        move: (id, directoryId) => {
            const entity = store.get(type, id);
            entity.fs = {key: entity.fs.key, ...(directoryId ? {directoryId: Number(directoryId)} : {})};
            return store.commit(SIGNED_IN_USER, [{op: "update", type, id, entity, valueChanged: false}]);
        },
    });
    const secrets = valueOps(T.SECRET, null);
    const plainValues = valueOps(T.PLAIN_VALUE, "value");
    const assets = valueOps(T.ASSET, null);

    const nodeByIdentifier = (identifier) => {
        const item = store.all(T.NODE).find((n) => n.entity.reported?.identifier === identifier);
        if (!item) throw refuse(404, "Node not found");
        return item;
    };

    const duplicateDeployment = "A deployment with this name already exists in this space";
    const deploymentKey = (spaceId, name) => `${Number(spaceId)}:${name}`;

    const checkDeploymentNames = (ops) => {
        const changes = ops.filter(op => op.type === T.DEPLOYMENT);
        const changed = new Set(changes.map(op => op.id));
        const names = new Set(store.all(T.DEPLOYMENT).filter(d => !changed.has(d.id))
            .map(d => deploymentKey(d.entity.spaceId, d.entity.name)));
        for (const {op, entity} of changes) {
            if (op === "delete") continue;
            const key = deploymentKey(entity.spaceId, entity.name);
            if (names.has(key)) throw refuse(409, duplicateDeployment);
            names.add(key);
        }
    };

    const refuseWrite = (type, kind, id, entity) => {
        const current = kind === 2 ? store.get(type, id) : undefined;
        if (kind === 2 && !current) throw refuse(404, "Not found");
        if (type === T.SPACE && store.all(T.SPACE).some((s) => Number(s.id) !== id && s.entity.name === entity.name)) {
            throw refuse(409, `A space named ${entity.name} already exists`);
        }
        if (type === T.AUTHZ_GRANT_TEMPLATE && current?.builtin) throw refuse(409, "Built-in templates cannot be changed");
        if (type === T.AUTHZ_GRANT && current?.builtin) throw refuse(409, "A built-in grant cannot be changed");
        if ((type === T.VAULT_DIRECTORY || type === T.ASSET_DIRECTORY) && current && Number(current.spaceId) !== Number(entity.spaceId)) {
            throw refuse(400, "Moving between spaces is not supported");
        }
        if (type === T.NODE_ACCESS_POLICY) checkNodeAccessWrite({op: kind === 1 ? "create" : "update", id, policy: entity});
    };
    const refuseDelete = (type, id) => {
        if (type === T.SPACE && store.all(T.DEPLOYMENT).some((d) => Number(d.entity.spaceId) === id)) throw refuse(409, "The space still holds deployments");
        if (type === T.AUTHZ_GRANT_TEMPLATE) {
            if (store.get(type, id)?.builtin) throw refuse(409, "Built-in templates cannot be deleted");
            if (store.all(T.AUTHZ_GRANT).some((g) => Number(g.entity.grant?.value?.template?.templateId) === id)) throw refuse(409, "Templates referenced by grants cannot be deleted");
        }
        if (type === T.AUTHZ_GRANT && store.get(type, id)?.builtin) throw refuse(409, "A built-in grant cannot be changed");
        if (type === T.NODE_ACCESS_POLICY) checkNodeAccessWrite({op: "delete", id});
    };

    const checkNodeAccessWrite = (write) => {
        const policies = store.all(T.NODE_ACCESS_POLICY).map((item) => item.entity);
        const placements = store.all(T.DEPLOYMENT).map((d) => {
            const nodeId = Number(d.entity.scheduling?.placement?.value?.dedicatedNodes?.nodes?.[0] || 0);
            const spaceId = Number(d.entity.spaceId || 0);
            return {deployment: d.entity.name, spaceId, nodeId, space: store.get(T.SPACE, spaceId)?.name, node: store.get(T.NODE, nodeId)?.operator?.name};
        }).filter((d) => d.nodeId);
        writePolicies(policies, write, placements, refuse);
    };

    const revealDefault = (secretId, version) => {
        const key = store.get(T.SECRET, secretId)?.fs?.key || "secret";
        if (key === "github_token") return `ghp_${commitSha(`gh${version}`).slice(0, 36)}`;
        if (key.includes("api_key")) return `sk_live_${commitSha(`${key}${version}`).slice(0, 32)}`;
        return `${commitSha(`${key}:${version}`).slice(0, 8)}-${commitSha(`${key}:${version}:b`).slice(0, 16)}`;
    };


    // --- moves to another space -----------------------------------------------------
    //
    // A move is a clone under a new id, a rewrite of every reference to the old
    // object and a delete of it, in one commit. planMove derives what the
    // server derives: the referrers, the grants that name the object and every
    // reason the move would be refused.

    const MOVED = {
        [T.DEPLOYMENT]: {noun: "Deployment"},
        [T.SECRET]: {noun: "Secret", dirType: T.VAULT_DIRECTORY, dirMissing: "vault_directory_not_found", taken: ["secret_name_exists", "Secret name already exists"], outside: ["secret_reference_outside_space", "Deployment references a secret outside its own or the global space"]},
        [T.PLAIN_VALUE]: {noun: "Plain value", dirType: T.VAULT_DIRECTORY, dirMissing: "vault_directory_not_found", taken: ["plain_value_name_exists", "Plain value name already exists"], outside: ["plain_value_reference_outside_space", "Deployment references a plain value outside its own or the global space"]},
        [T.ASSET]: {noun: "Asset", dirType: T.ASSET_DIRECTORY, dirMissing: "asset_directory_not_found", taken: ["asset_key_exists", "Asset key already exists"], outside: ["asset_reference_outside_space", "Deployment references an asset outside its own or the global space"]},
    };
    const REFUSAL_STATUS = {
        move_space_not_found: 404, move_pins_old_version: 409,
        move_referenced_by_settings: 409, deployment_move_not_stopped: 409, duplicate_deployment: 409, node_space_not_allowed: 409,
        secrets_locked: 503, asset_content_missing: 409,
    };

    const issuedIds = new Map();
    const freshId = (type) => {
        const id = Math.max(store.nextId(type), (issuedIds.get(type) || 0) + 1);
        issuedIds.set(type, id);
        return id;
    };

    // The reference objects inside one deployment that name (type, id).
    const referencesTo = (entity, type, id) => {
        const runtime = entity.spec?.workload?.value?.container?.runtime || {};
        const found = [];
        const add = (ref, idField) => { if (ref && Number(ref[idField]) === Number(id)) found.push({ref, idField}); };
        for (const env of Object.values(runtime.envVars || {})) {
            if (type === T.SECRET) add(env.value?.secret?.secret, "secretId");
            if (type === T.PLAIN_VALUE) add(env.value?.plainValue?.plainValue, "plainValueId");
            if (type === T.ASSET) add(env.value?.asset?.asset, "assetId");
            if (type === T.DEPLOYMENT) add(env.value?.address, "deploymentId");
        }
        if (type === T.ASSET) for (const mount of runtime.assetMounts || []) add(mount.asset, "assetId");
        if (type === T.DEPLOYMENT) for (const mount of runtime.crossDeploymentMounts || []) add(mount, "deploymentId");
        if (type === T.SECRET) for (const route of entity.spec?.networking?.ingress || []) add(route.config?.value?.https?.certSource?.value?.secret?.secret, "secretId");
        return found;
    };

    function grantsNamingDeployment(id) {
        const templates = store.all(T.AUTHZ_GRANT_TEMPLATE).map(({entity}) => readTemplate(entity));
        return store.all(T.AUTHZ_GRANT).filter(({entity}) =>
            rulesOf({templates}, readGrant(entity)).some(r => r.deployments?.ids.includes(id))
        ).map(grant => grant.id);
    }

    const settingsNaming = (type, id) => {
        const out = [];
        const walk = (value, path) => {
            if (!value || typeof value !== "object" || value instanceof Date || value instanceof Uint8Array) return;
            const named = type === T.SECRET ? value.secretId : value.plainValueId;
            if (named != null && Number(named) === Number(id)) out.push(path.filter((part) => !["value", "plainValueRef"].includes(part)).join("."));
            for (const [key, child] of Object.entries(value)) walk(child, [...path, key]);
        };
        walk(store.get(T.SYSTEM_CONFIG, 1)?.settings, []);
        return out;
    };

    const stopped = (item) => !item.entity.scheduling?.running
        && instancesOf(item.id).every((inst) => Number(statusOf(inst.id)?.runner?.status || 3) === 3);

    const planMove = (type, id, destSpace, directoryId = 0) => {
        const spec = MOVED[type];
        const item = store.latest(type, Number(id));
        if (!item) throw refuse(404, `${spec.noun} not found`);
        const dest = Number(destSpace);
        const source = Number(item.entity.spaceId || 0);
        const refusals = [];
        const refuseWith = (code, message, entities = []) => { refusals.push({code, message, entities}); };
        const deploymentRef = (d) => ({entityType: T.DEPLOYMENT, entityId: d.id});
        const referrers = store.all(T.DEPLOYMENT).filter((d) => (type !== T.DEPLOYMENT || d.id !== item.id) && referencesTo(d.entity, type, item.id).length > 0);
        const policies = type !== T.DEPLOYMENT ? [] : store.all(T.NETWORK_POLICY).filter((policy) =>
            [policy.entity.source, policy.entity.destination].some((peer) => Number(peer?.target?.value?.deployment?.deploymentId) === item.id));
        const grantIds = type === T.DEPLOYMENT ? grantsNamingDeployment(item.id) : [];
        const hiddenGrants = dataset.hiddenGrants.filter((hidden) => hidden.type === type && hidden.id === item.id).reduce((sum, hidden) => sum + hidden.count, 0);
        const plan = {type, item, dest, directoryId: Number(directoryId || 0), referrers, policies, refusals, grantIds, hiddenGrants};

        if (type === T.DEPLOYMENT && source === SPACE.system) { refuseWith("deployment_move_system", "A system deployment cannot be moved"); return plan; }
        if (type === T.DEPLOYMENT && dest === SPACE.system) { refuseWith("deployment_move_system_space", "A deployment cannot be moved into the system space"); return plan; }
        if (dest === source) { refuseWith("move_same_space", "The destination is the space the object is in"); return plan; }
        if (!store.latest(T.SPACE, dest)) { refuseWith("move_space_not_found", "The destination space does not exist"); return plan; }

        if (type === T.DEPLOYMENT) {
            if (!stopped(item)) refuseWith("deployment_move_not_stopped", "A deployment must be stopped before it is moved");
            const nodeId = Number(item.entity.scheduling?.placement?.value?.dedicatedNodes?.nodes?.[0] || 0);
            const allowed = store.sidecars.nodeAccess.items.find((entry) => Number(entry.nodeId) === nodeId)?.runDeploymentSpaces || [];
            if (!allowed.map(Number).includes(dest)) {
                refuseWith("node_space_not_allowed", `Node ${store.get(T.NODE, nodeId)?.operator?.name || nodeId} may not run deployments of space ${store.get(T.SPACE, dest).name}`);
            }
            const key = deploymentKey(dest, item.entity.name);
            if (store.all(T.DEPLOYMENT).some(d => deploymentKey(d.entity.spaceId, d.entity.name) === key)) {
                refuseWith("duplicate_deployment", duplicateDeployment);
            }
            for (const valueType of [T.SECRET, T.PLAIN_VALUE, T.ASSET]) {
                const beyond = store.all(valueType).some((value) => ![dest, SPACE.global].includes(Number(value.entity.spaceId))
                    && referencesTo(item.entity, valueType, value.id).length > 0);
                if (beyond) refuseWith(...MOVED[valueType].outside);
            }
        } else {
            const current = Number(item.meta.valueVersion || 1);
            const old = referrers.filter((d) => referencesTo(d.entity, type, item.id).some(({ref}) => Number(ref.version || current) !== current));
            if (old.length) refuseWith("move_pins_old_version", "A deployment pins a version that is not the current one. Roll it to the current version and repeat the move", old.map(deploymentRef));
            const settings = type === T.ASSET ? [] : settingsNaming(type, item.id);
            if (settings.length) refuseWith("move_referenced_by_settings", `A value named by a cluster setting cannot leave the global space: ${settings.join("; ")}`);
            if (type === T.SECRET && !store.sidecars.secretsStatus?.unlocked) refuseWith("secrets_locked", "Secrets store is locked; unlock with the root key");
            if (plan.directoryId && Number(store.get(spec.dirType, plan.directoryId)?.spaceId) !== dest) refuseWith(spec.dirMissing, "Folder not found");
            const siblings = type === T.ASSET ? [T.ASSET] : [T.SECRET, T.PLAIN_VALUE];
            if (siblings.some((sibling) => store.all(sibling).some((other) => Number(other.entity.spaceId) === dest
                && Number(other.entity.fs?.directoryId || 0) === plan.directoryId && other.entity.fs?.key === item.entity.fs.key))) {
                refuseWith(...spec.taken);
            }
        }
        const outside = referrers.filter((d) => dest !== SPACE.global && Number(d.entity.spaceId) !== dest);
        if (outside.length) refuseWith("move_references_outside_space", "The object is referenced from outside the destination space", outside.map(deploymentRef));
        return plan;
    };

    const entityNames = (entities) => entities.slice(0, 5).map((ref) => ref.entityType === T.DEPLOYMENT
        ? `deployment "${store.get(T.DEPLOYMENT, ref.entityId)?.name}" (${ref.entityId})`
        : `network policy ${ref.entityId}`).join("; ");

    const checkListed = (listed, actual, idField, what) => {
        const want = new Map((listed || []).map((entry) => [Number(entry[idField]), Number(entry.expectedBlockSeq || 0)]));
        const same = want.size === actual.length && actual.every((entry) => want.has(entry.id)
            && (want.get(entry.id) === 0 || want.get(entry.id) >= Number(entry.meta.blockSeq)));
        if (!same) throw refuse(409, `Referencing ${what} changed; refresh and try again`);
    };

    const recordDeleted = (item) => {
        const history = historyFor(item.id);
        const at = Date.now();
        deletedDeployments.unshift({
            record: {deployment: item.entity, meta: {...item.meta, updatedTime: at, author: by(SIGNED_IN_USER), deleted: true}},
            last: item.meta,
            entries: history.entries,
            instances: history.instances.map((inst) => ({...inst, state: 2})),
            ended: at,
        });
    };

    // executeMove answers as a move does: the first refusal as an
    // error, or the receipt that states the clone alone.
    const executeMove = (type, id, destSpace, directoryId, listed = {}) => {
        const plan = planMove(type, id, destSpace, directoryId);
        const {item, dest, referrers, policies} = plan;
        checkListed(listed.deployments, referrers, "deploymentId", "deployments");
        if (type === T.DEPLOYMENT) checkListed(listed.policies, policies, "networkPolicyId", "network policies");
        const first = plan.refusals[0];
        if (first) throw refuse(REFUSAL_STATUS[first.code] || 400, first.entities.length ? `${first.message}: ${entityNames(first.entities)}` : first.message);

        const cloneId = freshId(type);
        const entity = clone(item.entity);
        entity.id = cloneId;
        entity.spaceId = dest;
        if (type === T.DEPLOYMENT) {
            entity.volumeId = Number(item.entity.volumeId || item.id);
            entity.scheduling = {...entity.scheduling, running: false};
        } else {
            entity.fs = {key: item.entity.fs.key, ...(plan.directoryId ? {directoryId: plan.directoryId} : {})};
        }
        const ops = [{op: "create", type, id: cloneId, entity}];
        for (const referrer of referrers) {
            const rewritten = clone(referrer.entity);
            for (const {ref, idField} of referencesTo(rewritten, type, item.id)) {
                ref[idField] = cloneId;
                if (type === T.DEPLOYMENT && "spaceId" in ref) ref.spaceId = dest;
                if (type !== T.DEPLOYMENT) ref.version = 1;
            }
            ops.push({op: "update", type: T.DEPLOYMENT, id: referrer.id, entity: rewritten});
        }
        for (const policy of policies) {
            const rewritten = clone(policy.entity);
            for (const peer of [rewritten.source, rewritten.destination]) {
                const target = peer?.target?.value?.deployment;
                if (target && Number(target.deploymentId) === item.id) target.deploymentId = cloneId;
            }
            ops.push({op: "update", type: T.NETWORK_POLICY, id: policy.id, entity: rewritten});
        }
        if (type === T.DEPLOYMENT) {
            recordDeleted(item);
            ops.push(...instancesOf(item.id).map((inst) => ({op: "update", type: T.INSTANCE, id: inst.id, entity: {...inst.entity, state: 2}})));
        }
        ops.push({op: "delete", type, id: item.id});

        const current = Number(item.meta.valueVersion || 1);
        if (type === T.SECRET) secretValues.set(`${cloneId}:1`, secretValues.get(`${item.id}:${current}`) ?? revealDefault(item.id, current));
        if (type === T.ASSET && assetContent.has(`${item.id}:${current}`)) assetContent.set(`${cloneId}:1`, assetContent.get(`${item.id}:${current}`));

        store.commit(SIGNED_IN_USER, ops);
        for (const referrer of referrers) if (referrer.entity.scheduling?.running) setTimeout(() => void rollout(referrer.id), 600);
        return store.receipt([{type, id: cloneId}]);
    };

    // statedMove is a write of a move group: the clone names the moved
    // entity and its destination, and the updates name the referrers.
    const statedMove = async (mutations) => {
        await sleep(250);
        const head = mutations[0].header, stated = Object.values(mutations[0].body.payload.value)[0];
        const type = Number(head.entityType), id = Number(head.sourceId);
        if (!store.get(type, id)) throw refuse(404, `${MOVED[type].noun} not found`);
        const listed = (of, idField) => mutations.slice(1, -1).filter((m) => Number(m.header.entityType) === of).map((m) => ({[idField]: Number(m.header.entityId)}));
        return executeMove(type, id, Number(stated.spaceId), Number(stated.fs?.directoryId || 0),
            {deployments: listed(T.DEPLOYMENT, "deploymentId"), policies: listed(T.NETWORK_POLICY, "networkPolicyId")});
    };

    const handlers = {
        postV1GlobalEventStream: (_, options = {}) => store.stream(options.signal),

        async getV1AuthMethods() { return rt("AuthMethodsResponse", {passkeyLoginEnabled: true, requirePasskey: false, localCaAvailable: true}); },
        async getV1AuthCurrentSession() { return loginResponse(); },
        async postV1AuthPasswordLogin({username}) {
            await sleep(300);
            const user = store.all(T.USER).find((u) => u.entity.name === username && u.entity.status === 1);
            if (!user) throw refuse(401, "Invalid username or password");
            return loginResponse(user.id);
        },
        async postV1AuthLinkPasskeyStart() { throw refuse(400, "Passkeys are not available in the fixture"); },
        async postV1AuthPasskeyLoginStart() { throw refuse(400, "Passkeys are not available in the fixture"); },
        async postV1AuthPasskeyRegisterStart() { throw refuse(400, "Passkeys are not available in the fixture"); },
        async postV1RootAdminsList({rootKey}) {
            await sleep(300);
            if (!rootKey) throw refuse(401, "The root key is not valid");
            return rt("RootAdminList", {items: [{userId: SIGNED_IN_USER, name: "joss", status: 1}, {userId: 2, name: "alice", status: 1}]});
        },
        async postV1RootAdminsCreate({name}) {
            const id = store.nextId(T.USER);
            store.commit(0, [{op: "create", type: T.USER, id, entity: {id, name, status: 1}}]);
            return loginResponse(id, "us_root_admin_fixture");
        },
        async postV1RootAdminsRecover({userId}) { return loginResponse(Number(userId), "us_root_admin_fixture"); },
        async postV1AuthLinkInfo({token}) {
            await sleep(200);
            return rt("LinkInfo", token.startsWith("r_") ? {userName: "bob"} : {});
        },
        async postV1AuthInviteAccept({name}) {
            await sleep(200);
            const id = store.nextId(T.USER);
            store.commit(0, [{op: "create", type: T.USER, id, entity: {id, name, status: 2, invite: 1}}]);
            return rt("PendingApproval", {userId: id});
        },
        async postV1AuthRecoveryRedeem() {
            await sleep(200);
            store.commit(0, [{op: "update", type: T.USER, id: 3, entity: {...store.get(T.USER, 3), status: 3}}]);
            return rt("PendingApproval", {userId: 3});
        },

        async getV1Account() { return rt("AccountView", account); },
        async postV1AccountRename({name}) {
            const user = {...store.get(T.USER, account.userId), name};
            account = {...account, name};
            return store.commit(account.userId, [{op: "update", type: T.USER, id: account.userId, entity: user}]);
        },
        async postV1AccountPassword({next}) { await sleep(200); account = {...account, hasPassword: Boolean(next)}; },
        async postV1AccountPasskeysDelete({id}) {
            const key = (bytes) => Array.from(bytes || []).join(",");
            account = {...account, passkeys: account.passkeys.filter((p) => key(p.id) !== key(id))};
        },

        async postV1UserInvitesCreate({label, maxUses, expiresInDays, grants}) {
            const id = store.nextId(T.USER_INVITE);
            const expiresAt = new Date(Date.now() + (expiresInDays || 7) * DAY);
            store.commit(SIGNED_IN_USER, [{op: "create", type: T.USER_INVITE, id, entity: {id, label, maxUses, uses: 0, expiresAt, grants: grants || [], linkKey: linkKeyOf("i", id)}}]);
            return createdLink("i", id, expiresAt);
        },
        async postV1UserRecoveriesCreate({userId}) {
            const id = store.nextId(T.USER_RECOVERY);
            const expiresAt = new Date(Date.now() + 7 * DAY);
            store.commit(SIGNED_IN_USER, [{op: "create", type: T.USER_RECOVERY, id, entity: {id, userId: Number(userId), expiresAt, linkKey: linkKeyOf("r", id)}}]);
            return createdLink("r", id, expiresAt);
        },

        // The one write. The fixture checks no version and no law but the
        // few refusals its screens show, which it throws as errors of the
        // API. It answers a write it makes as the receipt of a reply.
        async postV1Write({operationGroupId, mutations}) {
            // The writes of entities, of a secret's value (10) and place
            // (11), the viewed updates (13) and the approval of a user (14),
            // which state their entities as an entity write states any other.
            if (![1, 10, 11, 13, 14].includes(Number(operationGroupId))) return {result: {receipt: await statedMove(mutations)}};
            const ops = [], started = [], named = [], stated = [], evicted = [];
            for (const m of mutations) {
                const type = Number(m.header.entityType), kind = Number(m.header.kind);
                if (kind === 3) {
                    const id = Number(m.header.entityId);
                    refuseDelete(type, id);
                    if (type === T.DEPLOYMENT) {
                        ops.push(...instancesOf(id).map((inst) => ({op: "update", type: T.INSTANCE, id: inst.id, entity: {...inst.entity, state: 2}})));
                    }
                    ops.push({op: "delete", type, id});
                    continue;
                }
                const id = kind === 1 ? store.nextId(type) : Number(m.header.entityId);
                const entity = {...Object.values(m.body.payload.value)[0], id};
                refuseWrite(type, kind, id, entity);
                const op = {op: kind === 1 ? "create" : "update", type, id, entity};
                if (kind === 2 && VALUES.has(type)) op.valueChanged = type === T.PLAIN_VALUE && store.get(type, id)?.value !== entity.value;
                if (type === T.SECRET) {
                    // The store holds a secret without the value its write states.
                    if (entity.value?.length) {
                        stated.push({id, value: new TextDecoder().decode(entity.value)});
                        op.valueChanged = kind === 2;
                    }
                    delete entity.value;
                }
                if (type === T.ASSET && (kind === 1 || store.get(type, id)?.storageKey !== entity.storageKey)) {
                    if (!uploadedContent.has(entity.storageKey)) throw refuse(409, "The content store does not hold the content the asset names");
                    op.valueChanged = true;
                    named.push({id, storageKey: entity.storageKey});
                }
                if (type === T.NODE && entity.status === 8 && store.get(T.NODE, id)?.status !== 8) {
                    const held = store.all(T.DEPLOYMENT).filter((d) => Number(d.entity.scheduling?.placement?.value?.dedicatedNodes?.nodes?.[0]) === id && Number(d.entity.spaceId) !== 0);
                    if (held.length) throw refuse(409, "Deployments are still placed on this node");
                    evicted.push(id);
                }
                ops.push(op);
                if (type === T.DEPLOYMENT) started.push(id);
            }
            if (started.length) checkDeploymentNames(ops);
            for (const op of ops) {
                if (op.type === T.DEPLOYMENT && op.op === "delete") recordDeleted(deploymentOf(op.id));
            }
            const receipt = store.commit(SIGNED_IN_USER, ops);
            for (const id of evicted) store.commit(0, [{op: "update", type: T.NODE_STATUS, id, entity: {...store.get(T.NODE_STATUS, id), updatedAt: new Date(), isConnected: false}}]);
            for (const {id, storageKey} of named) assetContent.set(`${id}:${store.latest(T.ASSET, id).meta.valueVersion}`, uploadedContent.get(storageKey));
            for (const {id, value} of stated) secretValues.set(`${id}:${store.latest(T.SECRET, id).meta.valueVersion}`, value);
            for (const id of started) setTimeout(() => void rollout(id), 600);
            return {result: {receipt}};
        },

        async postV1AgentSessionsRevoke({sessionId}) {
            const item = store.all(T.AGENT_SESSION).find((s) => s.entity.sessionId === sessionId);
            store.commit(SIGNED_IN_USER, [{op: "update", type: T.AGENT_SESSION, id: item.id, entity: {...item.entity, status: item.entity.status === 1 ? 3 : 4}}]);
        },
        async postV1UserSessionsRevoke({sessionId}) {
            const item = store.all(T.USER_SESSION).find((s) => s.entity.sessionId === sessionId);
            store.commit(SIGNED_IN_USER, [{op: "update", type: T.USER_SESSION, id: item.id, entity: {...item.entity, revokedAt: new Date()}}]);
        },

        async postV1MovesPreview({entityType, entityId, spaceId, directoryId}) {
            await sleep(180);
            if (!MOVED[Number(entityType)]) throw refuse(400, "A move preview takes a deployment, a secret, a plain value or an asset");
            const plan = planMove(Number(entityType), Number(entityId), Number(spaceId), Number(directoryId || 0));
            return rt("MovePreview", {
                referencingDeployments: plan.referrers.map((d) => ({deploymentId: d.id, expectedBlockSeq: d.meta.blockSeq})),
                referencingNetworkPolicies: plan.policies.map((policy) => ({networkPolicyId: policy.id, expectedBlockSeq: policy.meta.blockSeq})),
                refusals: plan.refusals,
                grantIds: plan.grantIds,
                hiddenGrants: plan.hiddenGrants,
            });
        },
        async postV1DeploymentsRecentlyDeleted({limit, offset, spaceId} = {}) {
            await sleep(80);
            const size = Number(limit) > 0 && Number(limit) <= 200 ? Number(limit) : 25;
            const from = Math.max(0, Number(offset || 0));
            const visible = deletedDeployments.filter((d) => spaceId == null || Number(d.record.deployment.spaceId) === Number(spaceId));
            const items = visible.slice(from, from + size).map((d) => ({last: wrapperOf(d.record.deployment, d.last), deleted: deletedVersion(d).metadata}));
            return rt("RecentlyDeletedDeployments", {items, total: visible.length});
        },
        async postV1DeploymentsHistory({deploymentId}) { await sleep(120); return historyFor(Number(deploymentId)); },
        async postV1DeploymentsVersions({deploymentId, selectedBranch}) {
            await sleep(250);
            const item = readableDeployment(deploymentId);
            const container = item.entity.spec?.workload?.value?.container || {};
            const source = container.source?.value || {};
            if (Number(item.entity.spaceId) === SPACE.system) return rt("DeploymentVersions", {deploymentId, source: {githubRelease: {releases: releases(Date.now())}}});
            if (source.nixImageBuild) {
                const branch = selectedBranch || "main";
                return rt("DeploymentVersions", {deploymentId, source: {nixImageBuild: {branches: ["main", "release/2026-11", "feat/checkout-v2", "fix/pool-timeouts"], selectedBranch: branch, commits: commitsFor(`${source.nixImageBuild.repo}:${branch}`, branch === "main" ? container.version : "", Date.now())}}});
            }
            return rt("DeploymentVersions", {deploymentId, source: {containerImage: {tags: tagsFor(source.remoteImage?.image, container.version, Date.now())}}});
        },
        async postV1ReposValidate(request) {
            await sleep(350);
            const ok = (message) => ({checked: true, ok: true, message});
            if (request.source?.containerImage) {
                const image = request.source.containerImage.image;
                return rt("RepoValidateResponse", {source: {containerImage: {image: ok(`${image} is reachable`), tags: request.source.containerImage.refreshVersions ? tagsFor(image, "", Date.now()) : []}}});
            }
            const nix = request.source?.nixImageBuild || {};
            const branch = nix.selectedBranch || "main";
            const commits = commitsFor(`${nix.repoUrl}:${branch}`, "", Date.now());
            return rt("RepoValidateResponse", {source: {nixImageBuild: {
                checkedRepoUrl: nix.repoUrl, gitRepository: nix.checkRepo ? ok("Repository is accessible") : {},
                checkedBranch: branch, branchCheck: nix.checkBranch ? ok(`Branch ${branch} exists`) : {},
                checkedCommit: nix.selectedCommit, commitCheck: nix.checkCommit ? ok("Commit found") : {},
                checkedFlakePath: nix.selectedFlakePath || "", nixFlakeFile: nix.checkFlakePath ? ok("flake.nix found") : {},
                availableBranches: nix.refreshAvailableBranches ? {loaded: true, branches: ["main", "release/2026-11", "feat/checkout-v2", "fix/pool-timeouts"]} : {},
                availableCommits: nix.refreshAvailableCommits ? {loaded: true, branch, commits} : {},
            }}});
        },
        postV1DeploymentsPrepareOutput({deploymentId}, options = {}) {
            const item = store.latest(T.DEPLOYMENT, Number(deploymentId));
            const lines = NIX_BUILD_LOG(item?.entity.name || "app", item?.entity.spec?.workload?.value?.container?.version || "");
            const enc = new TextEncoder();
            return (async function* () {
                for (const line of lines) {
                    if (options.signal?.aborted) throw abortError();
                    await sleep(40);
                    yield rt("PrepareOutputChunk", {data: enc.encode(`${line}\n`)});
                }
            })();
        },
        async postV1DeploymentsRunReport({instanceId, run}) {
            await sleep(150);
            const deleted = deletedDeployments.find((d) => d.instances.some((i) => Number(i.id) === Number(instanceId))) || null;
            const inst = deleted
                ? {entity: deleted.instances.find((i) => Number(i.id) === Number(instanceId))}
                : store.latest(T.INSTANCE, Number(instanceId));
            if (!inst) throw refuse(404, "Deployment not found");
            const dep = deleted
                ? {id: Number(deleted.record.deployment.id), entity: deleted.record.deployment, meta: deleted.record.meta}
                : store.latest(T.DEPLOYMENT, Number(inst?.entity.deployment?.deploymentId));
            const lastStatus = deleted
                ? deleted.entries.map((e) => e.value.status).find((s) => s && Number(s.instanceId) === Number(instanceId))
                : statusOf(Number(instanceId));
            const status = lastStatus?.runner || {};
            const current = (status.numberOfRestarts || 0) + 1;
            const running = Number(run) === current && [2, 4].includes(status.status);
            const crashed = dep?.entity.name === "billing-cron";
            const started = (deleted ? deleted.ended : Date.now()) - (current - Number(run) + 1) * 6 * MIN;
            return rt("DeploymentRunReport", {
                deploymentId: dep?.id, deploymentVersion: Number(inst?.entity.deployment?.version || 1),
                nodeId: Number(inst?.entity.nodeId || 1), instanceOrdinal: 0, run: Number(run), running, startedAt: new Date(started),
                ...(running ? {} : {stoppedAt: new Date(started + 5 * MIN), exitCode: crashed ? 1 : status.crashReason ? 143 : 0}),
                status: running ? 2 : crashed || status.crashReason ? 5 : 3,
                crashReason: Number(run) === current ? Number(status.crashReason || 0) : 0,
                logLines: status.crashReason
                    ? ["level=INFO msg=\"listening\" addr=:8080", "level=INFO msg=\"connected to database\"", "level=INFO msg=\"warming caches\" loaded=18 total=240"]
                    : crashed
                    ? ["level=INFO msg=\"billing run starting\" period=2026-11", "level=INFO msg=\"loaded 1,284 subscriptions\"", "level=ERROR msg=\"stripe: invalid API key provided\" code=401", "panic: billing: cannot continue without payment provider", "", "goroutine 1 [running]:", "main.main()", "\t/app/cmd/billing/main.go:88 +0x1f4", "exit status 1"]
                    : ["level=INFO msg=\"listening\" addr=:8080", "level=INFO msg=\"connected to database\"", "level=INFO msg=\"ready\""],
                warnings: [],
            });
        },
        async postV1DeploymentsLogQuery(request) { await sleep(180); return buildLogs(store, request, deletedOf(request.deploymentId)); },
        async postV1MetricsLatest() { await sleep(150); return buildLatest(store); },
        async postV1MetricsQuery(request) { await sleep(220); return buildMetrics(store, request, deletedOf(request.deploymentId)); },
        async postV1MetricsNodesLatest() { await sleep(450); return buildNodeLatest(store); },
        async postV1Releases() {
            const binaries = [1, 2].map(architecture => ({architecture, sha256: new Uint8Array(32).fill(architecture)}));
            return {releases: [
                {version: "v0.0.648", label: "", author: "", time: new Date("2026-12-08T08:59:00Z"), binaries},
                {version: "v0.0.647", label: "", author: "", time: new Date("2026-12-08T07:14:00Z"), binaries},
            ]};
        },
        async postV1MetricsNodesQuery(request) { await sleep(220); return buildNodeMetrics(store, request); },
        async postV1NixStoreReset() { await sleep(300); },
        async postV1ArchiveStatus() { await sleep(250); return buildArchiveStatus(store); },
        async postV1GlobalExportedConfig() { return rt("ExportedConfigBlob", {blob: bytesOf("export", 2048)}); },

        async postV1SecretsGenerate(request) { return secrets.create(request).update; },
        async postV1SecretsReveal({secretId, version}) {
            await sleep(150);
            const value = secretValues.get(`${secretId}:${version}`) ?? revealDefault(Number(secretId), Number(version));
            return rt("SecretRevealResponse", {value: new TextEncoder().encode(value)});
        },
        // A secret holds a certificate when its name says so, and the
        // certificate covers the hostnames under example.com.
        async postV1SecretsCheckCertificate({secretId, hostname}) {
            await sleep(150);
            const name = String(store.get(T.SECRET, Number(secretId))?.fs?.key || "");
            if (!/cert|tls/i.test(name)) return rt("SecretCertificateCheck", {result: 2});
            const notAfter = new Date(Date.now() + 60 * 24 * 3600 * 1000);
            return rt("SecretCertificateCheck", {result: /(^|\.)example\.com$/.test(String(hostname)) ? 1 : 3, notAfter});
        },
        async getV1MigrationReadiness() {
            return rt("MigrationReadiness", migrationReadiness());
        },
        async postV1MigrationPrepare() {
            await sleep(400);
            migration.rootPrepared = true;
            return rt("MigrationReadiness", migrationReadiness());
        },
        async postV1RootKeyRotate() {
            await sleep(400);
            migration.rootPrepared = true;
            store.publishSidecar("secretsStatus", {unlocked: true, rootKeyConfigured: true, rootKeyRotationDue: false});
            return rt("RootKeyResponse", {rootKey: "orbit candle maple vessel harbor crisp lantern quiet velvet ember glide summit"});
        },
        async postV1SecretsUnlock() {
            store.publishSidecar("secretsStatus", {unlocked: true, rootKeyConfigured: true, rootKeyRotationDue: false});
            return rt("SecretsStatusResponse", {unlocked: true, rootKeyConfigured: true, rootKeyRotationDue: false});
        },



        async getV1NodeInvitesClusterCa() {
            return rt("ClusterCaFingerprint", {fingerprint: "sha256:4f2a9c1e7b3d5a8f0c6e2b9d1a7f3c5e8b0d2f4a6c8e0b1d3f5a7c9e1b3d5f7a"});
        },
        async postV1NodesExposure({identifier}) {
            const item = nodeByIdentifier(identifier);
            const held = store.all(T.DEPLOYMENT).filter((d) => Number(d.entity.scheduling?.placement?.value?.dedicatedNodes?.nodes?.[0]) === item.id);
            return rt("NodeExposure", {
                nodeId: item.id,
                deployments: held.map((d) => ({id: d.id, name: d.entity.name, spaceId: d.entity.spaceId, version: d.meta.version})),
                secrets: [{id: 1, name: "postgres_password", spaceId: SPACE.prod, version: 3}],
                plainValues: [{id: 1, name: "feature_flags.json", spaceId: SPACE.prod, version: 3}],
                acmeHostnames: ["api.example.com"], githubToken: true,
            });
        },
    };

    const uploadedContent = new Map();
    const assetVersion = (assetId, version) => {
        const history = store.history(T.ASSET, Number(assetId));
        return history.find((h) => Number(h.meta.valueVersion) === Number(version)) || history[history.length - 1];
    };

    installFetch(async (url, init) => {
        const u = new URL(url, location.origin);
        if (u.pathname === "/v1/assets/content" && init?.method === "POST") {
            const body = new Uint8Array(await new Response(init?.body).arrayBuffer());
            return new Response(await upload(body), {status: 200});
        }
        if (u.pathname === "/v1/assets/content") {
            const version = assetVersion(u.searchParams.get("asset_id"), u.searchParams.get("version"));
            const bytes = assetContent.get(`${version?.id}:${version?.meta.valueVersion}`) || bytesOf(`asset-${version?.id}`, Math.min(4096, Number(version?.entity.sizeBytes || 64)));
            return new Response(bytes, {status: 200, headers: {"Content-Type": "application/octet-stream"}});
        }
        if (u.pathname === "/v1/tls/ca.crt") {
            return new Response(dataset.rows.length ? "-----BEGIN CERTIFICATE-----\nMIIBszCCAVmgAwIBAgIUFixtureLocalWebUiCA\n-----END CERTIFICATE-----\n" : "", {status: 200});
        }
        return null;
    }, log);

    // upload is the content upload: it keeps the bytes under a storage key
    // and answers with what an asset states to name them. A write of an
    // asset names the key after.
    const upload = async (bytes) => {
        const sha256 = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
        const storageKey = `a/${commitSha(`up${uploadedContent.size}${Date.now()}`).slice(0, 32)}`;
        uploadedContent.set(storageKey, bytes);
        return model.encodeStoredAssetContent({storageKey, sha256, sizeBytes: bytes.length});
    };
    installXhr(upload);

    const unmocked = new Set();
    for (const name of Object.getOwnPropertyNames(Capi.prototype)) {
        if (name === "constructor" || typeof Capi.prototype[name] !== "function") continue;
        if (handlers[name]) {
            capi[name] = handlers[name];
            continue;
        }
        capi[name] = (...args) => {
            const message = `not mocked in fixture: ${name}`;
            if (!unmocked.has(name)) log.error(message, args[0]);
            unmocked.add(name);
            return Promise.reject(new Error(message));
        };
    }

    setInterval(() => {
        const crash = dataset.instances.find((i) => i.deploymentId === 5);
        const current = crash && store.get(T.INSTANCE_STATUS, crash.id);
        if (!current?.runner) return;
        const restarting = current.runner.status === 5;
        const runner = {...current.runner, status: restarting ? 4 : 5, ...(restarting ? {numberOfRestarts: current.runner.numberOfRestarts + 1, lastRestartAt: new Date()} : {exitCode: 1})};
        const nodeStatus = store.get(T.NODE_STATUS, NODE.a);
        store.commit(0, [
            {op: "update", type: T.INSTANCE_STATUS, id: crash.id, entity: {...current, updatedAt: new Date(), runner}},
            {op: "update", type: T.NODE_STATUS, id: NODE.a, entity: {...nodeStatus, updatedAt: new Date()}},
        ]);
        store.publishSidecar("backupStatus", {...store.sidecars.backupStatus, localBlockSeq: store.blockSeq, remoteBlockSeq: store.blockSeq, inSync: true, lastSyncAt: new Date()});
    }, 20000);

    return {store, unmocked};
}

function installFetch(handle, log) {
    const realFetch = window.fetch.bind(window);
    window.fetch = async (input, init) => {
        const url = typeof input === "string" ? input : input?.url || String(input);
        const path = new URL(url, location.origin).pathname;
        if (!path.startsWith("/v1/")) return realFetch(input, init);
        const response = await handle(url, init);
        if (response) return response;
        const message = `not mocked in fixture: fetch ${path}`;
        log.error(message);
        throw new Error(message);
    };
}

function installXhr(upload) {
    const RealXHR = window.XMLHttpRequest;
    window.XMLHttpRequest = class FixtureXHR extends RealXHR {
        open(method, url, ...rest) {
            this.fixtureUrl = new URL(url, location.origin);
            if (!this.fixtureUrl.pathname.startsWith("/v1/")) return super.open(method, url, ...rest);
        }
        setRequestHeader(name, value) {
            if (!this.fixtureUrl?.pathname.startsWith("/v1/")) super.setRequestHeader(name, value);
        }
        send(body) {
            if (!this.fixtureUrl?.pathname.startsWith("/v1/")) return super.send(body);
            (async () => {
                const bytes = new Uint8Array(await new Response(body).arrayBuffer());
                for (let loaded = 0; loaded < bytes.length; loaded += Math.max(1, Math.ceil(bytes.length / 5))) {
                    this.upload.onprogress?.({loaded, total: bytes.length, lengthComputable: true});
                    await sleep(120);
                }
                const encoded = this.fixtureUrl.pathname === "/v1/assets/content" ? await upload(bytes) : null;
                Object.defineProperty(this, "status", {value: encoded ? 200 : 404});
                Object.defineProperty(this, "response", {value: encoded ? encoded.buffer : new ArrayBuffer(0)});
                this.onload?.();
            })();
        }
    };
}

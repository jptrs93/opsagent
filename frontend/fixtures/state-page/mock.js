// The in-memory cluster behind the State page fixture: the entities of the
// core and reported streams as counts, the head of the log, and a clock that
// writes a block every few seconds. Nothing here talks to a server.

const mulberry32 = (seed) => () => {
    seed |= 0;
    seed = (seed + 0x6D2B79F5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

const SPACE_PRESETS = {
    typical: [
        {id: 0, name: "_system", deployments: ["opendeploy", "netproxy"], secrets: 4, configs: 3, assets: 1},
        {id: 1, name: "global", deployments: ["grafana", "s3", "backup-runner"], secrets: 6, configs: 5, assets: 4},
        {id: 2, name: "staging", deployments: ["api", "web", "worker", "reports", "postgres", "redis"], secrets: 11, configs: 9, assets: 6, deleted: ["api-v1"]},
        {id: 3, name: "prod", deployments: ["api", "web", "worker", "postgres", "redis", "storefront", "checkout", "search", "mailer"], secrets: 18, configs: 12, assets: 14, deleted: ["checkout-v1", "legacy-cron"]},
    ],
    fresh: [
        {id: 0, name: "_system", deployments: ["opendeploy", "netproxy"], secrets: 1, configs: 0, assets: 0, fresh: true},
        {id: 1, name: "global", deployments: [], secrets: 0, configs: 0, assets: 0, fresh: true},
    ],
};

const WORDS = ["api", "web", "worker", "cron", "search", "billing", "auth", "ingest", "export", "mailer", "queue", "cache", "gateway", "media", "notify", "ledger", "sync", "events", "reports", "metrics"];

const largeSpaces = (rand) => {
    const spaces = [
        {id: 0, name: "_system", deployments: ["opendeploy", "netproxy"], secrets: 4, configs: 3, assets: 1},
        {id: 1, name: "global", deployments: ["grafana", "s3", "backup-runner", "loki", "vault-sync"], secrets: 9, configs: 8, assets: 6},
    ];
    const teams = ["payments", "search", "growth", "platform", "data", "mobile", "identity", "ops", "ml", "support"];
    teams.forEach((team, i) => {
        for (const env of ["staging", "prod"]) {
            const n = 12 + Math.floor(rand() * 30);
            spaces.push({
                id: spaces.length, name: `${team}-${env}`,
                deployments: Array.from({length: n}, (_, k) => `${WORDS[(k * 7 + i) % WORDS.length]}-${k}`),
                secrets: 10 + Math.floor(rand() * 40), configs: 5 + Math.floor(rand() * 30), assets: Math.floor(rand() * 25),
                deleted: Array.from({length: Math.floor(rand() * 6)}, (_, k) => `old-${WORDS[k]}`),
            });
        }
    });
    return spaces;
};

const NODE_NAMES = {
    typical: ["primary", "worker-a", "worker-b", "gpu-1", "edge-syd"],
    fresh: ["primary"],
    large: ["primary", ...Array.from({length: 39}, (_, i) => `node-${String(i + 1).padStart(2, "0")}`)],
};

const USER_NAMES = ["joss", "alice", "ben", "chloe", "dev", "erin", "farid", "gia", "hana", "ivan", "jun", "kai", "lena", "mo", "nina"];

const DATASET_SHAPE = {
    typical: {block: 48213, users: 9, sessionScale: 1, uptimeDays: 96},
    large: {block: 1842301, users: 220, sessionScale: 4, uptimeDays: 540},
    fresh: {block: 9, users: 1, sessionScale: 0, uptimeDays: 0},
};

export const DATASETS = Object.keys(DATASET_SHAPE);

const CLUSTER_LISTS = {
    network_policies: {typical: 7, large: 140, fresh: 0},
    space_domain_policies: {typical: 3, large: 24, fresh: 1},
    node_access_policies: {typical: 4, large: 31, fresh: 2},
    grant_templates: {typical: 6, large: 22, fresh: 3},
    grants: {typical: 14, large: 410, fresh: 2},
    nix_store_resets: {typical: 2, large: 9, fresh: 0},
    keyslots: {typical: 3, large: 3, fresh: 2},
    user_invites: {typical: 6, large: 260, fresh: 0},
    user_recoveries: {typical: 1, large: 31, fresh: 0},
};

// A cluster: its entities as counts, the head of the log, and the block that
// last wrote each table.
export function createCluster(dataset) {
    const rand = mulberry32(dataset.length * 7919 + 17);
    const shape = DATASET_SHAPE[dataset];
    const fresh = dataset === "fresh";
    const head = shape.block;
    const int = (lo, hi) => lo + Math.floor(rand() * (hi - lo + 1));
    const pick = (arr) => arr[Math.floor(rand() * arr.length)];

    const nodeNames = NODE_NAMES[dataset];
    const nodes = nodeNames.map((name, i) => ({id: i + 1, name, evicted: false}));
    if (!fresh) nodes.push({id: nodes.length + 1, name: "old-worker", evicted: true});

    // A value (secret, config, asset) is referenced when a reconciling
    // deployment version binds it; then the version it pins is reconciling.
    const values = (count, prefix, maxVersions) => Array.from({length: count}, (_, i) => {
        const versions = int(1, maxVersions);
        const referenced = rand() < 0.72;
        return {name: `${prefix}_${i + 1}`, versions, reconciling: referenced ? Math.min(versions, rand() < 0.15 ? 2 : 1) : 0, referenced};
    });
    // What a delete pruned: the tree holds none of it, the counts do.
    const prunedValues = (count, maxVersions) => {
        const n = fresh ? 0 : Math.round(count * (0.1 + rand() * 0.3));
        return {n, versions: n * int(1, maxVersions)};
    };

    let nextDeploymentId = 101;
    const spaces = (dataset === "large" ? largeSpaces(rand) : SPACE_PRESETS[dataset]).map((space) => {
        const deployment = (name, deleted) => {
            const versions = space.fresh ? 1 : int(2, deleted ? 20 : 80);
            const instances = space.fresh ? 1 : int(Math.min(versions, 2), Math.max(3, Math.round(versions * 1.4)));
            const live = deleted ? 0 : int(1, 3);
            const statuses = space.fresh ? 3 : int(instances * 3, instances * 12);
            return {
                id: nextDeploymentId++, name, deleted,
                versions, reconcilingVersions: deleted ? 0 : Math.min(versions, int(1, 2)),
                instances, liveInstances: Math.min(instances, live),
                statusHistory: Math.max(0, statuses - live),
            };
        };
        return {
            id: space.id, name: space.name,
            deployments: [...space.deployments.map((n) => deployment(n, false)), ...(space.deleted || []).map((n) => deployment(n, true))],
            secrets: values(space.secrets, "secret", 14),
            configs: values(space.configs, "config", 8),
            assets: values(space.assets, "file", 22),
            pruned: {secrets: prunedValues(space.secrets, 14), configs: prunedValues(space.configs, 8), assets: prunedValues(space.assets, 22)},
            vaultDirectories: space.fresh ? 0 : Math.ceil(space.secrets / 4),
            assetDirectories: space.fresh ? 0 : Math.ceil(space.assets / 5),
        };
    });

    const lockedFrom = dataset === "large" ? 214 : dataset === "typical" ? 8 : Infinity;
    const sessionCount = (n) => ({total: n, live: n ? Math.max(1, Math.round(n * (0.08 + rand() * 0.15))) : 0});
    const users = Array.from({length: shape.users}, (_, i) => ({
        id: i + 1, name: USER_NAMES[i] || `user-${i + 1}`, locked: i >= lockedFrom,
        userSessions: sessionCount(fresh ? 1 : int(3, 40) * shape.sessionScale),
        agentSessions: sessionCount(fresh || i % 3 ? 0 : int(4, 60) * shape.sessionScale),
    }));

    const acme = fresh ? [] : (dataset === "large"
        ? Array.from({length: 64}, (_, i) => `${pick(WORDS)}-${i}.example.com`)
        : ["shop.example.com", "api.example.com", "status.example.com", "api.staging.example.net"]
    ).map((host) => ({host, attempts: int(1, 9)}));

    const chunk = (perNodeDay) => {
        const n = fresh ? 0 : Math.round(nodeNames.length * shape.uptimeDays * perNodeDay);
        return {n, archived: Math.max(0, n - nodeNames.length * int(2, 5))};
    };

    const reportedShare = fresh ? 0.2 : 0.41;
    const now = Date.now();
    const cluster = {
        dataset,
        blockSeq: head,
        writeSeq: {core: Math.round(head * (1 - reportedShare)) + (fresh ? 1 : 312), reported: Math.round(head * reportedShare)},
        lastBlock: {time: now - (fresh ? 4 * 60_000 : 4_000), changedTables: []},
        systemConfig: 1,
        nodes,
        lists: Object.fromEntries(Object.entries(CLUSTER_LISTS).map(([key, by]) => [key, by[dataset]])),
        prunedLists: Object.fromEntries(Object.entries(CLUSTER_LISTS).map(([key, by]) => [key, fresh ? 0 : Math.round(by[dataset] * rand() * 0.6)])),
        acme,
        spaces,
        users,
        nodeStatusHistory: nodeNames.map((name) => ({name, n: fresh ? 3 : int(shape.uptimeDays * 40, shape.uptimeDays * 160)})),
        chunks: {log_chunks: chunk(3), deployment_metrics_chunks: chunk(2.2), node_metrics_chunks: chunk(1)},
        lastWrite: {},
        logBytes: head * (fresh ? 900 : 2_350),
        backupMode: "on",
        backup: {blockSeq: head, lastSyncTime: now - 2_000},
        rand,
    };
    for (const stream of Object.keys(TABLES)) {
        for (const [key] of TABLES[stream]) {
            cluster.lastWrite[`${stream}/${key}`] = Math.max(1, head - Math.floor(rand() * rand() * (stream === "reported" && !key.includes("chunks") ? 900 : head)));
        }
    }
    return cluster;
}

// --- the clock ------------------------------------------------------------------

// Writes one block: one operation, the streams it wrote and the tables it
// wrote.
export function writeBlock(cluster) {
    const {rand} = cluster;
    const pick = (arr) => arr[Math.floor(rand() * arr.length)];
    const seq = cluster.blockSeq + 1;
    const r = rand();
    const live = cluster.spaces.flatMap((s) => s.deployments.filter((d) => !d.deleted));
    const node = pick(cluster.nodes.filter((n) => !n.evicted));
    const changedTables = [];
    let streams = ["reported"];

    if (r < 0.4) {
        cluster.nodeStatusHistory.find((n) => n.name === node.name).n += 1;
        changedTables.push("reported/node_status");
    } else if (r < 0.72 && live.length) {
        pick(live).statusHistory += 1;
        changedTables.push("reported/instance_status");
    } else if (r < 0.82) {
        const key = pick(Object.keys(cluster.chunks));
        cluster.chunks[key].n += 1 + Math.floor(rand() * 3);
        changedTables.push(`reported/${key}`);
    } else if (r < 0.92 && live.length) {
        streams = ["core", "reported"];
        const d = pick(live);
        d.versions += 1;
        d.instances += 1;
        d.statusHistory += 1;
        changedTables.push("core/deployment_versions", "core/instances", "reported/instance_status");
    } else {
        streams = ["core"];
        const user = pick(cluster.users);
        user.userSessions.total += 1;
        user.userSessions.live += 1;
        changedTables.push("core/user_sessions");
    }

    cluster.blockSeq = seq;
    cluster.logBytes += 300 + Math.floor(rand() * (streams.includes("core") ? 6_000 : 900));
    for (const stream of streams) cluster.writeSeq[stream] += 1;
    for (const key of changedTables) cluster.lastWrite[key] = seq;
    cluster.lastBlock = {time: Date.now(), changedTables};
    return cluster;
}

// --- the entity tables ------------------------------------------------------------

// The counts of an entity type as its count leaf states them
// (datamodel/materialised/core_state_tree.dm): `total` is every one ever
// written, and each other field one class. What the fields leave of the
// total is not stated: the page derives it, and names it by the table.
// `pruned` is drawn with `deleted`: both are gone for whoever reads the page.
//
// A tone is how the page draws a state: `main` the accent, `soft` a hatched
// accent, `bad` red, `off` grey.
const STATES = {
    reconciling: {label: "reconciling", tone: "main"},
    latest: {label: "latest", tone: "main"},
    history: {label: "history", tone: "soft"},
    unreferenced: {label: "unreferenced", tone: "soft"},
    held: {label: "not reconciling", tone: "soft"},
    disabled: {label: "disabled", tone: "soft"},
    unused: {label: "unused", tone: "soft"},
    finalised: {label: "finalised", tone: "soft"},
    evicted: {label: "evicted", tone: "off"},
    deleted: {label: "deleted", tone: "bad"},
};

// The name of what the fields of a table leave of its total. A table that
// is not listed is `held`: the tree holds it and nothing reconciles against
// it.
const LEFTOVER = {
    "core/deployment_versions": "history",
    "core/secrets": "unreferenced", "core/secret_versions": "unreferenced",
    "core/configs": "unreferenced", "core/config_versions": "unreferenced",
    "core/assets": "unreferenced", "core/asset_versions": "unreferenced",
    "reported/node_status": "history", "reported/instance_status": "history",
    "core/grants": "disabled", "core/grant_templates": "unused",
};

const OUTSIDE = "Not reconciling: no node projection is derived from it.";
const VALUE_NOTE = () => "Reconciling: a version of it is pinned. Unreferenced: nothing pins one. A delete prunes it with its versions.";
const VERSION_NOTE = "Reconciling: a version that a reconciling deployment version, or the cluster settings, pins. Unreferenced: every other version, the latest included. Deleted: the versions of a deleted value.";
const CHUNK_NOTE = "One record per sealed file on a node, never sent to a browser. Not reconciling.";

// [key, entity type, branch, note, the table it is the versions of]
const TABLES = {
    core: [
        ["system_config", "SystemConfig", "cluster", "The settings of the cluster. Reconciling whole."],
        ["nodes", "Node", "cluster", "A node is never deleted: eviction is a status, and an evicted node is not reconciling."],
        ["network_policies", "NetworkPolicy", "cluster", "Reconciling whole: the projections carry the policies of each node."],
        ["space_domain_policies", "SpaceDomainPolicy", "cluster", "Reconciling whole: they decide which space publishes which hostname."],
        ["node_access_policies", "NodeAccessPolicy", "cluster", "Reconciling whole: they decide which node runs which space."],
        ["grant_templates", "GrantTemplate", "cluster", "Reconciling: a grant that is not disabled applies it. Unused: no such grant does."],
        ["grants", "Grant", "cluster", "Reconciling: in force. Disabled: switched off, and it gives nothing."],
        ["nix_store_resets", "NixStoreReset", "cluster", "Reconciling whole: a node acts on a reset."],
        ["keyslots", "Keyslot", "cluster", OUTSIDE],
        ["acme_issuance_attempts", "AcmeIssuanceAttempt", "cluster", OUTSIDE],
        ["user_invites", "UserInvite", "cluster", OUTSIDE],
        ["user_recoveries", "UserRecovery", "cluster", OUTSIDE],
        ["spaces", "Space", "spaces", "Reconciling whole: a space is part of the address of its deployments."],
        ["deployments", "Deployment", "spaces",
            "The current row of each deployment that is not deleted. A deleted deployment is counted from the version that deleted it."],
        ["deployment_versions", "DeploymentWrapper", "spaces",
            "Reconciling: the current version, and the version each instance that is not final runs. History: what is left, any other version of a deployment that is not deleted. Deleted: the other versions of a deleted deployment.", "deployments"],
        ["instances", "Instance", "spaces",
            "Reconciling: the instances that are not final, which the nodes run. Finalised: stopped or replaced. Deleted: the final instances of a deleted deployment."],
        ["secrets", "Secret", "spaces", VALUE_NOTE("secret")],
        ["secret_versions", "SecretVersion", "spaces", VERSION_NOTE, "secrets"],
        ["configs", "PlainValue", "spaces", VALUE_NOTE("plain value")],
        ["config_versions", "PlainValueVersion", "spaces", VERSION_NOTE, "configs"],
        ["vault_directories", "VaultDirectory", "spaces", OUTSIDE],
        ["assets", "Asset", "spaces", VALUE_NOTE("asset")],
        ["asset_versions", "AssetVersion", "spaces", VERSION_NOTE, "assets"],
        ["asset_directories", "AssetDirectory", "spaces", OUTSIDE],
        ["users", "User", "users", OUTSIDE],
        ["user_sessions", "UserSession", "sessions", `Sessions are never deleted. ${OUTSIDE}`],
        ["agent_sessions", "AgentSession", "sessions", `Sessions are never deleted. ${OUTSIDE}`],
    ],
    reported: [
        ["node_status", "NodeStatus", "node_statuses", "Latest: the last status of each node, which the scheduler reads. History: what is left, every status before it."],
        ["instance_status", "InstanceStatus", "spaces",
            "Latest: the last status of each instance that is not final, which the scheduler reads. History: what is left, every status before it. Finalised: the statuses of a final instance. Deleted: those of a final instance of a deleted deployment."],
        ["log_chunks", "LogChunk", "log_chunks", CHUNK_NOTE],
        ["deployment_metrics_chunks", "DeploymentMetricsChunk", "deployment_metrics_chunks", CHUNK_NOTE],
        ["node_metrics_chunks", "NodeMetricsChunk", "node_metrics_chunks", CHUNK_NOTE],
    ],
};

// A row for each entity table: its counts as the count leaf states them, the
// states the page draws from them, and the block that last wrote it.
function tablesOf(cluster) {
    const rows = new Map();
    const out = {};
    for (const [stream, defs] of Object.entries(TABLES)) {
        out[stream] = defs.map(([key, type, branch, note, versionsOf]) => {
            const row = {stream, key, type, branch, note, versionsOf: versionsOf || null, entities: 0, counts: {total: 0}, lastBlock: 0};
            rows.set(`${stream}/${key}`, row);
            return row;
        });
    }
    // add counts n in the total of a table, and in a field when it names
    // one. With no field the n are part of what the fields leave.
    const add = (stream, key, field, n) => {
        if (n <= 0) return;
        const {counts} = rows.get(`${stream}/${key}`);
        counts.total += n;
        if (field) counts[field] = (counts[field] || 0) + n;
    };

    add("core", "system_config", "reconciling", cluster.systemConfig);
    cluster.nodes.forEach((n) => add("core", "nodes", n.evicted ? "evicted" : "reconciling", 1));
    const reconcilingLists = new Set(["network_policies", "space_domain_policies", "node_access_policies", "nix_store_resets"]);
    for (const [key, n] of Object.entries(cluster.lists)) {
        const inForce = reconcilingLists.has(key) ? n : key === "grants" || key === "grant_templates" ? Math.round(n * 0.8) : 0;
        add("core", key, "reconciling", inForce);
        add("core", key, null, n - inForce);
        add("core", key, "pruned", cluster.prunedLists[key]);
    }
    cluster.acme.forEach((g) => add("core", "acme_issuance_attempts", null, g.attempts));

    for (const space of cluster.spaces) {
        add("core", "spaces", "reconciling", 1);
        for (const d of space.deployments) {
            add("core", "deployments", d.deleted ? "deleted" : "reconciling", 1);
            if (d.deleted) {
                add("core", "deployment_versions", "deleted", d.versions);
                add("core", "instances", "deleted", d.instances);
                add("reported", "instance_status", "deleted", d.statusHistory);
                continue;
            }
            const finalStatuses = Math.round(d.statusHistory * (d.instances - d.liveInstances) / Math.max(1, d.instances));
            add("core", "deployment_versions", "reconciling", d.reconcilingVersions);
            add("core", "deployment_versions", null, d.versions - d.reconcilingVersions);
            add("core", "instances", "reconciling", d.liveInstances);
            add("core", "instances", "finalised", d.instances - d.liveInstances);
            add("reported", "instance_status", "latest", d.liveInstances);
            add("reported", "instance_status", null, d.statusHistory - finalStatuses);
            add("reported", "instance_status", "finalised", finalStatuses);
        }
        for (const [key, versions] of [["secrets", "secret_versions"], ["configs", "config_versions"], ["assets", "asset_versions"]]) {
            for (const v of space[key]) {
                add("core", key, v.referenced ? "reconciling" : null, 1);
                add("core", versions, "reconciling", v.reconciling);
                add("core", versions, null, v.versions - v.reconciling);
            }
            add("core", key, "pruned", space.pruned[key].n);
            add("core", versions, "pruned", space.pruned[key].versions);
        }
        add("core", "vault_directories", null, space.vaultDirectories);
        add("core", "asset_directories", null, space.assetDirectories);
    }

    for (const u of cluster.users) {
        add("core", "users", null, 1);
        add("core", "user_sessions", null, u.userSessions.total);
        add("core", "agent_sessions", null, u.agentSessions.total);
    }

    cluster.nodes.filter((n) => !n.evicted).forEach((n) => add("reported", "node_status", "latest", 1));
    cluster.nodeStatusHistory.forEach((n) => add("reported", "node_status", null, n.n));
    for (const [key, c] of Object.entries(cluster.chunks)) add("reported", key, null, c.n);

    for (const list of Object.values(out)) {
        for (const row of list) {
            const {total, ...fields} = row.counts;
            const stated = Object.values(fields).reduce((sum, n) => sum + n, 0);
            const drawn = {
                ...fields,
                [LEFTOVER[`${row.stream}/${row.key}`] || "held"]: total - stated,
                deleted: (fields.deleted || 0) + (fields.pruned || 0),
            };
            delete drawn.pruned;
            row.states = Object.keys(STATES).filter((st) => drawn[st] > 0).map((state) => ({state, count: drawn[state], ...STATES[state]}));
            row.entities = total;
            row.lastBlock = total ? cluster.lastWrite[`${row.stream}/${row.key}`] : 0;
        }
    }
    return out;
}

// The backup of the log to a bucket. `mode` is the fixture's switch: off,
// on (a sync every 5 seconds copies every block) or stalled (no sync).
export function syncBackup(cluster) {
    if (cluster.backupMode !== "on") return;
    cluster.backup = {blockSeq: cluster.blockSeq, lastSyncTime: Date.now()};
}

// The backup status sidecar of the cluster, which the Replication tab reads.
export function backupStatusOf(cluster) {
    const dbSizeBytes = Math.round(cluster.logBytes * 2.6);
    if (cluster.backupMode === "off") return {configured: false, dbSizeBytes, localBlockSeq: cluster.blockSeq};
    const stalled = cluster.backupMode === "stalled";
    return {
        configured: true, running: true, inSync: cluster.backup.blockSeq === cluster.blockSeq, dbSizeBytes,
        localBlockSeq: cluster.blockSeq, remoteBlockSeq: cluster.backup.blockSeq, lastSyncAt: new Date(cluster.backup.lastSyncTime),
        format: 6, files: 3, error: stalled ? "bucket unreachable: connection refused" : "",
    };
}

// The archive status the Replication tab requests: the chunk records of the
// cluster split over its nodes.
export function archiveStatusOf(cluster) {
    const nodes = cluster.nodes.filter((n) => !n.evicted);
    const counts = (chunks, each) => ({chunks, bytes: chunks * each});
    const kind = (c, each, first) => {
        const total = Math.floor(c.n / nodes.length) + (first ? c.n % nodes.length : 0);
        const archived = Math.floor(c.archived / nodes.length) + (first ? c.archived % nodes.length : 0);
        return {local: counts(total, each), archived: counts(archived, each), pending: counts(total - archived, each), lastArchivedAt: Date.now() - 40 * 60_000};
    };
    return {
        enabled: true,
        nodes: nodes.map((n, i) => ({
            nodeId: n.id,
            logs: kind(cluster.chunks.log_chunks, 38e6, i === 0),
            deploymentMetrics: kind(cluster.chunks.deployment_metrics_chunks, 410e3, i === 0),
            nodeMetrics: kind(cluster.chunks.node_metrics_chunks, 1.2e6, i === 0),
        })),
    };
}

// What the page reads, as src/lib/stateStats.js builds it in the app: `head`
// from the last block frame, `tables` from the count leaves, and
// `changedTables` from the types the frame of the last block changes.
export function statsOf(cluster) {
    return {
        head: {
            blockSeq: cluster.blockSeq,
            writeSeq: {...cluster.writeSeq},
            lastBlockTime: cluster.lastBlock.time,
            logBytes: cluster.logBytes,
        },
        tables: tablesOf(cluster),
        changedTables: [...cluster.lastBlock.changedTables],
    };
}

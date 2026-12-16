// What the State page reads, built from what the follower of the state trees
// holds for a cluster admin: the head of the log from the last block frame,
// and a row for each entity table from the count leaf of its type. No van,
// no DOM, so `node` can run it.
import {
    ACME_ISSUANCE_ATTEMPT, AGENT_SESSION, AGENT_SESSION_INVITE, ASSET, ASSET_DIRECTORY, AUTHZ_GRANT, AUTHZ_GRANT_TEMPLATE, DEPLOYMENT,
    CUSTODIAL_KEY, CUSTODIAL_KEY_RECOVERY, CUSTODY_ASSIGNMENT, CUSTODIAN_PAIR, INGRESS,
    DEPLOYMENT_METRICS_CHUNK, INSTANCE, INSTANCE_SESSION, INSTANCE_STATUS, LOG_CHUNK, NETWORK_POLICY, NIX_STORE_GENERATION, NODE, NODE_ACCESS_POLICY, NODE_INVITE, NODE_PROFILE,
    NODE_METRICS_CHUNK, NODE_OBSERVED_STATUS, NODE_REPORTED_STATUS, PLAIN_VALUE, ROOT_KEY, SECRET, SECRET_KEYSLOT, SERVICE_ACCOUNT, SPACE, SPACE_DOMAIN_POLICY, SYSTEM_CONFIG, USER,
    USER_INVITE, USER_RECOVERY, USER_SESSION, VAULT_DIRECTORY,
} from "../state/tree.js";

// How the page draws a state of a table. A tone is `main` the accent, `soft`
// a hatched accent, `bad` red, `off` grey. `held` is what the tree holds and
// nothing reconciles against.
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

const OUTSIDE = "Not reconciling: no node projection is derived from it.";
const VALUE_NOTE = "Reconciling: a version of it is pinned. Unreferenced: nothing pins one. A delete prunes it with its versions.";
const VERSION_NOTE = "Reconciling: a version that a reconciling deployment version, or the cluster settings, pins. Unreferenced: every other version, the latest included. Deleted: the versions of a deleted value.";
const CHUNK_NOTE = "One record per sealed file on a node, never sent to a browser. Not reconciling.";

// A table of the page: [key, entity type, name of the type, top branch, the
// state that what its count leaf leaves of the total is in, note, the table
// it is the versions of]. The versions of an entity are counted in the
// count leaf of its type.
const TABLES = {
    core: [
        ["system_config", SYSTEM_CONFIG, "SystemConfig", "cluster", "held", "The settings of the cluster. Reconciling whole."],
        ["nodes", NODE, "Node", "cluster", "held", "A node is never deleted: eviction is a status, and an evicted node is not reconciling."],
        ["network_policies", NETWORK_POLICY, "NetworkPolicy", "cluster", "held", "Reconciling whole: the projections carry the policies of each node."],
        ["space_domain_policies", SPACE_DOMAIN_POLICY, "SpaceDomainPolicy", "cluster", "held", "Reconciling whole: they decide which space publishes which hostname."],
        ["node_access_policies", NODE_ACCESS_POLICY, "NodeAccessPolicy", "cluster", "held", "Reconciling whole: they decide which node runs which space."],
        ["grant_templates", AUTHZ_GRANT_TEMPLATE, "GrantTemplate", "cluster", "unused", "Reconciling: a grant that is not disabled applies it. Unused: no such grant does."],
        ["grants", AUTHZ_GRANT, "Grant", "cluster", "disabled", "Reconciling: in force. Disabled: switched off, and it gives nothing."],
        ["nix_store_generations", NIX_STORE_GENERATION, "NixStoreGeneration", "cluster", "held", "Reconciling whole: a node acts on a reset."],
        ["keyslots", SECRET_KEYSLOT, "Keyslot", "cluster", "held", OUTSIDE],
        ["custodial_keys", CUSTODIAL_KEY, "CustodialKey", "cluster", "held", "A public key for each retained space or system epoch."],
        ["custodial_key_recoveries", CUSTODIAL_KEY_RECOVERY, "CustodialKeyRecovery", "cluster", "held", "The active root has one recovery record for each retained custodial key."],
        ["custody_assignments", CUSTODY_ASSIGNMENT, "CustodyAssignment", "cluster", "held", "Each assignment names a custodian and the scopes it serves."],
        ["custodian_pairs", CUSTODIAN_PAIR, "CustodianPair", "cluster", "held", "Each TDH2a pair records the public points of two matching shares."],
        ["root_keys", ROOT_KEY, "RootKey", "cluster", "held", `A root key is never deleted: a rotation revokes the one before it, and a revoked root key is refused. ${OUTSIDE}`],
        ["acme_issuance_attempts", ACME_ISSUANCE_ATTEMPT, "AcmeIssuanceAttempt", "cluster", "held", OUTSIDE],
        ["user_invites", USER_INVITE, "UserInvite", "cluster", "held", OUTSIDE],
        ["user_recoveries", USER_RECOVERY, "UserRecovery", "cluster", "held", OUTSIDE],
        ["node_invites", NODE_INVITE, "NodeInvite", "cluster", "held", OUTSIDE],
        ["node_profiles", NODE_PROFILE, "NodeProfile", "cluster", "held", "The configuration of the machines of the nodes that reference a profile."],
        ["service_accounts", SERVICE_ACCOUNT, "ServiceAccount", "cluster", "held", "An identity a deployment runs as. Not reconciling: a node reads the account of an instance from the version of its deployment."],
        ["instance_sessions", INSTANCE_SESSION, "InstanceSession", "cluster", "held", `A session a node stated for an instance that runs as a service account. Sessions are never deleted, and one is valid for 12 hours while its instance runs. ${OUTSIDE}`],
        ["spaces", SPACE, "Space", "spaces", "held", "Reconciling whole: a space is part of the address of its deployments."],
        ["ingresses", INGRESS, "Ingress", "spaces", "held", "Each live hostname reconciles against its latest ingress version."],
        ["deployments", DEPLOYMENT, "Deployment", "spaces", "held", "Reconciling: a deployment that is not deleted. No deployment is pruned."],
        ["deployment_versions", DEPLOYMENT, "DeploymentWrapper", "spaces", "history",
            "Reconciling: the current version, and the version each instance that is not final runs. History: what is left, any other version of a deployment that is not deleted. Deleted: the other versions of a deleted deployment.", "deployments"],
        ["instances", INSTANCE, "Instance", "spaces", "held",
            "Reconciling: the instances that are not final, which the nodes run. Finalised: stopped or replaced. Deleted: the final instances of a deleted deployment."],
        ["secrets", SECRET, "Secret", "spaces", "unreferenced", VALUE_NOTE],
        ["secret_versions", SECRET, "SecretVersion", "spaces", "unreferenced", VERSION_NOTE, "secrets"],
        ["configs", PLAIN_VALUE, "PlainValue", "spaces", "unreferenced", VALUE_NOTE],
        ["config_versions", PLAIN_VALUE, "PlainValueVersion", "spaces", "unreferenced", VERSION_NOTE, "configs"],
        ["vault_directories", VAULT_DIRECTORY, "VaultDirectory", "spaces", "held", OUTSIDE],
        ["assets", ASSET, "Asset", "spaces", "unreferenced", VALUE_NOTE],
        ["asset_versions", ASSET, "AssetVersion", "spaces", "unreferenced", VERSION_NOTE, "assets"],
        ["asset_directories", ASSET_DIRECTORY, "AssetDirectory", "spaces", "held", OUTSIDE],
        ["users", USER, "User", "users", "held", OUTSIDE],
        ["user_sessions", USER_SESSION, "UserSession", "sessions", "held", `Sessions are never deleted. ${OUTSIDE}`],
        ["agent_sessions", AGENT_SESSION, "AgentSession", "sessions", "held", `Sessions are never deleted. ${OUTSIDE}`],
        ["agent_session_invites", AGENT_SESSION_INVITE, "AgentSessionInvite", "sessions", "held", `A link an agent follows to request a session of its user. It is deleted only with its user. ${OUTSIDE}`],
    ],
    reported: [
        ["node_observed_status", NODE_OBSERVED_STATUS, "NodeObservedStatus", "node_observed_statuses", "history", "Latest: the last status the primary observed of each node, which the scheduler reads. History: what is left, every status before it."],
        ["node_reported_status", NODE_REPORTED_STATUS, "NodeReportedStatus", "node_reported_statuses", "history", "Latest: the last status each node stated of its reconciliation. History: what is left, every status before it."],
        ["instance_status", INSTANCE_STATUS, "InstanceStatus", "spaces", "history",
            "Latest: the last status of each instance that is not final, which the scheduler reads. History: what is left, every status before it. Finalised: the statuses of a final instance. Deleted: those of a final instance of a deleted deployment."],
        ["log_chunks", LOG_CHUNK, "LogChunk", "log_chunks", "held", CHUNK_NOTE],
        ["deployment_metrics_chunks", DEPLOYMENT_METRICS_CHUNK, "DeploymentMetricsChunk", "deployment_metrics_chunks", "held", CHUNK_NOTE],
        ["node_metrics_chunks", NODE_METRICS_CHUNK, "NodeMetricsChunk", "node_metrics_chunks", "held", CHUNK_NOTE],
    ],
};

// The fields of a count leaf that are classes of the entities, and of the
// versions of them.
const ENTITY_FIELDS = {reconciling: "reconciling", latest: "latest", finalised: "finalised", evicted: "evicted", deleted: "deleted"};
const VERSION_FIELDS = {reconciling: "versionsReconciling", deleted: "versionsDeleted"};

// The states of a table, from the count leaf of its type. What the classes
// leave of the total is the leftover state of the table, and what was
// pruned is drawn with what is deleted: both are gone for whoever reads the
// page.
const tableOf = (tree, stream, [key, type, name, branch, leftover, note, versionsOf]) => {
    const counted = tree.counts.get(type) || {};
    const total = (versionsOf ? counted.versionsTotal : counted.total) || 0;
    const pruned = (versionsOf ? counted.versionsPruned : counted.pruned) || 0;
    const drawn = Object.fromEntries(Object.entries(versionsOf ? VERSION_FIELDS : ENTITY_FIELDS).map(([state, field]) => [state, counted[field] || 0]));
    const stated = Object.values(drawn).reduce((sum, n) => sum + n, 0);
    drawn[leftover] = (drawn[leftover] || 0) + total - pruned - stated;
    drawn.deleted += pruned;
    return {
        stream, key, type: name, entityType: type, branch, note, versionsOf: versionsOf || null,
        states: Object.keys(STATES).filter(state => drawn[state] > 0).map(state => ({state, count: drawn[state], ...STATES[state]})),
        entities: total,
        lastBlock: tree.wrote.get(type) || 0,
    };
};

// stateStats is null for a viewer who is sent no count: any viewer but a
// cluster admin. changedTables names the tables the last block wrote.
export function stateStats(tree) {
    if (!tree.counts.size) return null;
    const tables = Object.fromEntries(Object.entries(TABLES).map(([stream, defs]) => [stream, defs.map(def => tableOf(tree, stream, def))]));
    const head = tree.head;
    return {
        head: {blockSeq: head.blockSeq, writeSeq: {core: head.core, reported: head.reported}, lastBlockTime: head.time, logBytes: head.logBytes},
        tables,
        changedTables: Object.values(tables).flat().filter(t => t.lastBlock === head.blockSeq).map(t => `${t.stream}/${t.key}`),
    };
}

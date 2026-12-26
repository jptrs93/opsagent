// The rows of the Control page, from a ControlStatusReport as the core
// states it, the nodes and spaces of the viewer and the status the core gives
// of a decision file or a root write file. Nothing here verifies or signs.

export const hex = (bytes) => Array.from(bytes || [], (byte) => byte.toString(16).padStart(2, "0")).join("");

const WRITE_TRUST = {1: "trusted leader", 2: "verified writes"};
const LEVELS = {1: "projection", 2: "redacted", 3: "entities", 4: "authenticated replay"};
const PERMISSIONS = {1: "promote", 2: "manage standbys", 3: "manage custody entitlements", 4: "manage distributors"};
const SIGNATURE_SCHEMES = {1: "Ed25519", 2: "ECDSA P-256"};
const WRAPPING_SCHEMES = {1: "HPKE X25519", 2: "ML-KEM-768 with X25519"};
const SIGNATURE_ROLES = {1: "root", 2: "incoming root", 3: "grantee"};
const WORK = {1: "Acquire", 2: "Provision standby", 3: "Rewrap custody copy", 4: "Rewrap guard copy", 5: "Needs an operator"};
const OPERATIONS = {
    "Client.AdmitAdmin": "Create a cluster admin",
    "Client.RecoverRootAdmin": "Recover a cluster admin",
    "Client.RewrapRecovery": "Rewrap recovery copies",
    "Client.RetireRecoveryCopies": "Retire recovery copies",
};

const boundNodes = (nodes) => new Map((nodes || []).filter((node) => node.principalId).map((node) => [node.principalId, node]));
const nodeName = (bound, principalId) => {
    const node = bound.get(principalId);
    return node ? node.name || `node ${node.id}` : "";
};
const principalText = (bound, principalId) => {
    const name = nodeName(bound, principalId);
    return name ? `${name} (principal ${principalId})` : `principal ${principalId}`;
};

function scopeText(selector, spaces) {
    const choice = selector.value;
    if (choice.allSpaces) return "all spaces";
    const kind = choice.exactScope.scope.kind.value;
    if (kind.ingressScope) return "ingress";
    if (kind.leaderScope) return "leader scope";
    const id = kind.spaceScope.id;
    const space = (spaces || []).find((candidate) => candidate.id === id);
    return space?.name ? `space ${space.name}` : `space ${id}`;
}

// The verified or stated control state as the tiles and tables of the page.
export function controlView(report, {nodes = [], spaces = []} = {}) {
    const state = report.state;
    const bound = boundNodes(nodes);
    const signers = new Set(state.rootSigning.value.signers);
    const leader = state.leaderAssignment.value.principalId;
    const standbys = new Set(state.standbyAssignments.map((entry) => entry.value.principalId));
    const distributors = new Set((state.distributorAssignments || []).map((entry) => entry.value.principalId));
    const recovery = state.recoveryPolicy.value;
    const verification = state.verification.value;
    return {
        controlSeq: report.controlSeq,
        controlHead: hex(report.controlHead),
        clusterId: report.clusterId ? hex(report.clusterId) : "",
        threshold: Number(state.rootSigning.value.threshold),
        signers: signers.size,
        writeTrust: WRITE_TRUST[verification.writeTrust],
        workerMinimum: LEVELS[verification.workerMinimum],
        custodianMinimum: LEVELS[verification.custodianMinimum],
        caFingerprint: hex(state.clusterIdentity.value.clusterCaFingerprint),
        leader: principalText(bound, leader),
        standbys: [...standbys].map((principalId) => principalText(bound, principalId)),
        principals: state.principals.map(({value}) => ({
            id: value.id,
            node: nodeName(bound, value.id),
            roles: [
                value.id === leader ? "leader" : "",
                standbys.has(value.id) ? "standby" : "",
                signers.has(value.id) ? "root signer" : "",
                distributors.has(value.id) ? "distributor" : "",
            ].filter(Boolean),
            scheme: SIGNATURE_SCHEMES[value.signingKey.scheme],
            key: hex(value.signingKey.publicKey),
        })),
        grants: state.grants.map(({value}) => ({
            id: value.id,
            principalId: value.principalId,
            node: nodeName(bound, value.principalId),
            permissions: value.permissions.map((permission) => PERMISSIONS[permission]),
        })),
        entitlements: state.custodyEntitlements.map(({value}) => ({
            id: value.id,
            principalId: value.principalId,
            node: nodeName(bound, value.principalId),
            scopes: value.selectors.map((selector) => scopeText(selector, spaces)),
        })),
        recipients: state.wrappingRecipients.map(({version, value}) => ({
            id: value.id,
            version,
            use: [value.id === recovery.custody ? "custody" : "", value.id === recovery.guard ? "guard" : ""].filter(Boolean),
            scheme: WRAPPING_SCHEMES[value.wrappingKey.scheme],
            key: hex(value.wrappingKey.publicKey),
        })),
    };
}

function materialText(material) {
    const of = material.value;
    if (of.custodialKeyId != null) return `custodial key ${of.custodialKeyId}`;
    if (of.guardKeyId != null) return `guard key ${of.guardKeyId}`;
    return `leader share of pair ${of.custodianPairId}`;
}

// The pending work of the key reconciler, one group for each principal with
// the node bound to it. Work that no connected holder can do comes first.
export function workGroups(report, nodes = []) {
    const bound = boundNodes(nodes);
    const groups = new Map();
    for (const item of report.work || []) {
        const principalId = item.principalId || 0;
        if (!groups.has(principalId)) {
            groups.set(principalId, {
                principalId,
                node: nodeName(bound, principalId),
                title: principalId ? principalText(bound, principalId) : "Needs an operator",
                items: [],
            });
        }
        groups.get(principalId).items.push({kind: item.kind, action: WORK[item.kind], material: materialText(item.material)});
    }
    return [...groups.values()].sort((a, b) => a.principalId - b.principalId);
}

const copyText = (copy) => `recipient ${copy.recipientId} version ${copy.version}`;

// One row for each established custodial key and each guard version: the
// recovery copies it has, and whether one is for the current recipient.
export function coverageRows(report) {
    const coverage = report.coverage;
    const row = (kind, id, entry, recipient) => ({
        kind,
        id,
        recipient: copyText(recipient),
        copies: (entry.copies || []).map(copyText),
        state: entry.current ? "current" : (entry.copies || []).length ? "stale" : "none",
    });
    return [
        ...(coverage.keys || []).map((entry) => row("custodial key", entry.keyId, entry, coverage.custody)),
        ...(coverage.guardKeys || []).map((entry) => row("guard key", entry.guardKeyId, entry, coverage.guard)),
    ];
}

export const COVERAGE_STATES = {
    current: {label: "current", tone: "ok"},
    stale: {label: "older version only", tone: "warn"},
    none: {label: "no copy", tone: "error"},
};

export function coverageSummary(rows) {
    const count = (state) => rows.filter((row) => row.state === state).length;
    return {current: count("current"), stale: count("stale"), none: count("none")};
}

const signers = (bound, ids) => ids.map((principalId) => ({principalId, text: principalText(bound, principalId)}));
const needed = (bound, count, role, ids) => Number(count) > 0 ? [{count: Number(count), role, signers: signers(bound, ids)}] : [];

// What a decision file or a root write file holds, who has signed it and
// whose signature it still needs, from the status of the core. The core
// states each change as one line, the same as the commands print.
export function fileView(status, {nodes = []} = {}) {
    const bound = boundNodes(nodes);
    if (status.kind === "decision") {
        const lacks = status.outstanding;
        return {
            kind: "decision",
            title: `Decision ${status.controlSeq}`,
            controlHead: hex(status.controlHead),
            changes: status.changes,
            signed: status.signatures.map((signature) => ({
                principalId: signature.principalId,
                role: SIGNATURE_ROLES[signature.role],
                text: principalText(bound, signature.principalId),
            })),
            needed: [
                ...needed(bound, lacks.root, "root", lacks.rootSigners),
                ...needed(bound, lacks.incoming, "incoming root", lacks.incomingSigners),
            ],
            grantees: signers(bound, lacks.grantees || []),
            clusterCa: status.clusterCa,
            ready: status.ready,
        };
    }
    return {
        kind: "write",
        title: `${OPERATIONS[status.operation] || status.operation || `Operation ${status.operationId}`}${status.writes > 1 ? `, ${status.writes} writes` : ""}`,
        changes: status.changes,
        signed: status.signed.map((principalId) => ({principalId, role: "root", text: principalText(bound, principalId)})),
        needed: needed(bound, status.missing, "root", status.unsigned),
        grantees: [],
        clusterCa: false,
        ready: status.ready,
    };
}

export function submittedText(result) {
    if (result?.fingerprint) return `Submitted. The cluster CA fingerprint is ${hex(result.fingerprint)}.`;
    if (!result?.repeated) return "Submitted.";
    return `The leader accepted ${result.accepted} writes. It took nothing from ${result.repeated}, whose copies it has already changed. The Recovery tab lists the copies.`;
}

export const fileName = (view) => view.kind === "decision" ? "decision.txt" : "root-write.txt";

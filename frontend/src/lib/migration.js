const PASSKEY_ALGORITHM = 1, HTTP_BESIDE_HTTPS = 2, LISTEN_HOSTNAME = 3, ANY_NODE_LISTENER = 4;

const settingLabels = {
    "http_web.listen": "HTTP listen address",
    "https_web.listen": "HTTPS listen address",
    "cluster.listen": "Cluster listen address",
};

export function blockerText(blocker) {
    switch (blocker.kind) {
    case PASSKEY_ALGORITHM:
        return `User ${blocker.name || blocker.id} has a passkey that is not an ES256 key. Remove it, or register one that is.`;
    case HTTP_BESIDE_HTTPS:
        return "The Web UI is served over HTTP and over HTTPS. Turn one of them off.";
    case LISTEN_HOSTNAME:
        return `${settingLabels[blocker.name]} names a host. Give it an IP address, or a port alone.`;
    case ANY_NODE_LISTENER:
        return `Deployment ${blocker.name} has an ingress that listens on any node. Name the node it listens on.`;
    }
    throw new Error(`unknown migration blocker kind ${blocker.kind}`);
}

export function waitingNodes(readiness) {
    return readiness.nodes.filter((node) => !node.keyStated);
}

export function readinessSummary(readiness) {
    if (readiness.ready) return "Ready for the storage migration.";
    const open = [];
    if (!readiness.rootPrepared) open.push("the root key is not prepared");
    const waiting = waitingNodes(readiness).length;
    if (waiting) open.push(`${waiting} of ${readiness.nodes.length} workers ${waiting === 1 ? "has" : "have"} not stated a signing key`);
    if (readiness.blockers.length) open.push(`${readiness.blockers.length} ${readiness.blockers.length === 1 ? "thing blocks" : "things block"}`);
    return `Not ready: ${open.join(", ")}.`;
}

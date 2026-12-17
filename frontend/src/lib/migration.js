const PASSKEY_ALGORITHM = 1, HTTP_BESIDE_HTTPS = 2, LISTEN_HOSTNAME = 3, ANY_NODE_LISTENER = 4;

const STORAGE_NOT_READY = 1, STORAGE_LOCKED = 2, STORAGE_FAILED = 3, STORAGE_FOLLOWING = 4;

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

// storageText is what the primary keeps of the next storage format, as
// {text, tone}: tone is "ok", "warn" or "muted".
export function storageText(readiness) {
    const storage = readiness.storage;
    switch (storage.stage) {
    case STORAGE_NOT_READY:
        return readiness.ready
            ? {text: "Not migrated yet. The history migrates at the next start of the primary.", tone: "muted"}
            : {text: "Not migrated. The history migrates at the first start of the primary after the cluster is ready.", tone: "muted"};
    case STORAGE_LOCKED:
        return {text: "Waiting: the secrets store is locked. Unlock it, then restart the primary.", tone: "warn"};
    case STORAGE_FAILED:
        return {text: `The migration stopped: ${storage.reason}`, tone: "warn"};
    case STORAGE_FOLLOWING:
        return {text: `Migrated at block ${storage.cut}. The next format holds the write log through block ${storage.through}, in ${storage.blocks} blocks.`, tone: "ok"};
    }
    throw new Error(`unknown migration storage stage ${storage.stage}`);
}

export function sharedHostnameText(shared) {
    const names = shared.deployments;
    const list = `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
    return `Hostname ${shared.hostname} is published by deployments ${list}. The next format publishes a hostname for one deployment: the first to claim it keeps it, and the routes of the others are left out. Give each deployment its own hostname.`;
}

export function settingSecretText(pin) {
    return `Setting ${pin.setting} pins the secret ${pin.secret} of the space ${pin.space}. The next format lets a setting pin a system secret alone. Create a system secret with the value and select it for the setting.`;
}

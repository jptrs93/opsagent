import {ASSET, DEPLOYMENT, NETWORK_POLICY, PLAIN_VALUE, SECRET, written} from "../state/tree.js";
import {describeGrantUsers} from "./authz.js";
import {deploymentDeleted} from "./deployment.js";
import {resolvePolicyPeer} from "./networkPolicies.js";

export const MOVE_KINDS = {
    deployment: {entityType: DEPLOYMENT, noun: "deployment", plural: "deployments", method: "postV1DeploymentsMove", idField: "deploymentId"},
    secret: {entityType: SECRET, noun: "secret", plural: "secrets", method: "postV1SecretsMove", idField: "secretId", directoryField: "vaultDirectoryId"},
    plainValue: {entityType: PLAIN_VALUE, noun: "plain value", plural: "plain values", method: "postV1PlainValuesMove", idField: "plainValueId", directoryField: "vaultDirectoryId"},
    asset: {entityType: ASSET, noun: "asset", plural: "assets", method: "postV1AssetsMove", idField: "assetId", directoryField: "assetDirectoryId"},
};

const kindOf = (kind) => {
    const found = MOVE_KINDS[kind];
    if (!found) throw new Error(`unknown move kind ${kind}`);
    return found;
};

export function movePreviewRequest({kind, id}, {spaceId, directoryId} = {}) {
    const request = {entityType: kindOf(kind).entityType, entityId: Number(id), spaceId: Number(spaceId)};
    if (kind !== "deployment" && Number(directoryId || 0)) request.directoryId = Number(directoryId);
    return request;
}

const deploymentSeqs = (preview) => (preview?.referencingDeployments || [])
    .map((item) => ({deploymentId: Number(item.deploymentId), expectedBlockSeq: Number(item.expectedBlockSeq || 0)}));
const policySeqs = (preview) => (preview?.referencingNetworkPolicies || [])
    .map((item) => ({networkPolicyId: Number(item.networkPolicyId), expectedBlockSeq: Number(item.expectedBlockSeq || 0)}));

// moveRequest is the request of the kind's move endpoint. The referrer lists
// are the preview's, unchanged: the server refuses a move whose lists differ
// from the referrers it derives.
export function moveRequest({kind, id, expectedBlockSeq}, {spaceId, directoryId} = {}, preview = null) {
    const spec = kindOf(kind);
    const request = {[spec.idField]: Number(id), spaceId: Number(spaceId), referencingDeployments: deploymentSeqs(preview)};
    if (kind === "deployment") {
        request.expectedBlockSeq = Number(expectedBlockSeq || 0);
        request.referencingNetworkPolicies = policySeqs(preview);
        return request;
    }
    if (Number(directoryId || 0)) request[spec.directoryField] = Number(directoryId);
    return request;
}

export const moveMethod = (kind) => kindOf(kind).method;

// movedId is the id of the clone, read from the receipt of a move. It is 0
// when the caller may not view the destination and the receipt states no
// clone.
export const movedId = (receipt, kind) => Number(written(receipt, kindOf(kind).entityType)?.id || 0);

const sameSeqs = (a, b, idField) => {
    const key = (list) => (list || []).map((item) => `${Number(item[idField])}:${Number(item.expectedBlockSeq || 0)}`).sort().join(",");
    return key(a) === key(b);
};

// referrersDiffer says whether two previews list different referrers, or the
// same referrers at different blocks.
export const referrersDiffer = (before, after) =>
    !sameSeqs(before?.referencingDeployments, after?.referencingDeployments, "deploymentId")
    || !sameSeqs(before?.referencingNetworkPolicies, after?.referencingNetworkPolicies, "networkPolicyId");

// referrersChangedError recognises the answer of a move whose referrer lists
// no longer match. The wire error carries no code, so the status and the two
// fixed messages are what there is to read.
export const referrersChangedError = (error) => Number(error?.status || 0) === 409
    && /^Referencing (deployments|network policies) changed/.test(String(error?.message || ""));

const deploymentRow = (deployments, id) => (deployments || []).find((row) => {
    const record = row?.config || row;
    return record?.deployment && !deploymentDeleted(record) && Number(record.deployment.id) === Number(id);
});

const spaceNameIn = (spaces, id) => (spaces || []).find((space) => Number(space.id) === Number(id))?.name || `space ${id}`;

export function deploymentLabel(id, {deployments, spaces} = {}) {
    const row = deploymentRow(deployments, id);
    if (!row) return `deployment ${id}`;
    const deployment = (row.config || row).deployment;
    return `${deployment.name || `deployment ${id}`} (${spaceNameIn(spaces, deployment.spaceId || 0)})`;
}

export function networkPolicyLabel(id, {networkPolicies, deployments, spaces} = {}) {
    const policy = (networkPolicies || []).find((item) => Number(item.id) === Number(id));
    if (!policy) return `network policy ${id}`;
    const source = resolvePolicyPeer(policy.source, spaces, deployments);
    const destination = resolvePolicyPeer(policy.destination, spaces, deployments);
    return `network policy ${id}: ${source.label} → ${destination.label}`;
}

// entityLabel names an entity a refusal or a referrer list refers to. An id
// the stores do not hold is shown as the id.
export function entityLabel(ref, stores = {}) {
    const type = Number(ref?.entityType || 0);
    const id = Number(ref?.entityId || 0);
    if (type === DEPLOYMENT) return deploymentLabel(id, stores);
    if (type === NETWORK_POLICY) return networkPolicyLabel(id, stores);
    return `entity ${id}`;
}

export function grantLabel(id, {grants, userName} = {}) {
    const grant = (grants || []).find((item) => Number(item.id) === Number(id));
    if (!grant) return `grant ${id}`;
    return `${grant.name || `grant ${id}`}, for ${describeGrantUsers(grant, userName)}`;
}

const REFUSAL_TEXT = {
    move_delete_denied: ({noun}) => `You need the delete permission on this ${noun}. A move deletes it from its space.`,
    move_create_denied: ({plural, destination}) => `You need the create permission for ${plural} in ${destination}. A move creates a new one there.`,
    move_referrer_update_denied: () => "You need the update permission on everything the move rewrites. You may not update:",
    move_same_space: ({noun, destination}) => `This ${noun} is already in ${destination}.`,
    move_space_not_found: () => "The destination space no longer exists.",
    move_references_outside_space: ({noun, destination}) =>
        `Deployments outside ${destination} reference this ${noun}. A deployment can only reference a ${noun} of its own space or of the global space. Change these deployments first, or move to the global space:`,
    move_pins_old_version: ({noun}) =>
        `Deployments pin a version of this ${noun} that is not the current one. The new ${noun} holds only the current version. Roll these deployments to the current version first:`,
    deployment_move_not_stopped: () => "The deployment is not stopped. Stop it and wait until every instance has stopped.",
    deployment_move_system: () => "A system deployment cannot be moved.",
    deployment_move_system_space: () => "A deployment cannot be moved into the _system space.",
    secret_reserved_name: () => "This secret has a reserved name and cannot be moved.",
    secrets_locked: () => "The secrets store is locked. Unlock it with the root key first: the new secret has to be sealed again.",
    asset_content_missing: () => "The content of the asset's current version is not stored yet. Try again when the upload has finished.",
    duplicate_deployment: ({name, destination}) => `A deployment named ${name} already exists in ${destination} on the same node.`,
    secret_name_exists: ({name}) => `The destination folder already holds a secret, plain value or folder named ${name}.`,
    plain_value_name_exists: ({name}) => `The destination folder already holds a secret, plain value or folder named ${name}.`,
    asset_key_exists: ({name}) => `The destination folder already holds an asset or folder named ${name}.`,
    secret_reference_outside_space: ({destination}) => `The deployment references a secret that is in neither ${destination} nor the global space. Move the secret or remove the reference first.`,
    plain_value_reference_outside_space: ({destination}) => `The deployment references a plain value that is in neither ${destination} nor the global space. Move the plain value or remove the reference first.`,
    asset_reference_outside_space: ({destination}) => `The deployment references an asset that is in neither ${destination} nor the global space. Move the asset or remove the reference first.`,
    vault_directory_not_found: ({destination}) => `The destination folder is not in ${destination}.`,
    asset_directory_not_found: ({destination}) => `The destination folder is not in ${destination}.`,
};

const LIST_CODES = new Set(["move_referrer_update_denied", "move_references_outside_space", "move_pins_old_version"]);

const sentence = (text) => /[.:]$/.test(text) ? text : `${text}.`;

// refusalView turns one refusal of a preview into a sentence and the names of
// the entities it concerns. label resolves an EntityRef to a name. A refusal
// that names entities under a code without a list sentence is the refusal of
// a rewritten referrer, and a code with no sentence of its own shows the
// server's message.
export function refusalView(refusal, {kind, name = "", destination = "the destination space", label = entityLabel} = {}) {
    const spec = kindOf(kind);
    const code = String(refusal?.code || "");
    const message = String(refusal?.message || "").trim();
    const entities = (refusal?.entities || []).map((ref) => label(ref));
    const known = REFUSAL_TEXT[code];
    let text;
    if (code === "move_host_access_denied") {
        text = `The deployment needs a host permission you do not hold in ${destination}.${message ? ` ${sentence(message)}` : ""}`;
    } else if (known && (entities.length === 0 || LIST_CODES.has(code))) {
        text = known({noun: spec.noun, plural: spec.plural, name: name || `this ${spec.noun}`, destination});
        if (entities.length === 0) text = text.replace(/:$/, ".");
    } else if (entities.length > 0) {
        text = `The move rewrites these, and the rewrite would be refused${message ? `: ${sentence(message)}` : "."}`;
    } else {
        text = message ? sentence(message) : `The move is refused (${code || "unknown reason"}).`;
    }
    return {code, text, entities};
}

// movedSelectionKey is the explorer row key of the clone, or null when the
// receipt named none.
export const movedSelectionKey = (kind, newId) => Number(newId || 0) ? `${kind}:${Number(newId)}` : null;

export const moveBlocked = (preview) => (preview?.refusals || []).length > 0;

// hiddenGrantsLine is the last line of the grant list: the grants that name
// the old object and that the viewer may not see.
export function hiddenGrantsLine(hidden, shown) {
    const count = Number(hidden || 0);
    if (count <= 0) return "";
    if (shown > 0) return `and ${count} more you cannot see`;
    return count === 1 ? "1 grant you cannot see" : `${count} grants you cannot see`;
}

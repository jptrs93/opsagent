import {ASSET, DEPLOYMENT, INGRESS, NETWORK_POLICY, PLAIN_VALUE, SECRET, placementOf, written} from "../state/tree.js";
import {dirIdForWire} from "./valueExplorer.js";
import {targetId, certificatePin} from "./ingress.js";
import {deploymentDeleted} from "./deployment.js";
import {resolvePolicyPeer} from "./networkPolicies.js";
import {RULE_MOVE_MUTATIONS_DIFFER, RULE_MOVE_REFERRERS_DIFFER, STALE, refusedBy} from "./writeRefusal.js";

// group is the operation group of the write that moves an entity of the
// kind.
export const MOVE_KINDS = {
    deployment: {entityType: DEPLOYMENT, noun: "deployment", plural: "deployments", group: "deploymentMove"},
    secret: {entityType: SECRET, noun: "secret", plural: "secrets", group: "secretMove"},
    plainValue: {entityType: PLAIN_VALUE, noun: "plain value", plural: "plain values", group: "plainValueMove"},
    asset: {entityType: ASSET, noun: "asset", plural: "assets", group: "assetMove"},
};

const kindOf = (kind) => {
    const found = MOVE_KINDS[kind];
    if (!found) throw new Error(`unknown move kind ${kind}`);
    return found;
};

// A deployment pins a value or an asset of its own space or of the default
// space.
const DEFAULT_SPACE_ID = 1;
const reaches = (deploymentSpace, valueSpace) => Number(valueSpace) === DEFAULT_SPACE_ID || Number(valueSpace) === Number(deploymentSpace);

// Build a plan entirely from the signed-in user's current view. The engine
// checks the submitted rewrites and rejects stale or incomplete plans.
export function planMove({kind, id}, target, {deployments, ingresses = [], networkPolicies, grants, templates}, w) {
    const type = kindOf(kind).entityType;
    const source = w.held(type, id);
    if (!source) throw new Error("Reload to see the latest version before moving it.");
    const referencingDeployments = [], referencingNetworkPolicies = [], grantIds = [], refusals = [];
    const plan = {referencingDeployments, referencingNetworkPolicies, grantIds, refusals};
    const older = [], outside = [], running = [];
    for (const {config, instances = []} of deployments) {
        if (!config?.deployment || deploymentDeleted(config)) continue;
        const deploymentId = config.deployment.id;
        if (kind === "deployment" && deploymentId === id) continue;
        if (kind !== "deployment" && instances.some(i => pinsValue(kind, i.config?.deployment, id))) {
            running.push({entityType: DEPLOYMENT, entityId: deploymentId});
        }
        const copy = structuredClone(config.deployment);
        const checkPin = pin => {
            if (pin !== source.version) older.push({entityType: DEPLOYMENT, entityId: deploymentId});
        };
        rewriteReferrer(kind, copy, id, w.PLACEHOLDER, target.spaceId, checkPin);
        if (JSON.stringify(copy) !== JSON.stringify(config.deployment)) {
            referencingDeployments.push({deploymentId, expectedBlockSeq: config.meta.blockSeq});
            if (kind !== "deployment" && !reaches(config.deployment.spaceId, target.spaceId)) {
                outside.push({entityType: DEPLOYMENT, entityId: deploymentId});
            }
        }
    }
    if (outside.length) refusals.push({code: "move_references_outside_space", entities: outside});
    for (const i of ingresses) {
        if (kind === "deployment" && targetId(i) === id) {
            refusals.push({message: `Retarget or delete the ingress for ${i.hostname} before moving this deployment.`});
        }
        const pin = certificatePin(i);
        if (kind === "secret" && pin?.secretId === id) {
            if (pin.version !== source.version) refusals.push({message: `Update the certificate pin for ${i.hostname} to the latest version first.`});
            (plan.referencingIngresses ??= []).push({ingressId: i.id, hostname: i.hostname, expectedBlockSeq: i.blockSeq});
        }
    }
    if (older.length) refusals.push({code: "move_pins_old_version", entities: older});
    if (running.length) refusals.push({code: "move_pinned_by_instance", entities: running});
    if (kind !== "deployment") {
        const placement = w.held(placementOf[type].type, id);
        if (!placement) throw new Error("Reload to see the latest name and folder before moving it.");
        plan.contentBlockSeq = source.blockSeq;
        plan.placementBlockSeq = placement.blockSeq;
        return plan;
    }
    if (source.entity.scheduling?.running) refusals.push({code: "deployment_move_not_stopped"});
    if (source.entity.spec?.serviceAccount?.account.value.spaceServiceAccountId) refusals.push({message: "Remove the space service account before moving this deployment."});
    for (const policy of networkPolicies) {
        if (Number(policy.destination?.target?.value?.deployment?.deploymentId) === Number(id)) {
            refusals.push({message: `Retarget or remove destination policy #${policy.id} before moving this deployment.`});
            continue;
        }
        const copy = structuredClone(policy);
        rewritePolicy(copy, id, w.PLACEHOLDER);
        if (JSON.stringify(copy) !== JSON.stringify(policy)) {
            referencingNetworkPolicies.push({networkPolicyId: policy.id, expectedBlockSeq: policy.blockSeq});
        }
    }
    const namesDeployment = rule => rule.kind.value.deployment?.targets?.values.includes(id);
    for (const {id: grantId, terms} of grants) {
        const {spaceRules, spaceTemplateBinding} = terms.grant.value;
        if (spaceRules?.rules.some(namesDeployment) || spaceTemplateBinding?.deployments?.values.includes(id)) {
            grantIds.push(grantId);
        }
    }
    for (const template of templates) {
        if (template.spec.rules.some(namesDeployment)) {
            refusals.push({message: `Update the grant template ${template.name} before moving this deployment.`});
        }
    }
    if (grantIds.length) refusals.push({message: "Remove or update the grants that name this deployment before moving it."});
    return plan;
}

const deploymentSeqs = (preview) => (preview?.referencingDeployments || [])
    .map((item) => ({deploymentId: Number(item.deploymentId), expectedBlockSeq: Number(item.expectedBlockSeq || 0)}));
const policySeqs = (preview) => (preview?.referencingNetworkPolicies || [])
    .map((item) => ({networkPolicyId: Number(item.networkPolicyId), expectedBlockSeq: Number(item.expectedBlockSeq || 0)}));

export const moveGroup = (kind) => kindOf(kind).group;

// movedClone is the entity a move creates: the entity as it is, with no id
// and in its destination. The clone of a deployment keeps the volume of the
// deployment it is made from. The clone of a secret states no value: the
// primary seals the value of the secret again for the clone.
export function movedClone(kind, entity, {spaceId} = {}) {
    const out = {...entity, id: 0, spaceId: Number(spaceId)};
    if (kind === "deployment") out.volumeId = entity.volumeId ?? Number(entity.id);
    return out;
}

// pinsValue says whether a version of a deployment pins the value, at any
// version of the value. The move deletes the value it is made from, and the
// primary refuses that delete while an instance that has not ended names
// such a version of its deployment. A row holds those instances, each with
// the version it names.
const pinsValue = (kind, deployment, id) => {
    let pinned = false;
    if (deployment) rewriteReferrer(kind, structuredClone(deployment), id, 0, 0, () => { pinned = true; });
    return pinned;
};

// rewriteReferrer changes every reference of a deployment to the moved
// entity into a reference to the clone. A reference to a value pins version
// 1 of the clone, and an address names the destination space beside it.
export function rewriteReferrer(kind, deployment, id, clone, spaceId, checkPin) {
    const from = Number(id);
    const repin = (ref, field) => {
        if (ref && Number(ref[field]) === from) {
            checkPin?.(ref.version);
            Object.assign(ref, {[field]: clone, version: 1});
        }
    };
    const runtime = deployment.spec?.workload?.value?.container?.runtime;
    if (!runtime) return;
    for (const env of Object.values(runtime.envVars || {})) {
        const value = env?.value || {};
        if (kind === "secret") repin(value.secret?.secret, "secretId");
        if (kind === "plainValue") repin(value.plainValue?.plainValue, "plainValueId");
        if (kind === "asset") repin(value.asset?.asset, "assetId");
        if (kind === "deployment" && Number(value.address?.deploymentId) === from) Object.assign(value.address, {deploymentId: clone, spaceId: Number(spaceId)});
    }
    if (kind === "asset") for (const mount of runtime.assetMounts || []) repin(mount.asset, "assetId");
    if (kind === "deployment") {
        for (const {value} of deployment.spec?.networking?.connectsTo || []) {
            const peer = value.deploymentTarget;
            if (peer && Number(peer.deploymentId) === from) peer.deploymentId = clone;
        }
        for (const mount of runtime.crossDeploymentMounts || []) {
            if (Number(mount.deploymentId) === from) mount.deploymentId = clone;
        }
    }
}

// rewritePolicy changes the peers of a network policy that name the moved
// deployment into peers that name the clone.
export function rewritePolicy(policy, id, clone) {
    for (const peer of [policy.source, policy.destination]) {
        const named = peer?.target?.value?.deployment;
        if (named && Number(named.deploymentId) === Number(id)) peer.target.value.deployment = {deploymentId: clone};
    }
}

// Value moves pair a new placement with the clone and retire the old
// placement just before deleting its resource. Referrers pin the clone.
export function moveMutations({kind, id, expectedBlockSeq = 0}, target, preview, w) {
    const type = kindOf(kind).entityType;
    const source = w.held(type, id)?.entity;
    if (!source) throw new Error(`The ${kindOf(kind).noun} is not loaded. Reload the page and try again.`);
    const clone = movedClone(kind, source, target);
    const out = [w.clone(type, id, clone)];
    const placement = placementOf[type];
    if (placement) {
        const current = w.held(placement.type, id);
        if (!current) throw new Error("The name and folder are not loaded. Reload the page and try again.");
        out.push(w.create(placement.type, {
            [placement.id]: 0, spaceId: clone.spaceId, key: current.entity.key, directoryId: dirIdForWire(target.directoryId),
        }));
    }
    for (const item of deploymentSeqs(preview)) {
        out.push(w.update(DEPLOYMENT, item.deploymentId,
            (deployment) => rewriteReferrer(kind, deployment, id, w.PLACEHOLDER, target.spaceId), {blockSeq: item.expectedBlockSeq}));
    }
    if (kind === "secret") {
        for (const item of preview.referencingIngresses || []) {
            out.push(w.update(INGRESS, item.ingressId, ingress => {
                Object.assign(certificatePin(ingress), {secretId: w.PLACEHOLDER, version: 1});
            }, {blockSeq: item.expectedBlockSeq}));
        }
    }
    if (kind === "deployment") {
        for (const item of policySeqs(preview)) {
            out.push(w.update(NETWORK_POLICY, item.networkPolicyId, (policy) => rewritePolicy(policy, id, w.PLACEHOLDER), {blockSeq: item.expectedBlockSeq}));
        }
    }
    if (placement) out.push(w.remove(placement.type, id, {blockSeq: preview.placementBlockSeq || 0}));
    out.push(w.remove(type, id, {blockSeq: preview.contentBlockSeq || expectedBlockSeq}));
    return out;
}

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
    || !sameSeqs(before?.referencingIngresses, after?.referencingIngresses, "ingressId")
    || !sameSeqs(before?.referencingNetworkPolicies, after?.referencingNetworkPolicies, "networkPolicyId");

// referrersChangedError recognises the answer of a move whose mutations no
// longer match what the primary derives: an entity of the move changed, or
// the referrers did. The write of a move answers with a refusal of a class.
export const referrersChangedError = (error) => error?.refusal?.class === STALE
    || refusedBy(error, RULE_MOVE_REFERRERS_DIFFER) || refusedBy(error, RULE_MOVE_MUTATIONS_DIFFER);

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
    const {exactUsers, exactServiceAccounts, exactClusterServiceAccounts} = grant.subjects.value;
    const names = exactUsers ? exactUsers.users.map(userName).join(", ")
        : exactServiceAccounts ? exactServiceAccounts.serviceAccounts.map(n => `space account #${n}`).join(", ")
        : exactClusterServiceAccounts ? exactClusterServiceAccounts.serviceAccounts.map(n => `cluster account #${n}`).join(", ") : "selected users";
    return `${grant.name || `grant ${id}`}, for ${names}`;
}

const REFUSAL_TEXT = {
    move_same_space: ({noun, destination}) => `This ${noun} is already in ${destination}.`,
    move_space_not_found: () => "The destination space no longer exists.",
    move_references_outside_space: ({noun, destination}) =>
        `Deployments outside ${destination} reference this ${noun}. A deployment can only reference a ${noun} of its own space or of the default space. Change these deployments first, or move to the default space:`,
    move_pins_old_version: ({noun}) =>
        `Deployments pin a version of this ${noun} that is not the current one. The new ${noun} holds only the current version. Roll these deployments to the current version first:`,
    move_pinned_by_instance: ({noun}) =>
        `Instances of these deployments run with this ${noun}, and the move deletes it. Stop these deployments and wait until every instance has ended first:`,
    deployment_move_not_stopped: () => "The deployment is not stopped. Stop it and wait until every instance has stopped.",
    deployment_move_system_space: () => "A deployment cannot be moved into the _system space.",
    secret_reserved_name: () => "This secret has a reserved name and cannot be moved.",
    secrets_locked: () => "The secrets store is locked. The leader does not hold the guard key, and the new secret cannot be sealed without it.",
    asset_content_missing: () => "The content of the asset's current version is not stored yet. Try again when the upload has finished.",
    duplicate_deployment: ({name, destination}) => `A deployment named ${name} already exists in ${destination}.`,
    secret_name_exists: ({name}) => `The destination folder already holds a secret, plain value or folder named ${name}.`,
    plain_value_name_exists: ({name}) => `The destination folder already holds a secret, plain value or folder named ${name}.`,
    asset_key_exists: ({name}) => `The destination folder already holds an asset or folder named ${name}.`,
    secret_reference_outside_space: ({destination}) => `The deployment references a secret that is in neither ${destination} nor the global space. Move the secret or remove the reference first.`,
    plain_value_reference_outside_space: ({destination}) => `The deployment references a plain value that is in neither ${destination} nor the global space. Move the plain value or remove the reference first.`,
    asset_reference_outside_space: ({destination}) => `The deployment references an asset that is in neither ${destination} nor the global space. Move the asset or remove the reference first.`,
    vault_directory_not_found: ({destination}) => `The destination folder is not in ${destination}.`,
    asset_directory_not_found: ({destination}) => `The destination folder is not in ${destination}.`,
};

const LIST_CODES = new Set(["move_references_outside_space", "move_pins_old_version", "move_pinned_by_instance"]);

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
    if (known && (entities.length === 0 || LIST_CODES.has(code))) {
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

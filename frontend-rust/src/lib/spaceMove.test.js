import assert from "node:assert/strict";
import {test} from "node:test";
import {
    deploymentLabel, entityLabel, grantLabel, hiddenGrantsLine, moveBlocked, moveGroup, moveMutations, planMove,
    movedId, movedSelectionKey, networkPolicyLabel, referrersChangedError, referrersDiffer, refusalView,
} from "./spaceMove.js";
import {SECRET_PLACEMENT, PLAIN_VALUE_PLACEMENT, ASSET_PLACEMENT} from "../state/tree.js";
import {goneElement, idLeaf, put, receipt} from "../state/frames.js";

const DEPLOYMENT = 1, SECRET = 4, PLAIN_VALUE = 5, ASSET = 6, NETWORK_POLICY = 7;

const stores = {
    spaces: [{id: 1, name: "global"}, {id: 2, name: "prod"}, {id: 3, name: "staging"}],
    deployments: [
        {config: {deployment: {id: 10, name: "api", spaceId: 2}, meta: {}}},
        {config: {deployment: {id: 11, name: "worker", spaceId: 3}, meta: {}}},
        {config: {deployment: {id: 12, name: "gone", spaceId: 2}, meta: {deleted: true}}},
    ],
    networkPolicies: [
        {id: 4, source: {target: {value: {space: {spaceId: 3}}}}, destination: {target: {value: {deployment: {deploymentId: 10}}}}},
    ],
};

const preview = {
    referencingDeployments: [{deploymentId: 10, expectedBlockSeq: 41}, {deploymentId: 11, expectedBlockSeq: 57}],
    referencingNetworkPolicies: [{networkPolicyId: 4, expectedBlockSeq: 12}],
    refusals: [],
    grantIds: [6],
    hiddenGrants: 2,
};

test("a move preview collects policy and grant references without a network request", () => {
    const source = {id: 10, kind: "deployment"};
    const deployments = {values: [10]};
    const rule = {kind: {value: {deployment: {targets: deployments}}}};
    const state = {...stores, templates: [], grants: [
        {id: 4, terms: {grant: {value: {spaceRules: {rules: [rule]}}}}},
        {id: 5, terms: {grant: {value: {spaceTemplateBinding: {deployments}}}}},
    ]};
    const write = writesOver({"1/10": {entity: {id: 10}}});
    const plan = planMove(source, {spaceId: 2}, state, write);
    assert.deepEqual(plan.referencingNetworkPolicies, []);
    assert.match(plan.refusals[0].message, /destination policy/);
    assert.deepEqual(plan.grantIds, [4, 5]);
    const templates = [{name: "ops", spec: {rules: [rule]}}];
    assert.ok(moveBlocked(planMove(source, {spaceId: 2}, {...state, grants: [], templates}, write)));
    assert.ok(moveBlocked(plan));
    assert.ok(!moveBlocked(planMove(source, {spaceId: 2}, {...state, grants: [], networkPolicies: []}, write)));
    const withAccount = writesOver({"1/10": {entity: {id: 10, spec: {serviceAccount: {account: {value: {spaceServiceAccountId: 8}}}}}}});
    const blocked = planMove(source, {spaceId: 2}, {...state, grants: [], networkPolicies: []}, withAccount);
    assert.match(blocked.refusals[0].message, /service account/);
    const cluster = writesOver({"1/10": {entity: {id: 10, spec: {serviceAccount: {account: {value: {clusterServiceAccountId: 8}}}}}}});
    assert.ok(!moveBlocked(planMove(source, {spaceId: 2}, {...state, grants: [], networkPolicies: []}, cluster)));
});

const PLACEHOLDER = 2 ** 52;

// A write module over a fixed set of held entities. Its mutations are plain
// records of what the move stated.
const writesOver = (entities) => ({
    PLACEHOLDER,
    held: (type, id) => entities[`${type}/${id}`],
    create: (type, entity) => ({kind: "create", type, entity}),
    clone: (type, sourceId, entity) => ({kind: "clone", type, sourceId, entity}),
    update: (type, id, change, {blockSeq}) => {
        const entity = structuredClone(entities[`${type}/${id}`].entity);
        change(entity);
        return {kind: "update", type, id, blockSeq, entity};
    },
    remove: (type, id, {blockSeq}) => ({kind: "delete", type, id, blockSeq}),
});

const runtimeOf = (runtime) => ({workload: {value: {container: {runtime}}}});

test("a deployment move states the clone, the referrers that name it and the delete", () => {
    const w = writesOver({
        [`${DEPLOYMENT}/9`]: {entity: {id: 9, name: "db", spaceId: 2, spec: runtimeOf({envVars: {}}), volumeId: undefined}},
        [`${DEPLOYMENT}/10`]: {entity: {id: 10, spaceId: 2, spec: runtimeOf({
            envVars: {DB: {value: {address: {deploymentId: 9, spaceId: 2}}}, OTHER: {value: {address: {deploymentId: 8, spaceId: 2}}}},
            crossDeploymentMounts: [{deploymentId: 9, containerPath: "/db"}, {deploymentId: 8, containerPath: "/other"}],
        })}},
        [`${DEPLOYMENT}/11`]: {entity: {id: 11, spaceId: 3, spec: runtimeOf({envVars: {DB: {value: {address: {deploymentId: 9, spaceId: 2}}}}})}},
        [`${NETWORK_POLICY}/4`]: {entity: {id: 4, source: {target: {value: {space: {spaceId: 3}}}}, destination: {target: {value: {deployment: {deploymentId: 9}}}}}},
    });
    const [clone, api, worker, policy, remove] = moveMutations({kind: "deployment", id: 9, expectedBlockSeq: 88}, {spaceId: 3}, preview, w);
    assert.deepEqual(clone, {kind: "clone", type: DEPLOYMENT, sourceId: 9, entity: {id: 0, name: "db", spaceId: 3, spec: runtimeOf({envVars: {}}), volumeId: 9}});
    assert.deepEqual(api.entity.spec, runtimeOf({
        envVars: {DB: {value: {address: {deploymentId: PLACEHOLDER, spaceId: 3}}}, OTHER: {value: {address: {deploymentId: 8, spaceId: 2}}}},
        crossDeploymentMounts: [{deploymentId: PLACEHOLDER, containerPath: "/db"}, {deploymentId: 8, containerPath: "/other"}],
    }));
    assert.deepEqual([api.blockSeq, worker.blockSeq, policy.blockSeq], [41, 57, 12]);
    assert.deepEqual(worker.entity.spec.workload.value.container.runtime.envVars.DB.value.address, {deploymentId: PLACEHOLDER, spaceId: 3});
    assert.deepEqual(policy.entity.destination.target.value.deployment, {deploymentId: PLACEHOLDER});
    assert.deepEqual(policy.entity.source.target.value, {space: {spaceId: 3}});
    assert.deepEqual(remove, {kind: "delete", type: DEPLOYMENT, id: 9, blockSeq: 88});
    assert.equal(moveGroup("deployment"), "deploymentMove");
});

test("the clone of a deployment keeps a volume the deployment states", () => {
    const w = writesOver({[`${DEPLOYMENT}/9`]: {entity: {id: 9, spaceId: 2, volumeId: 5}}});
    const [clone] = moveMutations({kind: "deployment", id: 9}, {spaceId: 3}, {}, w);
    assert.equal(clone.entity.volumeId, 5);
});

test("a value move states the clone in its folder and pins version 1 of it in the referrers", () => {
    const refs = {referencingDeployments: [{deploymentId: 10, expectedBlockSeq: 41}]};
    const w = writesOver({
        [`${PLAIN_VALUE}/2`]: {entity: {id: 2, spaceId: 2, value: "x"}},
        [`${PLAIN_VALUE_PLACEMENT}/2`]: {entity: {plainValueId: 2, key: "url", directoryId: 4, spaceId: 2}},
        [`${ASSET}/2`]: {entity: {id: 2, spaceId: 2, contentId: 34}},
        [`${ASSET_PLACEMENT}/2`]: {entity: {assetId: 2, key: "ca.pem", spaceId: 2}},
        [`${DEPLOYMENT}/10`]: {entity: {id: 10, spaceId: 2, spec: runtimeOf({
            envVars: {
                URL: {value: {plainValue: {plainValue: {plainValueId: 2, version: 6}}}},
                CA: {value: {asset: {asset: {assetId: 2, version: 3}}}},
            },
            assetMounts: [{asset: {assetId: 2, version: 3}, containerPath: "/ca.pem"}, {asset: {assetId: 7, version: 1}, containerPath: "/b"}],
        })}},
    });
    const [valueClone, valuePlacement, valueRef, oldPlacement, valueRemove] = moveMutations({kind: "plainValue", id: 2}, {spaceId: 1}, refs, w);
    assert.deepEqual(valueClone.entity, {id: 0, spaceId: 1, value: "x"});
    assert.deepEqual(valuePlacement, {kind: "create", type: PLAIN_VALUE_PLACEMENT, entity: {plainValueId: 0, spaceId: 1, key: "url", directoryId: undefined}});
    assert.deepEqual(oldPlacement, {kind: "delete", type: PLAIN_VALUE_PLACEMENT, id: 2, blockSeq: 0});
    const env = valueRef.entity.spec.workload.value.container.runtime.envVars;
    assert.deepEqual(env.URL.value.plainValue.plainValue, {plainValueId: PLACEHOLDER, version: 1});
    assert.deepEqual(env.CA.value.asset.asset, {assetId: 2, version: 3});
    assert.deepEqual(valueRemove, {kind: "delete", type: PLAIN_VALUE, id: 2, blockSeq: 0});

    const [assetClone, assetPlacement, assetRef, oldAssetPlacement] = moveMutations({kind: "asset", id: 2}, {spaceId: 1, directoryId: 3}, {...refs, referencingNetworkPolicies: [{networkPolicyId: 4}]}, w);
    assert.deepEqual(assetClone.entity, {id: 0, contentId: 34, spaceId: 1});
    assert.deepEqual(assetPlacement, {kind: "create", type: ASSET_PLACEMENT, entity: {assetId: 0, spaceId: 1, key: "ca.pem", directoryId: 3}});
    assert.equal(oldAssetPlacement.type, ASSET_PLACEMENT);
    const runtime = assetRef.entity.spec.workload.value.container.runtime;
    assert.deepEqual(runtime.envVars.CA.value.asset.asset, {assetId: PLACEHOLDER, version: 1});
    assert.deepEqual(runtime.assetMounts.map((mount) => mount.asset), [{assetId: PLACEHOLDER, version: 1}, {assetId: 7, version: 1}]);
    assert.deepEqual([moveGroup("plainValue"), moveGroup("asset"), moveGroup("secret")], ["plainValueMove", "assetMove", "secretMove"]);
});

test("a move of an entity the page does not hold is not sent", () => {
    assert.throws(() => moveMutations({kind: "asset", id: 2}, {spaceId: 1}, {}, writesOver({})), /not loaded/);
});

test("a secret move states a clone with no value and pins version 1 of it in the env vars and the routes", () => {
    const refs = {referencingDeployments: [{deploymentId: 10, expectedBlockSeq: 41}]};
    refs.referencingIngresses = [{ingressId: 6, expectedBlockSeq: 42}];
    const cert = (secretId, version) => ({config: {value: {https: {certSource: {value: {secret: {secret: {secretId, version}}}}}}}});
    const w = writesOver({
        [`${SECRET}/2`]: {entity: {id: 2, spaceId: 2}},
        [`${SECRET_PLACEMENT}/2`]: {entity: {secretId: 2, spaceId: 2, key: "token", directoryId: 4}},
        [`${DEPLOYMENT}/10`]: {entity: {id: 10, spaceId: 2, spec: {
            ...runtimeOf({envVars: {TOKEN: {value: {secret: {secret: {secretId: 2, version: 5}}}}, OTHER: {value: {secret: {secret: {secretId: 3, version: 1}}}}}}),
        }}},
        "43/6": {entity: cert(2, 5)},
    });
    refs.placementBlockSeq = 16;
    const [clone, placement, referrer, ingress, oldPlacement, remove] = moveMutations({kind: "secret", id: 2, expectedBlockSeq: 9}, {spaceId: 1, directoryId: 7}, refs, w);
    assert.deepEqual(clone, {kind: "clone", type: SECRET, sourceId: 2, entity: {id: 0, spaceId: 1}});
    assert.deepEqual(placement, {kind: "create", type: SECRET_PLACEMENT, entity: {secretId: 0, spaceId: 1, key: "token", directoryId: 7}});
    assert.deepEqual(oldPlacement, {kind: "delete", type: SECRET_PLACEMENT, id: 2, blockSeq: 16});
    const env = referrer.entity.spec.workload.value.container.runtime.envVars;
    assert.deepEqual(env.TOKEN.value.secret.secret, {secretId: PLACEHOLDER, version: 1});
    assert.deepEqual(env.OTHER.value.secret.secret, {secretId: 3, version: 1});
    assert.deepEqual(ingress.entity, cert(PLACEHOLDER, 1));
    assert.equal(ingress.type, 43);
    assert.deepEqual(remove, {kind: "delete", type: SECRET, id: 2, blockSeq: 9});
});

test("a value that an instance runs with does not move", () => {
    const version = (plainValueId) => ({deployment: {id: 10, spaceId: 2, spec: runtimeOf({
        envVars: {MESSAGE: {value: {plainValue: {plainValue: {plainValueId, version: 1}}}}},
    })}, meta: {blockSeq: 3}});
    const state = (config, instances) => ({...stores, grants: [], templates: [], deployments: [{config, instances}]});
    const w = writesOver({
        [`${PLAIN_VALUE}/7`]: {version: 1, blockSeq: 4, entity: {id: 7, spaceId: 2}},
        [`${PLAIN_VALUE_PLACEMENT}/7`]: {blockSeq: 8, entity: {plainValueId: 7, spaceId: 2, key: "url"}},
    });
    const source = {id: 7, kind: "plainValue"};
    const refused = [{code: "move_pinned_by_instance", entities: [{entityType: DEPLOYMENT, entityId: 10}]}];

    assert.deepEqual(planMove(source, {spaceId: 1}, state(version(7), []), w).refusals, []);
    assert.deepEqual(planMove(source, {spaceId: 1}, state(version(7), [{config: version(7)}]), w).refusals, refused);
    // An instance of an earlier version holds the value after its deployment left it.
    const left = planMove(source, {spaceId: 1}, state(version(8), [{config: version(8)}, {config: version(7)}]), w);
    assert.deepEqual([left.refusals, left.referencingDeployments], [refused, []]);
    assert.deepEqual(planMove(source, {spaceId: 1}, state(version(7), [{config: version(8)}, {}]), w).refusals, []);

    const view = refusalView(refused[0], {kind: "plainValue", label: ref => `deployment ${ref.entityId}`});
    assert.match(view.text, /^Instances of these deployments run with this plain value, and the move deletes it\. Stop these deployments .* first:$/);
    assert.deepEqual(view.entities, ["deployment 10"]);
});

test("the clone is found by the create in the receipt", () => {
    const moved = (type, from, to, entity) => receipt(9, [goneElement(type, from, {space: 2}), goneElement(type, to, {space: 3}), idLeaf(type, to, {space: 3}), put(type, to, entity, {blockSeq: 9}, {space: 3})]);
    assert.equal(movedId(moved(DEPLOYMENT, 30, 31, {id: 31, name: "api", spaceId: 3}), "deployment"), 31);
    assert.equal(movedId(moved(PLAIN_VALUE, 7, 8, {id: 8, spaceId: 3}), "plainValue"), 8);
    assert.equal(movedId(moved(PLAIN_VALUE, 7, 8, {id: 8, spaceId: 3}), "secret"), 0);
    assert.equal(movedId(receipt(9, [goneElement(ASSET, 7, {space: 2})]), "asset"), 0, "a caller who may not view the destination is told of the removal alone");
    assert.equal(movedId(receipt(9, []), "asset"), 0);
    assert.equal(movedId(undefined, "asset"), 0);
    assert.equal(movedSelectionKey("plainValue", 8), "plainValue:8");
    assert.equal(movedSelectionKey("asset", 8), "asset:8");
    assert.equal(movedSelectionKey("secret", 0), null);
});

test("referrer changes are recognised from the answer and from a second preview", () => {
    assert.equal(referrersChangedError({status: 409, message: "A deployment must be stopped before it is moved"}), false);
    assert.equal(referrersChangedError({refusal: {class: "group", rule: 16}}), true);
    assert.equal(referrersChangedError({refusal: {class: "group", rule: 15}}), true);
    assert.equal(referrersChangedError({refusal: {class: "stale"}}), true);
    assert.equal(referrersChangedError({refusal: {class: "group", rule: 26}}), false);
    assert.equal(referrersDiffer(preview, structuredClone(preview)), false);
    assert.equal(referrersDiffer(preview, {...preview, referencingDeployments: [...preview.referencingDeployments].reverse()}), false);
    assert.equal(referrersDiffer(preview, {...preview, referencingDeployments: [{deploymentId: 10, expectedBlockSeq: 42}, {deploymentId: 11, expectedBlockSeq: 57}]}), true);
    assert.equal(referrersDiffer(preview, {...preview, referencingNetworkPolicies: []}), true);
    assert.equal(referrersDiffer({}, {}), false);
});

test("entities are named from the stores and shown as ids when unknown", () => {
    assert.equal(deploymentLabel(10, stores), "api (prod)");
    assert.equal(deploymentLabel(12, stores), "deployment 12");
    assert.equal(deploymentLabel(99, stores), "deployment 99");
    assert.equal(networkPolicyLabel(4, stores), "network policy 4: space staging → api");
    assert.equal(networkPolicyLabel(5, stores), "network policy 5");
    assert.equal(entityLabel({entityType: DEPLOYMENT, entityId: 11}, stores), "worker (staging)");
    assert.equal(entityLabel({entityType: NETWORK_POLICY, entityId: 4}, stores), "network policy 4: space staging → api");
    assert.equal(entityLabel({entityType: SECRET, entityId: 3}, stores), "entity 3");
    assert.equal(entityLabel({entityType: DEPLOYMENT, entityId: 10}), "deployment 10");
});

test("grants are named with the users they apply to", () => {
    const grants = [
        {id: 6, subjects: {value: {exactUsers: {users: [5]}}}},
        {id: 7, name: "release_team", subjects: {value: {allUsers: {excluding: []}}}},
    ];
    const userName = (id) => ({5: "deploy-bot"})[id] || `user ${id}`;
    assert.match(grantLabel(6, {grants, userName}), /^grant 6, for .*deploy-bot/);
    assert.match(grantLabel(7, {grants, userName}), /^release_team, for /);
    assert.equal(grantLabel(9, {grants, userName}), "grant 9");
    assert.equal(hiddenGrantsLine(0, 2), "");
    assert.equal(hiddenGrantsLine(3, 2), "and 3 more you cannot see");
    assert.equal(hiddenGrantsLine(1, 0), "1 grant you cannot see");
    assert.equal(hiddenGrantsLine(4, 0), "4 grants you cannot see");
});

test("a refusal reads as a sentence with the entities it names", () => {
    const context = {kind: "secret", name: "postgres_password", destination: "global", label: (ref) => entityLabel(ref, stores)};
    assert.deepEqual(refusalView({code: "move_pins_old_version", message: "A deployment pins a version that is not the current one.", entities: [{entityType: DEPLOYMENT, entityId: 11}]}, context), {
        code: "move_pins_old_version",
        text: "Deployments pin a version of this secret that is not the current one. The new secret holds only the current version. Roll these deployments to the current version first:",
        entities: ["worker (staging)"],
    });
    assert.deepEqual(refusalView({code: "move_references_outside_space", entities: [{entityType: DEPLOYMENT, entityId: 10}, {entityType: DEPLOYMENT, entityId: 77}]}, {...context, destination: "staging"}), {
        code: "move_references_outside_space",
        text: "Deployments outside staging reference this secret. A deployment can only reference a secret of its own space or of the default space. Change these deployments first, or move to the default space:",
        entities: ["api (prod)", "deployment 77"],
    });
    assert.equal(refusalView({code: "move_pins_old_version", entities: []}, context).text.endsWith("first."), true);
    assert.equal(refusalView({code: "secrets_locked", message: "Secrets store is locked"}, context).text,
        "The secrets store is locked. The leader does not hold the guard key, and the new secret cannot be sealed without it.");
    assert.equal(refusalView({code: "secret_name_exists"}, context).text,
        "The destination folder already holds a secret, plain value or folder named postgres_password.");
});

test("deployment refusals name the deployment and the destination", () => {
    const context = {kind: "deployment", name: "postgres", destination: "staging", label: (ref) => entityLabel(ref, stores)};
    assert.equal(refusalView({code: "deployment_move_not_stopped"}, context).text,
        "The deployment is not stopped. Stop it and wait until every instance has stopped.");
    assert.equal(refusalView({code: "duplicate_deployment"}, context).text,
        "A deployment named postgres already exists in staging.");
});

test("a refusal without a sentence of its own shows the server's message", () => {
    const context = {kind: "deployment", name: "postgres", destination: "staging", label: (ref) => entityLabel(ref, stores)};
    assert.equal(refusalView({code: "node_space_not_allowed", message: "Node worker-b may not run deployments of space staging"}, context).text,
        "Node worker-b may not run deployments of space staging.");
    assert.deepEqual(refusalView({code: "ingress_domain_not_allowed", message: "This space may not publish that hostname", entities: [{entityType: DEPLOYMENT, entityId: 10}]}, context), {
        code: "ingress_domain_not_allowed",
        text: "The move rewrites these, and the rewrite would be refused: This space may not publish that hostname.",
        entities: ["api (prod)"],
    });
    assert.equal(refusalView({code: "", message: ""}, context).text, "The move is refused (unknown reason).");
    assert.equal(refusalView({code: "move_referenced_by_settings", message: "A value named by a cluster setting cannot leave the default space: Backup S3 bucket"}, {...context, kind: "plainValue"}).text,
        "A value named by a cluster setting cannot leave the default space: Backup S3 bucket.");
});

test("any refusal blocks the move", () => {
    assert.equal(moveBlocked(preview), false);
    assert.equal(moveBlocked({refusals: [{code: "deployment_move_not_stopped"}]}), true);
    assert.equal(moveBlocked(null), false);
});

test("a value pinned from another space moves to the default space alone", () => {
    const pinned = (id, spaceId) => ({config: {meta: {blockSeq: 3}, deployment: {id, spaceId, spec: runtimeOf({
        envVars: {MESSAGE: {value: {plainValue: {plainValue: {plainValueId: 7, version: 2}}}}},
    })}}});
    const state = {...stores, grants: [], templates: [], deployments: [pinned(10, 2), pinned(11, 3)]};
    const w = writesOver({
        [`${PLAIN_VALUE}/7`]: {version: 2, blockSeq: 3, entity: {id: 7, spaceId: 2}},
        [`${PLAIN_VALUE_PLACEMENT}/7`]: {blockSeq: 9, entity: {plainValueId: 7, spaceId: 2, key: "url"}},
    });
    const source = {id: 7, kind: "plainValue"};
    assert.deepEqual(planMove(source, {spaceId: 3}, state, w).refusals,
        [{code: "move_references_outside_space", entities: [{entityType: DEPLOYMENT, entityId: 10}]}]);
    const plan = planMove(source, {spaceId: 1}, state, w);
    assert.deepEqual(plan.refusals, []);
    assert.deepEqual(plan.referencingDeployments.map(d => d.deploymentId), [10, 11]);
    assert.deepEqual([plan.contentBlockSeq, plan.placementBlockSeq], [3, 9]);
});

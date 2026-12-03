import assert from "node:assert/strict";
import {test} from "node:test";
import {
    deploymentLabel, entityLabel, grantLabel, hiddenGrantsLine, moveBlocked, moveMethod, movePreviewRequest, moveRequest,
    movedId, movedSelectionKey, networkPolicyLabel, referrersChangedError, referrersDiffer, refusalView,
} from "./spaceMove.js";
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

test("the preview request names the entity, the destination space and a folder of a value", () => {
    assert.deepEqual(movePreviewRequest({kind: "deployment", id: 9}, {spaceId: 3, directoryId: 5}),
        {entityType: DEPLOYMENT, entityId: 9, spaceId: 3});
    assert.deepEqual(movePreviewRequest({kind: "secret", id: 2}, {spaceId: 1}), {entityType: SECRET, entityId: 2, spaceId: 1});
    assert.deepEqual(movePreviewRequest({kind: "plainValue", id: 2}, {spaceId: 1, directoryId: 0}), {entityType: PLAIN_VALUE, entityId: 2, spaceId: 1});
    assert.deepEqual(movePreviewRequest({kind: "asset", id: 2}, {spaceId: 1, directoryId: 8}), {entityType: ASSET, entityId: 2, spaceId: 1, directoryId: 8});
    assert.throws(() => movePreviewRequest({kind: "folder", id: 1}, {spaceId: 1}), /unknown move kind/);
});

test("a deployment move sends the lists of the preview with their blocks", () => {
    assert.deepEqual(moveRequest({kind: "deployment", id: 9, expectedBlockSeq: 88}, {spaceId: 3}, preview), {
        deploymentId: 9, expectedBlockSeq: 88, spaceId: 3,
        referencingDeployments: [{deploymentId: 10, expectedBlockSeq: 41}, {deploymentId: 11, expectedBlockSeq: 57}],
        referencingNetworkPolicies: [{networkPolicyId: 4, expectedBlockSeq: 12}],
    });
    assert.deepEqual(moveRequest({kind: "deployment", id: 9}, {spaceId: 3}, {}), {
        deploymentId: 9, expectedBlockSeq: 0, spaceId: 3, referencingDeployments: [], referencingNetworkPolicies: [],
    });
    assert.equal(moveMethod("deployment"), "postV1DeploymentsMove");
});

test("a value move names its folder field and never sends the policy list", () => {
    const lists = {referencingDeployments: [{deploymentId: 10, expectedBlockSeq: 41}, {deploymentId: 11, expectedBlockSeq: 57}]};
    assert.deepEqual(moveRequest({kind: "secret", id: 2}, {spaceId: 1, directoryId: 7}, preview), {secretId: 2, spaceId: 1, vaultDirectoryId: 7, ...lists});
    assert.deepEqual(moveRequest({kind: "plainValue", id: 2}, {spaceId: 1}, preview), {plainValueId: 2, spaceId: 1, ...lists});
    assert.deepEqual(moveRequest({kind: "asset", id: 2}, {spaceId: 1, directoryId: 3}, preview), {assetId: 2, spaceId: 1, assetDirectoryId: 3, ...lists});
    assert.deepEqual([moveMethod("secret"), moveMethod("plainValue"), moveMethod("asset")],
        ["postV1SecretsMove", "postV1PlainValuesMove", "postV1AssetsMove"]);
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
    assert.equal(referrersChangedError({status: 409, message: "Referencing deployments changed; refresh and try again"}), true);
    assert.equal(referrersChangedError({status: 409, message: "Referencing network policies changed; refresh and try again: network policy 4"}), true);
    assert.equal(referrersChangedError({status: 409, message: "A deployment must be stopped before it is moved"}), false);
    assert.equal(referrersChangedError({status: 400, message: "Referencing deployments changed; refresh and try again"}), false);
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
        {id: 6, users: {exactUsers: {values: [5]}}},
        {id: 7, name: "release_team", users: {allUsersExcluding: {values: []}}},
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
        text: "Deployments outside staging reference this secret. A deployment can only reference a secret of its own space or of the global space. Change these deployments first, or move to the global space:",
        entities: ["api (prod)", "deployment 77"],
    });
    assert.equal(refusalView({code: "move_pins_old_version", entities: []}, context).text.endsWith("first."), true);
    assert.equal(refusalView({code: "secrets_locked", message: "Secrets store is locked"}, context).text,
        "The secrets store is locked. Unlock it with the root key first: the new secret has to be sealed again.");
    assert.equal(refusalView({code: "secret_name_exists"}, context).text,
        "The destination folder already holds a secret, plain value or folder named postgres_password.");
});

test("deployment refusals name the deployment and the destination", () => {
    const context = {kind: "deployment", name: "postgres", destination: "staging", label: (ref) => entityLabel(ref, stores)};
    assert.equal(refusalView({code: "deployment_move_not_stopped"}, context).text,
        "The deployment is not stopped. Stop it and wait until every instance has stopped.");
    assert.equal(refusalView({code: "duplicate_deployment"}, context).text,
        "A deployment named postgres already exists in staging on the same node.");
    assert.equal(refusalView({code: "move_create_denied"}, context).text,
        "You need the create permission for deployments in staging. A move creates a new one there.");
    assert.equal(refusalView({code: "move_host_access_denied", message: "Missing permission use_host_network"}, context).text,
        "The deployment needs a host permission you do not hold in staging. Missing permission use_host_network.");
    assert.deepEqual(refusalView({code: "move_referrer_update_denied", entities: [{entityType: NETWORK_POLICY, entityId: 4}, {entityType: DEPLOYMENT, entityId: 10}]}, context), {
        code: "move_referrer_update_denied",
        text: "You need the update permission on everything the move rewrites. You may not update:",
        entities: ["network policy 4: space staging → api", "api (prod)"],
    });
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
    assert.equal(refusalView({code: "move_referenced_by_settings", message: "A value named by a cluster setting cannot leave the global space: Backup S3 bucket"}, {...context, kind: "plainValue"}).text,
        "A value named by a cluster setting cannot leave the global space: Backup S3 bucket.");
});

test("any refusal blocks the move", () => {
    assert.equal(moveBlocked(preview), false);
    assert.equal(moveBlocked({refusals: [{code: "deployment_move_not_stopped"}]}), true);
    assert.equal(moveBlocked(null), false);
});

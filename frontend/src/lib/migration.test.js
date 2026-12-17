import assert from "node:assert/strict";
import {test} from "node:test";
import {blockerText, readinessSummary, settingSecretText, sharedHostnameText, storageText, waitingNodes} from "./migration.js";

const ready = {ready: true, rootPrepared: true, nodes: [{nodeId: 2, name: "worker", keyStated: true}], blockers: []};

test("a ready cluster says so", () => {
    assert.equal(readinessSummary(ready), "Ready for the storage migration.");
    assert.deepEqual(waitingNodes(ready), []);
});

test("a cluster that is not ready names each open part", () => {
    assert.equal(readinessSummary({...ready, ready: false, rootPrepared: false}), "Not ready: the root key is not prepared.");
    const nodes = [{nodeId: 2, name: "a", keyStated: false}, {nodeId: 3, name: "b", keyStated: true}, {nodeId: 4, name: "c", keyStated: false}];
    assert.deepEqual(waitingNodes({...ready, nodes}).map((n) => n.name), ["a", "c"]);
    assert.equal(readinessSummary({ready: false, rootPrepared: false, nodes, blockers: [{kind: 2, id: 0, name: "http_web.enabled"}]}),
        "Not ready: the root key is not prepared, 2 of 3 workers have not stated a signing key, 1 thing blocks.");
    assert.equal(readinessSummary({...ready, ready: false, nodes: nodes.slice(0, 2)}), "Not ready: 1 of 2 workers has not stated a signing key.");
});

test("each blocker says what to change", () => {
    assert.match(blockerText({kind: 1, id: 7, name: "ana"}), /^User ana has a passkey that is not an ES256 key/);
    assert.match(blockerText({kind: 1, id: 7, name: ""}), /^User 7 /);
    assert.match(blockerText({kind: 2, id: 0, name: "http_web.enabled"}), /HTTP and over HTTPS/);
    assert.match(blockerText({kind: 3, id: 0, name: "cluster.listen"}), /^Cluster listen address names a host/);
    assert.match(blockerText({kind: 4, id: 12, name: "web"}), /^Deployment web has an ingress that listens on any node/);
    assert.throws(() => blockerText({kind: 9, id: 0, name: ""}));
});

test("the storage row says what the primary keeps of the next format", () => {
    const storage = (stage, more = {}) => ({...ready, storage: {stage, reason: "", migrated: false, tenantId: "", cut: 0, through: 0, blocks: 0, ...more}});
    assert.match(storageText(storage(1)).text, /at the next start of the primary/);
    assert.match(storageText({...storage(1), ready: false}).text, /after the cluster is ready/);
    assert.deepEqual(storageText(storage(2)), {text: "Waiting: the secrets store is locked. Unlock it, then restart the primary.", tone: "warn"});
    assert.deepEqual(storageText(storage(3, {reason: "the log files differ"})), {text: "The migration stopped: the log files differ", tone: "warn"});
    assert.deepEqual(storageText(storage(4, {migrated: true, cut: 90, through: 95, blocks: 80})),
        {text: "Migrated at block 90. The next format holds the write log through block 95, in 80 blocks.", tone: "ok"});
    assert.throws(() => storageText(storage(9)));
});

test("a shared hostname names its deployments and what is left out", () => {
    assert.match(sharedHostnameText({hostname: "app.example.org", deployments: ["api", "web"]}),
        /^Hostname app\.example\.org is published by deployments api and web\. .* the routes of the others are left out/);
    assert.match(sharedHostnameText({hostname: "a.example", deployments: ["a", "b", "c"]}), /deployments a, b and c\./);
});

test("a setting that pins a secret of a space names the setting, the secret and the space", () => {
    assert.match(settingSecretText({setting: "repo.github_token", secret: "github.token", space: "global"}),
        /^Setting repo\.github_token pins the secret github\.token of the space global\. .* a system secret alone\./);
});

import test from "node:test";
import assert from "node:assert/strict";
import {controlView, coverageRows, coverageSummary, fileName, fileView, hex, submittedText, workGroups} from "./controlState.js";

const key = (byte) => Uint8Array.from({length: 32}, () => byte);
const entry = (value, version = 1) => ({version, value});
const principal = (id) => entry({id, signingKey: {scheme: 1, publicKey: key(id)}});
const space = (id) => ({value: {exactScope: {scope: {kind: {value: {spaceScope: {id}}}}}}});

const report = (over = {}) => ({
    controlSeq: 4,
    controlHead: key(0xab),
    state: {
        principals: [1, 2, 3, 4].map(principal),
        rootSigning: entry({signers: [1, 2], threshold: 2}, 2),
        grants: [entry({id: 1, principalId: 4, permissions: [1, 2]})],
        leaderAssignment: entry({principalId: 3}),
        wrappingRecipients: [
            entry({id: 1, wrappingKey: {scheme: 1, publicKey: key(0x11)}}, 2),
            entry({id: 2, wrappingKey: {scheme: 1, publicKey: key(0x22)}}),
        ],
        recoveryPolicy: entry({custody: 1, guard: 2}),
        custodyEntitlements: [entry({id: 1, principalId: 4, selectors: [{value: {allSpaces: {}}}, {value: {exactScope: {scope: {kind: {value: {ingressScope: {}}}}}}}]}),
            entry({id: 2, principalId: 3, selectors: [space(7), space(9)]})],
        distributorAssignments: [],
        verification: entry({writeTrust: 1, workerMinimum: 1, custodianMinimum: 2}),
        clusterIdentity: entry({clusterCaFingerprint: key(0xca)}),
        standbyAssignments: [entry({id: 1, principalId: 4})],
    },
    coverage: {custody: {recipientId: 1, version: 2}, guard: {recipientId: 2, version: 1}, keys: [], guardKeys: []},
    work: [],
    ...over,
});

const nodes = [
    {id: 10, name: "leader-a", principalId: 3},
    {id: 11, name: "worker-b", principalId: 4},
    {id: 12, name: "worker-c"},
];

test("the control state names the leader, the standbys and the root signers by principal and node", () => {
    const view = controlView(report(), {nodes, spaces: [{id: 7, name: "payments"}]});
    assert.equal(view.controlSeq, 4);
    assert.equal(view.controlHead, "ab".repeat(32));
    assert.deepEqual([view.threshold, view.signers], [2, 2]);
    assert.deepEqual([view.writeTrust, view.workerMinimum, view.custodianMinimum], ["trusted leader", "projection", "redacted"]);
    assert.equal(view.caFingerprint, "ca".repeat(32));
    assert.deepEqual([view.leader, view.standbys], ["leader-a (principal 3)", ["worker-b (principal 4)"]]);
    assert.deepEqual(view.principals.map((row) => [row.id, row.node, row.roles]), [
        [1, "", ["root signer"]],
        [2, "", ["root signer"]],
        [3, "leader-a", ["leader"]],
        [4, "worker-b", ["standby"]],
    ]);
    assert.equal(view.principals[2].key, hex(key(3)));
    assert.deepEqual(view.grants, [{id: 1, principalId: 4, node: "worker-b", permissions: ["promote", "manage standbys"]}]);
    assert.deepEqual(view.entitlements.map((row) => [row.principalId, row.node, row.scopes]), [
        [4, "worker-b", ["all spaces", "ingress"]],
        [3, "leader-a", ["space payments", "space 9"]],
    ]);
    assert.deepEqual(view.recipients.map((row) => [row.id, row.version, row.use]), [[1, 2, ["custody"]], [2, 1, ["guard"]]]);
});

test("the_work_of_a_principal_is_grouped_under_its_node", () => {
    const groups = workGroups(report({work: [
        {kind: 1, principalId: 4, material: {value: {custodialKeyId: 12}}},
        {kind: 2, principalId: 4, material: {value: {guardKeyId: 3}}},
        {kind: 2, principalId: 4, material: {value: {custodianPairId: 8}}},
        {kind: 3, principalId: 3, material: {value: {custodialKeyId: 12}}},
        {kind: 1, principalId: 2, material: {value: {custodialKeyId: 5}}},
        {kind: 5, material: {value: {guardKeyId: 2}}},
    ]}), nodes);
    assert.deepEqual(groups.map((group) => [group.principalId, group.node, group.title, group.items.length]), [
        [0, "", "Needs an operator", 1],
        [2, "", "principal 2", 1],
        [3, "leader-a", "leader-a (principal 3)", 1],
        [4, "worker-b", "worker-b (principal 4)", 3],
    ]);
    assert.deepEqual(groups[3].items, [
        {kind: 1, action: "Acquire", material: "custodial key 12"},
        {kind: 2, action: "Provision standby", material: "guard key 3"},
        {kind: 2, action: "Provision standby", material: "leader share of pair 8"},
    ]);
    assert.deepEqual(groups[0].items, [{kind: 5, action: "Needs an operator", material: "guard key 2"}]);
    assert.deepEqual(workGroups(report(), nodes), []);
});

test("a_copy_of_an_older_recipient_version_is_marked_stale", () => {
    const rows = coverageRows(report({coverage: {
        custody: {recipientId: 1, version: 2},
        guard: {recipientId: 2, version: 1},
        keys: [
            {keyId: 5, copies: [{recipientId: 1, version: 1}], current: false},
            {keyId: 6, copies: [{recipientId: 1, version: 1}, {recipientId: 1, version: 2}], current: true},
        ],
        guardKeys: [
            {guardKeyId: 1, copies: [{recipientId: 2, version: 1}], current: true},
            {guardKeyId: 2, copies: [], current: false},
        ],
    }}));
    assert.deepEqual(rows.map((row) => [row.kind, row.id, row.state]), [
        ["custodial key", 5, "stale"],
        ["custodial key", 6, "current"],
        ["guard key", 1, "current"],
        ["guard key", 2, "none"],
    ]);
    assert.deepEqual(rows[0].copies, ["recipient 1 version 1"]);
    assert.equal(rows[0].recipient, "recipient 1 version 2");
    assert.equal(rows[3].recipient, "recipient 2 version 1");
    assert.deepEqual(coverageSummary(rows), {current: 2, stale: 1, none: 1});
});

test("a_decision_file_lists_who_signed_and_who_is_missing", () => {
    const status = {
        file: "decision 0a\n",
        kind: "decision",
        controlSeq: 5,
        controlHead: key(0xcd),
        changes: [`+ Principal 5: ed25519 ${"05".repeat(32)}`, `Admits the control-only node "standby-d" at 10.0.0.4, signing key ${"05".repeat(32)}`],
        signatures: [{principalId: 1, role: 1, signature: new Uint8Array(64)}],
        outstanding: {root: 1, rootSigners: [2], incoming: 2, incomingSigners: [2, 5], grantees: []},
        clusterCa: false,
        ready: false,
    };
    const view = fileView(status, {nodes});
    assert.equal(view.title, "Decision 5");
    assert.deepEqual(view.changes, status.changes);
    assert.deepEqual(view.signed, [{principalId: 1, role: "root", text: "principal 1"}]);
    assert.deepEqual(view.needed, [
        {count: 1, role: "root", signers: [{principalId: 2, text: "principal 2"}]},
        {count: 2, role: "incoming root", signers: [{principalId: 2, text: "principal 2"}, {principalId: 5, text: "principal 5"}]},
    ]);
    assert.equal(view.ready, false);
    assert.equal(fileName(view), "decision.txt");

    const signed = fileView({...status, signatures: [...status.signatures, {principalId: 2, role: 1}, {principalId: 2, role: 2}, {principalId: 5, role: 2}],
        outstanding: {root: 0, rootSigners: [], incoming: 0, incomingSigners: [], grantees: []}, ready: true}, {nodes});
    assert.deepEqual(signed.signed.map((signature) => [signature.principalId, signature.role]), [[1, "root"], [2, "root"], [2, "incoming root"], [5, "incoming root"]]);
    assert.deepEqual(signed.needed, []);
    assert.equal(signed.ready, true);
});

test("a root write file shows its changes, its signers and how many signatures it lacks", () => {
    const changes = ['Creates the user "Ada" as a cluster admin, under an ID that the leader gives', "NOT RECOGNISED: Create of entity type 1"];
    const view = fileView({file: "write 0a\n", kind: "write", operationId: 0x10040, operation: "Client.AdmitAdmin", changes, writes: 1,
        signed: [1], missing: 1, unsigned: [2], ready: false});
    assert.equal(view.title, "Create a cluster admin");
    assert.deepEqual(view.changes, changes);
    assert.deepEqual(view.signed, [{principalId: 1, role: "root", text: "principal 1"}]);
    assert.deepEqual(view.needed, [{count: 1, role: "root", signers: [{principalId: 2, text: "principal 2"}]}]);
    assert.equal(fileName(view), "root-write.txt");
    const done = {kind: "write", changes: [], signed: [1, 2], missing: 0, unsigned: [], ready: true};
    assert.equal(fileView({...done, operationId: 0x10099, writes: 1}).title, "Operation 65689");
    assert.equal(fileView({...done, operation: "Client.RewrapRecovery", writes: 3}).title, "Rewrap recovery copies, 3 writes");
});

test("a submission says which writes the leader had taken before", () => {
    assert.equal(submittedText(undefined), "Submitted.");
    assert.equal(submittedText({accepted: 3, repeated: 0}), "Submitted.");
    assert.match(submittedText({accepted: 1, repeated: 2}), /accepted 1 writes. It took nothing from 2,/);
    assert.match(submittedText({fingerprint: key(0xca)}), /fingerprint is cacaca/);
});

import {test} from "node:test";
import assert from "node:assert/strict";
import {SSH_KEYS_ADDED, SSH_KEYS_EXACT, PROFILE_NAME_TAKEN, PROFILE_REFERENCED, profileState, profileSummary} from "./nodeProfiles.js";
import {laws} from "./lawTable.js";

const KEY = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAA";
const OTHER = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBBBB";

test("a profile is summed up by its accounts, its keys, its mode and its sudo section", () => {
    assert.equal(profileSummary({name: "x"}), "SSH not managed");
    assert.equal(profileSummary({sudo: {passwordlessUsers: ["a"]}}), "SSH not managed · passwordless sudo for 1 account");
    assert.equal(profileSummary({ssh: {mode: SSH_KEYS_EXACT, access: [{users: ["a", "b"], authorizedKeys: [{key: KEY}, {key: OTHER}]}, {users: ["b"], authorizedKeys: [{key: KEY}]}]}}),
        "2 accounts · 2 keys · only these keys · passwords off", "an account and a key of several groups count once");
    assert.equal(profileSummary({ssh: {mode: SSH_KEYS_ADDED, passwordAuthentication: true, access: [{users: ["a"], authorizedKeys: [{key: KEY}]}]}, sudo: {passwordlessUsers: ["a", "b"]}}),
        "1 account · 1 key · added to own keys · passwords allowed · passwordless sudo for 2 accounts");
});

test("the state of a profile on a node follows the status the node states of its version", () => {
    const profiles = [{id: 3, name: "ops", version: 2}];
    const node = {profileId: 3, profileVersion: 2, settled: true};
    assert.equal(profileState({profileId: 0, settled: true}, profiles).state, "none");
    assert.equal(profileState({profileId: 0}, profiles).state, "none");
    assert.deepEqual(profileState({...node, settled: false}, profiles), {state: "applying", text: "ops v2, applying"});
    assert.deepEqual(profileState(node, profiles), {state: "applied", text: "ops v2"});
    assert.deepEqual(profileState({...node, sshFailure: 3}, profiles),
        {state: "failed", text: "ops v2: SSH: /etc/ssh/sshd_config has no Include of /etc/ssh/sshd_config.d."});
    assert.deepEqual(profileState({...node, sshFailure: 3, sudoFailure: 5}, profiles),
        {state: "failed", text: "ops v2: SSH: /etc/ssh/sshd_config has no Include of /etc/ssh/sshd_config.d. sudo: visudo refuses the file of the profile."});
    assert.deepEqual(profileState({profileId: 0, settled: true, sshFailure: 1}, profiles),
        {state: "failed", text: "removing the profile: SSH: The SSH section of the profile failed. The agent log of this node has the error."});
    assert.deepEqual(profileState({...node, missingAccounts: ["deploy"]}, profiles), {state: "missing", text: "ops v2: the machine has no account deploy"});
    assert.deepEqual(profileState(node, []), {state: "applied", text: "profile #3 v2"});
    assert.deepEqual(profileState({...node, profileVersion: 1}, profiles), {state: "applied", text: "ops v1"}, "the node names the version it references");
    assert.deepEqual(profileState({profileId: 0, inlineProfile: true, settled: true}, profiles), {state: "applied", text: "its own profile"});
});

test("the laws the page names are in the law table", () => {
    const names = Object.values(laws).map(([identity, name]) => name || identity);
    assert.ok(names.includes(PROFILE_REFERENCED));
    assert.ok(names.includes(PROFILE_NAME_TAKEN));
});

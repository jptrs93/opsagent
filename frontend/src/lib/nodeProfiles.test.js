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

test("the state of a profile on a node follows the status the node states", () => {
    const profiles = [{id: 3, name: "ops", version: 2}];
    assert.equal(profileState({profileId: 0}, profiles).state, "none");
    assert.equal(profileState({profileId: 0, appliedProfile: {profileId: 3, version: 2}}, profiles).state, "removing");
    assert.deepEqual(profileState({profileId: 3}, profiles), {state: "applying", text: "ops v2, applying"});
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 1}}, profiles).state, "applying");
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 2}}, profiles), {state: "applied", text: "ops v2"});
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 2}, sshFailure: "no Include"}, profiles),
        {state: "failed", text: "ops v2: SSH: no Include"});
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 2}, sshFailure: "no Include", sudoFailure: "visudo refuses the file"}, profiles),
        {state: "failed", text: "ops v2: SSH: no Include; sudo: visudo refuses the file"});
    assert.equal(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 1}, sshFailure: "no Include"}, profiles).state, "applying", "the failure is of another version");
    assert.deepEqual(profileState({profileId: 0, sshFailure: "sshd -t failed"}, profiles), {state: "failed", text: "removing the profile: SSH: sshd -t failed"});
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 2, missingAccounts: ["deploy"]}}, profiles),
        {state: "missing", text: "ops v2: the machine has no account deploy"});
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 2}}, []), {state: "applied", text: "profile #3 v2"});
});

test("the laws the page names are in the law table", () => {
    const names = Object.values(laws).map(([identity, name]) => name || identity);
    assert.ok(names.includes(PROFILE_REFERENCED));
    assert.ok(names.includes(PROFILE_NAME_TAKEN));
});

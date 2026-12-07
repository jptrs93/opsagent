import {test} from "node:test";
import assert from "node:assert/strict";
import {
    SSH_KEYS_ADDED, SSH_KEYS_EXACT, PROFILE_NAME_TAKEN, PROFILE_REFERENCED,
    draftFromProfile, draftProblems, draftProfile, newProfileDraft, parseKeys, profileState, profileSummary,
} from "./nodeProfiles.js";
import {laws} from "./lawTable.js";

const KEY = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAA";
const OTHER = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBBBB";

const draft = (fields) => ({...newProfileDraft(), name: "ops", ...fields});

test("a key line is the type and the key, then a comment", () => {
    assert.deepEqual(parseKeys(`  ${KEY} ops@laptop  \n\n ssh-rsa BBBB  `), [{key: KEY, comment: "ops@laptop"}, {key: "ssh-rsa BBBB", comment: ""}]);
});

test("a new profile adds its keys to the account's own", () => {
    assert.equal(newProfileDraft().mode, SSH_KEYS_ADDED);
});

test("a draft round-trips a profile into the fields a write states", () => {
    const profile = {id: 3, name: "ops", ssh: {passwordAuthentication: false, mode: SSH_KEYS_EXACT, accounts: [
        {user: "ubuntu", authorizedKeys: [{key: KEY, comment: "ops@laptop"}, {key: OTHER, comment: ""}]},
        {user: "root", authorizedKeys: [{key: OTHER, comment: ""}]},
    ]}};
    const d = draftFromProfile(profile);
    assert.deepEqual(d, {name: "ops", manageSsh: true, passwordAuthentication: false, mode: SSH_KEYS_EXACT,
        accounts: [{user: "ubuntu", keys: `${KEY} ops@laptop\n${OTHER}`}, {user: "root", keys: OTHER}]});
    assert.deepEqual(draftProfile(d), {name: "ops", ssh: profile.ssh});
    assert.deepEqual(draftProfile({...d, manageSsh: false}), {name: "ops", ssh: undefined});
    assert.equal(draftProfile({...d, accounts: [...d.accounts, {user: " ", keys: ""}]}).ssh.accounts.length, 2);
});

test("a draft that the value laws would refuse, or that would let no one in, is not saved", () => {
    assert.deepEqual(draftProblems(newProfileDraft()), ["Name the profile."]);
    assert.deepEqual(draftProblems(draft({mode: SSH_KEYS_EXACT, accounts: []})), ["List a key or allow passwords, or sshd accepts no one."]);
    assert.deepEqual(draftProblems(draft({mode: SSH_KEYS_EXACT, accounts: [], passwordAuthentication: true})), []);
    assert.deepEqual(draftProblems(draft({accounts: []})), []);
    assert.deepEqual(draftProblems(draft({accounts: [{user: "ubuntu", keys: KEY}]})), []);
    assert.deepEqual(draftProblems(draft({accounts: [{user: "", keys: KEY}]})), ["Name each account."]);
    assert.deepEqual(draftProblems(draft({accounts: [{user: "Ubuntu", keys: KEY}]})), ["Ubuntu is not an account name."]);
    assert.deepEqual(draftProblems(draft({accounts: [{user: "ubuntu", keys: ""}, {user: "root", keys: KEY}]})), ["List a key for ubuntu."]);
    assert.deepEqual(draftProblems(draft({accounts: [{user: "ubuntu", keys: `${KEY} a\n${KEY} b`}]})), ["A key is listed twice for ubuntu."]);
    assert.deepEqual(draftProblems(draft({accounts: [{user: "ubuntu", keys: "AAAA"}]})), ["A key line holds the type of the key and the key."]);
    assert.deepEqual(draftProblems(draft({accounts: [{user: "root", keys: KEY}, {user: "root", keys: OTHER}]})), ["An account is listed twice."]);
    assert.deepEqual(draftProblems(draft({manageSsh: false, accounts: [{user: "", keys: "x"}]})), []);
});

test("a profile is summed up by its accounts, its keys and its mode", () => {
    assert.equal(profileSummary({name: "x"}), "SSH not managed");
    assert.equal(profileSummary({ssh: {mode: SSH_KEYS_EXACT, accounts: [{user: "a", authorizedKeys: [{key: KEY}, {key: OTHER}]}, {user: "b", authorizedKeys: [{key: KEY}]}]}}),
        "2 accounts · 3 keys · only these keys · passwords off");
    assert.equal(profileSummary({ssh: {mode: SSH_KEYS_ADDED, passwordAuthentication: true, accounts: [{user: "a", authorizedKeys: [{key: KEY}]}]}}),
        "1 account · 1 key · added to own keys · passwords allowed");
});

test("the state of a profile on a node follows the status the node states", () => {
    const profiles = [{id: 3, name: "ops", version: 2}];
    assert.equal(profileState({profileId: 0}, profiles).state, "none");
    assert.equal(profileState({profileId: 0, appliedProfile: {profileId: 3, version: 2}}, profiles).state, "removing");
    assert.deepEqual(profileState({profileId: 3}, profiles), {state: "applying", text: "ops v2, applying"});
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 1}}, profiles).state, "applying");
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 2}}, profiles), {state: "applied", text: "ops v2"});
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 2}, sshFailure: "no Include"}, profiles),
        {state: "failed", text: "ops v2: no Include"});
    assert.equal(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 1}, sshFailure: "no Include"}, profiles).state, "applying", "the failure is of another version");
    assert.deepEqual(profileState({profileId: 0, sshFailure: "sshd -t failed"}, profiles), {state: "failed", text: "removing the profile: sshd -t failed"});
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 2, sshMissingAccounts: ["deploy"]}}, profiles),
        {state: "missing", text: "ops v2: the machine has no account deploy"});
    assert.deepEqual(profileState({profileId: 3, appliedProfile: {profileId: 3, version: 2}}, []), {state: "applied", text: "profile #3 v2"});
});

test("the laws the page names are in the law table", () => {
    const names = Object.values(laws).map(([identity, name]) => name || identity);
    assert.ok(names.includes(PROFILE_REFERENCED));
    assert.ok(names.includes(PROFILE_NAME_TAKEN));
});

import {test} from "node:test";
import assert from "node:assert/strict";
import {evaluateNodeProfile, newNodeProfileCode, printNodeProfile} from "./nodeProfile.js";

const KEY = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAA";
const OTHER = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAAB";

const problems = (text) => evaluateNodeProfile(text).diagnostics.map((d) => d.message);

test("a profile prints as code that reads back as the profile", () => {
    const profile = {
        name: "ssh-keys",
        ssh: {passwordAuthentication: false, mode: 1, access: [
            {users: ["ubuntu", "cillian"], authorizedKeys: [{key: KEY, comment: "ops laptop"}, {key: OTHER, comment: ""}]},
            {users: ["cillian"], authorizedKeys: [{key: OTHER, comment: "desktop"}]},
        ]},
        sudo: {passwordlessUsers: ["ubuntu"]},
    };
    const text = printNodeProfile({id: 7, ...profile});
    assert.equal(text, `node_profile {
  name = "ssh-keys"

  ssh {
    password_authentication = false
    mode                    = "Added"

    access {
      users           = ["ubuntu", "cillian"]
      authorized_keys = [
        "${KEY} ops laptop",
        "${OTHER}",
      ]
    }

    access {
      users           = ["cillian"]
      authorized_keys = [
        "${OTHER} desktop",
      ]
    }
  }

  sudo {
    passwordless_users = ["ubuntu"]
  }
}
`);
    assert.deepEqual(evaluateNodeProfile(text), {profile, diagnostics: []});
});

test("a section the code leaves out is not in the profile", () => {
    assert.deepEqual(evaluateNodeProfile(`node_profile { name = "bare" }`).profile, {name: "bare", ssh: undefined, sudo: undefined});
    assert.equal(printNodeProfile({id: 1, name: "bare"}), `node_profile {\n  name = "bare"\n}\n`);
    assert.deepEqual(evaluateNodeProfile(`node_profile {\n name = "x"\n ssh {\n mode = "Exact"\n password_authentication = true\n }\n sudo {}\n}`).profile,
        {name: "x", ssh: {passwordAuthentication: true, mode: 2, access: []}, sudo: {passwordlessUsers: []}});
});

test("the code of a new profile names what it still needs", () => {
    assert.deepEqual(problems(newNodeProfileCode), ["Name the profile.", "List a user of the group.", "List a key of the group."]);
    assert.equal(evaluateNodeProfile(newNodeProfileCode).profile, null);
});

test("what the value laws would refuse is a problem of the code", () => {
    const group = (users, keys) => `node_profile { name = "x" ssh { access { users = ${JSON.stringify(users)} authorized_keys = ${JSON.stringify(keys)} } } }`;
    assert.deepEqual(problems(group(["ubuntu"], [KEY])), []);
    assert.deepEqual(problems(group(["Ubuntu"], [KEY])), [`"Ubuntu" is not an account name.`]);
    assert.deepEqual(problems(group(["a", "a"], [KEY])), ["a is listed twice in a group."]);
    assert.deepEqual(problems(group(["a"], [`${KEY} one`, `${KEY} two`])), ["A key is listed twice in a group."]);
    assert.deepEqual(problems(group(["a"], ["AAAA"])), ["A key is one line: the type, the key, and a comment if it has one."]);
    assert.deepEqual(problems(`node_profile { name = "x" ssh { mode = "Exact" } }`), ["List a key or allow passwords, or sshd accepts no one."]);
    assert.deepEqual(problems(`node_profile { name = "x" sudo { passwordless_users = ["ALL", "ops", "ops"] } }`), [`"ALL" is not an account name.`, "ops is listed twice."]);
    assert.deepEqual(problems(`node_profile { name = "x" ssh { mode = "Open" } }`), [`"Open" is not one of "Added", "Exact".`]);
});

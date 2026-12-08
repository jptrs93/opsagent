import {evaluate} from "./evaluate.js";
import {attribute, print, raw} from "./print.js";
import {compileSchema} from "./schema.js";

export const nodeProfileTypeDefinition = `type NodeProfile root {
    id: u64
    name: string
    ssh: ?type SshServer {
        password_authentication: bool
        mode: enum SshKeysMode {
            Added
            Exact
        }
        access: []type SshAccess {
            users: []string
            authorized_keys: []type AuthorizedKey {
                key: string
                comment: string
            }
        }
    }
    sudo: ?type Sudo {
        passwordless_users: []string
    }
}
`;

let compiled = null;

export function nodeProfileSchema() {
    if (!compiled) {
        const {schema, diagnostics} = compileSchema(nodeProfileTypeDefinition);
        if (!schema) throw new Error(`NodeProfile type definition does not compile: ${diagnostics.map(item => item.message).join(" ")}`);
        compiled = schema;
    }
    return compiled;
}

export const newNodeProfileCode = `node_profile {
  name = ""

  ssh {
    password_authentication = false
    mode                    = "Added"

    access {
      users           = []
      authorized_keys = []
    }
  }
}
`;

const KEY_HINT = "A key is one line: the type, the key, and a comment if it has one.";
const ACCOUNT_NAME = /^[a-z_][a-z0-9_-]{0,31}$/;
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;

const blocksNamed = (parent, name) => (parent?.body || []).filter(item => item.kind === "block" && item.name === name);
const attributeNamed = (parent, name) => (parent?.body || []).find(item => item.kind === "attribute" && item.name === name);

function keyObject(item, report) {
    const fields = item.value.trim().split(/\s+/).filter(Boolean);
    if (fields.length < 2) report(item, KEY_HINT);
    const entry = (name, value) => ({
        kind: "attribute", name, nameToken: {type: "identifier", value: name, from: item.from, to: item.to},
        value: {kind: "string", value, from: item.from, to: item.to}, from: item.from, to: item.to,
    });
    return {kind: "object", entries: [entry("key", fields.slice(0, 2).join(" ")), entry("comment", fields.slice(2).join(" "))], from: item.from, to: item.to};
}

// The code states a key as the line of a .pub file. The type holds it as the
// type and the key, and the comment beside them.
export const nodeProfileCodeForm = {
    fromCode(ast, report) {
        const root = ast.body.find(item => item.kind === "block" && item.name === "node_profile");
        for (const ssh of blocksNamed(root, "ssh")) {
            for (const access of blocksNamed(ssh, "access")) {
                const keys = attributeNamed(access, "authorized_keys");
                if (keys?.value.kind !== "list") continue;
                keys.value = {...keys.value, items: keys.value.items.map(item => item.kind === "string" ? keyObject(item, report) : item)};
            }
        }
        return ast;
    },
    toCode(tree) {
        for (const ssh of blocksNamed(tree, "ssh")) {
            const stated = name => attributeNamed(ssh, name);
            const head = [
                stated("password_authentication") || attribute("password_authentication", {kind: "boolean", value: false}),
                stated("mode") || attribute("mode", {kind: "string", value: "Added"}),
            ];
            ssh.body = [...head, ...ssh.body.filter(item => !head.includes(item))];
            for (const access of blocksNamed(ssh, "access")) {
                const blocks = blocksNamed(access, "authorized_keys");
                if (!blocks.length) continue;
                const lines = blocks.map(item => {
                    const field = name => attributeNamed(item, name)?.value.value || "";
                    return JSON.stringify([field("key"), field("comment")].filter(Boolean).join(" "));
                });
                access.body = access.body.filter(item => !blocks.includes(item));
                access.body.push(attribute("authorized_keys", raw(`[\n${lines.map(line => `        ${line},\n`).join("")}      ]`)));
            }
        }
        return tree;
    },
};

const keyBody = key => key.trim().split(/\s+/).slice(0, 2).join(" ");

function accountRules(users, at, report, twice) {
    const seen = new Set();
    for (const user of users) {
        if (!ACCOUNT_NAME.test(user)) report(at, `${JSON.stringify(user)} is not an account name.`);
        if (seen.has(user)) report(at, twice(user));
        seen.add(user);
    }
}

// The value laws of a profile, so the editor names what a write would be
// refused for.
export function nodeProfileRules(instance, report) {
    if (!instance.name.trim()) report(instance, "Name the profile.");
    const ssh = instance.ssh;
    if (ssh) {
        for (const access of ssh.access) {
            if (!access.users.length) report(access, "List a user of the group.");
            accountRules(access.users, access, report, user => `${user} is listed twice in a group.`);
            if (!access.authorized_keys.length) report(access, "List a key of the group.");
            const bodies = access.authorized_keys.map(item => keyBody(item.key));
            if (new Set(bodies).size !== bodies.length) report(access, "A key is listed twice in a group.");
            if (access.authorized_keys.some(item => CONTROL.test(item.key) || CONTROL.test(item.comment))) report(access, KEY_HINT);
        }
        if (ssh.mode === "Exact" && !ssh.password_authentication && !ssh.access.length) {
            report(ssh, "List a key or allow passwords, or sshd accepts no one.");
        }
    }
    if (instance.sudo) accountRules(instance.sudo.passwordless_users, instance.sudo, report, user => `${user} is listed twice.`);
}

const MODES = ["", "Added", "Exact"];

const instanceOf = profile => ({
    id: Number(profile.id || 0),
    name: profile.name || "",
    ...(profile.ssh ? {ssh: {
        password_authentication: Boolean(profile.ssh.passwordAuthentication),
        mode: MODES[Number(profile.ssh.mode)] || "Added",
        access: (profile.ssh.access || []).map(access => ({
            users: [...(access.users || [])],
            authorized_keys: (access.authorizedKeys || []).map(item => ({key: item.key || "", comment: item.comment || ""})),
        })),
    }} : {}),
    ...(profile.sudo ? {sudo: {passwordless_users: [...(profile.sudo.passwordlessUsers || [])]}} : {}),
});

// profileOf is the profile a write states, without its id.
const profileOf = instance => ({
    name: instance.name.trim(),
    ssh: instance.ssh ? {
        passwordAuthentication: instance.ssh.password_authentication,
        mode: MODES.indexOf(instance.ssh.mode),
        access: instance.ssh.access.map(access => ({
            users: access.users,
            authorizedKeys: access.authorized_keys.map(item => ({key: item.key, comment: item.comment})),
        })),
    } : undefined,
    sudo: instance.sudo ? {passwordlessUsers: instance.sudo.passwordless_users} : undefined,
});

export function printNodeProfile(profile) {
    return print(nodeProfileSchema(), "NodeProfile", instanceOf(profile), {rewrite: nodeProfileCodeForm.toCode});
}

// evaluateNodeProfile reads the code of a profile: the profile a write
// states, absent while the code has a problem, and the problems.
export function evaluateNodeProfile(text) {
    const result = evaluate(nodeProfileSchema(), "NodeProfile", text, {rewrite: nodeProfileCodeForm.fromCode});
    const diagnostics = [...result.diagnostics];
    if (result.instance) {
        nodeProfileRules(result.instance, (value, message) => {
            const node = result.nodeOf(value) || result.nodeOf(result.instance);
            diagnostics.push({from: node?.from ?? 0, to: node?.to ?? 0, severity: "error", message});
        });
    }
    const failed = diagnostics.some(item => item.severity === "error");
    return {profile: result.instance && !failed ? profileOf(result.instance) : null, diagnostics};
}

// Node profiles as the Nodes page writes and shows them: the draft of the
// editor, the profile a write states from it, and what a node applied.

// The modes of the keys of an SSH section (SshKeysMode).
export const SSH_KEYS_ADDED = 1;
export const SSH_KEYS_EXACT = 2;

// keyBody is the type and the key of an OpenSSH public key line, without the
// comment, which tells two keys apart.
const keyBody = (line) => line.trim().split(/\s+/).slice(0, 2).join(" ");

// An account name as the value law states it: a lowercase letter or an
// underscore, then lowercase letters, digits, underscores or hyphens, at most
// 32 in all.
const ACCOUNT_NAME = /^[a-z_][a-z0-9_-]{0,31}$/;

// parseKeys reads one key a line: the type and the key, then a comment.
export function parseKeys(text) {
    return (text || "").split("\n").map((line) => line.trim()).filter(Boolean).map((line) => {
        const fields = line.split(/\s+/);
        return {key: fields.slice(0, 2).join(" "), comment: fields.slice(2).join(" ")};
    });
}

const keysText = (keys) => (keys || []).map((k) => [k.key, k.comment].filter(Boolean).join(" ")).join("\n");

export const newAccountDraft = () => ({user: "", keys: ""});

export const newProfileDraft = () => ({name: "", manageSsh: true, passwordAuthentication: false, mode: SSH_KEYS_ADDED, accounts: [newAccountDraft()]});

export const draftFromProfile = (profile) => ({
    name: profile.name || "",
    manageSsh: Boolean(profile.ssh),
    passwordAuthentication: Boolean(profile.ssh?.passwordAuthentication),
    mode: Number(profile.ssh?.mode || SSH_KEYS_ADDED),
    accounts: (profile.ssh?.accounts || []).map((a) => ({user: a.user, keys: keysText(a.authorizedKeys)})),
});

// An account the editor holds with neither a name nor a key is left out.
const draftAccounts = (draft) => draft.accounts.filter((a) => a.user.trim() || a.keys.trim());

// draftProfile is the profile a write states, without its id.
export const draftProfile = (draft) => ({
    name: draft.name.trim(),
    ssh: draft.manageSsh ? {
        passwordAuthentication: draft.passwordAuthentication,
        mode: draft.mode,
        accounts: draftAccounts(draft).map((a) => ({user: a.user.trim(), authorizedKeys: parseKeys(a.keys)})),
    } : undefined,
});

export function draftProblems(draft) {
    const problems = [];
    if (!draft.name.trim()) problems.push("Name the profile.");
    if (!draft.manageSsh) return problems;
    const accounts = draftAccounts(draft);
    const users = accounts.map((a) => a.user.trim());
    for (const [i, account] of accounts.entries()) {
        const user = users[i];
        if (!user) problems.push("Name each account.");
        else if (!ACCOUNT_NAME.test(user)) problems.push(`${user} is not an account name.`);
        const keys = parseKeys(account.keys);
        if (!keys.length) problems.push(`List a key for ${user || "each account"}.`);
        if (keys.some((k) => !k.key.includes(" "))) problems.push("A key line holds the type of the key and the key.");
        const bodies = keys.map((k) => keyBody(k.key));
        if (new Set(bodies).size !== bodies.length) problems.push(`A key is listed twice for ${user || "an account"}.`);
    }
    const named = users.filter(Boolean);
    if (new Set(named).size !== named.length) problems.push("An account is listed twice.");
    if (draft.mode === SSH_KEYS_EXACT && !draft.passwordAuthentication && accounts.length === 0) {
        problems.push("List a key or allow passwords, or sshd accepts no one.");
    }
    return problems;
}

// profileSummary is the SSH section of a profile in a few words.
export function profileSummary(profile) {
    const ssh = profile.ssh;
    if (!ssh) return "SSH not managed";
    const accounts = ssh.accounts || [];
    const keys = accounts.reduce((n, a) => n + (a.authorizedKeys || []).length, 0);
    const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
    const mode = Number(ssh.mode) === SSH_KEYS_EXACT ? "only these keys" : "added to own keys";
    return `${plural(accounts.length, "account")} · ${plural(keys, "key")} · ${mode} · passwords ${ssh.passwordAuthentication ? "allowed" : "off"}`;
}

// The laws a write of a profile breaks that the Nodes page names: the
// reference of a node to its profile, which a delete of a referenced profile
// breaks, and the unique name.
export const PROFILE_REFERENCED = "core.global.Node@R3.profile@9.exists";
export const PROFILE_NAME_TAKEN = "NodeProfile.node_profile_name";

// profileState is how a node stands against the profile it references,
// beside the version the state holds: state is none, applied, missing
// (applied, and accounts it lists are not on the machine), applying, failed
// or removing. The latest status of the node names the profile and the
// version it is of, and the failure of its SSH section.
export function profileState(machine, profiles) {
    const wanted = machine.profileId ? (profiles || []).find((p) => Number(p.id) === Number(machine.profileId)) : undefined;
    const applied = machine.appliedProfile;
    if (!machine.profileId) {
        if (applied) return {state: "removing", text: "removing the profile"};
        return machine.sshFailure ? {state: "failed", text: `removing the profile: ${machine.sshFailure}`} : {state: "none", text: "none"};
    }
    const name = wanted?.name || `profile #${machine.profileId}`;
    const version = Number(wanted?.version || 0);
    const same = applied && Number(applied.profileId) === Number(machine.profileId) && (!version || Number(applied.version) === version);
    if (same && machine.sshFailure) return {state: "failed", text: `${name} v${applied.version}: ${machine.sshFailure}`};
    const missing = same ? applied.sshMissingAccounts || [] : [];
    if (missing.length) return {state: "missing", text: `${name} v${applied.version}: the machine has no account ${missing.join(", ")}`};
    if (same) return {state: "applied", text: `${name} v${applied.version}`};
    return {state: "applying", text: version ? `${name} v${version}, applying` : `${name}, applying`};
}

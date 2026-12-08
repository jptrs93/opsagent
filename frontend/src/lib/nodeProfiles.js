// Node profiles as the Nodes page shows them: a profile in a few words, and
// what a node applied. The code of a profile is in dsl/nodeProfile.js.

export const SSH_KEYS_ADDED = 1;
export const SSH_KEYS_EXACT = 2;

const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;

// profileSummary is the sections of a profile in a few words.
export function profileSummary(profile) {
    const ssh = profile.ssh;
    const sudo = profile.sudo ? ` · passwordless sudo for ${plural((profile.sudo.passwordlessUsers || []).length, "account")}` : "";
    if (!ssh) return `SSH not managed${sudo}`;
    const access = ssh.access || [];
    const accounts = new Set(access.flatMap((a) => a.users || []));
    const keys = new Set(access.flatMap((a) => (a.authorizedKeys || []).map((k) => k.key)));
    const mode = Number(ssh.mode) === SSH_KEYS_EXACT ? "only these keys" : "added to own keys";
    return `${plural(accounts.size, "account")} · ${plural(keys.size, "key")} · ${mode} · passwords ${ssh.passwordAuthentication ? "allowed" : "off"}${sudo}`;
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
// version it is of, and the failure of each section.
export function profileState(machine, profiles) {
    const wanted = machine.profileId ? (profiles || []).find((p) => Number(p.id) === Number(machine.profileId)) : undefined;
    const applied = machine.appliedProfile;
    const failure = [machine.sshFailure && `SSH: ${machine.sshFailure}`, machine.sudoFailure && `sudo: ${machine.sudoFailure}`].filter(Boolean).join("; ");
    if (!machine.profileId) {
        if (applied) return {state: "removing", text: "removing the profile"};
        return failure ? {state: "failed", text: `removing the profile: ${failure}`} : {state: "none", text: "none"};
    }
    const name = wanted?.name || `profile #${machine.profileId}`;
    const version = Number(wanted?.version || 0);
    const same = applied && Number(applied.profileId) === Number(machine.profileId) && (!version || Number(applied.version) === version);
    if (same && failure) return {state: "failed", text: `${name} v${applied.version}: ${failure}`};
    const missing = same ? applied.missingAccounts || [] : [];
    if (missing.length) return {state: "missing", text: `${name} v${applied.version}: the machine has no account ${missing.join(", ")}`};
    if (same) return {state: "applied", text: `${name} v${applied.version}`};
    return {state: "applying", text: version ? `${name} v${version}, applying` : `${name}, applying`};
}

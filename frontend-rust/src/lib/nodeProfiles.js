// Node profiles as the Nodes page shows them: a profile in a few words, and
// what a node applied. The code of a profile is in dsl/nodeProfile.js.
import {reconcileFailureText} from "./reconcileFailure.js";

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
export const PROFILE_REFERENCED = "NodeProfile.delete_needs_unused";
export const PROFILE_NAME_TAKEN = "NodeProfile.node_profile_name";

// profileState is how a node stands against the profile it states, a
// shared profile at a version or a profile of its own: state is none,
// applied, missing (applied, and accounts it lists are not on the machine),
// applying or failed. A version of the node states its profile, so the
// outcome is read from the status the node stated of that version: the
// failure of each section and the accounts the machine lacks.
export function profileState(machine, profiles) {
    const failure = [machine.sshFailure && `SSH: ${reconcileFailureText("profileSsh", machine.sshFailure)}`,
        machine.sudoFailure && `sudo: ${reconcileFailureText("profileSudo", machine.sudoFailure)}`].filter(Boolean).join(" ");
    if (!machine.profileId && !machine.inlineProfile) {
        return failure ? {state: "failed", text: `removing the profile: ${failure}`} : {state: "none", text: "none"};
    }
    const shared = (profiles || []).find((p) => Number(p.id) === Number(machine.profileId));
    const name = machine.inlineProfile ? "its own profile" : `${shared?.name || `profile #${machine.profileId}`} v${machine.profileVersion}`;
    if (!machine.settled) return {state: "applying", text: `${name}, applying`};
    if (failure) return {state: "failed", text: `${name}: ${failure}`};
    const missing = machine.missingAccounts || [];
    if (missing.length) return {state: "missing", text: `${name}: the machine has no account ${missing.join(", ")}`};
    return {state: "applied", text: name};
}

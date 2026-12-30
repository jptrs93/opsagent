// Space and cluster accounts allocate IDs independently. Keep the kind with
// the ID while editing, even if the selected account is hidden from the viewer.
export const accountKey = account => `${account.spaceId ? "space" : "cluster"}/${account.id}`;

export function referenceKey(reference) {
    if (!reference) return "";
    const {spaceServiceAccountId, clusterServiceAccountId} = reference.account.value;
    if (spaceServiceAccountId) return `space/${spaceServiceAccountId}`;
    if (clusterServiceAccountId) return `cluster/${clusterServiceAccountId}`;
    throw new Error("Unknown service account reference.");
}

export function serviceAccountRef(key) {
    const [scope, id] = key.split("/");
    if (scope === "space") return {account: {value: {spaceServiceAccountId: Number(id)}}};
    if (scope === "cluster") return {account: {value: {clusterServiceAccountId: Number(id)}}};
    throw new Error("Choose a space or cluster service account.");
}

// A rollout can keep an older deployment version in use until its last
// instance finishes. Count each deployment once for each account it uses.
export function deploymentsRunningAs(rows, account) {
    const key = accountKey(account);
    const uses = row => referenceKey(row.config?.deployment?.spec?.serviceAccount) === key;
    return (rows || [])
        .filter(row => uses(row) || row.instances?.some(uses))
        .map(row => row.config.deployment.name || `deployment ${row.config.deployment.id}`)
        .sort((a, b) => a.localeCompare(b));
}

// Include disabled grants. They give no permissions but still name the account.
export function grantsOfAccount(grants, account) {
    const selector = account.spaceId ? "exactServiceAccounts" : "exactClusterServiceAccounts";
    return (grants || []).filter(grant => grant.subjects?.value?.[selector]?.serviceAccounts.includes(account.id));
}

export function nameProblem(name, accounts, selfId = 0, spaceId) {
    if (!name) return "Give the account a name.";
    if (name !== name.trim()) return "A name has no space at either end.";
    if ((accounts || []).some((a) => a.spaceId === spaceId && a.name === name && Number(a.id) !== Number(selfId))) return "Another service account has this name.";
    return "";
}

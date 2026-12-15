// What the Service accounts tab reads of a service account: the deployments
// that run as it and the grants that select it. No van and no DOM.
import {grantServiceAccountIds} from "./authz.js";

export const ACCOUNT_NAME_TAKEN = "ServiceAccount.service_account_name";
export const ACCOUNT_IN_USE = "ServiceAccount.delete_needs_unused";

// runsAs is the id of the service account a deployment row runs as, and 0
// for one that runs as none.
export const runsAs = (row) => Number(row?.config?.deployment?.spec?.serviceAccount || 0);

// deploymentsRunningAs is the deployments that run as the account, by name.
export const deploymentsRunningAs = (rows, accountId) => (rows || [])
    .filter((row) => runsAs(row) === Number(accountId))
    .map((row) => row.config.deployment.name || `deployment ${row.config.deployment.id}`)
    .sort((a, b) => a.localeCompare(b));

// grantsOfAccount is the grants that select the account, a disabled one
// included: it is held and gives nothing.
export const grantsOfAccount = (grants, accountId) =>
    (grants || []).filter((grant) => grantServiceAccountIds(grant).includes(Number(accountId)));

// nameProblem is why a name cannot be saved, or "" when it can: a name is not
// empty, has no space at either end, and is unique among the accounts the
// viewer sees.
export function nameProblem(name, accounts, selfId = 0) {
    if (!name) return "Give the account a name.";
    if (name !== name.trim()) return "A name has no space at either end.";
    if ((accounts || []).some((a) => a.name === name && Number(a.id) !== Number(selfId))) return "Another service account has this name.";
    return "";
}

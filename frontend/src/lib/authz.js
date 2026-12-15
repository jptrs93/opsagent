// Go encodes all spaces in a policy as an empty exclusion list.
export const exactSpaces = (values) => ({exactSpaces: {values: [...values]}});
export const allSpaces = () => ({allSpacesExcluding: {values: []}});
export function readSpaceSelector(sel) {
    const all = sel?.allSpacesExcluding;
    if (all) return {mode: all.values?.length ? "allExcept" : "all", values: [...(all.values || [])], argumentId: 0};
    const exact = sel?.exactSpaces;
    return {mode: exact?.values?.length ? "list" : "none", values: [...(exact?.values || [])], argumentId: 0};
}

export const grantTemplateId = record => Number(record.grant.value.template?.templateId || 0);
export const templateGrantSource = (templateId, args) => ({value: {template: {templateId, args}}});

export const CLUSTER_ADMIN_TEMPLATE_ID = 1;
const CLUSTER_ADMIN_NAME = "cluster_admin";

export function isClusterAdminGrant(grant, templatesById) {
    const templateId = grantTemplateId(grant);
    if (!templateId) return false;
    const template = templatesById?.get?.(templateId);
    if (!template) return templateId === CLUSTER_ADMIN_TEMPLATE_ID;
    return Boolean(template.builtin) && template.name === CLUSTER_ADMIN_NAME;
}

// --- the users of a grant ---------------------------------------------------------

// A grant selects either the users it lists, or every user but the ones it
// lists, or the service accounts it lists. A grant for every user selects no
// service account.
export const exactUsersSelector = (ids) => ({exactUsers: {values: [...ids].map(Number)}});
export const allUsersExcludingSelector = (ids = []) => ({allUsersExcluding: {values: [...ids].map(Number)}});
export const exactServiceAccountsSelector = (ids) => ({exactServiceAccounts: {values: [...ids].map(Number)}});

export const grantForAllUsers = (grant) => Boolean(grant?.users?.allUsersExcluding);
export const grantForServiceAccounts = (grant) => Boolean(grant?.users?.exactServiceAccounts);
export const grantUserIds = (grant) => (grant?.users?.exactUsers?.values || []).map(Number);
export const grantExcludedUserIds = (grant) => (grant?.users?.allUsersExcluding?.values || []).map(Number);
export const grantServiceAccountIds = (grant) => (grant?.users?.exactServiceAccounts?.values || []).map(Number);

export function grantSelectsUser(grant, userId) {
    const id = Number(userId || 0);
    if (!id) return false;
    return grantForAllUsers(grant) ? !grantExcludedUserIds(grant).includes(id) : grantUserIds(grant).includes(id);
}

// The grants a user holds: enabled ones that select it. A disabled grant
// gives nothing.
export const grantsHeldBy = (grants, userId) =>
    (grants || []).filter((g) => !g?.disabled && grantSelectsUser(g, userId));

// describeGrantUsers reads a grant's selector as a short phrase.
export function describeGrantUsers(grant, userName = (id) => `user ${id}`, accountName = (id) => `service account ${id}`) {
    if (grantForServiceAccounts(grant)) {
        const accounts = grantServiceAccountIds(grant);
        return accounts.length ? accounts.map(accountName).join(", ") : "nobody";
    }
    if (grantForAllUsers(grant)) {
        const excluded = grantExcludedUserIds(grant);
        return excluded.length ? `all users except ${excluded.map(userName).join(", ")}` : "all users";
    }
    const ids = grantUserIds(grant);
    return ids.length ? ids.map(userName).join(", ") : "nobody";
}

// grantRevokeBlock returns why a grant may not be taken away, or null when it
// may. `userId` names the one user it is taken from; without it the whole
// grant is deleted or disabled. Only cluster_admin is protected, in the two
// cases that lock somebody out: taking it off yourself, and taking the last
// one off the cluster. The backend guard behind this is broader: it refuses to
// remove the last enabled grant that can manage access, whatever grant
// template it came from, so a custom access-managing template does not unlock
// the last cluster_admin here. A grant of service accounts makes no cluster
// admin, so it is never protected and never counts as another one.
export function grantRevokeBlock(grant, {grants, templatesById, selfUserId, userId} = {}) {
    if (!isClusterAdminGrant(grant, templatesById) || grant?.disabled || grantForServiceAccounts(grant)) return null;
    const self = Number(selfUserId || 0);
    const losesSelf = userId ? Number(userId) === self : grantSelectsUser(grant, self);
    if (self && losesSelf) return "You cannot remove your own cluster_admin grant.";
    const whole = !userId || (!grantForAllUsers(grant) && grantUserIds(grant).length <= 1);
    if (!whole) return null;
    const others = (grants || []).filter((g) =>
        Number(g?.id || 0) !== Number(grant?.id || 0) && !g?.disabled && !grantForServiceAccounts(g) && isClusterAdminGrant(g, templatesById));
    if (!others.length) return "This is the last cluster_admin grant and cannot be removed.";
    return null;
}

// groupGrantsByUser indexes the grants that list users by each user they
// list. A grant for all users is on no row: it is everyone's.
export function groupGrantsByUser(grants) {
    const byUser = new Map();
    for (const grant of grants || []) {
        for (const userId of grantUserIds(grant)) {
            if (!byUser.has(userId)) byUser.set(userId, []);
            byUser.get(userId).push(grant);
        }
    }
    return byUser;
}

// Template IDs are allocated independently in the two series.
export const templateKey = template => template.scope + "/" + template.id;

export function grantTemplateKey(record) {
    const grant = record.terms.grant.value;
    if (grant.spaceTemplateBinding) return "space/" + grant.spaceTemplateBinding.templateId;
    if (grant.clusterGrantTemplateId) return "cluster/" + grant.clusterGrantTemplateId;
}

// Bootstrap reserves ClusterGrantTemplate 1 even for viewers who cannot read it.
export const isClusterAdminGrant = grant => grant.terms.grant.value.clusterGrantTemplateId === 1;

// --- the users of a grant ---------------------------------------------------------

// A grant selects either the users it lists, or every user but the ones it
// lists, or the service accounts it lists. A grant for every user selects no
// service account.
const subjects = grant => grant.subjects.value;
export const grantForAllUsers = grant => Boolean(subjects(grant).allUsers);
export const grantForClusterServiceAccounts = grant => Boolean(subjects(grant).exactClusterServiceAccounts);
export const grantForServiceAccounts = grant => Boolean(subjects(grant).exactServiceAccounts || grantForClusterServiceAccounts(grant));
export const grantUserIds = grant => (subjects(grant).exactUsers?.users || []).map(Number);
export const grantExcludedUserIds = grant => (subjects(grant).allUsers?.excluding || []).map(Number);
export function grantServiceAccountIds(grant) {
    const {exactServiceAccounts, exactClusterServiceAccounts} = subjects(grant);
    return ((exactServiceAccounts || exactClusterServiceAccounts)?.serviceAccounts || []).map(Number);
}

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
export function describeGrantUsers(grant, userName = (id) => `user ${id}`, accountName = (id, cluster) => `${cluster ? "cluster " : ""}service account ${id}`) {
    if (grantForServiceAccounts(grant)) {
        const accounts = grantServiceAccountIds(grant);
        return accounts.length ? accounts.map(id => accountName(id, grantForClusterServiceAccounts(grant))).join(", ") : "nobody";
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
export function grantRevokeBlock(grant, {grants, selfUserId, userId} = {}) {
    if (!isClusterAdminGrant(grant) || grant?.disabled || grantForServiceAccounts(grant)) return null;
    const self = Number(selfUserId || 0);
    const losesSelf = userId ? Number(userId) === self : grantSelectsUser(grant, self);
    if (self && losesSelf) return "You cannot remove your own cluster_admin grant.";
    const whole = !userId || (!grantForAllUsers(grant) && grantUserIds(grant).length <= 1);
    if (!whole) return null;
    const others = (grants || []).filter((g) =>
        Number(g?.id || 0) !== Number(grant?.id || 0) && !g?.disabled && !grantForServiceAccounts(g) && isClusterAdminGrant(g));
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

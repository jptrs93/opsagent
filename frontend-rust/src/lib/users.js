import {serviceAccountsS, usersMapS} from "../state/deployments.js";

// The name of the author of a write, as authorOf states one. A write that
// names no user and no service account, of a node or of the root, has
// no name.
export const authorDisplayName = (author) => {
    if (author?.spaceServiceAccount || author?.clusterServiceAccount) {
        const id = author.spaceServiceAccount || author.clusterServiceAccount;
        const local = Boolean(author.spaceServiceAccount);
        const label = local ? 'space service account' : 'cluster service account';
        const account = serviceAccountsS.val.find(a => a.id === id && Boolean(a.spaceId) === local);
        return account ? `${account.name} (${label})` : `${label} ${id}`;
    }
    if (!author?.user) return null;
    const name = usersMapS.val.get(author.user)?.name;
    if (!author.agent) return name || 'unknown';
    if (!name) return 'unknown agent';
    return name.endsWith('s') ? `${name}' agent` : `${name}'s agent`;
};

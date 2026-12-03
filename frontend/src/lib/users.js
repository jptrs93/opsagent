import {usersMapS} from "../state/deployments.js";

// The name of the author of a write, as authorOf states one. A write that
// names no user, of a node or of the root key, has no name.
export const authorDisplayName = (author) => {
    if (!author?.user) return null;
    const name = usersMapS.val.get(author.user)?.name;
    if (!author.agent) return name || 'unknown';
    if (!name) return 'unknown agent';
    return name.endsWith('s') ? `${name}' agent` : `${name}'s agent`;
};

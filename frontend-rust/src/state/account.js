// Permanent credentials come from the Account exchange. Public key IDs,
// rather than authenticator credential IDs, identify the keys to revoke.
import van from "vanjs-core";
import {api} from "../browser/index.js";
import {loginS, onLogout} from "./login.js";
import {usersMapS} from "./deployments.js";
import {USER_PROFILE} from "./tree.js";
import {update, write} from "./write.js";

export const accountS = van.state(null);
onLogout(() => { accountS.val = null; });

export async function loadAccount() {
    const view = await api.account();
    accountS.val = {
        id: Number(view.userId || 0),
        name: view.name || "",
        email: view.email || "",
        keys: view.keys || [],
        status: Number(view.status || 0),
        clusterAdmin: Boolean(view.clusterAdmin),
    };
    return accountS.val;
}

// self() merges the account view with the user entity from the stream, so
// the panel has the joined date and the status without a second request.
export function accountSelf(userId) {
    const id = Number(userId || loginS.val?.userId || 0);
    const entity = usersMapS.val.get(id);
    const view = accountS.val && accountS.val.id === id ? accountS.val : null;
    if (!entity && !view) return null;
    return {
        id,
        name: view?.name ?? entity?.name ?? "",
        createdAt: Number(entity?.createdAt || 0),
        status: Number(view?.status ?? entity?.status ?? 0),
        keys: view?.keys || [],
    };
}

export const accountActions = {
    async rename({name}) {
        await write(update(USER_PROFILE, loginS.val.userId, profile => { profile.name = name; }));
        await loadAccount();
    },
    async addKey(kind) {
        await api.registerKey({kind});
        await loadAccount();
    },
    async removeKey(id) {
        await api.revokeUserKey(id);
        await loadAccount();
    },
};

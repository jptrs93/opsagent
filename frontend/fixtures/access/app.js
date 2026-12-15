import van from "vanjs-core";
import {shell} from "../users-redesign/shell.js";
import {usersPage} from "../../src/pages/users.js";
import {accountS, accountSelf} from "../../src/state/account.js";
import {loginS} from "../../src/state/login.js";
import {serviceAccountsS, spacesS, userInvitesS, usersMapS} from "../../src/state/deployments.js";
import {changed, populate} from "./store.js";
import {accessOverlays} from "../../src/access/overlays.js";
import {initial, scaled} from "./data.js";

// `?scale=300` shows the page with that many users and a fifth as many
// deployments, kept apart from the stored sample data.
const params = new URLSearchParams(location.search);
const scale = Number(params.get("scale")) || 0;
const key = "opendeploy.access-preview.v6" + (scale ? ".scale" + scale : "");
if (location.hash === "#reset") {
    localStorage.removeItem(key);
    history.replaceState(null, "", location.pathname + location.search);
}
let data = JSON.parse(localStorage.getItem(key)) ?? scaled(initial, scale);

// No request in this preview can reach the primary. The dashboard shell
// already supplies the event stream.
const unavailable = () => { throw new Error("This action needs a connected cluster."); };
window.fetch = unavailable;
loginS.val = {token: "fixture", userId: data.viewer};
usersMapS.val = new Map(data.users.map(user => [user.id, {
    ...user, status: 1, createdAt: Date.UTC(2026, user.id % 12, 10),
}]));
accountS.val = {...usersMapS.val.get(data.viewer), clusterAdmin: true, hasPassword: true};
spacesS.val = data.spaces;
serviceAccountsS.val = data.accounts;
userInvitesS.val = data.invites.map(i => ({
    id: i.id, label: i.name, uses: i.uses, maxUses: i.limit, author: {user: data.viewer},
    expiresAt: new Date(Date.now() + 7 * 86400000), revokedAt: i.revoked ? new Date() : null,
}));
populate(data);
const access = accessOverlays(() => data, (type, row, remove) => {
    data = changed(data, type, row, remove);
    localStorage.setItem(key, JSON.stringify(data));
    populate(data);
});
const account = {
    self: accountSelf,
    actions: {rename: unavailable, changePassword: unavailable, addPasskey: unavailable, deletePasskey: unavailable},
    onManageSessions: unavailable,
};
van.add(document.body, shell(usersPage({access, account, isAdmin: () => true})));

// Direct links open an editor over the page.
switch (params.get("open")) {
    case "grant": access.editGrant({}); break;
    case "template": access.editTemplate(); break;
    case "rule": access.editTemplate(null, {addRule: true}); break;
}

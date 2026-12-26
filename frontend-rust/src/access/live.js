import van from "vanjs-core";
import {authzGrantsS, authzTemplatesS, deploymentsS, serviceAccountsS, spacesS, usersMapS} from "../state/deployments.js";
import {AUTHZ_GRANT, AUTHZ_GRANT_TEMPLATE} from "../state/tree.js";
import {create, held, remove, update, write} from "../state/write.js";
import {userUnapproved} from "../lib/userLinks.js";
import {loginS} from "../state/login.js";
import {canRotateCustodialKeys, subjectRules} from "./columns.js";
import {accessOverlays} from "./overlays.js";
import {readGrant, readTemplate, writeGrant, writeTemplate} from "./records.js";

const custodyRules = van.derive(() => {
    const userId = loginS.val?.userId;
    if (!userId) return [];
    const grants = authzGrantsS.val.map(readGrant);
    const templates = authzTemplatesS.val.map(readTemplate);
    return subjectRules({grants, templates}, "users", userId).rules.filter(r => r.kind === "custody");
});

export const canRotateCustody = spaceId => canRotateCustodialKeys(custodyRules.val, spaceId);

// Only committed stream updates change the page. Keep the version the
// editor opened so a concurrent change cannot be silently overwritten.
export function liveAccess() {
    const data = van.derive(() => ({
        spaces: spacesS.val.filter(s => s.id && !s.deleted),
        users: [...usersMapS.val].filter(([, u]) => !userUnapproved(u)).map(([id, u]) => ({id, name: u.name})),
        deployments: deploymentsS.val.map(({config: {deployment: d}}) => ({id: d.id, name: d.name, space: d.spaceId})),
        accounts: serviceAccountsS.val,
        grants: authzGrantsS.val.map(readGrant),
        templates: authzTemplatesS.val.map(t => ({...readTemplate(t), blockSeq: held(AUTHZ_GRANT_TEMPLATE, t.id)?.blockSeq})),
    }));
    return accessOverlays(() => data.val, (type, row, deleting) => {
        const kind = type === "templates" ? AUTHZ_GRANT_TEMPLATE : AUTHZ_GRANT;
        if (deleting) return write(remove(kind, row.id, row));
        const entity = type === "templates" ? writeTemplate(row) : writeGrant(row, data.val.templates);
        return write(row.id ? update(kind, row.id, () => entity, row) : create(kind, entity));
    });
}

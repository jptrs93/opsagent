// The switchable users fixture and the full application use the same
// permission vocabulary and records as the access editor.
import {initial, scaled} from "../access/data.js";
import {changed, populate as populateRecords} from "../access/store.js";
import {accessOverlays} from "../../src/access/overlays.js";
import {serviceAccountsS, spacesS, usersMapS} from "../../src/state/deployments.js";

const day = Date.parse;
const typical = () => ({
    ...initial,
    spaces: [
        {id: 1, name: "global"}, {id: 2, name: "prod"}, {id: 3, name: "staging"}, {id: 4, name: "dev"},
    ],
    users: [
        {id: 1, name: "joss", createdAt: day("2026-03-02T09:04:00Z"), status: 1},
        {id: 2, name: "alice", createdAt: day("2026-04-11T13:30:00Z"), status: 1},
        {id: 3, name: "bob", createdAt: day("2026-05-20T10:15:00Z"), status: 1},
        {id: 4, name: "priya", createdAt: day("2026-06-02T08:00:00Z"), status: 1},
        {id: 5, name: "deploy-bot", createdAt: day("2026-07-15T12:00:00Z"), status: 1},
        {id: 6, name: "sam", createdAt: day("2026-08-30T16:20:00Z"), status: 1},
    ],
});
const busy = () => scaled(typical(), 300);
const empty = () => {
    const db = typical();
    return {...db, spaces: db.spaces.slice(0, 1), users: db.users.slice(0, 1), accounts: [], deployments: [],
        templates: db.templates.filter(t => t.builtin),
        grants: db.grants.filter(g => g.builtin || g.template === 1).map(g => g.builtin ? g : {...g, subject: {type: "users", ids: [1]}})};
};

export const DATASETS = {typical, busy, empty};
let data = typical();
export function populate(key) {
    data = DATASETS[key]();
    spacesS.val = data.spaces;
    serviceAccountsS.val = data.accounts;
    usersMapS.val = new Map(data.users.map(u => [u.id, {...u, status: 1}]));
    populateRecords(data);
    return data;
}

export function mockAccess() {
    return accessOverlays(() => data, (type, row, remove) => {
        data = changed(data, type, row, remove);
        populateRecords(data);
    });
}

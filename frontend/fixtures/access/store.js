import {problem} from "../../src/access/model.js";
import {writeGrant, writeTemplate} from "../../src/access/records.js";
import {authzGrantsS, authzTemplatesS} from "../../src/state/deployments.js";

export function populate(db) {
    authzTemplatesS.val = db.templates.map(writeTemplate);
    authzGrantsS.val = db.grants.map(g => writeGrant(g, db.templates));
}

export function changed(data, type, row, remove) {
    const list = data[type];
    const next = remove ? list.filter(r => r.id !== row.id)
        : row.id ? list.map(r => r.id === row.id ? row : r)
        : [{...row, id: Math.max(0, ...list.map(r => r.id)) + 1}, ...list];
    const db = {...data, [type]: next};
    const reason = problem(db);
    if (reason) throw new Error(reason);
    return db;
}

import van from "vanjs-core";
import {rememberDeleted} from "../lib/deletedDeployment.js";
import {onLogout} from "./login.js";

export const openedDeletedS = van.state([]);

export function rememberDeletedDeployment(record) {
    openedDeletedS.val = rememberDeleted(openedDeletedS.val, record);
}

onLogout(() => { openedDeletedS.val = []; });

export const deletedScopeItems = (records = openedDeletedS.val) => records.map(record => ({config: record, instances: []}));

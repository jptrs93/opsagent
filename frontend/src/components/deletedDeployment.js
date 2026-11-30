import van from "vanjs-core";
import {formatHistoryTime} from "../lib/date.js";
import {resolveUserDisplayName} from "../lib/users.js";

const {span} = van.tags;

export const deletedTag = () => span({class: "deleted-tag", "data-testid": "deleted-tag"}, "deleted");

export function deletedLine(record) {
    const at = formatHistoryTime(new Date(Number(record?.meta?.updatedTime || 0)));
    const by = resolveUserDisplayName(Number(record?.meta?.updatedActor || 0));
    return `deleted${at ? ` ${at}` : ''}${by ? ` by ${by}` : ''}`;
}

import van from "vanjs-core";
import {formatHistoryTime} from "../lib/date.js";
import {authorDisplayName} from "../lib/users.js";

const {span} = van.tags;

export const deletedTag = () => span({class: "deleted-tag", "data-testid": "deleted-tag"}, "deleted");

export function deletedLine(record) {
    const at = formatHistoryTime(new Date(Number(record?.meta?.updatedTime || 0)));
    const by = authorDisplayName(record?.meta?.author);
    return `deleted${at ? ` ${at}` : ''}${by ? ` by ${by}` : ''}`;
}

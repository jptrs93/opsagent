import {deploymentId} from "./deployment.js";

export const DELETED_PAGE_SIZE = 25;

export function rememberDeleted(records, record) {
    const id = deploymentId(record);
    if (!id) return records;
    return [record, ...records.filter(item => deploymentId(item) !== id)];
}

export function deletedPage(total, offset, count, limit = DELETED_PAGE_SIZE) {
    const first = count > 0 ? offset + 1 : 0;
    const last = offset + count;
    return {
        label: total > 0 ? `${first}–${last} of ${total}` : '',
        hasPrevious: offset > 0,
        hasNext: last < total,
        previousOffset: Math.max(0, offset - limit),
        nextOffset: offset + limit,
    };
}

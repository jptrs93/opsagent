import {fmtSize} from "./assetExplorer.js";

// Physical length of the primary log, including its outer frames.
export function databaseSizeText(status) {
    const size = Number(status?.dbSizeBytes || 0);
    return size ? fmtSize(size) : "unknown";
}

// How many blocks of the write log the bucket does not hold yet.
export function blocksBehind(status) {
    return Math.max(0, Number(status?.localBlockSeq || 0) - Number(status?.remoteBlockSeq || 0));
}

// A sync is fresh while the last one is not older than a few uploads: the
// log moves between two uploads, so a bucket that is a block behind for a
// moment is not a backup that fell behind.
export const SYNC_FRESH_MS = 30_000;
export function syncFresh(status, now = Date.now()) {
    const at = status?.lastSyncAt ? new Date(status.lastSyncAt).getTime() : 0;
    return Boolean(status?.running) && !status?.error && now - at <= SYNC_FRESH_MS;
}

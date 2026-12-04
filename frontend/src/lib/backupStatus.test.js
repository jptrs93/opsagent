import assert from "node:assert/strict";
import {test} from "node:test";
import {blocksBehind, databaseSizeText, syncFresh} from "./backupStatus.js";

test("the database size is one number, and unknown when the status has none", () => {
    assert.equal(databaseSizeText({dbSizeBytes: 7_748_272}), "7.75 MB");
    assert.equal(databaseSizeText({dbSizeBytes: 3_204_000_000}), "3.20 GB");
    assert.equal(databaseSizeText(undefined), "unknown");
    assert.equal(databaseSizeText({configured: true}), "unknown");
});

test("the bucket is behind by the blocks it does not hold", () => {
    assert.equal(blocksBehind({localBlockSeq: 120, remoteBlockSeq: 117}), 3);
    assert.equal(blocksBehind({localBlockSeq: 120, remoteBlockSeq: 120}), 0);
    assert.equal(blocksBehind(null), 0);
});

test("a sync is fresh for thirty seconds while the replicator runs with no error", () => {
    const now = 1_800_000_000_000;
    assert.equal(syncFresh({running: true, lastSyncAt: new Date(now - 6_000)}, now), true);
    assert.equal(syncFresh({running: true, lastSyncAt: new Date(now - 31_000)}, now), false);
    assert.equal(syncFresh({running: true}, now), false);
    assert.equal(syncFresh({running: false, lastSyncAt: new Date(now)}, now), false);
    assert.equal(syncFresh({running: true, error: "upload failed", lastSyncAt: new Date(now)}, now), false);
});

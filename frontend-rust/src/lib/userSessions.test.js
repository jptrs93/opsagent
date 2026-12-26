import test from "node:test";
import assert from "node:assert/strict";
import {signingKeyExpiresAt, signingKeyStatus, summarizeUserAgent, userSessionExpiresAt, userSessionLive, userSessionStatus} from "./userSessions.js";

const now = Date.parse("2026-10-23T12:00:00Z");
const at = (iso) => new Date(iso);

test("a session is active until revoked or expired", () => {
    const live = {createdAt: new Date(now), lifetime: 48 * 3600_000, status: 1};
    assert.deepEqual(userSessionExpiresAt(live), at("2026-10-25T12:00:00Z"));
    assert.equal(userSessionStatus(live, now).label, "Active");
    assert.equal(userSessionLive(live, now), true);
    assert.equal(userSessionStatus({...live, status: 2}, now).label, "Revoked");
    assert.equal(userSessionLive({...live, status: 2}, now), false);
    assert.equal(userSessionStatus(live, now + live.lifetime).label, "Expired");
    assert.equal(userSessionLive({...live, createdAt: null}, now), false);
});

test("a signing key expires independently from any read session", () => {
    const user = {acceptedAt: new Date(now), lifetime: 12 * 3600_000, agent: false, status: 1};
    assert.equal(signingKeyStatus(user, now).label, "Active");
    assert.deepEqual(signingKeyExpiresAt(user), at("2026-10-24T00:00:00Z"));
    const pending = {...user, agent: true, lifetime: 6 * 3600_000};
    assert.equal(signingKeyStatus(pending, now).label, "Awaiting collection");
    assert.equal(signingKeyStatus(pending, now + 15 * 60_000).label, "Collection expired");
    assert.deepEqual(signingKeyExpiresAt(pending), at("2026-10-23T12:15:00Z"));
    const active = {...pending, status: 2, acceptedAt: at("2026-10-23T12:02:00Z")};
    assert.deepEqual(signingKeyExpiresAt(active), at("2026-10-23T18:02:00Z"));
    assert.equal(signingKeyStatus(active, Date.parse("2026-10-23T18:02:00Z")).label, "Expired");
});

test("a user agent reads as a browser and a system", () => {
    assert.equal(summarizeUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36"), "Chrome 140 · macOS");
    assert.equal(summarizeUserAgent(""), "Unknown device");
});

import test from "node:test";
import assert from "node:assert/strict";
import {summarizeUserAgent, userSessionLive, userSessionStatus} from "./userSessions.js";

const now = Date.parse("2026-10-23T12:00:00Z");
const at = (iso) => new Date(iso);
const none = new Date(0);

test("a session is active until revoked or expired", () => {
    const live = {expiresAt: at("2026-10-25T12:00:00Z"), revokedAt: none};
    assert.equal(userSessionStatus(live, now).label, "Active");
    assert.equal(userSessionLive(live, now), true);
    assert.equal(userSessionStatus({...live, revokedAt: at("2026-10-23T11:00:00Z")}, now).label, "Revoked");
    assert.equal(userSessionLive({...live, revokedAt: at("2026-10-23T11:00:00Z")}, now), false);
    assert.equal(userSessionStatus({...live, expiresAt: at("2026-10-23T11:59:00Z")}, now).label, "Expired");
});

test("a user agent reads as a browser and a system", () => {
    assert.equal(summarizeUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36"), "Chrome 140 · macOS");
    assert.equal(summarizeUserAgent(""), "Unknown device");
});

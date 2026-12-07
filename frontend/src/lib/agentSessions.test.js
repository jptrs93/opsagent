import assert from "node:assert/strict";
import test from "node:test";
import {
    PICKUP_TTL_MS,
    REQUEST_TTL_MS,
    STATUS,
    orderSessions,
    pickupExpired,
    requestExpired,
    sessionExpired,
    sessionLive,
    sessionPending,
    sessionStatus,
    sessionStoppable,
} from "./agentSessions.js";

const NOW = new Date("2026-08-06T12:00:00Z").getTime();
const at = (offsetHours) => new Date(NOW + offsetHours * 3600 * 1000);

const session = (id, {hoursLeft = 6, status = STATUS.APPROVED} = {}) => ({
    id,
    sessionId: `s-${id}`,
    createdAt: at(-1),
    status,
    token: {prefix: `tok${id}`, expiresAt: at(hoursLeft)},
});

const pending = (id) => ({
    id,
    sessionId: `s-${id}`,
    createdAt: at(-0.05),
    status: STATUS.PENDING,
    approvalCode: "K7M-4QP2",
    requestingAddress: "10.0.0.4",
});

test("an approved session with time left is live", () => {
    assert.equal(sessionLive(session("a"), NOW), true);
    assert.equal(sessionExpired(session("a"), NOW), false);
});

test("expiry is treated as exclusive", () => {
    const expiring = {...session("a"), token: {prefix: "tok", expiresAt: new Date(NOW)}};
    assert.equal(sessionExpired(expiring, NOW), true);
    assert.equal(sessionLive(expiring, NOW), false);
});

// A pending or uncollected session has no token yet. Reading that as "expired"
// would show every fresh request as dead on arrival.
test("a missing token is not treated as expired", () => {
    assert.equal(sessionExpired({}, NOW), false);
    assert.equal(sessionExpired({token: undefined}, NOW), false);
    assert.equal(sessionExpired({token: {prefix: "tok", expiresAt: new Date(0)}}, NOW), false);
    assert.equal(sessionPending(pending("p"), NOW), true);
});

test("status reports why a session stopped, not just that it did", () => {
    assert.equal(sessionStatus(pending("p"), NOW).label, "Awaiting approval");
    assert.equal(sessionStatus(session("a", {status: STATUS.REVOKED}), NOW).label, "Revoked");
    assert.equal(sessionStatus(session("b", {status: STATUS.REJECTED}), NOW).label, "Rejected");
    assert.equal(sessionStatus(session("c", {hoursLeft: -1}), NOW).label, "Expired");
    assert.equal(sessionStatus(session("d"), NOW).label, "Active");
});

test("an approved session with no token is waiting to be collected", () => {
    const approved = {...session("a"), token: undefined};
    assert.equal(sessionStatus(approved, NOW).label, "Approved, not collected");
    assert.equal(sessionLive(approved, NOW), true);
});

test("pending requests sort above live sessions, and dead ones sink", () => {
    const ordered = orderSessions([
        session("expired", {hoursLeft: -2}),
        session("live-newer"),
        session("revoked", {status: STATUS.REVOKED}),
        pending("request"),
        session("live-older", {hoursLeft: 3}),
    ], NOW);
    assert.deepEqual(
        ordered.map(s => s.id),
        ["request", "live-newer", "live-older", "expired", "revoked"],
    );
});

// The server returns newest-first; the partition must not disturb that, or the
// top row would stop being the session the operator just started.
test("ordering is stable within each group", () => {
    const input = [session("s1"), session("s2"), session("s3")];
    assert.deepEqual(orderSessions(input, NOW).map(s => s.id), ["s1", "s2", "s3"]);
});

test("only pending and live sessions can be stopped", () => {
    assert.equal(sessionStoppable(pending("p"), NOW), true);
    assert.equal(sessionStoppable(session("a"), NOW), true);
    assert.equal(sessionStoppable(session("b", {hoursLeft: -1}), NOW), false);
    assert.equal(sessionStoppable(session("c", {status: STATUS.REVOKED}), NOW), false);
});

test("an empty or missing list is handled", () => {
    assert.deepEqual(orderSessions([], NOW), []);
    assert.deepEqual(orderSessions(undefined, NOW), []);
});

test("a request older than its time to be approved is expired, with nothing written", () => {
    const request = {...pending("p"), createdAt: new Date(NOW - REQUEST_TTL_MS)};
    assert.equal(requestExpired(request, NOW), true);
    assert.equal(sessionPending(request, NOW), false);
    assert.equal(sessionStoppable(request, NOW), false);
    assert.equal(sessionStatus(request, NOW).label, "Expired");
    const fresh = {...pending("q"), createdAt: new Date(NOW - REQUEST_TTL_MS + 1000)};
    assert.equal(requestExpired(fresh, NOW), false);
    assert.equal(sessionPending(fresh, NOW), true);
    assert.deepEqual(orderSessions([request, session("a"), fresh], NOW).map((s) => s.id), ["q", "a", "p"]);
});

test("an approval that was not collected in time is expired", () => {
    const approved = {...session("a"), token: undefined, approvedAt: new Date(NOW - PICKUP_TTL_MS)};
    assert.equal(pickupExpired(approved, NOW), true);
    assert.equal(sessionLive(approved, NOW), false);
    assert.equal(sessionStatus(approved, NOW).label, "Expired, not collected");
    const waiting = {...approved, approvedAt: new Date(NOW - PICKUP_TTL_MS + 1000)};
    assert.equal(pickupExpired(waiting, NOW), false);
    assert.equal(sessionStatus(waiting, NOW).label, "Approved, not collected");
    assert.equal(pickupExpired({...session("b"), approvedAt: new Date(NOW - 2 * PICKUP_TTL_MS)}, NOW), false);
});

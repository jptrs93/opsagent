import assert from "node:assert/strict";
import test from "node:test";
import {
    ACME_CHALLENGE_POSTED, ACME_CHALLENGE_READY, ACME_FAILED, ACME_ISSUED, ACME_REQUESTED, ACME_TLS_ALPN_01,
    acmeHostnamesOfRoutes, acmeStatusOf, describeAcmeStatus,
} from "./acmeAttempts.js";

const NOW = new Date(2026, 11, 1, 12, 0).getTime();
const DAY = 24 * 3600 * 1000;
const nodeName = id => ({1: "ingress-a", 2: "ingress-b"})[id] || `node ${id}`;
const https = (hostname, certSource) => ({hostname, config: {value: {https: {containerPort: 8080, certSource}}}});
const issued = (id, hostname, notAfter) => ({id, hostname, attempt: 1, method: 1, initiator: 1, answeringNodes: [1], state: ACME_ISSUED,
    certificate: {secret: {secretId: 9, version: id}, notBefore: new Date(notAfter - 90 * DAY), notAfter: new Date(notAfter)}});
const describe = (attempts, hostname = "app.test") => describeAcmeStatus(acmeStatusOf(attempts, hostname), {now: NOW, nodeName});

test("the ACME hostnames of a deployment are those of its HTTPS routes with no supplied certificate", () => {
    assert.deepEqual(acmeHostnamesOfRoutes([
        https("B.test."), https("a.test", {value: {acme: {challenge: ACME_TLS_ALPN_01}}}), https("a.test"),
        https("own.test", {value: {secret: {secret: {secretId: 4, version: 1}}}}),
        {hostname: "db.test", config: {value: {tlsPassthrough: {containerPort: 5432}}}},
    ]), ["a.test", "b.test"]);
    assert.deepEqual(acmeHostnamesOfRoutes(undefined), []);
});

test("a hostname with no attempt has no certificate and no attempt", () => {
    assert.deepEqual(describe([issued(1, "other.test", NOW + DAY)]), {hostname: "app.test", text: "no certificate yet · no attempt yet", tone: "muted"});
});

test("an issued attempt states the expiry of its certificate", () => {
    const status = describe([issued(3, "app.test", new Date(2027, 1, 20).getTime())]);
    assert.deepEqual(status, {hostname: "app.test", text: "certificate valid until Feb 20, 2027", tone: "ok"});
    assert.equal(describe([issued(3, "app.test", NOW - DAY)]).tone, "attention");
    assert.match(describe([issued(3, "app.test", NOW - DAY)]).text, /^certificate expired Nov 30, 2026$/);
});

test("an open attempt states what it waits for", () => {
    const open = (state, extra = {}) => ({id: 5, hostname: "app.test", attempt: 2, method: ACME_TLS_ALPN_01, initiator: 1, answeringNodes: [1, 2], state, ...extra});
    assert.equal(describe([open(ACME_REQUESTED)]).text, "no certificate yet · attempt 2 (tls-alpn-01): ingress-a is opening an order");
    assert.equal(describe([open(ACME_CHALLENGE_POSTED, {readyReports: [{node: 1, time: new Date(NOW)}]})]).text,
        "no certificate yet · attempt 2 (tls-alpn-01): waiting for ingress-b to serve the answer");
    assert.equal(describe([open(ACME_CHALLENGE_READY)]).text, "no certificate yet · attempt 2 (tls-alpn-01): ingress-a asked the CA to validate");
});

test("a failed renewal keeps the certificate and states the reason and the next attempt", () => {
    const failed = retryAfter => ({id: 8, hostname: "app.test", attempt: 3, method: 1, initiator: 2, answeringNodes: [2], state: ACME_FAILED,
        failure: {reason: 11, retryAfter: new Date(retryAfter)}});
    const status = describe([issued(3, "app.test", new Date(2027, 0, 5).getTime()), failed(new Date(2026, 11, 1, 16, 30).getTime())]);
    assert.equal(status.tone, "attention");
    assert.equal(status.text, "certificate valid until Jan 5, 2027 · attempt 3 (http-01) failed: the CA could not validate: check that the hostname resolves to the publishing nodes and that port 80 or 443 is reachable; next attempt Dec 1, 16:30");
    assert.match(describe([failed(NOW - 1000)]).text, /^no certificate yet · attempt 3 \(http-01\) failed: the CA could not validate: .+ is reachable; next attempt due$/);
});

test("the last issued attempt and the last attempt are chosen by id", () => {
    const status = acmeStatusOf([issued(4, "app.test", NOW + DAY), issued(2, "app.test", NOW), {id: 6, hostname: "app.test", state: ACME_REQUESTED}], "app.test");
    assert.equal(status.issued.id, 4);
    assert.equal(status.last.id, 6);
});

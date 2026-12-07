import assert from "node:assert/strict";
import test from "node:test";
import {CERT_EXPIRED, CERT_HOSTNAME_NOT_COVERED, CERT_NOT_A_CERTIFICATE_AND_KEY, CERT_OK, certSecretsOf, certificateProblems} from "./certificateCheck.js";

const https = (hostname, certSource) => ({hostname, config: {value: {https: {containerPort: 8080, certSource}}}});
const secret = (secretId, version) => ({value: {secret: {secret: {secretId, version}}}});
const spec = {networking: {ingress: [
    https("a.example.com", secret(7, 2)),
    https("b.example.com", {value: {acme: {challenge: 1}}}),
    https("c.example.com"),
    {hostname: "d.example.com", config: {value: {tcp: {containerPort: 5432}}}},
    https("e.example.com", secret(9, 1)),
]}};

test("the certificate secrets of a spec are the secrets of its HTTPS routes", () => {
    assert.deepEqual(certSecretsOf(spec), [
        {secretId: 7, version: 2, hostname: "a.example.com"},
        {secretId: 9, version: 1, hostname: "e.example.com"},
    ]);
    assert.deepEqual(certSecretsOf({}), []);
});

test("a problem is a certificate its route cannot serve, and a check that fails finds none", async () => {
    const answers = {
        7: {result: CERT_HOSTNAME_NOT_COVERED, notAfter: new Date(2027, 0, 5)},
        9: {result: CERT_EXPIRED, notAfter: new Date(2026, 10, 2)},
    };
    assert.deepEqual(await certificateProblems(spec, async ({secretId}) => answers[secretId]), [
        "The certificate of a.example.com does not cover that hostname.",
        "The certificate of e.example.com expired on Nov 2, 2026.",
    ]);
    assert.deepEqual(await certificateProblems(spec, async ({secretId}) => ({result: secretId === 7 ? CERT_NOT_A_CERTIFICATE_AND_KEY : CERT_OK})), [
        "The secret of a.example.com does not hold a certificate and its key.",
    ]);
    assert.deepEqual(await certificateProblems(spec, async () => { throw new Error("forbidden"); }), []);
});

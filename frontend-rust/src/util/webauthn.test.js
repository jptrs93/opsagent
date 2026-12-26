import assert from "node:assert/strict";
import test from "node:test";
import {assertPasskey, enrollPasskey} from "./webauthn.js";

test("login is discoverable and writes select the signing credential", async t => {
    const requests = [];
    const credentialId = Uint8Array.of(7);
    const previous = Object.getOwnPropertyDescriptor(globalThis, "navigator");
    const credentials = {
        async get({publicKey}) {
            requests.push(publicKey);
            return {rawId: credentialId, response: {clientDataJSON: Uint8Array.of(1, 2)}};
        },
    };
    Object.defineProperty(globalThis, "navigator", {value: {credentials}, configurable: true});
    t.after(() => {
        if (previous) Object.defineProperty(globalThis, "navigator", previous);
        else delete globalThis.navigator;
    });

    const login = new Uint8Array(32);
    const write = new Uint8Array(48);
    await assertPasskey({challenge: login});
    const response = await assertPasskey({challenge: write, credentialId, requireUserVerification: true});
    assert.equal(requests[0].challenge, login);
    assert.equal(requests[0].allowCredentials, undefined);
    assert.equal(requests[1].challenge, write);
    assert.deepEqual(requests[1].allowCredentials, [{type: "public-key", id: credentialId}]);
    assert.equal(requests[1].userVerification, "required");
    assert.deepEqual(response.clientDataJson, Uint8Array.of(1, 2));

    await assert.rejects(assertPasskey({challenge: login, credentialId}), /challenge length/);
    await assert.rejects(assertPasskey({challenge: write}), /challenge length/);
    await assert.rejects(enrollPasskey({options: {challenge: write}}), /challenge length/);
    assert.equal(requests.length, 2);
});

test("passkey registration exports only the credential ID and ES256 public point", async t => {
    const keys = await crypto.subtle.generateKey({name: "ECDSA", namedCurve: "P-256"}, true, ["sign", "verify"]);
    const spki = await crypto.subtle.exportKey("spki", keys.publicKey);
    const raw = await crypto.subtle.exportKey("raw", keys.publicKey);
    const credentialId = Uint8Array.of(42, 99);
    const previous = Object.getOwnPropertyDescriptor(globalThis, "navigator");
    let algorithm = -7;
    const credentials = {
        async create({publicKey}) {
            assert.equal(publicKey.rp.id, "example.test");
            assert.deepEqual(publicKey.user.id, Uint8Array.of(21));
            assert.deepEqual(publicKey.pubKeyCredParams, [{type: "public-key", alg: -7}]);
            return {rawId: credentialId, response: {getPublicKey: () => spki, getPublicKeyAlgorithm: () => algorithm}};
        },
    };
    Object.defineProperty(globalThis, "navigator", {value: {credentials}, configurable: true});
    t.after(() => {
        if (previous) Object.defineProperty(globalThis, "navigator", previous);
        else delete globalThis.navigator;
    });
    const request = {
        options: {challenge: new Uint8Array(32), relyingPartyId: "example.test", requireUserVerification: true},
        userHandle: Uint8Array.of(21), userName: "test", displayName: "Test", algorithms: [-7],
        requireResidentKey: true, excludedCredentialIds: [],
    };
    assert.deepEqual(await enrollPasskey(request), {credentialId, publicKey: new Uint8Array(raw)});
    algorithm = -257;
    await assert.rejects(enrollPasskey(request), /ES256/);
});

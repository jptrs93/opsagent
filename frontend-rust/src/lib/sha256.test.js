import test from "node:test";
import assert from "node:assert/strict";
import {createHash, randomBytes} from "node:crypto";
import {newSha256, sha256Of} from "./sha256.js";

const hex = (bytes) => Buffer.from(bytes).toString("hex");
const expected = (bytes) => createHash("sha256").update(bytes).digest("hex");

test("the hash of the empty input and of a known input", async () => {
    assert.equal(hex(await sha256Of(new Uint8Array(0))), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert.equal(hex(await sha256Of(new TextEncoder().encode("abc"))), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
});

test("every length around the block and the padding boundaries", async () => {
    for (const n of [1, 54, 55, 56, 57, 63, 64, 65, 119, 120, 121, 127, 128, 129, 1000, 65536, 65537]) {
        const bytes = new Uint8Array(randomBytes(n));
        assert.equal(hex(await sha256Of(bytes)), expected(bytes), `length ${n}`);
    }
});

test("bytes given in parts hash as the bytes given whole", () => {
    const bytes = new Uint8Array(randomBytes(5000));
    for (const sizes of [[1], [63, 1, 64, 65], [7, 500, 3], [64], [4096]]) {
        const hash = newSha256();
        let at = 0;
        for (let i = 0; at < bytes.length; i++) {
            const size = sizes[i % sizes.length];
            hash.update(bytes.subarray(at, at + size));
            at += size;
        }
        assert.equal(hex(hash.digest()), expected(bytes), `parts of ${sizes}`);
    }
});

test("a blob is hashed as a stream", async () => {
    const bytes = new Uint8Array(randomBytes(300_000));
    assert.equal(hex(await sha256Of(new Blob([bytes.subarray(0, 100_001), bytes.subarray(100_001)]))), expected(bytes));
});

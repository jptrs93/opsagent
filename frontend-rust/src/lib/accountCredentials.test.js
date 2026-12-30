import assert from "node:assert/strict";
import test from "node:test";
import {canRemoveKey, confirmPhrase, keyName, normalizePhrase} from "./accountCredentials.js";

test("confirmation requires every generated word in its original position", () => {
    const words = Array.from({length: 12}, (_, i) => "word" + i);
    const phrase = words.join(" ");
    const pasted = "    " + words.join("\n ").toUpperCase() + " ";
    assert.equal(normalizePhrase(pasted), phrase);
    assert.equal(confirmPhrase(phrase, pasted), true);
    for (const other of [phrase + " word12", words.slice(1).join(" "), words.reverse().join(" "), ""]) {
        assert.equal(confirmPhrase(phrase, other), false);
    }
    assert.equal(confirmPhrase("", ""), false);
});

test("all permanent key types preserve access, and the final one cannot be revoked", () => {
    const keys = ["ed25519", "passkey", "p256"].map((kind, i) => ({kind, id: i + 1}));
    for (const key of keys) {
        assert.ok(!canRemoveKey([key], key.id));
        assert.ok(canRemoveKey(keys, key.id));
        assert.match(keyName(key), new RegExp("#" + key.id));
    }
    assert.ok(!canRemoveKey(keys, 99));
    assert.equal(keyName({...keys[0], label: "Backup"}), "Backup");
});

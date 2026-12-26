import test from "node:test";
import assert from "node:assert/strict";
import {
    inviteStatus, inviteUses, linkUrl, linkUses, recoveryStatus, userLocked, userRecovering, userRejected, userUnapproved,
} from "./userLinks.js";

const now = Date.parse("2026-12-03T12:00:00Z");
const at = (iso) => new Date(iso);

test("a user is locked until approved, after an invite or a recovery", () => {
    assert.deepEqual([1, 2, 3, 4].map((status) => userLocked({status})), [false, true, true, false]);
    assert.deepEqual([1, 2, 3, 4].map((status) => userRejected({status})), [false, false, false, true]);
    assert.equal(userUnapproved({status: 2}), true);
    assert.equal(userRecovering({status: 3}), true);
    assert.equal(userLocked(undefined), false);
});

test("an invite is open until revoked, expired, or used up", () => {
    const invite = {uses: 1, expiresAt: at("2026-12-10T12:00:00Z"), status: 1};
    assert.deepEqual([inviteStatus(invite, now).label, inviteStatus(invite, now).open], ["Open", true]);
    assert.equal(inviteStatus({...invite, maxUses: 2}, now).label, "Open");
    assert.equal(inviteStatus({...invite, maxUses: 1}, now).label, "Used up");
    assert.equal(inviteStatus({...invite, expiresAt: at("2026-12-03T11:00:00Z")}, now).label, "Expired");
    assert.equal(inviteStatus({...invite, status: 2}, now).label, "Revoked");
    assert.equal(inviteUses(invite), "1");
    assert.equal(inviteUses({...invite, maxUses: 5}), "1 of 5");
});

test("a recovery link is followed once", () => {
    const recovery = {expiresAt: at("2026-12-10T12:00:00Z"), status: 1};
    assert.deepEqual([recoveryStatus(recovery, now).label, recoveryStatus(recovery, now).open], ["Unused", true]);
    assert.equal(recoveryStatus({...recovery, status: 3}, now).label, "Used");
    assert.equal(recoveryStatus({...recovery, status: 2}, now).label, "Revoked");
    assert.equal(recoveryStatus({...recovery, expiresAt: at("2026-12-03T11:00:00Z")}, now).label, "Expired");
});

test("a signed copy keeps the private key out of the request path", () => {
    const payload = Buffer.alloc(72, 5).toString("base64url");
    const token = "signed." + payload;
    assert.equal(linkUrl("invite", token, "https://od.example"), "https://od.example/invite/signed#" + payload);
    assert.equal(linkUrl("recovery", token, "https://od.example"), "https://od.example/recover/signed#" + payload);
    for (const token of ["r_4.abc", "i_3.abc", "signed.", "signed.bad?"]) {
        assert.throws(() => linkUrl("invite", token, "https://od.example"), /Invalid signed link/);
    }
});

test("an invite states a limit of 1 to 1000", () => {
    assert.equal(linkUses(" 1000 ", "users"), 1000);
    assert.equal(linkUses(1, "users"), 1);
    for (const value of ["", "0", "1001", "1.5", "many", undefined]) assert.throws(() => linkUses(value, "users"), /number of users is a whole number from 1 to 1000/);
});

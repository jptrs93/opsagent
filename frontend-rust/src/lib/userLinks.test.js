import test from "node:test";
import assert from "node:assert/strict";
import {
    daysLeft, inviteStatus, inviteUses, linkToken, linkUrl, linkUses, recoveryStatus, recoveryToken, userInviteToken, userLocked, userRecovering, userRejected, userUnapproved,
} from "./userLinks.js";

const now = Date.parse("2026-12-03T12:00:00Z");
const at = (iso) => new Date(iso);
const none = new Date(0);

test("a user is locked until approved, after an invite or a recovery", () => {
    assert.deepEqual([1, 2, 3, 4].map((status) => userLocked({status})), [false, true, true, false]);
    assert.deepEqual([1, 2, 3, 4].map((status) => userRejected({status})), [false, false, false, true]);
    assert.equal(userUnapproved({status: 2}), true);
    assert.equal(userRecovering({status: 3}), true);
    assert.equal(userLocked(undefined), false);
});

test("an invite is open until revoked, expired, or used up", () => {
    const invite = {uses: 1, expiresAt: at("2026-12-10T12:00:00Z"), revokedAt: none};
    assert.deepEqual([inviteStatus(invite, now).label, inviteStatus(invite, now).open], ["Open", true]);
    assert.equal(inviteStatus({...invite, maxUses: 2}, now).label, "Open");
    assert.equal(inviteStatus({...invite, maxUses: 1}, now).label, "Used up");
    assert.equal(inviteStatus({...invite, expiresAt: at("2026-12-03T11:00:00Z")}, now).label, "Expired");
    assert.equal(inviteStatus({...invite, revokedAt: at("2026-12-03T11:00:00Z")}, now).label, "Revoked");
    assert.equal(inviteUses(invite), "1");
    assert.equal(inviteUses({...invite, maxUses: 5}), "1 of 5");
});

test("a recovery link is followed once", () => {
    const recovery = {expiresAt: at("2026-12-10T12:00:00Z"), revokedAt: none, redeemedAt: none};
    assert.deepEqual([recoveryStatus(recovery, now).label, recoveryStatus(recovery, now).open], ["Unused", true]);
    assert.equal(recoveryStatus({...recovery, redeemedAt: at("2026-12-03T11:00:00Z")}, now).label, "Used");
    assert.equal(recoveryStatus({...recovery, revokedAt: at("2026-12-03T11:00:00Z")}, now).label, "Revoked");
    assert.equal(recoveryStatus({...recovery, expiresAt: at("2026-12-03T11:00:00Z")}, now).label, "Expired");
});

test("a link states its page and its days", () => {
    assert.equal(linkUrl("invite", "i_3.abc", "https://od.example"), "https://od.example/invite/i_3.abc");
    assert.equal(linkUrl("recovery", "r_4.abc", "https://od.example"), "https://od.example/recover/r_4.abc");
    assert.equal(daysLeft(at("2026-12-10T12:00:00Z"), now), 7);
    assert.equal(daysLeft(at("2026-12-03T13:00:00Z"), now), 1);
});

test("the token of a link is read from the entity that holds its key", () => {
    assert.equal(userInviteToken({id: 3, linkKey: "abc"}), "i_3.abc");
    assert.equal(recoveryToken({id: 4, linkKey: "abc"}), "r_4.abc");
    assert.equal(linkToken("n_", {id: 5, linkKey: "abc"}), "n_5.abc");
    assert.equal(linkUrl("invite", userInviteToken({id: 3, linkKey: "abc"}), "https://od.example"), "https://od.example/invite/i_3.abc");
    for (const keyless of [{id: 3}, {id: 3, linkKey: ""}, undefined]) assert.equal(userInviteToken(keyless), "");
});

test("an invite states a limit of 1 to 1000", () => {
    assert.equal(linkUses(" 1000 ", "users"), 1000);
    assert.equal(linkUses(1, "users"), 1);
    for (const value of ["", "0", "1001", "1.5", "many", undefined]) assert.throws(() => linkUses(value, "users"), /number of users is a whole number from 1 to 1000/);
});

import test from "node:test";
import assert from "node:assert/strict";
import {acmeFailureReasonText, reconcileFailureText} from "./reconcileFailure.js";

const PARTS = {release: 6, proxy: 7, profileSsh: 7, profileSudo: 5, dependencies: 5};

test("a part that did not fail has no text", () => {
    for (const part of Object.keys(PARTS)) {
        assert.equal(reconcileFailureText(part, 0), '');
        assert.equal(reconcileFailureText(part, undefined), '');
        assert.equal(reconcileFailureText(part, null), '');
    }
});

test("each cause of each part reads as its own sentence", () => {
    for (const [part, count] of Object.entries(PARTS)) {
        const texts = Array.from({length: count}, (_, i) => reconcileFailureText(part, i + 1));
        assert.equal(new Set(texts).size, count, part);
        for (const text of texts) assert.match(text, /^[A-Zcsv/].+\.$/, `${part}: ${text}`);
    }
});

test("an unknown cause, and one this build does not know, point to the agent log of the node", () => {
    for (const part of Object.keys(PARTS)) {
        const unknown = reconcileFailureText(part, 1);
        assert.match(unknown, / failed\. The agent log of this node has the error\.$/);
        assert.equal(reconcileFailureText(part, 99), unknown);
    }
    assert.equal(reconcileFailureText("release", 1), "The install of the release failed. The agent log of this node has the error.");
    assert.equal(reconcileFailureText("profileSudo", 6), reconcileFailureText("profileSudo", 1));
});

test("a failure of the release says what the node could not do", () => {
    assert.match(reconcileFailureText("release", 2), /^Neither the node's release source nor the published release has this release/);
    assert.match(reconcileFailureText("release", 3), /could not download the release\. It tries again every five minutes\.$/);
    assert.match(reconcileFailureText("release", 4), /does not have the hash this release states/);
    assert.match(reconcileFailureText("release", 5), /does not run on the node, or reports another version/);
    assert.match(reconcileFailureText("release", 6), /could not write the release to its disk or make it current/);
});

test("a failure of the proxy tells the binary from the image and the crash", () => {
    for (const cause of [2, 3, 4, 5]) assert.match(reconcileFailureText("proxy", cause), /binary of the proxy release/);
    assert.equal(reconcileFailureText("proxy", 6), "The node could not prepare the image of the proxy.");
    assert.equal(reconcileFailureText("proxy", 7), "The proxy crashed. Its log is opendeploy-proxy of this node.");
});

test("a failure of a profile section names the file and what to do", () => {
    assert.equal(reconcileFailureText("profileSsh", 2), "The machine has no /etc/ssh/sshd_config. Install the OpenSSH server.");
    assert.equal(reconcileFailureText("profileSsh", 3), "/etc/ssh/sshd_config has no Include of /etc/ssh/sshd_config.d.");
    assert.match(reconcileFailureText("profileSsh", 4), /could not write its files under \/etc\/ssh/);
    assert.match(reconcileFailureText("profileSsh", 5), /^sshd refuses its configuration with the profile in place\. The machine keeps/);
    assert.match(reconcileFailureText("profileSsh", 6), /AuthorizedKeysCommand before the profile\. .+ use the mode Added\.$/);
    assert.equal(reconcileFailureText("profileSsh", 7), "sshd could not be reloaded.");
    assert.equal(reconcileFailureText("profileSudo", 2), "The machine has no /etc/sudoers. Install sudo.");
    assert.equal(reconcileFailureText("profileSudo", 3), "/etc/sudoers has no includedir of /etc/sudoers.d.");
    assert.equal(reconcileFailureText("profileSudo", 4), "The node could not write /etc/sudoers.d/zz-opendeploy.");
    assert.equal(reconcileFailureText("profileSudo", 5), "visudo refuses the file of the profile.");
});

test("a failure of the dependencies names the runtime", () => {
    assert.match(reconcileFailureText("dependencies", 2), /could not download containerd or runc\. It tries again every minute\.$/);
    assert.match(reconcileFailureText("dependencies", 3), /does not have the pinned hash/);
    assert.match(reconcileFailureText("dependencies", 4), /could not write the container runtime to its disk/);
    assert.match(reconcileFailureText("dependencies", 5), /^containerd did not start\. See opendeploy-containerd\.service/);
});

test("the reason of a failed ACME attempt continues a line", () => {
    assert.equal(acmeFailureReasonText(0), '');
    assert.equal(acmeFailureReasonText(undefined), '');
    const texts = Array.from({length: 11}, (_, i) => acmeFailureReasonText(i + 1));
    assert.equal(new Set(texts).size, 11);
    for (const text of texts) assert.match(text, /^[a-z].*[^.]$/);
    assert.equal(acmeFailureReasonText(1), "the agent log of the node that ran the order has the error");
    assert.equal(acmeFailureReasonText(99), acmeFailureReasonText(1));
    assert.equal(acmeFailureReasonText(2), "no ingress claims the hostname any more");
    assert.equal(acmeFailureReasonText(3), "the method or the publishing node changed");
    assert.equal(acmeFailureReasonText(4), "the attempt ran past its deadline");
    assert.equal(acmeFailureReasonText(5), "the node that ran the order lost its connection");
    assert.equal(acmeFailureReasonText(6), "the node restarted during the order");
    assert.equal(acmeFailureReasonText(7), "the node could not reach the CA");
    assert.equal(acmeFailureReasonText(8), "the CA's rate limit is reached");
    assert.equal(acmeFailureReasonText(9), "the CA refused the order");
    assert.equal(acmeFailureReasonText(10), "the CA offers no challenge of this method");
    assert.match(acmeFailureReasonText(11), /^the CA could not validate: check that the hostname resolves to the publishing nodes/);
});

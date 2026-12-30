import test from "node:test";
import assert from "node:assert/strict";
import {allocationProblem, canonicalDomain, overlaps, parseDomains, patternCovers} from "./domainPolicies.js";

test("domain allocations are canonical, sorted and unique", () => {
    assert.deepEqual(parseDomains(" Bee.com, *.Example.ORG.\nBEE.COM. x..org"),
        {domains: ["*.example.org", "bee.com"], invalid: ["x..org"]});
    for (const bad of ["*", "a.*.org", "https://a.org", "-a.org", "a-.org", "a".repeat(64)]) {
        assert.equal(canonicalDomain(bad), null);
    }
});

test("wildcards cover descendants but exclude the suffix", () => {
    assert.ok(patternCovers("*.app.org", "a.b.app.org"));
    assert.ok(!patternCovers("*.app.org", "app.org"));
    assert.ok(!patternCovers("*.app.org", "anapp.org"));
    assert.ok(overlaps("*.app.org", "*.a.app.org"));
    assert.ok(overlaps("*.app.org", "*.org"));
});

test("reject overlapping patterns held by a different space", () => {
    const allocations = [{spaceId: 2, domains: ["*.app.org", "other.org"]}];
    const issue = text => allocationProblem(3, parseDomains(text), allocations);
    assert.ok(issue("one.app.org"));
    assert.ok(issue("*.sub.app.org"));
    assert.ok(issue("*.org"));
    assert.ok(issue("other.org"));
    assert.equal(issue("app.org"), "");
    assert.equal(allocationProblem(2, parseDomains("app.app.org"), allocations), "");
});

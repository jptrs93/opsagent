import assert from "node:assert/strict";
import test from "node:test";
import {
    ENTITY_TYPES,
    VERBS,
    allExcludingSelector,
    allowEffect,
    argumentBinding,
    argumentSelector,
    denyEffect,
    entityRef,
    exactSelector,
    ruleGrantSource,
    templateGrantSource,
    templateSelector,
} from "./authz.js";
import {
    APPLICABLE,
    PAIR_GLOSS,
    SPACE_APPLICABLE,
    SYSTEM_APPLICABLE,
    explainMatrix,
    grantSubject,
    mergeGrid,
    notApplicableReason,
    resolveSelector,
    ruleDefinition,
} from "./authzExplain.js";

const V = Object.fromEntries(VERBS.map((v) => [v.name, v.id]));
const E = Object.fromEntries(ENTITY_TYPES.map((e) => [e.name, e.id]));

// Position builders take the position kind when the rule is assembled, so a
// test reads in grammar order without repeating the kind.
const all = () => (kind) => allExcludingSelector(kind);
const allExcept = (...ids) => (kind) => allExcludingSelector(kind, ids);
const list = (...ids) => (kind) => exactSelector(kind, ids);
const arg = (id) => () => argumentSelector(id);
const rule = (permissions, spaces, entityTypes, entityRefs, extra = {}) => ({
    effect: extra.deny ? denyEffect(extra.delegatedOnly) : allowEffect(extra.delegationAllowed),
    selector: {
        permissions: permissions("permissions"),
        spaces: spaces("spaces"),
        entityTypes: entityTypes("entityTypes"),
        entityRefs: entityRefs("entityRefs"),
    },
});
const ref = (id) => entityRef("deployment", id);

const SPACES = [{id: 0, name: "_system"}, {id: 1, name: "global"}, {id: 2, name: "prod"}, {id: 3, name: "staging"}];
const spaceNames = new Map(SPACES.map((s) => [s.id, s.name]));
const opts = {spaceNames, spaces: SPACES};

const tabKeys = (m) => m.tabs.map((t) => t.key);
const tab = (m, key) => m.tabs.find((t) => t.key === key);
const cellsOf = (t) => mergeGrid(t.grid).cells;

test("every applicable pair has a gloss and every gloss names an applicable pair", () => {
    const applicable = new Set();
    for (const [type, verbs] of Object.entries(APPLICABLE)) for (const verb of verbs) applicable.add(`${type}:${verb}`);
    for (const key of applicable) assert.ok(PAIR_GLOSS[key], `${key} has no gloss`);
    for (const key of Object.keys(PAIR_GLOSS)) assert.ok(applicable.has(key), `${key} is glossed but never checked`);
});

test("the system and space tables partition the applicable pairs", () => {
    for (const [type, verbs] of Object.entries(APPLICABLE)) {
        const checked = new Set([...(SYSTEM_APPLICABLE[type] || []), ...(SPACE_APPLICABLE[type] || [])]);
        assert.deepEqual([...checked].sort(), [...verbs].sort(), `${type} is checked somewhere for each verb`);
    }
    for (const [type, verbs] of Object.entries(SYSTEM_APPLICABLE)) for (const verb of verbs) assert.ok(APPLICABLE[type].includes(verb), `${type}:${verb}`);
    for (const [type, verbs] of Object.entries(SPACE_APPLICABLE)) for (const verb of verbs) assert.ok(APPLICABLE[type].includes(verb), `${type}:${verb}`);
});

test("the logs of the agent and the proxy of a node are read by view_logs on the node", () => {
    assert.ok(APPLICABLE.node.includes("view_logs"));
    assert.ok(SYSTEM_APPLICABLE.node.includes("view_logs"));
    assert.ok(!SYSTEM_APPLICABLE.deployment);
    assert.equal(notApplicableReason("view_logs", "cluster"), "view_logs applies to deployments and nodes only");
});

test("resolveSelector reads each mode and marks the universe tokens", () => {
    const names = (v) => VERBS.find((x) => x.id === Number(v))?.name;
    const universe = VERBS;
    const P = (build) => build("permissions");
    assert.equal(resolveSelector(P(all()), "permissions", {names, universe}).mode, "all");
    assert.ok(resolveSelector(P(all()), "permissions", {names, universe}).tokens.every((t) => t.state === "on"));

    const except = resolveSelector(P(allExcept(V.reveal)), "permissions", {names, universe});
    assert.equal(except.mode, "allExcept");
    assert.equal(except.tokens.find((t) => t.name === "reveal").state, "excluded");
    assert.equal(except.tokens.find((t) => t.name === "view").state, "on");

    const listed = resolveSelector(P(list(V.view)), "permissions", {names, universe});
    assert.equal(listed.mode, "list");
    assert.equal(listed.tokens.find((t) => t.name === "view").state, "on");
    assert.equal(listed.tokens.find((t) => t.name === "create").state, "off");

    const open = resolveSelector(P(arg(4)), "permissions", {names, universe, argNames: new Map([[4, "actions"]])});
    assert.equal(open.mode, "arg");
    assert.equal(open.arg.name, "actions");

    const bound = resolveSelector(P(arg(4)), "permissions", {names, universe, bindings: new Map([[4, [V.view]]])});
    assert.equal(bound.mode, "list");
    assert.ok(bound.bound);
    assert.deepEqual(bound.include.map((i) => i.name), ["view"]);
});

test("ruleDefinition says which sessions a rule reaches", () => {
    const sessions = (r) => { const d = ruleDefinition(r, opts); return [d.users, d.agents]; };
    assert.deepEqual(sessions(rule(all(), all(), all(), all())), [true, false]);
    assert.deepEqual(sessions(rule(all(), all(), all(), all(), {delegationAllowed: true})), [true, true]);
    assert.deepEqual(sessions(rule(all(), all(), all(), all(), {deny: true})), [true, true]);
    assert.deepEqual(sessions(rule(all(), all(), all(), all(), {deny: true, delegatedOnly: true})), [false, true]);
});

test("a rule over every space gets a System tab first and one Any space tab", () => {
    const m = explainMatrix([rule(all(), all(), all(), all())], opts);
    assert.equal(m.deny, false);
    assert.deepEqual(tabKeys(m), ["system", "1-2-3"]);
    assert.deepEqual(m.tabs.map((t) => t.label), ["System", "Any space"]);
    assert.ok(tab(m, "system").system);

    const system = cellsOf(tab(m, "system"));
    assert.equal(system["node:view"].state, "user");
    assert.equal(system["node:view_logs"].state, "user");
    assert.equal(system["deployment:create"]?.state ?? "na", "na");
    assert.equal(system["deployment:update"]?.state ?? "na", "na");
    assert.equal(system["secret:view"].state, "na");
    assert.equal(system["space:create"].state, "user");
    assert.equal(system["space:update"].state, "na");
    assert.equal(system["domain_policy:update"].state, "user");
    assert.equal(system["domain_policy:reveal"].state, "na");
    assert.equal(system["service_account:run_as"].state, "user");
    assert.equal(system["service_account:reveal"].state, "na");
    assert.deepEqual(tab(m, "system").grid.types.map((t) => t.name), ["space", "node", "cluster", "user", "access", "domain_policy", "service_account"]);

    const any = cellsOf(tab(m, "1-2-3"));
    assert.equal(any["space:create"].state, "na");
    assert.equal(any["deployment:create"].state, "user");
    assert.equal(any["node:view"].state, "na");
    assert.equal(any["domain_policy:view"].state, "na");
    assert.equal(notApplicableReason("view", "domain_policy"), "view domain_policy is checked in the _system space, not here");
});

test("a delegable rule reaches both sessions and a scoped one leaves the rest out", () => {
    const m = explainMatrix([rule(list(V.view, V.update), list(2), list(E.deployment), list(ref(12), ref(14)), {delegationAllowed: true})], opts);
    assert.deepEqual(tabKeys(m), ["2"]);
    assert.equal(tab(m, "2").label, "prod");
    const cells = cellsOf(tab(m, "2"));
    assert.equal(cells["deployment:view"].state, "both");
    assert.equal(cells["deployment:delete"].state, "none");
    assert.equal(cells["secret:view"].state, "none");
    assert.deepEqual(cells["deployment:view"].markers, [1]);
    assert.deepEqual(tab(m, "2").grid.legend, [{marker: 1, text: "only deployment#12, deployment#14"}]);
});

test("an open spaces argument gets its own tab and a System tab led by the argument", () => {
    const argNames = new Map([[1, "spaces"]]);
    const rules = [rule(allExcept(V.use_host_mounts, V.use_host_network, V.use_privileged_ports), arg(1), all(), all())];
    const m = explainMatrix(rules, {...opts, argNames});
    assert.deepEqual(tabKeys(m), ["argSystem", "arg"]);
    assert.deepEqual(m.tabs.map((t) => t.label), ["System", "${spaces}"]);
    assert.equal(tab(m, "argSystem").lead, "Only applies when _system is one of the ${spaces} arguments.");
    assert.equal(tab(m, "argSystem").leadArg, "spaces");
    const cells = cellsOf(tab(m, "arg"));
    assert.equal(cells["deployment:update"].state, "user");
    assert.equal(cells["deployment:use_host_mounts"].state, "none");
    assert.equal(cells["deployment:use_privileged_ports"].state, "none");
    assert.equal(cellsOf(tab(explainMatrix([rule(all(), arg(1), all(), all())], {...opts, argNames}), "arg"))["deployment:use_privileged_ports"].state, "user");

    const bound = explainMatrix(rules, {...opts, argNames, bindings: new Map([[1, [2, 3]]])});
    assert.deepEqual(tabKeys(bound), ["2-3"]);
    assert.equal(tab(bound, "2-3").label, "prod, staging");
    assert.equal(tab(bound, "2-3").subtitle, "in prod, staging");
});

test("an argument in another position shows as depending on it", () => {
    const argNames = new Map([[2, "actions"]]);
    const m = explainMatrix([rule(arg(2), list(2), list(E.deployment), all())], {...opts, argNames});
    const cells = cellsOf(tab(m, "2"));
    assert.equal(cells["deployment:view"].state, "arg");
    assert.match(cells["deployment:view"].title, /\$\{actions\}/);
});

test("an agent-only deny reaches agents and not the person", () => {
    const m = explainMatrix([rule(list(V.delete), list(2), list(E.secret, E.plain_value), all(), {deny: true, delegatedOnly: true})], opts);
    assert.equal(m.deny, true);
    assert.deepEqual(tabKeys(m), ["2"]);
    const cells = cellsOf(tab(m, "2"));
    assert.equal(cells["secret:delete"].state, "agents");
    assert.equal(cells["plain_value:delete"].state, "agents");
    assert.equal(cells["deployment:delete"].state, "none");
});

test("a rule that covers nothing gets no tabs", () => {
    assert.deepEqual(explainMatrix([rule(list(), all(), all(), all())], opts).tabs, []);
    assert.deepEqual(explainMatrix([rule(all(), list(9), all(), all())], opts).tabs, []);
});

test("a grant template's rules fold into one table per space", () => {
    const rules = [
        rule(all(), all(), all(), all()),
        rule(allExcept(V.view_logs, V.reveal), allExcept(0), allExcept(E.secret), all(), {delegationAllowed: true}),
    ];
    const m = explainMatrix(rules, opts);
    assert.deepEqual(tabKeys(m), ["system", "1-2-3"]);
    const any = cellsOf(tab(m, "1-2-3"));
    assert.equal(any["deployment:view"].state, "both");
    assert.equal(any["deployment:view_logs"].state, "user");
    assert.equal(any["secret:view"].state, "user");
    assert.equal(cellsOf(tab(m, "system"))["node:view"].state, "user");
});

test("grantSubject binds a grant of a template and names a direct rule", () => {
    const wrap = (r) => ({
        effect: r.effect,
        selector: Object.fromEntries(Object.entries(r.selector).map(([key, sel]) => [key, sel.value ? sel : templateSelector(sel)])),
    });
    const template = {
        id: 2, name: "space_admin",
        spec: {arguments: [{id: 1, name: "spaces", kind: 2}], rules: [wrap(rule(all(), arg(1), all(), all()))]},
    };
    const templatesById = new Map([[2, template]]);
    const bound = grantSubject({grant: templateGrantSource(2, [argumentBinding(1, "spaces", [2])])}, {templatesById, spaceNames, spaces: SPACES});
    assert.equal(bound.subtitle, "Grant template space_admin with ${spaces} = prod");
    assert.deepEqual([...bound.bindings.entries()], [[1, [2]]]);
    assert.equal(bound.argNames.get(1), "spaces");
    assert.equal(bound.rules.length, 1);

    const direct = grantSubject({grant: ruleGrantSource(rule(list(V.view), all(), all(), all()))}, {templatesById, spaceNames, spaces: SPACES});
    assert.equal(direct.subtitle, "A single rule granted directly, not through a grant template.");
    assert.equal(direct.rules.length, 1);

    const gone = grantSubject({grant: templateGrantSource(9, [])}, {templatesById, spaceNames, spaces: SPACES});
    assert.equal(gone.rules.length, 0);
});

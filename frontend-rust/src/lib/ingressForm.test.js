import test from "node:test";
import assert from "node:assert/strict";
import {checkIngress, ingressInstance, ingressOf, newIngressInstance} from "../dsl/ingress.js";
import {certificatePin, targetId} from "./ingress.js";
import {formInstance, ingressForm} from "./ingressForm.js";

const catalog = {spaces: [{id: 4, name: "prod"}], nodes: [{id: 2, name: "worker-1"}], deployments: [{id: 3, spaceId: 4, name: "web"}, {id: 9, spaceId: 4, name: "next"}], secrets: []};
const path = (pathPrefix, port, more = {}) => ({pathPrefix, port, stripPrefix: false, backendProtocol: "Http1", maxRequestBodyBytes: "", flushIntervalMs: "", ...more});
const blank = newIngressInstance(catalog);
const fields = {
    hostname: " WEB.EXAMPLE.org. ", deploymentId: 3, addresses: "192.0.2.8, 2001:db8::/64", kind: "https",
    certificate: "5/3", port: "", hostPort: "", routes: [path("/", "80"), path("/health", "3000")],
};
const stated = (form, base = blank) => ingressOf(formInstance(form, base));

test("a form states one ingress and retargets every path", () => {
    const first = stated(fields);
    assert.equal(first.hostname, "web.example.org");
    assert.deepEqual(certificatePin(first), {secretId: 5, version: 3});
    assert.equal(targetId(first), 3);
    const base = ingressInstance({...first, id: 1});
    const form = ingressForm(base);
    assert.deepEqual({...form, hostname: fields.hostname}, fields);
    const next = stated({...form, deploymentId: 9}, base);
    assert.deepEqual(next.config.value.https.routes.map(route => route.target), [
        {deploymentId: 9, containerPort: 80}, {deploymentId: 9, containerPort: 3000},
    ]);
    const tunnel = stated({...form, kind: "tls", port: "8443", hostPort: "443"}, base);
    assert.deepEqual(tunnel.config.value.tlsPassthrough, {hostPort: 443, target: {deploymentId: 3, containerPort: 8443}});
    assert.equal(certificatePin(tunnel), undefined);
});

test("a form clears the bits past a prefix and keeps a stated ACME challenge", () => {
    const first = stated({...fields, addresses: "10.1.2.3/16, 2001:db8::1/64", certificate: "alpn", routes: [path(" /api/ ", "80")]});
    const [v4, v6] = first.listen[0].addresses;
    assert.deepEqual([...v4.value.ipv4.address.octets], [10, 1, 0, 0]);
    assert.deepEqual([...v6.value.ipv6.address.octets], [32, 1, 13, 184, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert.equal(first.config.value.https.routes[0].pathPrefix, "/api");
    assert.equal(first.config.value.https.certSource.value.acme.challenge, 2);
    const base = ingressInstance({...first, id: 1});
    assert.deepEqual(stated({...ingressForm(base), certificate: "http"}, base).config.value.https.certSource, {value: {acme: {challenge: 1}}});
    const none = stated({...fields, certificate: "http"}, {...blank, config: {https_config: {routes: []}}});
    assert.equal(none.config.value.https.certSource, undefined);
});

test("the selectors of an ingress stand while the form leaves its addresses and its deployment", () => {
    const listen = [{node: {specific_node: {node_id: 2}}, addresses: []}, {addresses: []}];
    const base = {...formInstance(fields, blank), id: 1, listen};
    assert.equal(formInstance({...ingressForm(base), hostPort: "", routes: [path("/", "81")]}, base).listen, listen);
    assert.deepEqual(formInstance({...ingressForm(base), deploymentId: 9}, base).listen, []);
    assert.throws(() => formInstance({...ingressForm(base), addresses: "nowhere"}, base), /"nowhere" is not an address/);
});

test("a field with no number breaks a law that names it", () => {
    const problems = form => checkIngress(formInstance(form, blank), catalog).diagnostics.map(item => item.message);
    assert.deepEqual(problems({...fields, routes: [path("/", "")]}), ["container_port is a port between 1 and 65535."]);
    assert.deepEqual(problems({...fields, routes: [path("/", "80", {flushIntervalMs: "x"})]}), ["flush_interval_ms is between 1 and 4294967295."]);
    assert.deepEqual(problems({...fields, hostname: ""}), ["Enter the hostname."]);
    assert.deepEqual(problems({...fields, deploymentId: 0}), ["Name the deployment."]);
    assert.deepEqual(problems({...fields, kind: "tls", port: "443", hostPort: "80"}), ["host_port cannot be 53 or 80."]);
});

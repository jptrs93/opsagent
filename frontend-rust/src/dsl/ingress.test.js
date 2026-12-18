import test from "node:test";
import assert from "node:assert/strict";
import {evaluateIngress, ingressInstance, newIngressCode, newIngressInstance, printIngress} from "./ingress.js";
import {parseIpPrefix} from "../lib/ipaddr.js";

const catalog = {
    spaces: [{id: 1, name: "global"}, {id: 4, name: "prod"}, {id: 5, name: "test"}],
    nodes: [{id: 2, name: "worker-1"}],
    deployments: [
        {id: 7, spaceId: 4, name: "api"},
        {id: 8, spaceId: 5, name: "api"},
        {id: 9, spaceId: 4, name: "host", hostNetwork: true},
    ],
    secrets: [
        {id: 3, spaceId: 4, path: "tls/api", version: 2},
        {id: 3, spaceId: 4, path: "tls/api", version: 3},
        {id: 6, spaceId: 5, path: "tls/other", version: 1},
    ],
};

const plain = value => JSON.parse(JSON.stringify(value, (key, item) => item instanceof Uint8Array ? Array.from(item) : item));
const messages = result => result.diagnostics.map(item => item.message);
const route = (pathPrefix, containerPort, more = {}) => ({pathPrefix, target: {deploymentId: 7, containerPort}, stripPrefix: false, backendProtocol: 2, ...more});

const https = {
    id: 5,
    hostname: "api.example.org",
    listen: [{node: {value: {specific: {nodeId: 2}}}, addresses: [parseIpPrefix("203.0.113.0/24"), parseIpPrefix("2001:db8::/32")]}],
    config: {value: {https: {
        certSource: {value: {secret: {secret: {secretId: 3, version: 2}}}},
        routes: [route("/", 8080), route("/api", 9090, {stripPrefix: true, backendProtocol: 1, maxRequestBodyBytes: 1048576, flushIntervalMs: 100})],
    }}},
};
const passthrough = {id: 6, hostname: "db.example.org", listen: [], config: {value: {tlsPassthrough: {hostPort: 8443, target: {deploymentId: 7, containerPort: 5432}}}}};

test("the code of an ingress names its deployment, node and certificate, and reads back as it was", () => {
    const text = printIngress(ingressInstance(https), catalog);
    assert.match(text, /hostname = "api\.example\.org"/);
    assert.match(text, /node {6}= node\("worker-1"\)/);
    assert.match(text, /addresses = \[prefix\("203\.0\.113\.0\/24"\), prefix\("2001:db8::\/32"\)\]/);
    assert.match(text, /cert_source = secret\("prod", "tls\/api", 2\)/);
    assert.match(text, /deployment_id {2}= deployment\("prod", "api"\)/);
    const result = evaluateIngress(text, catalog);
    assert.deepEqual(messages(result), []);
    const {id, ...stated} = https;
    assert.deepEqual(plain(result.ingress), plain(stated));
});

test("a TLS passthrough reads back as it was", () => {
    const text = printIngress(ingressInstance(passthrough), catalog);
    assert.match(text, /tls_passthrough_config \{\n {6}host_port = 8443/);
    const result = evaluateIngress(text, catalog);
    assert.deepEqual(messages(result), []);
    const {id, ...stated} = passthrough;
    assert.deepEqual(plain(result.ingress), plain(stated));
});

test("a new document names the first deployment with virtual networking and waits for a hostname and a port", () => {
    const text = newIngressCode(catalog);
    assert.match(text, /deployment_id {2}= deployment\("prod", "api"\)/);
    const result = evaluateIngress(text, catalog);
    assert.deepEqual(messages(result), ["Enter the hostname.", "container_port is a port between 1 and 65535."]);
    assert.equal(result.ingress, null);
    assert.deepEqual({id: 0, ...result.instance}, newIngressInstance(catalog));
    const filled = evaluateIngress(text.replace('hostname = ""', 'hostname = "Web.Example.org."').replace("container_port = 0", "container_port = 80"), catalog);
    assert.deepEqual(messages(filled), []);
    assert.equal(filled.ingress.hostname, "web.example.org");
    assert.deepEqual(filled.ingress.config.value.https.certSource, {value: {acme: {challenge: 1}}});
    assert.match(newIngressCode({}), /deployment\("space", "name"\)/);
});

test("the laws an editor can check name what breaks", () => {
    const text = printIngress(ingressInstance(https), catalog);
    const broken = (from, to) => messages(evaluateIngress(text.replace(from, to), catalog, ingressInstance(https)));
    assert.deepEqual(broken('"api.example.org"', '"other.example.org"'), ["The hostname of an ingress does not change. Publish other.example.org as a new ingress."]);
    assert.deepEqual(broken('path_prefix = "/api"', 'path_prefix = "/"'), ['"/" is the path of two routes.']);
    assert.deepEqual(broken('path_prefix = "/api"', 'path_prefix = "/api/"'), ['path_prefix is "/" or a path such as "/api", with no trailing slash.']);
    assert.deepEqual(broken("container_port = 9090", "container_port = 70000"), ["container_port is a port between 1 and 65535."]);
    assert.deepEqual(broken('node("worker-1")', "any_node()"), ["A listener names the node of its deployment or no node."]);
    assert.deepEqual(broken('prefix("203.0.113.0/24")', 'prefix("203.0.113.7/24")'), ["A prefix holds bits past its length."]);
    assert.deepEqual(broken('secret("prod", "tls/api", 2)', 'secret("test", "tls/other")'), ["The certificate is a secret of the space of the deployment or of the global space."]);
    assert.deepEqual(broken('secret("prod", "tls/api", 2)', 'secret("prod", "tls/none")'), ['No secret at "tls/none" exists in space "prod".']);
    const moved = broken(/deployment\("prod", "api"\)/g, 'deployment("test", "api")');
    assert.ok(moved.includes("An ingress stays in the space of its first deployment."), moved.join(" "));
    const host = broken(/deployment\("prod", "api"\)/g, 'deployment("prod", "host")');
    assert.ok(host.includes("host uses host networking. An ingress needs virtual networking."), host.join(" "));
    const split = messages(evaluateIngress(text.replace('deployment("prod", "api")', 'deployment("test", "api")'), catalog));
    assert.ok(split.includes("Every route of a hostname names one deployment."), split.join(" "));
    const tls = printIngress(ingressInstance(passthrough), catalog);
    assert.deepEqual(messages(evaluateIngress(tls.replace("host_port = 8443", "host_port = 80"), catalog)), ["host_port cannot be 53 or 80."]);
});

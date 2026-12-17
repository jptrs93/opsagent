import assert from "node:assert/strict";
import {test} from "node:test";
import {deploymentDocumentToHcl, parseDeploymentHcl} from "./deploymentHcl.js";
import {parseIpPrefix} from "../lib/ipaddr.js";

const catalogs = {
    nodes: [{id: 1, name: "primary"}, {id: 2, name: "worker-2"}],
    spaces: [{id: 1, name: "global"}],
    secretRefs: [{id: 7, stableId: 2, name: "web-cert", version: 3, spaceId: 1}],
};

const prefix = text => parseIpPrefix(text);

function document(networking) {
    return {
        identity: {name: "echo", spaceId: 1},
        scheduling: {running: true, placement: {value: {dedicatedNodes: {nodes: [2]}}}},
        spec: {
            workload: {value: {container: {
                source: {value: {remoteImage: {image: "docker.io/library/nginx"}}},
                runtime: {defaultVolume: {disabled: true}},
                version: "1.27",
                upgradeStrategy: 1,
            }}},
            networking,
        },
    };
}

const containerOf = doc => doc.spec.workload.value.container;

// Inserts a network block carrying `body` ahead of the scheduling block, since
// a virtual-mode document with no routes renders no network block at all.
function withNetwork(text, body) {
    assert.match(text, /\n {2}scheduling \{/);
    return text.replace("\n  scheduling {", `\n  network {\n    ${body}\n  }\n\n  scheduling {`);
}

function roundTrip(networking) {
    const text = deploymentDocumentToHcl(document(networking), catalogs);
    const {document: parsed, diagnostics} = parseDeploymentHcl(text, catalogs);
    assert.deepEqual(diagnostics, [], text);
    return {text, networking: parsed.spec.networking};
}

test("renders and parses every ingress block kind with listen selectors", () => {
    const networking = {
        mode: 1,
        portForwarding: [
            {protocol: 1, hostPort: 5432, containerPort: 5432, ipFilter: [{mode: 1, prefix: prefix("198.51.100.0/24")}, {mode: 2, prefix: prefix("198.51.100.7")}]},
            {protocol: 2, hostPort: 6000, containerPort: 5000},
        ],
        ingress: [
            {
                hostname: "api.example.test",
                config: {value: {https: {containerPort: 5001, backendProtocol: 2, flushIntervalMs: 1, certSource: {value: {acme: {challenge: 1}}}}}},
                listen: [{node: {value: {specific: {nodeId: 2}}}, addresses: [prefix("203.0.113.10")]}],
            },
            {
                hostname: "app.example.test",
                config: {value: {https: {
                    containerPort: 5000, pathPrefix: "/api", stripPrefix: true, backendProtocol: 1,
                    maxRequestBodyBytes: 20000000, certSource: {value: {secret: {secret: {secretId: 2, version: 3}}}},
                }}},
                listen: [{addresses: [prefix("0.0.0.0/0")]}, {addresses: [prefix("2001:db8::10"), prefix("203.0.113.0/24")]}],
            },
            {
                hostname: "db.example.test",
                config: {value: {tlsPassthrough: {hostPort: 5433, containerPort: 5432}}},
                listen: [{addresses: [prefix("::/0")]}],
            },
            {hostname: "raw.example.test", config: {value: {tlsPassthrough: {containerPort: 8443}}}},
        ],
    };
    const {text, networking: parsed} = roundTrip(networking);
    assert.match(text, /ingress \{\n {6}port_forward \{\n {8}protocol = "tcp"\n {8}container_port = 5432\n {8}allow = \["198\.51\.100\.0\/24"\]\n {8}deny = \["198\.51\.100\.7"\]\n {6}\}/);
    assert.match(text, /https \{\n {8}hostname = "api\.example\.test"\n {8}container_port = 5001\n {8}flush_interval_ms = 1\n {8}cert = acme\(\)\n {8}listen \{\n {10}node = node\("worker-2"\)\n {10}address = "203\.0\.113\.10"\n {8}\}/);
    assert.match(text, /address = ipv4\(\)/);
    assert.match(text, /address = \["2001:db8::10", "203\.0\.113\.0\/24"\]/);
    assert.match(text, /tls_passthrough \{\n {8}hostname = "db\.example\.test"\n {8}container_port = 5432\n {8}host_port = 5433\n {8}listen \{\n {10}address = ipv6\(\)/);
    assert.doesNotMatch(text, /host_port = 8443/, "the default passthrough host port is omitted");
    assert.doesNotMatch(text, /container_port = 5001\n {8}backend = /, "the http1 default is omitted");
    assert.match(text, /backend = "h2c"/);
    assert.doesNotMatch(text, /https\(|tls_passthrough\(|port_forward\(/, "the call form is gone");
    assert.deepEqual(parsed, networking);
});

test("a stored listener on any node renders and is refused when parsed", () => {
    const listen = [{node: {value: {any: {}}}}];
    const text = deploymentDocumentToHcl(document({mode: 1, ingress: [{hostname: "a.example.test", config: {value: {https: {containerPort: 80, backendProtocol: 1}}}, listen}]}), catalogs);
    assert.match(text, /node = any_node\(\)/);
    const {diagnostics} = parseDeploymentHcl(text, catalogs);
    assert.deepEqual(diagnostics.map((d) => d.message), ['An ingress cannot listen on any node. Use scheduled_node() or node("name").']);
});

test("omits the network block for virtual mode with no routes and defaults host ports", () => {
    const {text, networking} = roundTrip({mode: 1});
    assert.doesNotMatch(text, /network|ingress/, "virtual mode is the default and renders nothing");
    assert.deepEqual(networking, {mode: 1});
    const {text: forwardedText} = roundTrip({mode: 1, portForwarding: [{protocol: 1, hostPort: 8080, containerPort: 8080}]});
    assert.match(forwardedText, /network \{\n {4}ingress \{/, "routes render without a mode attribute");
    assert.doesNotMatch(forwardedText, /mode = /);
    const {networking: forwarded} = roundTrip({mode: 1, portForwarding: [{protocol: 1, hostPort: 8080, containerPort: 8080}]});
    assert.deepEqual(forwarded, {mode: 1, portForwarding: [{protocol: 1, hostPort: 8080, containerPort: 8080}]});
});

test("listen block defaults to the scheduled node and any address", () => {
    const source = withNetwork(deploymentDocumentToHcl(document({mode: 1}), catalogs), `ingress {
      https {
        hostname = "api.example.test"
        container_port = 8080
        listen {}
        listen { node = scheduled_node() }
        listen { address = any_address() }
      }
    }`);
    const {document: parsed, diagnostics} = parseDeploymentHcl(source, catalogs);
    assert.deepEqual(diagnostics, []);
    assert.deepEqual(parsed.spec.networking.ingress[0].listen, [{}, {}, {}]);
    assert.deepEqual(parsed.spec.networking.ingress[0].config, {value: {https: {containerPort: 8080, backendProtocol: 2}}});
});

test("rejects host_port on https, the call form, and bad selectors", () => {
    const base = deploymentDocumentToHcl(document({mode: 1}), catalogs);
    const cases = [
        [`ingress {\n      https {\n        hostname = "a.example"\n        container_port = 80\n        host_port = 8443\n      }\n    }`,
            /https is always published on 443; host_port is not configurable/],
        ['ingress = [https("a.example", 80)]', /Ingress routes are declared as blocks/],
        [`ingress {\n      https {\n        hostname = "a.example"\n        container_port = 80\n        listen { node = "primary" }\n      }\n    }`,
            /listen node must be scheduled_node\(\) or node\("name"\)/],
        [`ingress {\n      https {\n        hostname = "a.example"\n        container_port = 80\n        listen { node = any_node() }\n      }\n    }`,
            /An ingress cannot listen on any node/],
        [`ingress {\n      https {\n        hostname = "a.example"\n        container_port = 80\n        listen { node = node("nope") }\n      }\n    }`,
            /No node named "nope" exists/],
        [`ingress {\n      https {\n        hostname = "a.example"\n        container_port = 80\n        listen { node = node("primary") }\n      }\n    }`,
            /Ingress is served by the deployment's own node/],
        [`ingress {\n      https {\n        hostname = "a.example"\n        container_port = 80\n        listen { address = "example.com" }\n      }\n    }`,
            /listen address entries must be quoted IP addresses or CIDR prefixes/],
        [`ingress {\n      https {\n        hostname = "a.example"\n        container_port = 80\n        flush_interval_ms = -1\n      }\n    }`,
            /flush_interval_ms must be an integer from 1 to 60000/],
        [`ingress {\n      tls_passthrough {\n        container_port = 80\n      }\n    }`, /Required attribute hostname is missing/],
        [`ingress {\n      port_forward {\n        protocol = "sctp"\n        container_port = 80\n      }\n    }`, /Port-forward protocol must be "tcp" or "udp"/],
        [`ingress {\n      port_forward {\n        protocol = "tcp"\n        container_port = 80\n        allow = ["300.0.0.1"]\n      }\n    }`, /Port-forward allow entries must be quoted IP addresses or CIDR prefixes/],
        [`ingress {\n      https {\n        hostname = "a.example"\n        container_port = 80\n      }\n      https {\n        hostname = "b.example"\n        container_port = 80\n      }\n    }`, null],
    ];
    for (const [snippet, expected] of cases) {
        const source = withNetwork(base, snippet);
        const {diagnostics} = parseDeploymentHcl(source, catalogs);
        if (expected === null) {
            assert.deepEqual(diagnostics, [], snippet);
            continue;
        }
        assert.ok(diagnostics.some(item => expected.test(item.message)), `${snippet}\n${JSON.stringify(diagnostics)}`);
    }
});

test("the acme cert carries its challenge method as an optional argument", () => {
    const acmeNetworking = acme => ({mode: 1, ingress: [{hostname: "api.example.test", config: {value: {https: {containerPort: 8080, backendProtocol: 2, certSource: {value: {acme}}}}}}]});
    const acmeOf = networking => networking.ingress[0].config.value.https.certSource.value.acme;

    const http = roundTrip(acmeNetworking({challenge: 1}));
    assert.match(http.text, /\n {8}cert = acme\(\)\n/);
    assert.deepEqual(http.networking, acmeNetworking({challenge: 1}));

    const alpn = roundTrip(acmeNetworking({challenge: 2}));
    assert.match(alpn.text, /\n {8}cert = acme\("tls-alpn-01"\)\n/);
    assert.deepEqual(alpn.networking, acmeNetworking({challenge: 2}));

    for (const unspecified of [{}, {challenge: 0}]) {
        const {text, networking} = roundTrip(acmeNetworking(unspecified));
        assert.match(text, /\n {8}cert = acme\(\)\n/);
        assert.deepEqual(acmeOf(networking), {challenge: 1});
    }

    const base = deploymentDocumentToHcl(document({mode: 1}), catalogs);
    const route = cert => withNetwork(base, `ingress {\n      https {\n        hostname = "api.example.test"\n        container_port = 8080\n        cert = ${cert}\n      }\n    }`);
    for (const [cert, challenge, rendered] of [
        ["acme()", 1, "acme()"],
        ['acme("http-01")', 1, "acme()"],
        ['acme("tls-alpn-01")', 2, 'acme("tls-alpn-01")'],
    ]) {
        const {document: parsed, diagnostics} = parseDeploymentHcl(route(cert), catalogs);
        assert.deepEqual(diagnostics, [], cert);
        assert.deepEqual(acmeOf(parsed.spec.networking), {challenge}, cert);
        assert.ok(deploymentDocumentToHcl(parsed, catalogs).includes(`\n        cert = ${rendered}\n`), cert);
    }

    for (const cert of ['acme("dns-01")', 'acme("TLS-ALPN-01")', 'acme("")', "acme(2)", 'acme(["tls-alpn-01"])', 'acme("tls-alpn-01", "http-01")', 'acme("http-01", 1)']) {
        const {diagnostics} = parseDeploymentHcl(route(cert), catalogs);
        assert.deepEqual(diagnostics.map(item => item.message), ['HTTPS cert acme() takes one optional method: "http-01" or "tls-alpn-01".'], cert);
    }
    for (const cert of ['"acme"', 'letsencrypt("tls-alpn-01")']) {
        const {diagnostics} = parseDeploymentHcl(route(cert), catalogs);
        assert.deepEqual(diagnostics.map(item => item.message), ['HTTPS cert must be acme([method]) or secret("space", "folder/name"[, version]).'], cert);
    }
});

test("renders identity, source version, and scheduling in their blocks and round-trips both source kinds", () => {
    const nix = document({mode: 2});
    containerOf(nix).source = {value: {nixImageBuild: {repo: "github.com/acme/app", flake: "app/flake.nix"}}};
    containerOf(nix).version = "fb22005268a6fbf0f66008e52887c9b423646b57";
    const nixText = deploymentDocumentToHcl(nix, catalogs);
    assert.match(nixText, /^deployment \{\n {2}name = "echo"\n {2}space = space\("global"\)\n\n {2}container \{/);
    assert.match(nixText, /nix_image_build \{\n {8}repo = "github\.com\/acme\/app"\n {8}flake = "app\/flake\.nix"\n {8}version = "fb22005268a6fbf0f66008e52887c9b423646b57"\n {6}\}/);
    assert.match(nixText, /network \{\n {4}mode = "host"\n {2}\}\n\n {2}scheduling \{\n {4}running = true\n {4}dedicated_nodes \{\n {6}nodes = \[node\("worker-2"\)\]\n {4}\}\n {2}\}\n\}\n$/);
    assert.doesNotMatch(nixText, /\n {2}node = |\n {2}desired_running = |\n {4}version = /);
    const nixParsed = parseDeploymentHcl(nixText, catalogs);
    assert.deepEqual(nixParsed.diagnostics, []);
    assert.deepEqual(nixParsed.document, nix);

    const image = document({mode: 2});
    const imageText = deploymentDocumentToHcl(image, catalogs);
    assert.match(imageText, /remote_image \{\n {8}image = "docker\.io\/library\/nginx:1\.27"\n {6}\}/);
    assert.doesNotMatch(imageText, /version = /);
    const imageParsed = parseDeploymentHcl(imageText, catalogs);
    assert.deepEqual(imageParsed.diagnostics, []);
    assert.deepEqual(imageParsed.document, image);
});

test("points the previous root node, desired_running, container version, and source block names at their new homes", () => {
    const text = deploymentDocumentToHcl(document({mode: 2}), catalogs)
        .replace(/\n {2}scheduling \{[\s\S]*?\n {2}\}\n/, "\n  node = node(\"worker-2\")\n  desired_running = true\n")
        .replace(/\n {2}\}\n\n {2}network/, "\n    version = \"1.27\"\n  }\n\n  network");
    const {document: parsed, diagnostics} = parseDeploymentHcl(text, catalogs);
    assert.equal(parsed, null);
    const messages = diagnostics.map(item => item.message);
    assert.equal(messages.filter(message => /live in the scheduling block/.test(message)).length, 2, messages.join("\n"));
    assert.equal(messages.filter(message => /version is declared inside the source block/.test(message)).length, 1, messages.join("\n"));
    assert.ok(!messages.some(message => /is not valid in/.test(message)), messages.join("\n"));

    for (const [oldName, newName] of [["container_image", "remote_image"], ["nix_docker_build", "nix_image_build"]]) {
        const renamed = deploymentDocumentToHcl(document({mode: 2}), catalogs).replace("remote_image {", `${oldName} {`);
        const old = parseDeploymentHcl(renamed, catalogs);
        assert.equal(old.document, null);
        const oldMessages = old.diagnostics.map(item => item.message);
        assert.equal(oldMessages.filter(message => message.includes(`${newName} {`) && message.includes("previous names")).length, 1, oldMessages.join("\n"));
        assert.ok(!oldMessages.some(message => /is not valid in|requires exactly one/.test(message)), oldMessages.join("\n"));
    }
});

test("rollover without a timeout carries an empty readiness signal and a timeout must be positive", () => {
    const doc = document({mode: 1});
    containerOf(doc).upgradeStrategy = 2;
    containerOf(doc).readinessSignal = {};
    const text = deploymentDocumentToHcl(doc, catalogs);
    assert.match(text, /upgrade \{\n {6}strategy = "rollover"\n {4}\}/);
    assert.doesNotMatch(text, /readiness_timeout_seconds/);
    const parsed = parseDeploymentHcl(text, catalogs);
    assert.deepEqual(parsed.diagnostics, []);
    assert.deepEqual(parsed.document, doc);

    containerOf(doc).readinessSignal = {timeoutSeconds: 30};
    const timed = deploymentDocumentToHcl(doc, catalogs);
    assert.match(timed, /readiness_timeout_seconds = 30/);
    assert.deepEqual(parseDeploymentHcl(timed, catalogs).document, doc);
    const zero = parseDeploymentHcl(timed.replace("readiness_timeout_seconds = 30", "readiness_timeout_seconds = 0"), catalogs);
    assert.ok(zero.diagnostics.some(item => /readiness_timeout_seconds must be an integer from 1/.test(item.message)));
});

test("resources state memory, CPU and GPUs as attributes and round-trip", () => {
    const doc = document({mode: 1});
    containerOf(doc).runtime.resources = {memoryBytes: 2147483648, cpuMillis: 500, cpuLimitMillis: 1500, devices: [{kind: 1, count: 2}]};
    containerOf(doc).runtime.fileDescriptorLimit = 4096;
    const text = deploymentDocumentToHcl(doc, catalogs);
    assert.match(text, /resources \{\n {6}memory_bytes = 2147483648\n {6}cpu_millis = 500\n {6}cpu_limit_millis = 1500\n {6}nvidia_gpus = 2\n {6}file_descriptor_limit = 4096\n {4}\}/);
    const parsed = parseDeploymentHcl(text, catalogs);
    assert.deepEqual(parsed.diagnostics, []);
    assert.deepEqual(parsed.document, doc);

    containerOf(doc).runtime.resources = {cpuLimitMillis: 250};
    delete containerOf(doc).runtime.fileDescriptorLimit;
    const limited = deploymentDocumentToHcl(doc, catalogs);
    assert.match(limited, /resources \{\n {6}cpu_limit_millis = 250\n {4}\}/);
    assert.deepEqual(parseDeploymentHcl(limited, catalogs).document, doc);

    delete containerOf(doc).runtime.resources;
    const none = deploymentDocumentToHcl(doc, catalogs);
    assert.doesNotMatch(none, /resources/);
    assert.equal("resources" in containerOf(parseDeploymentHcl(none.replace("    upgrade", "    resources {}\n    upgrade"), catalogs).document).runtime, false);
});

test("resources are checked by the laws of the primary and against the node", () => {
    const doc = document({mode: 1});
    containerOf(doc).runtime.resources = {memoryBytes: 2147483648, cpuMillis: 500, cpuLimitMillis: 1500, devices: [{kind: 1, count: 1}]};
    const text = deploymentDocumentToHcl(doc, catalogs);
    const messages = (source, refs = catalogs) => parseDeploymentHcl(source, refs).diagnostics.map(item => item.message);
    assert.deepEqual(messages(text.replace("memory_bytes = 2147483648", "memory_bytes = 4194303")), ["Memory must be at least 4 MiB."]);
    assert.deepEqual(messages(text.replace("cpu_millis = 500", "cpu_millis = 0")), ["cpu_millis must be an integer from 1 to 4294967295."]);
    assert.deepEqual(messages(text.replace("cpu_limit_millis = 1500", "cpu_limit_millis = 499")), ["The CPU limit must be at least the CPU reservation."]);
    assert.deepEqual(messages(text.replace("nvidia_gpus = 1", "nvidia_gpus = 0")), ["nvidia_gpus must be an integer from 1 to 4294967295."]);
    assert.deepEqual(messages(text.replace("nvidia_gpus = 1", "gpus = 1")), ["Attribute gpus is not valid in resources."]);
    const rollover = messages(text.replace("  }\n\n  scheduling", "    upgrade {\n      strategy = \"rollover\"\n    }\n  }\n\n  scheduling"));
    assert.deepEqual(rollover, ["A deployment with a GPU needs the Re-create upgrade strategy: a rollover would hold the GPU twice."]);

    const GiB = 1024 ** 3;
    const sized = {...catalogs, nodes: [{id: 1, name: "primary"}, {id: 2, name: "worker-2", capacity: {cpuCount: 4, memoryBytes: 8 * GiB, devices: []}}]};
    assert.deepEqual(messages(text, sized), ["worker-2 has no NVIDIA GPU."]);
    const noGpu = text.replace("      nvidia_gpus = 1\n", "");
    assert.deepEqual(messages(noGpu, sized), []);
    assert.deepEqual(messages(noGpu.replace("memory_bytes = 2147483648", `memory_bytes = ${9 * GiB}`).replace("cpu_millis = 500", "cpu_millis = 4001").replace("cpu_limit_millis = 1500", "cpu_limit_millis = 5000"), sized),
        ["Memory is more than the 8.00 GiB of worker-2.", "The CPU reservation is more than the 4 CPUs of worker-2."]);
});

const folderCatalogs = {
    ...catalogs,
    spaces: [{id: 1, name: "global"}, {id: 4, name: "prod"}],
    vaultDirectories: [
        {id: 10, key: "ovh", parentId: 0, spaceId: 1},
        {id: 11, key: "cloud", parentId: 10, spaceId: 1},
        {id: 12, key: "certs", parentId: 0, spaceId: 4},
    ],
    assetDirectories: [{id: 20, key: "geo", parentId: 0, spaceId: 1}],
    secretRefs: [
        {id: 30, stableId: 101, name: "user1.secret", version: 1, spaceId: 1, directoryId: 11},
        {id: 31, stableId: 101, name: "user1.secret", version: 2, spaceId: 1, directoryId: 11},
        {id: 32, stableId: 102, name: "user1.secret", version: 1, spaceId: 1, directoryId: 0},
        {id: 33, stableId: 103, name: "web-cert", version: 1, spaceId: 4, directoryId: 12},
        {id: 34, stableId: 104, name: "other", version: 1, spaceId: 5, directoryId: 0},
    ],
    plainValueRefs: [{id: 40, stableId: 105, name: "access_key_id", version: 3, spaceId: 1, directoryId: 10}],
    assets: [{id: 50, key: "db", spaceId: 1, directoryId: 20, contentVersions: [{id: 51, version: 1}, {id: 52, version: 2}]}],
};

function prodDocument(runtime, ingress = []) {
    const doc = document({mode: 1, ingress});
    doc.identity.spaceId = 4;
    containerOf(doc).runtime = {defaultVolume: {disabled: true}, ...runtime};
    return doc;
}

test("references carry the space, the folder path, and a positional version", () => {
    const doc = prodDocument({
        envVars: {
            KEY: {value: {plainValue: {plainValue: {plainValueId: 105, version: 3}}}},
            SECRET: {value: {secret: {secret: {secretId: 101, version: 2}}}},
            ROOT_SECRET: {value: {secret: {secret: {secretId: 102, version: 1}}}},
            DB: {value: {asset: {asset: {assetId: 50, version: 1}}}},
            PLAIN: {value: {literal: {value: "text"}}},
        },
        assetMounts: [{asset: {assetId: 50, version: 2}, containerPath: "/geo", permission: 2}],
    }, [{hostname: "web.example.test", config: {value: {https: {containerPort: 80, backendProtocol: 2, certSource: {value: {secret: {secret: {secretId: 103, version: 1}}}}}}}}]);
    const text = deploymentDocumentToHcl(doc, folderCatalogs, {pinVersions: true});
    assert.match(text, /"KEY" = plain_value\("global", "ovh\/access_key_id", 3\)/);
    assert.match(text, /"SECRET" = secret\("global", "ovh\/cloud\/user1\.secret", 2\)/);
    assert.match(text, /"ROOT_SECRET" = secret\("global", "user1\.secret", 1\)/);
    assert.match(text, /"DB" = asset\("global", "geo\/db", 1\)/);
    assert.match(text, /"PLAIN" = "text"/);
    assert.match(text, /mount\(asset\("global", "geo\/db", 2\), "\/geo"\)/);
    assert.match(text, /cert = secret\("prod", "certs\/web-cert", 1\)/);
    assert.doesNotMatch(text, /\{ (version|space) = /);
    const {document: parsed, diagnostics} = parseDeploymentHcl(text, folderCatalogs);
    assert.deepEqual(diagnostics, []);
    assert.deepEqual(parsed, doc);

    // Unpinned create-mode output omits the latest version only.
    const unpinned = deploymentDocumentToHcl(doc, folderCatalogs);
    assert.match(unpinned, /"SECRET" = secret\("global", "ovh\/cloud\/user1\.secret"\)/);
    assert.match(unpinned, /"DB" = asset\("global", "geo\/db", 1\)/);
    const latest = parseDeploymentHcl(unpinned, folderCatalogs);
    assert.deepEqual(latest.diagnostics, []);
    assert.deepEqual(containerOf(latest.document).runtime.envVars.SECRET, {value: {secret: {secret: {secretId: 101, version: 2}}}});
});

test("rejects the old options form, foreign spaces, unknown paths, and bad versions", () => {
    const base = deploymentDocumentToHcl(prodDocument({}), folderCatalogs);
    const withEnv = value => base.replace(/\n {2}container \{\n/, `\n  container {\n    env_vars = {\n      "X" = ${value}\n    }\n`);
    const cases = [
        ['secret("user1.secret", { version = 1 })', /Secret references are secret\("space", "folder\/name"\[, version\]\); the \{ version, space \} options object is gone/],
        ['secret("user1.secret")', /options object is gone/],
        ['secret("staging", "other", 1)', /may only use the deployment's space or the global space/],
        ['secret("global", "cloud/user1.secret")', /No secret at "cloud\/user1\.secret" exists in space "global"/],
        ['secret("global", "ovh/cloud/user1.secret", 9)', /No secret at "ovh\/cloud\/user1\.secret" version 9 exists in space "global"/],
        ['secret("global", "ovh/cloud/user1.secret", 0)', /Secret version must be a positive integer/],
        ['asset("global", "db", 1)', /No asset at "db" version 1 exists in space "global"/],
    ];
    const withStaging = {...folderCatalogs, spaces: [...folderCatalogs.spaces, {id: 5, name: "staging"}]};
    for (const [value, expected] of cases) {
        const {document: parsed, diagnostics} = parseDeploymentHcl(withEnv(value), withStaging);
        assert.equal(parsed, null, value);
        assert.ok(diagnostics.some(item => expected.test(item.message)), `${value}: ${diagnostics.map(item => item.message).join("\n")}`);
    }
});

test("points the previous config function at plain_value", () => {
    const base = deploymentDocumentToHcl(prodDocument({}), folderCatalogs);
    const withEnv = value => base.replace(/\n {2}container \{\n/, `\n  container {\n    env_vars = {\n      "X" = ${value}\n    }\n`);
    const renamed = parseDeploymentHcl(withEnv('plain_value("global", "ovh/access_key_id", 3)'), folderCatalogs);
    assert.deepEqual(renamed.diagnostics, []);
    assert.deepEqual(containerOf(renamed.document).runtime.envVars.X, {value: {plainValue: {plainValue: {plainValueId: 105, version: 3}}}});

    const old = parseDeploymentHcl(withEnv('config("global", "ovh/access_key_id", 3)'), folderCatalogs);
    assert.equal(old.document, null);
    const messages = old.diagnostics.map(item => item.message);
    assert.equal(messages.filter(message => message.includes('plain_value("space", "folder/name"[, version])') && message.includes("previous name")).length, 1, messages.join("\n"));
    assert.ok(!messages.some(message => /Environment values must be/.test(message)), messages.join("\n"));
});

test("container images carry their version as the reference tag or digest", () => {
    const render = (image, version, running = true) => {
        const doc = document({mode: 2});
        containerOf(doc).source = {value: {remoteImage: {image}}};
        containerOf(doc).version = version;
        doc.scheduling.running = running;
        return {doc, text: deploymentDocumentToHcl(doc, catalogs)};
    };
    // A stored reference that still carries a tag renders the version once.
    const tagged = render("ghcr.io/jptrs93/declaritive-postgres:18.4_v12", "18.4_v12");
    assert.match(tagged.text, /image = "ghcr\.io\/jptrs93\/declaritive-postgres:18\.4_v12"/);
    const taggedParsed = parseDeploymentHcl(tagged.text, catalogs);
    assert.deepEqual(taggedParsed.diagnostics, []);
    assert.equal(containerOf(taggedParsed.document).source.value.remoteImage.image, "ghcr.io/jptrs93/declaritive-postgres");
    assert.equal(containerOf(taggedParsed.document).version, "18.4_v12");

    const digest = render("docker.io/library/postgres", "sha256:0123456789abcdef");
    assert.match(digest.text, /image = "docker\.io\/library\/postgres@sha256:0123456789abcdef"/);
    const digestParsed = parseDeploymentHcl(digest.text, catalogs);
    assert.deepEqual(digestParsed.diagnostics, []);
    assert.deepEqual(digestParsed.document, digest.doc);

    const port = render("localhost:5000/app", "1.2");
    assert.match(port.text, /image = "localhost:5000\/app:1\.2"/);
    const portParsed = parseDeploymentHcl(port.text, catalogs);
    assert.deepEqual(portParsed.diagnostics, []);
    assert.deepEqual(portParsed.document, port.doc);

    // No tag: fine for a stopped deployment, a diagnostic for a running one.
    const stopped = render("localhost:5000/app", "", false);
    assert.match(stopped.text, /image = "localhost:5000\/app"\n/);
    const stoppedParsed = parseDeploymentHcl(stopped.text, catalogs);
    assert.deepEqual(stoppedParsed.diagnostics, []);
    assert.equal(containerOf(stoppedParsed.document).version, "");
    const running = parseDeploymentHcl(stopped.text.replace("running = false", "running = true"), catalogs);
    assert.equal(running.document, null);
    assert.ok(running.diagnostics.some(item => /must include a tag or digest/.test(item.message)), running.diagnostics.map(item => item.message).join("\n"));

    // The previous separate version attribute earns the hint only.
    const old = tagged.text.replace(/image = "([^"]*):18\.4_v12"/, 'image = "$1"\n        version = "18.4_v12"');
    const oldParsed = parseDeploymentHcl(old, catalogs);
    assert.equal(oldParsed.document, null);
    const messages = oldParsed.diagnostics.map(item => item.message);
    assert.equal(messages.filter(message => /versioned by its reference/.test(message)).length, 1, messages.join("\n"));
    assert.ok(!messages.some(message => /is not valid in/.test(message)), messages.join("\n"));
});


test("deployment record ids survive address and volume reference round trips", () => {
    const database = {
        deployment: {id: 42, name: "database", spaceId: 1, scheduling: {running: true, placement: {value: {dedicatedNodes: {nodes: [2]}}}}, spec: {networking: {mode: 1}}},
        meta: {version: 1},
    };
    const refs = {...catalogs, deployments: [{config: database}]};
    const source = document({mode: 1});
    containerOf(source).runtime.envVars = {DATABASE: {value: {address: {deploymentId: 42, spaceId: 1}}}};
    containerOf(source).runtime.crossDeploymentMounts = [{deploymentId: 42, containerPath: "/database", permission: 2}];
    const text = deploymentDocumentToHcl(source, refs);
    assert.match(text, /address\("global", "database"\)/);
    assert.match(text, /deployment\("global", "database"\)/);
    const {document: parsed, diagnostics} = parseDeploymentHcl(text, refs);
    assert.deepEqual(diagnostics, [], text);
    assert.deepEqual(containerOf(parsed).runtime.envVars, containerOf(source).runtime.envVars);
    assert.deepEqual(containerOf(parsed).runtime.crossDeploymentMounts, containerOf(source).runtime.crossDeploymentMounts);

    // A bare record (no {config} wrapper) resolves the same way, and a
    // deleted record is not referenceable.
    assert.deepEqual(parseDeploymentHcl(text, {...catalogs, deployments: [database]}).diagnostics, []);
    const deleted = {...database, meta: {...database.meta, deleted: true}};
    assert.ok(parseDeploymentHcl(text, {...catalogs, deployments: [deleted]}).diagnostics.some(item => /No deployment named "database"/.test(item.message)));
});

test("a remote deployment resolves by space and name for addresses and cannot supply a volume", () => {
    const database = {
        deployment: {id: 42, name: "database", spaceId: 1, scheduling: {placement: {value: {dedicatedNodes: {nodes: [1]}}}}, spec: {networking: {mode: 1}}},
        meta: {version: 1},
    };
    const refs = {...catalogs, deployments: [database]};
    const source = document({mode: 1});
    const runtime = containerOf(source).runtime;
    runtime.envVars = {DATABASE: {value: {address: {deploymentId: 42, spaceId: 1}}}};
    const parse = () => parseDeploymentHcl(deploymentDocumentToHcl(source, refs), refs);
    assert.deepEqual(containerOf(parse().document).runtime.envVars, runtime.envVars);
    runtime.crossDeploymentMounts = [{deploymentId: 42, containerPath: "/data", permission: 2}];
    assert.match(parse().diagnostics[0].message, /volume must be on the same node/);
});

test("the default volume path is set only through the mount list", () => {
    const volumeDocument = runtime => {
        const doc = document({mode: 1});
        containerOf(doc).runtime = runtime;
        return doc;
    };
    const withVolume = deploymentDocumentToHcl(volumeDocument({defaultVolume: {containerPath: "/srv/data"}}), catalogs);
    assert.match(withVolume, /mount\(default_volume\(\), "\/srv\/data"\)/);
    assert.doesNotMatch(withVolume, /data_mount_path|process \{/);
    const disabledWithPath = deploymentDocumentToHcl(volumeDocument({defaultVolume: {disabled: true, containerPath: "/stale"}}), catalogs);
    assert.doesNotMatch(disabledWithPath, /data_mount_path|\/stale/);
    const source = withVolume.replace("\n  container {", '\n  container {\n    process { data_mount_path = "/y" }');
    const {document: parsed, diagnostics} = parseDeploymentHcl(source, catalogs);
    assert.equal(parsed, null);
    assert.deepEqual(diagnostics.map(item => item.message), ["Attribute data_mount_path is not valid in process."]);
});

test("the space of an existing deployment cannot be changed in code", () => {
    const spaces = [{id: 1, name: "global"}, {id: 2, name: "prod"}];
    const text = deploymentDocumentToHcl(document({mode: 1}), {...catalogs, spaces});
    assert.match(text, /space = space\("global"\)/);
    const constraints = {immutableName: "echo", immutableSpaceId: 1, immutableNodeId: 2, updateMode: true};
    assert.deepEqual(parseDeploymentHcl(text, {...catalogs, spaces}, constraints).diagnostics, []);
    const moved = text.replace('space("global")', 'space("prod")');
    const {document: parsed, diagnostics} = parseDeploymentHcl(moved, {...catalogs, spaces}, constraints);
    assert.equal(parsed, null);
    assert.deepEqual(diagnostics.map(item => item.message), [
        'Deployment space is immutable and must remain "global". To move the deployment to another space, stop it and use Move in its inspector.',
    ]);
    assert.notEqual(parseDeploymentHcl(moved, {...catalogs, spaces}).document, null);
});

test("the service account a deployment runs as is named in the deployment block", () => {
    const accounts = {...catalogs, serviceAccounts: [{id: 4, name: "deployer"}, {id: 5, name: "ci runner"}]};
    const doc = document({mode: 1});
    doc.spec.serviceAccount = 5;
    const text = deploymentDocumentToHcl(doc, accounts);
    assert.match(text, /\n {2}service_account = service_account\("ci runner"\)\n/);
    const {document: parsed, diagnostics} = parseDeploymentHcl(text, accounts);
    assert.deepEqual(diagnostics, [], text);
    assert.equal(parsed.spec.serviceAccount, 5);

    const none = deploymentDocumentToHcl(document({mode: 1}), accounts);
    assert.doesNotMatch(none, /service_account/);
    assert.equal("serviceAccount" in parseDeploymentHcl(none, accounts).document.spec, false);

    const missing = parseDeploymentHcl(text.replace("ci runner", "nobody"), accounts);
    assert.equal(missing.document, null);
    assert.match(missing.diagnostics[0].message, /No service account named "nobody" exists\./);
});

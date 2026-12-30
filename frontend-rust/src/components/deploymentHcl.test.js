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
                source: {value: {remoteImage: {image: "docker.io/library/nginx", version: "1.27"}}},
                runtime: {defaultVolume: {disabled: true}},
                upgradeStrategy: {value: {recreate: {}}},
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

test("renders and parses TCP and UDP port forwards with address filters", () => {
    const networking = {
        mode: 1,
        portForwarding: [
            {protocol: 1, hostPort: 5432, containerPort: 5432, ipFilter: [{mode: 1, prefix: prefix("198.51.100.0/24")}, {mode: 2, prefix: prefix("198.51.100.7")}]},
            {protocol: 2, hostPort: 6000, containerPort: 5000},
        ],
    };
    const {text, networking: parsed} = roundTrip(networking);
    assert.match(text, /ingress \{\n {6}port_forward \{\n {8}protocol = "tcp"\n {8}container_port = 5432\n {8}allow = \["198\.51\.100\.0\/24"\]\n {8}deny = \["198\.51\.100\.7"\]\n {6}\}/);
    assert.doesNotMatch(text, /https\(|tls_passthrough\(|port_forward\(/, "the call form is gone");
    assert.deepEqual(parsed, networking);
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

test("rejects inline hostnames and invalid port forwards", () => {
    const base = deploymentDocumentToHcl(document({mode: 1}), catalogs);
    const cases = [
        ['ingress = [https("a.example", 80)]', /separately in deployment Details/],
        ['ingress {\n      https {\n        hostname = "a.example"\n        container_port = 80\n      }\n    }', /separately in deployment Details/],
        ['ingress {\n      tls_passthrough {\n        hostname = "a.example"\n        container_port = 443\n      }\n    }', /separately in deployment Details/],
        [`ingress {\n      port_forward {\n        protocol = "sctp"\n        container_port = 80\n      }\n    }`, /Port-forward protocol must be "tcp" or "udp"/],
        [`ingress {\n      port_forward {\n        protocol = "tcp"\n        container_port = 80\n        allow = ["300.0.0.1"]\n      }\n    }`, /Port-forward allow entries must be quoted IP addresses or CIDR prefixes/],
    ];
    for (const [snippet, expected] of cases) {
        const source = withNetwork(base, snippet);
        const {diagnostics} = parseDeploymentHcl(source, catalogs);
        assert.ok(diagnostics.some(item => expected.test(item.message)), `${snippet}\n${JSON.stringify(diagnostics)}`);
    }
});

test("renders identity, source version, and scheduling in their blocks and round-trips both source kinds", () => {
    const nix = document({mode: 2});
    containerOf(nix).source = {value: {nixImageBuild: {repo: "github.com/acme/app", flake: "app/flake.nix", version: "fb22005268a6fbf0f66008e52887c9b423646b57"}}};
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
    containerOf(doc).upgradeStrategy = {value: {rollover: {readinessSignal: {}}}};
    const text = deploymentDocumentToHcl(doc, catalogs);
    assert.match(text, /upgrade \{\n {6}strategy = "rollover"\n {4}\}/);
    assert.doesNotMatch(text, /readiness_timeout_seconds/);
    const parsed = parseDeploymentHcl(text, catalogs);
    assert.deepEqual(parsed.diagnostics, []);
    assert.deepEqual(parsed.document, doc);

    containerOf(doc).upgradeStrategy = {value: {rollover: {readinessSignal: {timeoutSeconds: 30}}}};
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

function prodDocument(runtime) {
    const doc = document({mode: 1});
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
    });
    const text = deploymentDocumentToHcl(doc, folderCatalogs, {pinVersions: true});
    assert.match(text, /"KEY" = plain_value\("global", "ovh\/access_key_id", 3\)/);
    assert.match(text, /"SECRET" = secret\("global", "ovh\/cloud\/user1\.secret", 2\)/);
    assert.match(text, /"ROOT_SECRET" = secret\("global", "user1\.secret", 1\)/);
    assert.match(text, /"DB" = asset\("global", "geo\/db", 1\)/);
    assert.match(text, /"PLAIN" = "text"/);
    assert.match(text, /mount\(asset\("global", "geo\/db", 2\), "\/geo"\)/);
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
        containerOf(doc).source = {value: {remoteImage: version ? {image, version} : {image}}};
        doc.scheduling.running = running;
        return {doc, text: deploymentDocumentToHcl(doc, catalogs)};
    };
    // A stored reference that still carries a tag renders the version once.
    const tagged = render("ghcr.io/jptrs93/declaritive-postgres:18.4_v12", "18.4_v12");
    assert.match(tagged.text, /image = "ghcr\.io\/jptrs93\/declaritive-postgres:18\.4_v12"/);
    const taggedParsed = parseDeploymentHcl(tagged.text, catalogs);
    assert.deepEqual(taggedParsed.diagnostics, []);
    assert.equal(containerOf(taggedParsed.document).source.value.remoteImage.image, "ghcr.io/jptrs93/declaritive-postgres");
    assert.equal(containerOf(taggedParsed.document).source.value.remoteImage.version, "18.4_v12");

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
    assert.equal(containerOf(stoppedParsed.document).source.value.remoteImage.version, undefined);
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
    const source = document({mode: 1, connectsTo: [{value: {ownSpace: {}}}]});
    containerOf(source).runtime.envVars = {SELF: {value: {ownAddressEnv: {}}}, DATABASE: {value: {address: {deploymentId: 42, spaceId: 1}}}};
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
    const source = document({mode: 1, connectsTo: [{value: {ownSpace: {}}}]});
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
    const accounts = {...catalogs, serviceAccounts: [{id: 5, name: "ci runner"}, {spaceId: 1, id: 5, name: "ci runner"}]};
    const doc = document({mode: 1});
    doc.spec.serviceAccount = {account: {value: {spaceServiceAccountId: 5}}};
    const text = deploymentDocumentToHcl(doc, accounts);
    assert.match(text, /\n {2}service_account = service_account\("ci runner"\)\n/);
    const {document: parsed, diagnostics} = parseDeploymentHcl(text, accounts);
    assert.deepEqual(diagnostics, [], text);
    assert.deepEqual(parsed.spec.serviceAccount, doc.spec.serviceAccount);

    doc.spec.serviceAccount = {account: {value: {clusterServiceAccountId: 5}}};
    const cluster = deploymentDocumentToHcl(doc, accounts);
    assert.ok(cluster.includes('service_account = cluster_service_account("ci runner")'));
    assert.deepEqual(parseDeploymentHcl(cluster, accounts).document.spec.serviceAccount, doc.spec.serviceAccount);
    assert.equal(parseDeploymentHcl(cluster, {...accounts, serviceAccounts: [accounts.serviceAccounts[1]]}).document, null);

    const none = deploymentDocumentToHcl(document({mode: 1}), accounts);
    assert.doesNotMatch(none, /service_account/);
    assert.equal("serviceAccount" in parseDeploymentHcl(none, accounts).document.spec, false);

    const missing = parseDeploymentHcl(text.replace("ci runner", "nobody"), accounts);
    assert.equal(missing.document, null);
    assert.match(missing.diagnostics[0].message, /No service account named "nobody" exists\./);
});

test("dynamic placement, scoped accounts and declared cross-space destinations round trip", () => {
    const refs = {...catalogs, spaces: [...catalogs.spaces, {id: 2, name: "prod"}],
        serviceAccounts: [{spaceId: 1, id: 7, name: "reader"}, {spaceId: 2, id: 9, name: "reader"}],
        deployments: [{deployment: {id: 42, name: "db", spaceId: 2}, meta: {version: 1}}]};
    const doc = document({mode: 1, connectsTo: [{value: {ownSpace: {}}}, {value: {deploymentTarget: {deploymentId: 42}}}]});
    doc.scheduling.placement = {value: {dynamicScheduling: {}}};
    doc.spec.serviceAccount = {account: {value: {spaceServiceAccountId: 7}}};
    const text = deploymentDocumentToHcl(doc, refs);
    const parsed = parseDeploymentHcl(text, refs);
    assert.deepEqual(parsed.diagnostics, []);
    assert.deepEqual(parsed.document.scheduling, doc.scheduling);
    assert.deepEqual(parsed.document.spec.networking, doc.spec.networking);
    assert.deepEqual(parsed.document.spec.serviceAccount, doc.spec.serviceAccount);
    assert.ok(parseDeploymentHcl(text, refs, {immutableNodeId: 2}).diagnostics.length);
});

test("source definition and exact signed input round-trip without altering the evidence", () => {
    const original = document({});
    const pin = {sourceId: 2, version: 14};
    const artifact = new Uint8Array(32).fill(0xaa);
    const signature = new Uint8Array(64).fill(0x0c);
    Object.assign(original.spec, {sourceRef: pin, artifactSha256: artifact, inputSignature: signature});
    const text = deploymentDocumentToHcl(original, catalogs);
    const {document: parsed, diagnostics} = parseDeploymentHcl(text, catalogs);
    assert.deepEqual(diagnostics, []);
    assert.deepEqual(parsed.spec.sourceRef, pin);
    assert.deepEqual(parsed.spec.artifactSha256, artifact);
    assert.deepEqual(parsed.spec.inputSignature, signature);
    const bad = text.replace("0c".repeat(64), "00");
    assert.ok(parseDeploymentHcl(bad, catalogs).diagnostics.length);
});

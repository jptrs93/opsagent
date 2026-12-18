import {catalogFunctions, deploymentPrinters, GLOBAL_SPACE_ID} from "./deployment.js";
import {evaluate} from "./evaluate.js";
import {print} from "./print.js";
import {compileSchema} from "./schema.js";
import {masked} from "../lib/ingress.js";
import {formatIpPrefix} from "../lib/ipaddr.js";

export const ingressTypeDefinition = `type Ingress root {
    id: u64
    hostname: string
    listen: []type IngressListen {
        node: ?(type AnyNode {
        } | type SpecificNode {
            node_id: Node.id
        })
        addresses: [](IPv4Prefix | IPv6Prefix)
    }
    config: type TlsPassthroughConfig {
        host_port: ?i32
        target: IngressTarget
    } | type HttpsConfig {
        cert_source: ?(type AcmeCertSource {
            challenge: enum AcmeChallenge {
                Http01
                TlsAlpn01
            }
        } | type SecretCertSource {
            secret: SecretRef
        })
        routes: []type HttpsRoute {
            path_prefix: string
            target: IngressTarget
            strip_prefix: bool
            backend_protocol: enum HttpBackendProtocol {
                Http1
                H2c
            }
            max_request_body_bytes: ?i64
            flush_interval_ms: ?i64
        }
    }
}

type IngressTarget {
    deployment_id: Deployment.id
    container_port: i32
}

type IPv4Address {
    octets: [4]u8
}

type IPv6Address {
    octets: [16]u8
}

type IPv4Prefix {
    address: IPv4Address
    prefix_length: u8
}

type IPv6Prefix {
    address: IPv6Address
    prefix_length: u8
}

type SecretRef {
    secret_id: Secret.id
    version: u32
}

// Roots the ingress refers to, trimmed to what a reference needs.

type Deployment root {
    id: u64
}

type Node root {
    id: u64
    name: string
}

type Secret root {
    id: u64
}
`;

let compiled = null;

export function ingressSchema() {
    if (!compiled) {
        const {schema, diagnostics} = compileSchema(ingressTypeDefinition);
        if (!schema) throw new Error(`Ingress type definition does not compile: ${diagnostics.map(item => item.message).join(" ")}`);
        compiled = schema;
    }
    return compiled;
}

const FUNCTIONS = ["deployment", "node", "secret", "acme", "any_node", "prefix", "ipv4", "ipv6"];
const PORT_MAX = 65535;
const U32_MAX = 4294967295;
const PROTOCOLS = ["", "H2c", "Http1"];
const CHALLENGES = ["", "Http01", "TlsAlpn01"];

export const prefixInstance = prefix => {
    const family = prefix.value.ipv4 ? "ipv4" : "ipv6";
    const held = prefix.value[family];
    return {[`${family}_prefix`]: {address: {octets: Array.from(held.address.octets)}, prefix_length: Number(held.prefixLength || 0)}};
};

const prefixWire = instance => {
    const family = instance.ipv4_prefix ? "ipv4" : "ipv6";
    const held = instance[`${family}_prefix`];
    return {value: {[family]: {address: {octets: Uint8Array.from(held.address.octets)}, prefixLength: held.prefix_length}}};
};

const targetInstance = target => ({deployment_id: Number(target.deploymentId), container_port: Number(target.containerPort)});
const targetWire = target => ({deploymentId: target.deployment_id, containerPort: target.container_port});

// instanceOf is an ingress as the type of the code holds it.
export function ingressInstance(ingress) {
    const https = ingress.config.value.https;
    const tls = ingress.config.value.tlsPassthrough;
    const source = https?.certSource?.value;
    return {
        id: Number(ingress.id || 0),
        hostname: ingress.hostname,
        listen: (ingress.listen || []).map(listen => ({
            ...(listen.node?.value.specific ? {node: {specific_node: {node_id: Number(listen.node.value.specific.nodeId)}}} : {}),
            ...(listen.node?.value.any ? {node: {any_node: {}}} : {}),
            addresses: listen.addresses.map(prefixInstance),
        })),
        config: tls ? {tls_passthrough_config: {
            ...(tls.hostPort ? {host_port: Number(tls.hostPort)} : {}),
            target: targetInstance(tls.target),
        }} : {https_config: {
            ...(source?.acme ? {cert_source: {acme_cert_source: {challenge: CHALLENGES[Number(source.acme.challenge)] || "Http01"}}} : {}),
            ...(source?.secret ? {cert_source: {secret_cert_source: {secret: {
                secret_id: Number(source.secret.secret.secretId), version: Number(source.secret.secret.version),
            }}}} : {}),
            routes: https.routes.map(route => ({
                path_prefix: route.pathPrefix,
                target: targetInstance(route.target),
                strip_prefix: Boolean(route.stripPrefix),
                backend_protocol: PROTOCOLS[Number(route.backendProtocol)] || "Http1",
                ...(route.maxRequestBodyBytes ? {max_request_body_bytes: Number(route.maxRequestBodyBytes)} : {}),
                ...(route.flushIntervalMs ? {flush_interval_ms: Number(route.flushIntervalMs)} : {}),
            })),
        }},
    };
}

// ingressOf is the ingress a write states, without its id.
export function ingressOf(instance) {
    const tls = instance.config.tls_passthrough_config;
    const https = instance.config.https_config;
    const source = https?.cert_source;
    return {
        hostname: instance.hostname.trim().toLowerCase().replace(/\.$/, ""),
        listen: instance.listen.map(listen => ({
            ...(listen.node?.specific_node ? {node: {value: {specific: {nodeId: listen.node.specific_node.node_id}}}} : {}),
            ...(listen.node?.any_node ? {node: {value: {any: {}}}} : {}),
            addresses: listen.addresses.map(prefixWire),
        })),
        config: {value: tls ? {tlsPassthrough: {
            ...(tls.host_port ? {hostPort: tls.host_port} : {}),
            target: targetWire(tls.target),
        }} : {https: {
            ...(source?.acme_cert_source ? {certSource: {value: {acme: {challenge: CHALLENGES.indexOf(source.acme_cert_source.challenge)}}}} : {}),
            ...(source?.secret_cert_source ? {certSource: {value: {secret: {secret: {
                secretId: source.secret_cert_source.secret.secret_id, version: source.secret_cert_source.secret.version,
            }}}}} : {}),
            routes: https.routes.map(route => ({
                pathPrefix: route.path_prefix,
                target: targetWire(route.target),
                stripPrefix: route.strip_prefix,
                backendProtocol: PROTOCOLS.indexOf(route.backend_protocol),
                ...(route.max_request_body_bytes ? {maxRequestBodyBytes: route.max_request_body_bytes} : {}),
                ...(route.flush_interval_ms ? {flushIntervalMs: route.flush_interval_ms} : {}),
            })),
        }}},
    };
}

const HOSTNAME = /^(?=.{1,253}$)([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+$/;
const cleanPath = path => path === "/" || (/^\/[^\s?#\\]*[^\s?#\\/]$/.test(path) && !path.includes("//"));

const targetsOf = instance => instance.config.tls_passthrough_config
    ? [instance.config.tls_passthrough_config.target]
    : (instance.config.https_config?.routes || []).map(route => route.target);

// The laws of an ingress that the editor can check, so it names what a
// write would be refused for. The catalog gives the laws that span entities,
// and previous is the ingress an update changes.
export function ingressRules(instance, report, catalog = {}, previous = null) {
    const hostname = instance.hostname.trim().toLowerCase().replace(/\.$/, "");
    if (!hostname) report(instance, "Enter the hostname.");
    else if (!HOSTNAME.test(hostname)) report(instance, `${JSON.stringify(instance.hostname)} is not a hostname such as "api.example.org".`);
    else if (previous && hostname !== previous.hostname) report(instance, `The hostname of an ingress does not change. Publish ${hostname} as a new ingress.`);
    const port = (owner, value, name) => {
        if (!Number.isInteger(value) || value < 1 || value > PORT_MAX) report(owner, `${name} is a port between 1 and ${PORT_MAX}.`);
    };
    for (const listen of instance.listen) {
        if (listen.node?.any_node) report(listen, "A listener names the node of its deployment or no node.");
        const seen = new Set(listen.addresses.map(item => JSON.stringify(item)));
        if (seen.size !== listen.addresses.length) report(listen, "An address is listed twice.");
        if (listen.addresses.some(item => JSON.stringify(prefixInstance(masked(prefixWire(item)))) !== JSON.stringify(item))) {
            report(listen, "A prefix holds bits past its length.");
        }
    }
    const tls = instance.config.tls_passthrough_config;
    const https = instance.config.https_config;
    if (tls) {
        if (tls.host_port !== undefined) {
            port(tls, tls.host_port, "host_port");
            if (tls.host_port === 53 || tls.host_port === 80) report(tls, "host_port cannot be 53 or 80.");
        }
        port(tls.target, tls.target.container_port, "container_port");
    }
    if (https) {
        if (!https.routes.length) report(https, "State a route.");
        const prefixes = new Set();
        for (const route of https.routes) {
            if (!cleanPath(route.path_prefix)) report(route, 'path_prefix is "/" or a path such as "/api", with no trailing slash.');
            if (prefixes.has(route.path_prefix)) report(route, `${JSON.stringify(route.path_prefix)} is the path of two routes.`);
            prefixes.add(route.path_prefix);
            port(route.target, route.target.container_port, "container_port");
            if (route.target.deployment_id !== https.routes[0].target.deployment_id) report(route.target, "Every route of a hostname names one deployment.");
            if (route.max_request_body_bytes !== undefined && route.max_request_body_bytes < 1) report(route, "max_request_body_bytes is a positive number.");
            const flush = route.flush_interval_ms;
            if (flush !== undefined && (flush < 1 || flush > U32_MAX)) report(route, `flush_interval_ms is between 1 and ${U32_MAX}.`);
        }
    }
    const deployments = catalog.deployments || [];
    const target = targetsOf(instance)[0];
    const deployment = target && deployments.find(item => Number(item.id) === Number(target.deployment_id));
    if (target && !target.deployment_id) report(target, "Name the deployment.");
    const before = previous && deployments.find(item => Number(item.id) === Number(targetsOf(previous)[0]?.deployment_id));
    if (deployment && before && Number(deployment.spaceId) !== Number(before.spaceId)) {
        report(target, "An ingress stays in the space of its first deployment.");
    }
    if (deployment?.hostNetwork) report(target, `${deployment.name} uses host networking. An ingress needs virtual networking.`);
    const pinned = https?.cert_source?.secret_cert_source?.secret;
    const secret = pinned && (catalog.secrets || []).find(item => Number(item.id) === pinned.secret_id);
    if (secret && deployment && ![GLOBAL_SPACE_ID, Number(deployment.spaceId)].includes(Number(secret.spaceId))) {
        report(https.cert_source, "The certificate is a secret of the space of the deployment or of the global space.");
    }
}

const printers = catalog => {
    const all = deploymentPrinters(catalog);
    return {
        "Deployment.id": all["Deployment.id"], "Node.id": all["Node.id"], SecretRef: all.SecretRef,
        AcmeCertSource: all.AcmeCertSource, AnyNode: all.AnyNode, IPv4Prefix: all.IPv4Prefix, IPv6Prefix: all.IPv6Prefix,
    };
};

export function printIngress(instance, catalog) {
    return print(ingressSchema(), "Ingress", instance, {printers: printers(catalog)});
}

const firstTarget = catalog => (catalog.deployments || []).find(item => !item.hostNetwork);

// newIngressCode is the code a new document opens with: one HTTPS route to
// the first deployment the catalog holds, with the hostname and the port
// left to state.
export function newIngressCode(catalog = {}) {
    const deployment = firstTarget(catalog);
    const target = deployment ? printers(catalog)["Deployment.id"](Number(deployment.id)) : 'deployment("space", "name")';
    return `ingress {
  hostname = ""

  config {
    https_config {
      cert_source = acme()

      routes {
        path_prefix = "/"

        target {
          deployment_id  = ${target}
          container_port = 0
        }
      }
    }
  }
}
`;
}

// newIngressInstance is what newIngressCode states.
export function newIngressInstance(catalog = {}) {
    const deployment = firstTarget(catalog);
    return {
        id: 0,
        hostname: "",
        listen: [],
        config: {https_config: {cert_source: {acme_cert_source: {challenge: "Http01"}}, routes: [{
            path_prefix: "/",
            target: {deployment_id: Number(deployment?.id || 0), container_port: 0},
            strip_prefix: false,
            backend_protocol: "Http1",
        }]}},
    };
}

// checkIngress applies the laws to an instance: the ingress a write states,
// absent while a law is broken, and what breaks.
export function checkIngress(instance, catalog, previous = null, nodeOf = () => null) {
    const diagnostics = [];
    ingressRules(instance, (value, message) => {
        const node = nodeOf(value) || nodeOf(instance);
        diagnostics.push({from: node?.from ?? 0, to: node?.to ?? 0, severity: "error", message});
    }, catalog, previous);
    return {ingress: diagnostics.length ? null : ingressOf(instance), diagnostics};
}

// evaluateIngress reads the code of an ingress: the instance of the type
// when the code states one, the ingress a write states when no law is
// broken, and the problems.
export function evaluateIngress(text, catalog, previous = null) {
    const result = evaluate(ingressSchema(), "Ingress", text, {functions: catalogFunctions(ingressSchema(), catalog, FUNCTIONS)});
    const failed = result.diagnostics.some(item => item.severity === "error");
    if (!result.instance || failed) return {instance: null, ingress: null, diagnostics: result.diagnostics};
    const checked = checkIngress(result.instance, catalog, previous, result.nodeOf);
    return {instance: result.instance, ingress: checked.ingress, diagnostics: [...result.diagnostics, ...checked.diagnostics]};
}

export const addressesText = listen => listen.some(item => !item.addresses.length) ? ""
    : [...new Set(listen.flatMap(item => item.addresses.map(address => formatIpPrefix(prefixWire(address)))))].join(", ");

// The normal form of a deployment. A write states a deployment in this form,
// and the primary refuses one that is not (deployment_not_normal): it
// computes the form with the same rules and changes nothing for the caller.
// A value the rules of a spec refuse is left as it is, so the primary names
// what is wrong with it.

import {normalResources} from "./containerResources.js";

const ROLLOVER = 2;

const trimmed = value => String(value ?? '').trim();

// pathClean is the lexical clean of a slash-separated path: no empty or dot
// element, and no parent element that an element before it resolves.
export function pathClean(path) {
    if (path === '') return '.';
    const rooted = path.startsWith('/');
    const out = [];
    for (const part of path.split('/')) {
        if (part === '' || part === '.') continue;
        if (part === '..') {
            if (out.length && out[out.length - 1] !== '..') out.pop();
            else if (!rooted) out.push('..');
            continue;
        }
        out.push(part);
    }
    return (rooted ? '/' : '') + out.join('/') || (rooted ? '/' : '.');
}

// flakePath is the clean path of a flake inside its repository, or the path
// as given when it is not one.
export function flakePath(path) {
    const clean = pathClean(trimmed(path));
    if (clean === '.' || clean === '..' || clean.startsWith('/') || clean.startsWith('../') || /[\0\n\r]/.test(clean)) return path;
    if (clean.split('/').pop() !== 'flake.nix') return path;
    return clean;
}

function pathPrefix(prefix) {
    const value = trimmed(prefix);
    if (value === '' || value === '/') return '/';
    if (!value.startsWith('/') || /[?#\\ \t]/.test(value)) return prefix;
    return value.endsWith('/') ? value.slice(0, -1) : value;
}

const hostname = value => {
    const lower = trimmed(value).toLowerCase();
    return lower.endsWith('.') ? lower.slice(0, -1) : lower;
};

// masked clears the bits of an address past the length of its prefix.
function masked(prefix) {
    const family = prefix?.value?.ipv4 ? 'ipv4' : prefix?.value?.ipv6 ? 'ipv6' : '';
    const held = family && prefix.value[family];
    const octets = held?.address?.octets;
    const bits = Number(held?.prefixLength || 0);
    if (!octets || octets.length !== (family === 'ipv4' ? 4 : 16) || bits > octets.length * 8) return prefix;
    const out = Uint8Array.from(octets);
    for (let i = 0; i < out.length; i++) {
        const keep = Math.min(8, Math.max(0, bits - i * 8));
        out[i] &= (0xff << (8 - keep)) & 0xff;
    }
    return {value: {[family]: {...held, address: {...held.address, octets: out}}}};
}

function trimmedKeys(envVars) {
    const out = {};
    for (const [key, value] of Object.entries(envVars || {})) {
        const name = key.trim();
        if (name in out) return envVars;
        out[name] = value;
    }
    return out;
}

// normalSpec is the spec in normal form. It changes a copy.
export function normalSpec(spec) {
    const out = structuredClone(spec);
    const container = out?.workload?.value?.container;
    if (container) {
        const nix = container.source?.value?.nixImageBuild;
        if (nix) nix.flake = flakePath(nix.flake);
        if (Number(container.upgradeStrategy || 0) !== ROLLOVER) container.readinessSignal = undefined;
        const runtime = container.runtime;
        if (runtime) {
            runtime.envVars = trimmedKeys(runtime.envVars);
            runtime.overrideCommand = (runtime.overrideCommand || []).map(trimmed).filter(Boolean);
            if (runtime.defaultVolume?.containerPath) runtime.defaultVolume.containerPath = trimmed(runtime.defaultVolume.containerPath);
            for (const mount of runtime.mounts || []) {
                mount.hostPath = trimmed(mount.hostPath);
                mount.containerPath = trimmed(mount.containerPath);
            }
            for (const mount of runtime.crossDeploymentMounts || []) mount.containerPath = trimmed(mount.containerPath);
            for (const mount of runtime.assetMounts || []) mount.containerPath = trimmed(mount.containerPath);
            if (runtime.issuedTlsMount) runtime.issuedTlsMount.extraNames = (runtime.issuedTlsMount.extraNames || []).map(trimmed);
            runtime.resources = normalResources(runtime.resources);
        }
    }
    for (const route of out?.networking?.ingress || []) {
        route.hostname = hostname(route.hostname);
        for (const listen of route.listen || []) listen.addresses = (listen.addresses || []).map(masked);
        const https = route.config?.value?.https;
        if (https) https.pathPrefix = pathPrefix(https.pathPrefix);
    }
    return out;
}

// repository is an image reference without its tag and its digest.
function repository(image) {
    const name = String(image || '').split('@')[0];
    const colon = name.lastIndexOf(':');
    return colon > name.lastIndexOf('/') ? name.slice(0, colon) : name;
}

// versionSource is what a version of the workload is a version of: the
// repository and the flake of a Nix build, or the repository of an image.
function versionSource(spec) {
    const source = spec?.workload?.value?.container?.source?.value || {};
    if (source.nixImageBuild) return `nix\n${source.nixImageBuild.repo}\n${flakePath(source.nixImageBuild.flake)}`;
    if (source.remoteImage) return `image\n${repository(source.remoteImage.image)}`;
    return '';
}

// normalDeployment is the deployment in normal form. before is the
// deployment as it is, absent in a create. A stopped deployment whose version
// source changed states no version: the version it held is one of the source
// before.
export function normalDeployment(before, deployment) {
    const out = {...deployment, spec: normalSpec(deployment.spec)};
    const container = out.spec?.workload?.value?.container;
    if (before && container && !out.scheduling?.running && versionSource(before.spec) !== versionSource(out.spec)) container.version = '';
    return out;
}

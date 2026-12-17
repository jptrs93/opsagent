// The forms group fields by editing task. Only this boundary translates
// between those groups and the typed values exposed by the WASM client.
import {declareDependencies, resolveDependencies} from './dependencies.js';
import {formatIpAddress, parseIpAddress} from '../lib/ipaddr.js';

const choice = (name, fields = {}) => ({value: {[name]: fields}});
const literal = value => ({value: choice('literal', value)});
const text = setting => setting.value.value.literal;

function addressText({address, port}) {
    const ip = formatIpAddress(address);
    return literal((address.value.ipv6 ? '[' + ip + ']' : ip) + ':' + port);
}

function address(setting) {
    const parts = /^(?:\[([^\]]+)\]|([^:]*)):(\d+)$/.exec(text(setting));
    if (!parts) throw new Error('Enter a listen address and port, for example :8080 or [::1]:8080.');
    const ip = parts[1] || parts[2];
    const value = ip ? parseIpAddress(ip) : choice('anyAddress');
    if (!value) throw new Error('Enter a valid listen IP address.');
    return {address: value, port: Number(parts[3])};
}

const targetFields = ['accessKeyId', 'secretAccessKey', 'bucket', 'path', 'region', 'endpoint'];
const field = key => 's3' + key[0].toUpperCase() + key.slice(1);
const storeForm = target => Object.fromEntries(targetFields.map(k => [field(k), target[k]]));
const store = form => Object.fromEntries(targetFields.map(k => [k, form[field(k)]]));

function settingsForm(s) {
    const host = s.host.value.selfHosted;
    const assets = s.assets.value.s3Target;
    const archive = s.archive.value.archiveOn;
    const backup = host?.backup.value.backupOn;
    const out = {
        repo: s.repo, auth: s.auth,
        largeAssets: {useSeparateS3: literal(!!assets), keepLocalCopy: host?.keepLocalCopy,
            ...(assets && storeForm(assets))},
        archive: {enabled: literal(!!archive), useSeparateS3: literal(!!archive?.store.value.s3Target),
            ...(archive?.store.value.s3Target && storeForm(archive.store.value.s3Target))},
        backup: {enabled: literal(!!backup), ...(backup && storeForm(backup.target)),
            assetsPath: backup?.assetsPath, archivePath: backup?.archivePath},
        host: s.host, retention: s.retention,
    };
    if (host) {
        const {listen, tls, hostnames} = host.public;
        const plain = !!tls.value.plainHttp;
        out.cluster = {listen: addressText(host.cluster.listen)};
        out.httpsWeb = {enabled: literal(!plain), listen: addressText(listen), acmeHosts: hostnames,
            acmeEmail: tls.value.acme?.email ?? literal(''), tlsSelfManaged: literal(!!tls.value.certificateSecret),
            tlsCertPem: tls.value.certificateSecret?.bundle};
    }
    return out;
}

function settings(s) {
    const ownAssets = text(s.largeAssets.useSeparateS3);
    const assets = ownAssets ? choice('s3Target', store(s.largeAssets)) : choice('hostStore');
    const ownArchive = text(s.archive.useSeparateS3);
    const archive = text(s.archive.enabled) ? choice('archiveOn', {store: ownArchive
        ? choice('s3Target', store(s.archive)) : choice('hostStore')}) : choice('archiveOff');
    const result = {assets, archive, host: s.host, auth: s.auth, repo: s.repo, retention: s.retention};
    if (s.host.value.managedHost) return result;
    const web = s.httpsWeb;
    const plain = !text(web.enabled);
    const tls = plain ? choice('plainHttp') : text(web.tlsSelfManaged)
        ? choice('certificateSecret', {bundle: web.tlsCertPem}) : text(web.acmeEmail) !== ''
            ? choice('acme', {email: web.acmeEmail}) : choice('localCa');
    const backup = text(s.backup.enabled) ? choice('backupOn', {
        target: store(s.backup),
        assetsPath: s.backup.assetsPath,
        archivePath: s.backup.archivePath,
    }) : choice('backupOff');
    result.host = choice('selfHosted', {
        public: {listen: address(web.listen), tls, hostnames: web.acmeHosts},
        cluster: {listen: address(s.cluster.listen)}, keepLocalCopy: s.largeAssets.keepLocalCopy, backup,
    });
    return result;
}

export function deploymentForm(d) {
    if (!d) return d;
    const {dependencies, ...deployment} = d;
    const {container, upgradeStrategy, usesHostMounts, ...spec} = d.spec.value.container;
    const {defaultVolume, devShmSizeBytes, ...runtime} = container.runtime;
    resolveDependencies(runtime, dependencies);
    runtime.defaultVolume = {disabled: !!defaultVolume.value.noVolume, containerPath: defaultVolume.value.atPath?.containerPath ?? ''};
    if (devShmSizeBytes !== undefined) runtime.devShmSizeKb = devShmSizeBytes / 1024;
    return {...deployment, spec: {...spec, workload: choice('container', {...container, runtime, upgradeStrategy})}};
}

function deployment(d) {
    if (d.spec.networking?.ingress?.length) throw new Error("Publish hostnames separately in the deployment’s Ingress section.");
    const {workload, ...spec} = d.spec;
    const {upgradeStrategy, source, runtime} = workload.value.container;
    const {defaultVolume, devShmSizeKb, ...fields} = runtime;
    fields.defaultVolume = defaultVolume.disabled ? choice('noVolume') : defaultVolume.containerPath
        ? choice('atPath', {containerPath: defaultVolume.containerPath}) : choice('defaultPath');
    if (devShmSizeKb !== undefined) fields.devShmSizeBytes = devShmSizeKb * 1024;
    const dependencies = declareDependencies(fields);
    const usesHostMounts = !!fields.hostMounts?.length;
    return {...d, dependencies, spec: choice('container', {...spec, usesHostMounts, upgradeStrategy, container: {source, runtime: fields}})};
}

export const instanceForm = instance => ({...instance, state: instance.state - 1});

export function editor(kind, entity) {
    switch (kind) {
        case 'deployment': return deploymentForm(entity);
        case 'instance': return instanceForm(entity);
        case 'systemConfig': return {...entity, settings: settingsForm(entity.settings)};
        case 'secret': case 'asset': case 'plainValue': {
            const {key, directoryId, ...rest} = entity;
            return {...rest, fs: {key, directoryId}};
        }
        case 'grant': return {...entity, builtin: entity.builtin - 1};
        case 'nodeAccessPolicy': return {...entity, builtin: entity.builtin === 1 ? 2 : 0};
        default: return entity;
    }
}

export function record(kind, entity) {
    switch (kind) {
        case 'deployment': return deployment(entity);
        case 'systemConfig': return {...entity, settings: settings(entity.settings)};
        case 'secret': case 'asset': case 'plainValue': {
            const {fs, ...rest} = entity;
            if (kind === 'secret' && rest.spaceId === 0) delete rest.spaceId;
            return {...rest, ...fs};
        }
        case 'authzGrant': return {...entity, builtin: entity.builtin + 1};
        case 'nodeAccessPolicy': return {...entity, builtin: entity.builtin === 2 ? 1 : 2};
        case 'nodeInvite': case 'userInvite': case 'agentSessionInvite': return {...entity, label: entity.label || undefined};
        default: return entity;
    }
}

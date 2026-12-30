import assert from 'node:assert/strict';
import {test} from 'node:test';
import {deploymentDnsLabel} from '../lib/deployment.js';
import {parseIpAddress} from '../lib/ipaddr.js';
import {externalRoutes, setExternalRoutes} from '../lib/connectivity.js';
import {editor, record} from './model.js';
import {LINK_ACTIVE, LINK_REVOKED} from '../lib/userLinks.js';

const choice = (name, value = {}) => ({value: {[name]: value}});

test('rename and approval preserve the full profile including its user handle', () => {
    const current = {id: 7, name: 'alice', email: 'alice@example.org', webAuthnId: new Uint8Array([1, 2, 3]), invite: 4, status: 2};
    for (const edit of [{name: 'alice2'}, {status: 1}]) {
        const next = structuredClone(editor('user', current));
        Object.assign(next, edit);
        assert.deepEqual(record('user', next), {...current, ...edit});
    }
});

test('link revocation changes only the status of the parent record', () => {
    for (const kind of ['userInvite', 'nodeInvite', 'agentSessionInvite', 'userRecovery']) {
        const fields = kind === 'userRecovery' ? {userId: 7} : {label: 'invite', maxUses: 10, uses: 3};
        if (kind === 'agentSessionInvite') fields.userId = 7;
        const current = {id: 5, status: LINK_ACTIVE, expiresAt: new Date(9_000), ...fields};
        const next = structuredClone(editor(kind, current));
        next.status = LINK_REVOKED;
        assert.deepEqual(record(kind, next), {...current, status: LINK_REVOKED});
    }
});
const literal = value => ({value: choice('literal', value)});

test('deployment editing preserves the original name, addresses, volume choice and shared memory', () => {
    assert.equal(deploymentDnsLabel('API__--West'), 'api-west');
    for (const defaultVolume of [choice('noVolume'), choice('defaultPath'), choice('atPath', {containerPath: '/db'})]) {
        const runtime = {devShmSizeBytes: 65536, defaultVolume, envVars: {SELF: choice('ownAddressEnv')}};
        const dependencies = {secrets: [], plainValues: [], assets: [], addresses: [], volumes: []};
        const entity = {name: 'API__--West', dependencies, spec: choice('container', {
            usesHostMounts: false,
            container: {source: {}, runtime}, upgradeStrategy: {}, networking: {},
        })};
        const form = editor('deployment', entity);
        assert.equal(form.spec.workload.value.container.runtime.devShmSizeKb, 64);
        assert.deepEqual(record('deployment', form), entity);
    }
});

test('the browser keeps content, placements and server-only asset metadata separate', () => {
    for (const [kind, entity] of [
        ['secret', {id: 5, purpose: 2}],
        ['secretPlacement', {secretId: 5, key: 'builder'}],
        ['plainValue', {id: 6, spaceId: 3, value: 'config'}],
        ['plainValuePlacement', {plainValueId: 6, spaceId: 3, directoryId: 2, key: 'config'}],
        ['assetPlacement', {assetId: 7, spaceId: 3, key: 'file'}],
    ]) assert.deepEqual(record(kind, editor(kind, entity)), entity);
    const asset = {id: 7, spaceId: 3, contentId: 8};
    assert.deepEqual(record('asset', {...asset, sizeBytes: 5, sha256: new Uint8Array(32)}), asset);
});

test('settings retain independent archive and asset destinations and the retention policy with backup off', () => {
    const bucket = {bucket: literal('test'), endpoint: literal('endpoint'), region: literal('region'),
        accessKeyId: literal('key'), secretAccessKey: {secretId: 2, version: 1}, path: literal('assets')};
    const archive = choice('archiveOn', {store: choice('s3Target', {...bucket, path: literal('logs')})});
    for (const tls of [choice('plainHttp'), choice('localCa'), choice('certificateSecret', {bundle: {secretId: 3, version: 2}})]) {
        const host = choice('selfHosted', {
            public: {listen: {address: parseIpAddress('::1'), port: 8080}, tls, hostnames: literal('localhost')},
            cluster: {listen: {address: choice('anyAddress'), port: 9443}},
            backup: choice('backupOff'), keepLocalCopy: literal(true),
        });
        const forever = {keep: choice('forever')};
        const retention = {configuration: forever, instances: forever, statuses: forever, logs: forever, metrics: {keep: choice('days', {days: 30})}};
        const auth = {publicOrigin: 'https://ui.example.org:8443'};
        const config = {settings: {host, assets: choice('s3Target', bucket), archive, auth, retention}};
        assert.deepEqual(record('systemConfig', editor('systemConfig', config)), config);
    }
});

test('an ingress is a record of its own and no part of a deployment', () => {
    const i = {id: 1, hostname: 'web.example.org', listen: [], config: choice('https', {routes: [
        {pathPrefix: '/', target: {deploymentId: 9, containerPort: 80}, stripPrefix: false, backendProtocol: 2},
    ]})};
    assert.equal(record('ingress', i), i);
    assert.throws(() => record('deployment', {spec: {networking: {ingress: [i]}}}), /separately/);
});

test('deployment forms round trip typed dependency slots in canonical first-use order', () => {
    const secret = version => choice('secret', {secret: {secretId: 4, version}});
    const asset = {assetId: 8, version: 1};
    const runtime = {
        defaultVolume: {disabled: false, containerPath: '/data'},
        envVars: {
            '\u{10000}': secret(4), '\ue000': secret(9), '2': secret(2), '10': secret(7),
            PASS: secret(7), LABEL: choice('plainValue', {plainValue: {plainValueId: 2, version: 6}}),
            PEER: choice('address', {deploymentId: 5, spaceId: 1}),
            CONFIG: choice('asset', {asset}), SELF: choice('ownAddressEnv'),
        },
        crossDeploymentMounts: [{deploymentId: 5, containerPath: '/vol', permission: 1}],
        hostMounts: [{hostPath: '/srv/data', containerPath: '/data', permission: 2}],
        assetMounts: [{asset, containerPath: '/config', permission: 2}],
    };
    const form = {spec: {workload: choice('container', {source: {}, runtime, upgradeStrategy: {}})}};
    const wire = record('deployment', form);
    assert.deepEqual(wire.dependencies, {
        secrets: [7, 2, 9, 4].map(version => ({secretId: 4, version})),
        plainValues: [{plainValueId: 2, version: 6}], assets: [asset],
        addresses: [{deploymentId: 5, spaceId: 1}], volumes: [{deploymentId: 5}],
    });
    const spec = wire.spec.value.container;
    assert.equal(spec.usesHostMounts, true);
    const fields = spec.container.runtime;
    assert.deepEqual(fields.envVars.PASS, choice('secret', {secretIndex: 0}));
    assert.equal(fields.assetMounts[0].assetIndex, 0);
    assert.equal(fields.crossDeploymentMounts[0].volumeIndex, 0);
    const restored = editor('deployment', wire);
    assert.deepEqual(restored, form);
    restored.spec.workload.value.container.runtime.envVars.PASS.value.secret.secret.version = 15;
    assert.equal(wire.dependencies.secrets[0].version, 7);
    assert.equal(restored.spec.workload.value.container.runtime.envVars['10'].value.secret.secret.version, 7);
    fields.envVars.PASS.value.secret.secretIndex = 9;
    assert.throws(() => editor('deployment', wire), /dependency index/);
});

test('external routes can be configured independently', () => {
    const settings = {};
    setExternalRoutes(settings, 'member', 'gateway.example.org:9443, 192.0.2.12:9443');
    setExternalRoutes(settings, 'public', 'https://ui.example.org');
    const {discovery} = settings;
    assert.equal(externalRoutes(discovery, 'member'), 'gateway.example.org:9443, 192.0.2.12:9443');
    assert.equal(externalRoutes(discovery, 'public'), 'https://ui.example.org');
    setExternalRoutes(settings, 'member', '');
    assert.equal(discovery.routing.member, undefined);
    assert.equal(externalRoutes(discovery, 'public'), 'https://ui.example.org');
});

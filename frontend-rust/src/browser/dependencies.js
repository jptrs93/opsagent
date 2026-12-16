// Match Rust's BTreeMap<String, _> order, including non-BMP keys. JavaScript
// sorts UTF-16 code units by default, and enumerates numeric keys first.
function compareKeys([a], [b]) {
    const left = a[Symbol.iterator]();
    for (const right of b) {
        const step = left.next();
        if (step.done) return -1;
        const order = step.value.codePointAt(0) - right.codePointAt(0);
        if (order) return order;
    }
    return left.next().done ? 0 : 1;
}

function slots(items, key) {
    const indexes = new Map();
    return ref => {
        const id = key(ref);
        if (!indexes.has(id)) indexes.set(id, items.push(ref) - 1);
        return indexes.get(id);
    };
}

// Forms and HCL use inline references. Assign slots only when encoding a
// complete write, after any move or edit has rewritten its references.
export function declareDependencies(runtime) {
    const dependencies = {secrets: [], plainValues: [], assets: [], addresses: [], volumes: []};
    const secret = slots(dependencies.secrets, v => [v.secretId, v.version].join('/'));
    const plain = slots(dependencies.plainValues, v => [v.plainValueId, v.version].join('/'));
    const asset = slots(dependencies.assets, v => [v.assetId, v.version].join('/'));
    const address = slots(dependencies.addresses, v => [v.deploymentId, v.spaceId].join('/'));
    const volume = slots(dependencies.volumes, v => v.deploymentId);
    if (runtime.envVars) {
        runtime.envVars = Object.fromEntries(Object.entries(runtime.envVars).sort(compareKeys).map(([k, entry]) => {
            const v = entry.value;
            if (v.secret) return [k, {value: {secret: {secretIndex: secret(v.secret.secret)}}}];
            if (v.plainValue) return [k, {value: {plainValue: {plainValueIndex: plain(v.plainValue.plainValue)}}}];
            if (v.asset) return [k, {value: {asset: {assetIndex: asset(v.asset.asset)}}}];
            if (v.address) return [k, {value: {address: {addressIndex: address(v.address)}}}];
            return [k, entry];
        }));
    }
    if (runtime.crossDeploymentMounts) runtime.crossDeploymentMounts = runtime.crossDeploymentMounts.map(
        ({deploymentId, ...m}) => ({...m, volumeIndex: volume({deploymentId})}));
    if (runtime.assetMounts) runtime.assetMounts = runtime.assetMounts.map(
        ({asset: ref, ...m}) => ({...m, assetIndex: asset(ref)}));
    return dependencies;
}

export function resolveDependencies(runtime, dependencies) {
    // Each use can be edited independently, even when it shares a slot.
    const ref = (items, i) => {
        if (!items[i]) throw new Error('Invalid deployment dependency index.');
        return {...items[i]};
    };
    if (runtime.envVars) {
        runtime.envVars = Object.fromEntries(Object.entries(runtime.envVars).map(([k, entry]) => {
            const v = entry.value;
            if (v.secret) return [k, {value: {secret: {secret: ref(dependencies.secrets, v.secret.secretIndex)}}}];
            if (v.plainValue) return [k, {value: {plainValue: {plainValue: ref(dependencies.plainValues, v.plainValue.plainValueIndex)}}}];
            if (v.asset) return [k, {value: {asset: {asset: ref(dependencies.assets, v.asset.assetIndex)}}}];
            if (v.address) return [k, {value: {address: ref(dependencies.addresses, v.address.addressIndex)}}];
            return [k, entry];
        }));
    }
    if (runtime.crossDeploymentMounts) runtime.crossDeploymentMounts = runtime.crossDeploymentMounts.map(
        ({volumeIndex, ...m}) => ({...m, deploymentId: ref(dependencies.volumes, volumeIndex).deploymentId}));
    if (runtime.assetMounts) runtime.assetMounts = runtime.assetMounts.map(
        ({assetIndex, ...m}) => ({...m, asset: ref(dependencies.assets, assetIndex)}));
}

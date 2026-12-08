import {formatValue} from "../components/lineChart.js";
import {lawName, pathText} from "./writeRefusal.js";

export const DEVICE_NVIDIA_GPU = 1;
export const MIN_MEMORY_BYTES = 4 * 1024 * 1024;
export const MAX_U32 = 4294967295;

export const TARGET_FINALIZED = 2;
export const TARGET_PENDING = 5;

const MiB = 1024 * 1024;

export const MEMORY_UNITS = [
    {value: 'B', label: 'bytes', factor: 1},
    {value: 'MiB', label: 'MiB', factor: MiB},
    {value: 'GiB', label: 'GiB', factor: 1024 * MiB},
];

const stated = value => value !== undefined && value !== null;

export const memoryUnitFactor = unit => MEMORY_UNITS.find(item => item.value === unit)?.factor || 0;

export function memoryFormState(bytes) {
    const value = Number(bytes || 0);
    if (!Number.isSafeInteger(value) || value <= 0) return {value: '', unit: 'MiB'};
    for (const unit of [...MEMORY_UNITS].reverse()) {
        if (value % unit.factor === 0) return {value: String(value / unit.factor), unit: unit.value};
    }
    return {value: String(value), unit: 'B'};
}

export function cpuMillisOf(text) {
    const raw = String(text ?? '').trim();
    if (!/^[0-9]+(\.[0-9]{1,3})?$/.test(raw)) return NaN;
    return Math.round(Number(raw) * 1000);
}

export const cpusText = millis => String(Number(millis || 0) / 1000);

export const gpuCount = resources => (resources?.devices || [])
    .filter(device => Number(device.kind) === DEVICE_NVIDIA_GPU)
    .reduce((sum, device) => sum + Number(device.count || 0), 0);

export function resourcesOf({memoryBytes, cpuMillis, cpuLimitMillis, gpus}) {
    const out = {};
    if (stated(memoryBytes)) out.memoryBytes = memoryBytes;
    if (stated(cpuMillis)) out.cpuMillis = cpuMillis;
    if (stated(cpuLimitMillis)) out.cpuLimitMillis = cpuLimitMillis;
    if (stated(gpus)) out.devices = [{kind: DEVICE_NVIDIA_GPU, count: gpus}];
    return Object.keys(out).length ? out : undefined;
}

export function normalResources(resources) {
    if (!resources) return undefined;
    const devices = (resources.devices || [])
        .filter(device => Number(device.count || 0) > 0)
        .sort((a, b) => Number(a.kind) - Number(b.kind));
    if (!stated(resources.memoryBytes) && !stated(resources.cpuMillis) && !stated(resources.cpuLimitMillis) && !devices.length) return undefined;
    return {...resources, devices};
}

const plural = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`;

export function resourceProblems(resources, {rollover = false, capacity, nodeName = ''} = {}) {
    const problems = [];
    const add = (field, text) => problems.push({field, text});
    const node = nodeName || 'the node';
    const {memoryBytes, cpuMillis, cpuLimitMillis} = resources || {};
    const devices = resources?.devices || [];
    const gpus = gpuCount(resources);

    if (stated(memoryBytes) && memoryBytes < MIN_MEMORY_BYTES) add('memory', 'Memory must be at least 4 MiB.');
    else if (stated(memoryBytes) && capacity && memoryBytes > Number(capacity.memoryBytes || 0)) {
        add('memory', `Memory is more than the ${formatValue(Number(capacity.memoryBytes || 0), 'bytes')} of ${node}.`);
    }
    if (stated(cpuMillis) && cpuMillis < 1) add('cpu', 'The CPU reservation must be at least a thousandth of a CPU.');
    else if (stated(cpuMillis) && cpuMillis > MAX_U32) add('cpu', 'The CPU reservation is too large.');
    else if (stated(cpuMillis) && capacity && cpuMillis > 1000 * Number(capacity.cpuCount || 0)) {
        add('cpu', `The CPU reservation is more than the ${plural(Number(capacity.cpuCount || 0), 'CPU')} of ${node}.`);
    }
    if (stated(cpuLimitMillis) && cpuLimitMillis < 1) add('cpuLimit', 'The CPU limit must be at least a thousandth of a CPU.');
    else if (stated(cpuLimitMillis) && cpuLimitMillis > MAX_U32) add('cpuLimit', 'The CPU limit is too large.');
    else if (stated(cpuLimitMillis) && stated(cpuMillis) && cpuLimitMillis < cpuMillis) add('cpuLimit', 'The CPU limit must be at least the CPU reservation.');

    if (devices.some(device => Number(device.count || 0) < 1)) add('gpus', 'The number of GPUs must be at least 1.');
    else if (gpus > MAX_U32) add('gpus', 'The number of GPUs is too large.');
    else if (gpus > 0 && rollover) add('gpus', 'A deployment with a GPU needs the Re-create upgrade strategy: a rollover would hold the GPU twice.');
    else if (gpus > 0 && capacity) {
        const has = (capacity.devices || []).filter(device => Number(device.kind) === DEVICE_NVIDIA_GPU).length;
        if (gpus > has) add('gpus', has ? `More GPUs than the ${plural(has, 'NVIDIA GPU')} of ${node}.` : `${nodeName || 'The node'} has no NVIDIA GPU.`);
    }
    return problems;
}

const WITHIN_CAPACITY = 'Deployment.resources_within_node_capacity';
const RESOURCES = 'Deployment.DeploymentSpec.ContainerSpec.ContainerRuntime.ContainerResources.';
const LAW_TEXT = {
    'Deployment.DeploymentSpec.ContainerSpec.devices_need_recreate': 'A deployment with a GPU needs the Re-create upgrade strategy: a rollover would hold the GPU twice.',
    [`${RESOURCES}states_a_resource`]: 'The resources state nothing. Leave them out, or state memory, CPU or a GPU.',
    [`${RESOURCES}memory_at_least_4_mib`]: 'Memory must be at least 4 MiB.',
    [`${RESOURCES}cpu_limit_at_least_reservation`]: 'The CPU limit must be at least the CPU reservation.',
    [`${RESOURCES}devices_sorted_unique`]: 'The devices must be in order of their kind, each kind once.',
};
const CAPACITY_FIELD = {1: 'Memory is', 2: 'The CPU reservation is', 4: 'The number of GPUs is'};

export function resourcesRefusalText(error, nodeName = '') {
    const violations = error?.refusal?.violations || [];
    const node = nodeName || 'the node';
    const texts = [];
    for (const violation of violations) {
        const [name] = lawName(violation.law);
        if (name === WITHIN_CAPACITY) {
            const fields = (violation.paths || []).map(path => /\|1\.2\.12\.(\d+)/.exec(pathText(path))?.[1]).map(n => CAPACITY_FIELD[n]).filter(Boolean);
            if (fields.length) texts.push(...fields.map(field => `${field} more than ${node} has in total.`));
            else texts.push(`The resources are more than ${node} has in total, or it has not stated its capacity.`);
        } else if (LAW_TEXT[name]) texts.push(LAW_TEXT[name]);
    }
    return [...new Set(texts)].join(' ');
}

const WAITS_FOR = {1: 'memory', 2: 'CPU', 3: 'a GPU'};

export const PENDING_LABELS = ['Waiting for memory', 'Waiting for CPU', 'Waiting for a GPU', 'Waiting for room'];

export const pendingLabel = resource => `Waiting for ${WAITS_FOR[Number(resource)] || 'room'}`;

export const pendingText = (resource, nodeName) =>
    `${pendingLabel(resource)}${nodeName ? ` on ${nodeName}` : ''}. The instance starts when the node has room for what it reserves.`;

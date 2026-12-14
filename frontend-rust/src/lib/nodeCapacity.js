import {formatValue} from "../components/lineChart.js";
import {DEVICE_NVIDIA_GPU, TARGET_FINALIZED, TARGET_PENDING, gpuCount} from "./containerResources.js";

const ARCHITECTURES = {1: "amd64", 2: "arm64"};
const DEVICE_KINDS = {1: "NVIDIA GPU"};

// machineSummary is the architecture and the capacity a node states of its
// machine, on one line, or '' when the node has stated none (a node of a
// release up to v0.0.643 until its first report).
export function machineSummary(reported) {
    const capacity = reported?.capacity;
    if (!capacity) return '';
    const cpus = Number(capacity.cpuCount || 0);
    return [
        ARCHITECTURES[reported.architecture] || "unknown architecture",
        `${cpus} ${cpus === 1 ? "CPU" : "CPUs"}`,
        `${formatValue(Number(capacity.memoryBytes || 0), 'bytes')} memory`,
        `${formatValue(Number(capacity.diskBytes || 0), 'bytes')} disk`,
    ].join(" · ");
}

// machineDevices is a line for each device a node states, in the order it
// states them.
export function machineDevices(reported) {
    return (reported?.capacity?.devices || []).map(device => ({
        id: device.id,
        label: [
            device.model || DEVICE_KINDS[device.kind] || "unknown device",
            device.memoryBytes ? formatValue(Number(device.memoryBytes), 'bytes') : '',
        ].filter(Boolean).join(" · "),
    }));
}

const MiB = 1024 * 1024;
const MEMORY_RESERVE_MIN = 500 * MiB;
const MEMORY_RESERVE_MAX = 8 * 1024 * MiB;

export function memoryReserveBytes(memoryBytes) {
    return Math.min(Math.max(Math.floor(memoryBytes / 20), MEMORY_RESERVE_MIN), MEMORY_RESERVE_MAX, memoryBytes);
}

export function placeable(capacity) {
    if (!capacity) return null;
    const memory = Number(capacity.memoryBytes || 0);
    return {
        memoryBytes: memory - memoryReserveBytes(memory),
        cpuMillis: 1000 * Number(capacity.cpuCount || 0),
        gpus: (capacity.devices || []).filter(device => Number(device.kind) === DEVICE_NVIDIA_GPU).length,
    };
}

export function reservedOn(nodeId, rows) {
    const out = {memoryBytes: 0, cpuMillis: 0, gpus: 0, instances: 0, unknown: 0, holders: new Map()};
    for (const row of rows || []) {
        for (const state of row.instances || []) {
            const instance = state.instance || {};
            const target = Number(instance.state || 0);
            if (Number(instance.nodeId || 0) !== Number(nodeId) || target === TARGET_PENDING || target === TARGET_FINALIZED) continue;
            const name = row.config?.deployment?.name || `deployment ${instance.deployment?.deploymentId}`;
            for (const id of state.status?.runner?.devices || []) out.holders.set(id, {deployment: name, instanceId: Number(instance.id)});
            if (!state.config) {
                out.unknown++;
                continue;
            }
            const resources = state.config.deployment?.spec?.workload?.value?.container?.runtime?.resources;
            out.instances++;
            out.memoryBytes += Number(resources?.memoryBytes || 0);
            out.cpuMillis += Number(resources?.cpuMillis || 0);
            out.gpus += gpuCount(resources);
        }
    }
    return out;
}

export function reservationLines(capacity, reserved) {
    const room = placeable(capacity);
    if (!room) return [];
    const cpus = millis => String(millis / 1000);
    return [
        {key: 'memory', label: 'Memory', text: `${formatValue(reserved.memoryBytes, 'bytes')} of ${formatValue(room.memoryBytes, 'bytes')}`, over: reserved.memoryBytes > room.memoryBytes},
        {key: 'cpu', label: 'CPU', text: `${cpus(reserved.cpuMillis)} of ${cpus(room.cpuMillis)} CPUs`, over: reserved.cpuMillis > room.cpuMillis},
        {key: 'gpus', label: 'GPUs', text: `${reserved.gpus} of ${room.gpus}`, over: reserved.gpus > room.gpus},
    ];
}

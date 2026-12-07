import {formatValue} from "../components/lineChart.js";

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

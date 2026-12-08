import {test} from "node:test";
import assert from "node:assert/strict";
import {
    cpuMillisOf, cpusText, gpuCount, memoryFormState, normalResources, pendingLabel, pendingText,
    resourceProblems, resourcesOf, resourcesRefusalText,
} from "./containerResources.js";
import {refusalOf} from "./writeRefusal.js";

const GiB = 1024 ** 3;
const MiB = 1024 ** 2;

test("memory reads in the largest unit that holds it whole", () => {
    assert.deepEqual(memoryFormState(2 * GiB), {value: "2", unit: "GiB"});
    assert.deepEqual(memoryFormState(1536 * MiB), {value: "1536", unit: "MiB"});
    assert.deepEqual(memoryFormState(5000000), {value: "5000000", unit: "B"});
    assert.deepEqual(memoryFormState(undefined), {value: "", unit: "MiB"});
});

test("CPUs are written with up to three decimals and held as thousandths", () => {
    assert.equal(cpuMillisOf("0.5"), 500);
    assert.equal(cpuMillisOf(" 2 "), 2000);
    assert.equal(cpuMillisOf("1.125"), 1125);
    assert.equal(cpuMillisOf("0.001"), 1);
    assert.ok(Number.isNaN(cpuMillisOf("0.0005")));
    assert.ok(Number.isNaN(cpuMillisOf("-1")));
    assert.ok(Number.isNaN(cpuMillisOf("1e3")));
    assert.ok(Number.isNaN(cpuMillisOf("")));
    assert.equal(cpusText(500), "0.5");
    assert.equal(cpusText(2000), "2");
    assert.equal(cpuMillisOf(cpusText(1125)), 1125);
});

test("resources state only what is stated, and none when nothing is", () => {
    assert.equal(resourcesOf({}), undefined);
    assert.deepEqual(resourcesOf({cpuLimitMillis: 250}), {cpuLimitMillis: 250});
    assert.deepEqual(resourcesOf({memoryBytes: GiB, cpuMillis: 500, gpus: 2}), {memoryBytes: GiB, cpuMillis: 500, devices: [{kind: 1, count: 2}]});
    assert.equal(gpuCount({devices: [{kind: 1, count: 2}]}), 2);
    assert.equal(gpuCount(undefined), 0);
});

test("the normal form leaves out empty resources and zero counts and orders the devices", () => {
    assert.equal(normalResources(undefined), undefined);
    assert.equal(normalResources({devices: []}), undefined);
    assert.equal(normalResources({devices: [{kind: 1, count: 0}]}), undefined);
    assert.deepEqual(normalResources({cpuMillis: 1, devices: [{kind: 2, count: 1}, {kind: 1, count: 1}]}), {cpuMillis: 1, devices: [{kind: 1, count: 1}, {kind: 2, count: 1}]});
});

test("the value laws are named by the field they are of", () => {
    const fields = (resources, options) => resourceProblems(resources, options).map(problem => problem.field);
    assert.deepEqual(resourceProblems(undefined), []);
    assert.deepEqual(resourceProblems({memoryBytes: 4 * MiB, cpuMillis: 1, cpuLimitMillis: 1, devices: [{kind: 1, count: 1}]}), []);
    assert.deepEqual(fields({memoryBytes: 4 * MiB - 1}), ["memory"]);
    assert.deepEqual(fields({cpuMillis: 0}), ["cpu"]);
    assert.deepEqual(fields({cpuLimitMillis: 0}), ["cpuLimit"]);
    assert.deepEqual(fields({cpuMillis: 500, cpuLimitMillis: 499}), ["cpuLimit"]);
    assert.deepEqual(fields({cpuLimitMillis: 499}), []);
    assert.deepEqual(fields({devices: [{kind: 1, count: 0}]}), ["gpus"]);
    assert.deepEqual(resourceProblems({devices: [{kind: 1, count: 1}]}, {rollover: true}),
        [{field: "gpus", text: "A deployment with a GPU needs the Re-create upgrade strategy: a rollover would hold the GPU twice."}]);
    assert.deepEqual(fields({cpuMillis: 500}, {rollover: true}), []);
});

test("resources are checked against the total capacity of the node, and not when it states none", () => {
    const capacity = {cpuCount: 8, memoryBytes: 16 * GiB, devices: [{kind: 1, id: "GPU-a"}]};
    const texts = resources => resourceProblems(resources, {capacity, nodeName: "worker-1"}).map(problem => problem.text);
    assert.deepEqual(texts({memoryBytes: 16 * GiB, cpuMillis: 8000, devices: [{kind: 1, count: 1}]}), []);
    assert.deepEqual(texts({memoryBytes: 16 * GiB + 1}), ["Memory is more than the 16.0 GiB of worker-1."]);
    assert.deepEqual(texts({cpuMillis: 8001}), ["The CPU reservation is more than the 8 CPUs of worker-1."]);
    assert.deepEqual(texts({cpuLimitMillis: 64000}), []);
    assert.deepEqual(texts({devices: [{kind: 1, count: 2}]}), ["More GPUs than the 1 NVIDIA GPU of worker-1."]);
    assert.deepEqual(resourceProblems({devices: [{kind: 1, count: 1}]}, {capacity: {cpuCount: 1, memoryBytes: GiB, devices: []}}), [{field: "gpus", text: "The node has no NVIDIA GPU."}]);
    assert.deepEqual(resourceProblems({memoryBytes: 1024 * GiB, cpuMillis: 512000, devices: [{kind: 1, count: 8}]}), []);
});

const field = n => ({kind: 1, n});
const specPath = (...last) => ({steps: [field(4), field(1), {kind: 4, n: 1}, field(2), field(12), ...last.map(field)]});
const refused = (...violations) => ({refusal: refusalOf({rejection: {value: {laws: {mutations: [{violations}]}}}})});
const law = (level, owner, ownerN, n) => ({module: 2, level, owner, ownerN, kind: 1, n});

test("a write refused over the capacity of the node names the resource", () => {
    const capacity = law(4, 1, 1, 26);
    assert.equal(resourcesRefusalText(refused({law: capacity, paths: [specPath(1)]}), "worker-1"), "Memory is more than worker-1 has in total.");
    assert.equal(resourcesRefusalText(refused({law: capacity, paths: [specPath(2), specPath(4)]}), "worker-1"),
        "The CPU reservation is more than worker-1 has in total. The number of GPUs is more than worker-1 has in total.");
    assert.equal(resourcesRefusalText(refused({law: capacity, paths: []})), "The resources are more than the node has in total, or it has not stated its capacity.");
});

test("a write refused by a value law of the resources reads as its sentence, and any other refusal as none", () => {
    assert.equal(resourcesRefusalText(refused({law: law(1, 2, 60, 2), paths: [specPath(1)]})), "Memory must be at least 4 MiB.");
    assert.equal(resourcesRefusalText(refused({law: law(1, 2, 16, 5), paths: []})), "A deployment with a GPU needs the Re-create upgrade strategy: a rollover would hold the GPU twice.");
    assert.equal(resourcesRefusalText(refused({law: law(3, 1, 1, 13), paths: []})), "");
    assert.equal(resourcesRefusalText(new Error("offline")), "");
});

test("a pending instance says what it waits for and where", () => {
    assert.equal(pendingLabel(1), "Waiting for memory");
    assert.equal(pendingLabel(2), "Waiting for CPU");
    assert.equal(pendingLabel(3), "Waiting for a GPU");
    assert.equal(pendingLabel(0), "Waiting for room");
    assert.match(pendingText(1, "worker-1"), /^Waiting for memory on worker-1\. /);
    assert.match(pendingText(3, ""), /^Waiting for a GPU\. /);
});

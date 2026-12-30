import assert from "node:assert/strict";
import {test} from "node:test";
import {
    DeploymentCreationUpdate,
    localSourceLayers,
    overallSourceStatus,
    SOURCE_CONTAINER_IMAGE,
    SOURCE_NIX_IMAGE_BUILD,
} from "./deploymentCreationUpdate.js";
import {formInvalidReason} from "./deploymentForm.js";
import {parseIpPrefix} from "../lib/ipaddr.js";

const containerOf = spec => spec.workload.value.container;

const REPO = "github.com/acme/platform";
const FLAKE = "services/web/flake.nix";
const SHA_A = "a".repeat(40);
const SHA_B = "b".repeat(40);
const SHA_C = "c".repeat(40);

const settle = () => new Promise(resolve => setTimeout(resolve, 5));

// A fake validate endpoint answering every request shape the model builds,
// recording each request so tests can assert what was asked.
function fakeValidate({branches = ["main", "dev"], commits = {main: [SHA_A, SHA_B], dev: [SHA_C]}, flakeMissingAt = [], repoError = "", tags = ["1.2.0", "1.1.0"], imageError = ""} = {}) {
    const requests = [];
    const validateSource = async request => {
        requests.push(request);
        if (request.source.containerImage) {
            return {source: {containerImage: {
                image: imageError ? {checked: true, ok: false, message: imageError} : {checked: true, ok: true, message: "Image accessible."},
                tags: imageError ? [] : tags.map(id => ({id, label: id, time: new Date("2026-01-01T00:00:00Z")})),
            }}};
        }
        const src = request.source.nixImageBuild;
        const res = {checkedRepoUrl: src.repoUrl};
        if (repoError) {
            res.gitRepository = {checked: true, ok: false, message: repoError};
            res.availableBranches = {loaded: true, errorMessage: repoError};
            if (src.checkBranch) { res.checkedBranch = src.selectedBranch; res.branchCheck = {checked: true, ok: false, message: repoError}; }
            return {source: {nixImageBuild: res}};
        }
        res.gitRepository = {checked: true, ok: true, message: "Repo accessible."};
        if (src.refreshAvailableBranches || src.checkBranch) res.availableBranches = {loaded: true, branches};
        if (src.checkBranch) {
            res.checkedBranch = src.selectedBranch;
            res.branchCheck = branches.includes(src.selectedBranch)
                ? {checked: true, ok: true, message: "Branch exists."}
                : {checked: true, ok: false, message: `Branch '${src.selectedBranch}' doesn't exist.`};
        }
        if (src.refreshAvailableCommits) {
            res.availableCommits = {loaded: true, branch: src.selectedBranch, commits: (commits[src.selectedBranch] || []).map(id => ({id, label: `commit ${id.slice(0, 3)}`, time: new Date("2026-02-01T00:00:00Z")}))};
        }
        if (src.checkCommit && src.checkFlakePath) {
            const id = src.selectedCommit?.id || "";
            res.checkedCommit = {id};
            res.commitCheck = {checked: true, ok: true, message: "Commit exists."};
            res.checkedFlakePath = src.selectedFlakePath;
            res.nixFlakeFile = flakeMissingAt.includes(id)
                ? {checked: true, ok: false, message: `Flake path not found at ${id.slice(0, 7)}.`}
                : {checked: true, ok: true, message: `Flake path '${src.selectedFlakePath}' is a regular file.`};
        }
        return {source: {nixImageBuild: res}};
    };
    return {validateSource, requests};
}

const nixCreate = (fake, {repo = REPO, flake = FLAKE} = {}) => {
    const model = new DeploymentCreationUpdate({mode: "create", validateSource: fake.validateSource});
    model.form.sourceType.val = SOURCE_NIX_IMAGE_BUILD;
    model.form.nixRepo.val = repo;
    model.form.nixFlake.val = flake;
    return model;
};

const nixDeployment = ({version = SHA_A, running = true} = {}) => ({
    deployment: {
        id: 7,
        name: "web",
        spaceId: 1,
        scheduling: {running, placement: {value: {dedicatedNodes: {nodes: [11]}}}},
        spec: {workload: {value: {container: {
            source: {value: {nixImageBuild: {repo: REPO, flake: FLAKE, version}}},
        }}}, networking: {mode: 1}},
    },
    meta: {version: 3, blockSeq: 30},
});
const nixRow = ({version = SHA_A, running = true} = {}) => ({
    id: 7, version: 3, spaceId: 1, name: "web", variant: SOURCE_NIX_IMAGE_BUILD, deployedVersion: version, desiredRunning: running, runnerType: "container",
});

test("local layers: blank form is unvalidated, not invalid", () => {
    const layers = localSourceLayers({type: SOURCE_NIX_IMAGE_BUILD, repo: "", flake: "", target: "", image: ""});
    assert.equal(layers.repo.status, "unvalidated");
    assert.equal(layers.flake.status, "unvalidated");
    assert.equal(layers.target.status, "ok");
    assert.equal(overallSourceStatus(layers), "unvalidated");
});

test("local layers: flake path and target rules are errors", () => {
    const layers = localSourceLayers({type: SOURCE_NIX_IMAGE_BUILD, repo: REPO, flake: "/abs/flake.nix", target: "web", image: ""});
    assert.equal(layers.flake.status, "error");
    assert.equal(layers.target.status, "error");
    assert.equal(overallSourceStatus(layers), "error");
});

test("overall status is the union of the layers", () => {
    const ok = {status: "ok", message: ""};
    const trusted = {status: "trusted", message: ""};
    assert.equal(overallSourceStatus({a: trusted, b: trusted}), "trusted");
    assert.equal(overallSourceStatus({a: trusted, b: ok}), "ok");
    assert.equal(overallSourceStatus({a: ok, b: {status: "checking", message: ""}}), "checking");
    assert.equal(overallSourceStatus({a: ok, b: {status: "unvalidated", message: ""}}), "unvalidated");
    assert.equal(overallSourceStatus({a: {status: "error", message: ""}, b: {status: "checking", message: ""}}), "error");
    assert.equal(overallSourceStatus({}), "unvalidated");
});

test("create: typing issues no requests; validate lists branches then commits and selects nothing", async () => {
    const fake = fakeValidate();
    const model = nixCreate(fake);
    await settle();
    assert.equal(fake.requests.length, 0);
    assert.equal(model.overallStatus(), "unvalidated");
    assert.match(model.runningInvalidReason(), /Validate the source/);

    const ok = await model.validate();
    assert.equal(ok, true);
    assert.equal(fake.requests.length, 2, "repository listing, then commits of main");
    assert.equal(fake.requests[0].source.nixImageBuild.refreshAvailableBranches, true);
    assert.equal(fake.requests[0].source.nixImageBuild.selectedBranch, "");
    assert.equal(fake.requests[1].source.nixImageBuild.selectedBranch, "main");
    assert.deepEqual(model.nixImageBuild.branches.val, ["main", "dev"]);
    assert.equal(model.nixImageBuild.selectedBranch.val, "main");
    assert.equal(model.nixImageBuild.commits.val.length, 2);
    assert.equal(model.nixImageBuild.selectedCommit.val, "");
    assert.equal(model.overallStatus(), "ok");
    assert.equal(model.versions.val.loaded, true);
    assert.match(model.runningInvalidReason(), /Select a version/);
});

test("create: selecting a commit checks the flake there; a missing flake is an error", async () => {
    const fake = fakeValidate({flakeMissingAt: [SHA_B]});
    const model = nixCreate(fake);
    await model.validate();
    model.selectVersion(SHA_A);
    await settle();
    assert.equal(fake.requests.length, 3);
    assert.equal(fake.requests[2].source.nixImageBuild.checkFlakePath, true);
    assert.equal(fake.requests[2].source.nixImageBuild.selectedCommit.id, SHA_A);
    assert.equal(model.layerStatus("flake").status, "ok");
    assert.equal(model.runningInvalidReason(), "");
    assert.equal(containerOf(model.toCreatePayload().spec).source.value.nixImageBuild.version, SHA_A);
    assert.deepEqual(model.toCreatePayload().scheduling, {running: true, placement: {value: {dedicatedNodes: {nodes: []}}}});

    model.selectVersion(SHA_B);
    await settle();
    assert.equal(model.layerStatus("flake").status, "error");
    assert.equal(model.overallStatus(), "error");
    assert.match(model.sourceInvalidReason(), /Flake path: Flake path not found/);
});

test("create: a source edit drops the layers and lists; a repository edit drops the selection too", async () => {
    const fake = fakeValidate();
    const model = nixCreate(fake);
    await model.validate();
    model.selectVersion(SHA_A);
    await settle();
    assert.equal(model.overallStatus(), "ok");

    model.form.nixFlake.val = "other/flake.nix";
    await settle();
    assert.equal(model.overallStatus(), "unvalidated");
    assert.equal(model.versions.val.loaded, false);
    assert.equal(model.nixImageBuild.commits.val.length, 0);
    assert.equal(model.nixImageBuild.selectedCommit.val, SHA_A, "flake edit keeps the commit");

    model.form.nixRepo.val = "github.com/acme/other";
    await settle();
    assert.equal(model.nixImageBuild.selectedCommit.val, "", "repository edit clears the commit");
    assert.equal(fake.requests.length, 3, "edits issue no requests");
});

test("create: re-validate with a known branch is a single listing request", async () => {
    const fake = fakeValidate();
    const model = nixCreate(fake);
    await model.validate();
    model.form.nixFlake.val = "other/flake.nix";
    await settle();
    // The branch survives a flake edit, so one combined request lists both.
    await model.validate();
    assert.equal(fake.requests.length, 3);
    const last = fake.requests[2].source.nixImageBuild;
    assert.equal(last.selectedBranch, "main");
    assert.equal(last.refreshAvailableBranches, true);
    assert.equal(last.refreshAvailableCommits, true);
    assert.equal(model.overallStatus(), "ok");
});

test("create: branch change lists that branch's commits", async () => {
    const fake = fakeValidate();
    const model = nixCreate(fake);
    await model.validate();
    await model.selectBranch("dev");
    assert.equal(model.nixImageBuild.selectedBranch.val, "dev");
    assert.deepEqual(model.nixImageBuild.commits.val.map(item => item.id), [SHA_C]);
    assert.equal(fake.requests.at(-1).source.nixImageBuild.selectedBranch, "dev");
});

test("create: a rejected repository is an error layer and blocks saving", async () => {
    const fake = fakeValidate({repoError: "Repository is not accessible."});
    const model = nixCreate(fake);
    const ok = await model.validate();
    assert.equal(ok, false);
    assert.equal(model.layerStatus("repo").status, "error");
    assert.match(model.sourceInvalidReason(), /Repository: Repository is not accessible/);
    assert.equal(model.versions.val.error, "Repository is not accessible.");
});

test("create: validate refuses while required fields are missing", async () => {
    const fake = fakeValidate();
    const model = nixCreate(fake, {flake: ""});
    assert.equal(await model.validate(), false);
    assert.equal(fake.requests.length, 0);
    assert.equal(model.layerStatus("flake").message, "Flake path is required.");
});

test("create: stale responses are dropped when the source changes mid-flight", async () => {
    let release;
    const gate = new Promise(resolve => { release = resolve; });
    const inner = fakeValidate();
    const validateSource = async request => { await gate; return inner.validateSource(request); };
    const model = nixCreate({validateSource});
    const pending = model.validate();
    model.form.nixRepo.val = "github.com/acme/other";
    await settle();
    release();
    assert.equal(await pending, false);
    assert.equal(model.overallStatus(), "unvalidated");
    assert.equal(model.versions.val.loaded, false);
});

test("update: an unchanged source is trusted and needs no request to save running", async () => {
    const fake = fakeValidate();
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment: nixDeployment(), validateSource: fake.validateSource});
    await settle();
    assert.equal(model.overallStatus(), "trusted");
    assert.equal(model.sourceValid(), true);
    assert.equal(model.nixImageBuild.selectedCommit.val, SHA_A);
    assert.equal(model.runningInvalidReason(), "");
    assert.equal(fake.requests.length, 0);
    assert.equal(model.toUpdatePayload(), null, "nothing changed");
});

test("update: a trusted source lists lazily through the deployment versions endpoint", async () => {
    const fake = fakeValidate();
    const calls = [];
    const loadDeploymentVersions = async request => {
        calls.push(request);
        return {deploymentId: 7, source: {nixImageBuild: {branches: ["main", "release"], selectedBranch: "release", commits: [{id: SHA_A, label: "deployed", time: new Date(0)}]}}};
    };
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment: nixDeployment(), validateSource: fake.validateSource, loadDeploymentVersions});
    await model.ensureVersionsLoaded();
    assert.deepEqual(calls, [{deploymentId: 7}]);
    assert.equal(model.nixImageBuild.selectedBranch.val, "release");
    assert.equal(model.versionEntry()?.label, "deployed");
    await model.ensureVersionsLoaded();
    assert.equal(calls.length, 1, "loaded once");
    assert.equal(fake.requests.length, 0);
});

test("update: a trusted source selecting another commit skips the flake check", async () => {
    const fake = fakeValidate();
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment: nixDeployment(), validateSource: fake.validateSource});
    model.selectVersion(SHA_B);
    await settle();
    assert.equal(fake.requests.length, 0);
    assert.equal(model.overallStatus(), "trusted");
    assert.deepEqual(model.toUpdatePayload().update, {versionOnly: {targetVersion: SHA_B}});
});

test("update: an edited repository drops trust until validated; the old commit is cleared", async () => {
    const fake = fakeValidate();
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment: nixDeployment(), validateSource: fake.validateSource});
    model.form.nixRepo.val = "github.com/acme/other";
    await settle();
    assert.equal(model.overallStatus(), "unvalidated");
    assert.equal(model.nixImageBuild.selectedCommit.val, "");
    assert.match(model.runningInvalidReason(), /Validate the source/);
    model.form.nixRepo.val = REPO;
    await settle();
    assert.equal(model.overallStatus(), "trusted", "back to the saved tuple");
});

test("update: a stopped deployment may retarget its version as a spec update", async () => {
    const fake = fakeValidate();
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow({running: false}), deployment: nixDeployment({running: false}), validateSource: fake.validateSource});
    model.selectVersion(SHA_B);
    await settle();
    const payload = model.toUpdatePayload();
    assert.equal(containerOf(payload.update.spec.spec).source.value.nixImageBuild.version, SHA_B);
    assert.equal(payload.update.spec.spec.networking.mode, 1);
    assert.equal(model.toRunningPayload(payload), null, "the deployment stays stopped");
});

test("update: a stopped deployment with a partial sha cannot save", async () => {
    const fake = fakeValidate();
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow({running: false}), deployment: nixDeployment({running: false}), validateSource: fake.validateSource});
    model.selectVersion("abc123");
    await settle();
    assert.equal(model.versionInvalidReason(), "Version must be a full 40-character commit sha.");
});

test("code mode: replacing the document re-syncs the source and checks a new commit when valid", async () => {
    const fake = fakeValidate();
    const model = nixCreate(fake);
    await model.validate();
    const document = model.toDocument();
    containerOf(document.spec).source.value.nixImageBuild.version = SHA_B;
    model.replaceDocument(document);
    await settle();
    assert.equal(model.nixImageBuild.selectedCommit.val, SHA_B);
    assert.equal(model.overallStatus(), "ok");
    assert.equal(fake.requests.at(-1).source.nixImageBuild.selectedCommit.id, SHA_B);

    // A document that changes the repository resets the layers instead.
    const other = model.toDocument();
    containerOf(other.spec).source.value.nixImageBuild.repo = "github.com/acme/other";
    const before = fake.requests.length;
    model.replaceDocument(other);
    await settle();
    assert.equal(model.overallStatus(), "unvalidated");
    assert.equal(fake.requests.length, before, "no request without a validate");
});

test("image: validate lists tags; the reference's own tag pins the version", async () => {
    const fake = fakeValidate();
    const model = new DeploymentCreationUpdate({mode: "create", validateSource: fake.validateSource});
    model.form.sourceType.val = SOURCE_CONTAINER_IMAGE;
    model.form.containerImage.val = "docker.io/library/postgres";
    await settle();
    assert.equal(model.overallStatus(), "unvalidated");
    assert.equal(await model.validate(), true);
    assert.equal(fake.requests.length, 1);
    assert.equal(model.containerImage.tags.val.length, 2);
    assert.match(model.layerStatus("image").message, /2 tags/);
    assert.match(model.runningInvalidReason(), /Select a version/);
    model.selectVersion("1.1.0");
    assert.equal(model.runningInvalidReason(), "");
    assert.deepEqual(model.versionOptions().map(item => item.apply), ["1.2.0", "1.1.0"]);

    // A tag typed into the reference selects that version; the repository is
    // unchanged, so the validated layers survive.
    model.form.containerImage.val = "docker.io/library/postgres:18";
    await settle();
    assert.equal(model.explicitImageVersion(), "18");
    assert.equal(model.selectedTargetVersion(), "18");
    assert.equal(model.overallStatus(), "ok");
    assert.equal(containerOf(model.toDocument().spec).source.value.remoteImage.image, "docker.io/library/postgres");
    assert.equal(containerOf(model.toDocument().spec).source.value.remoteImage.version, "18");
});

test("image: an unchanged saved image is trusted even when the deployment is stopped", async () => {
    const fake = fakeValidate();
    const deployment = {
        deployment: {id: 9, name: "db", spaceId: 1, scheduling: {running: false, placement: {value: {dedicatedNodes: {nodes: [11]}}}}, spec: {workload: {value: {container: {source: {value: {remoteImage: {image: "docker.io/library/postgres", version: "17"}}}}}}}},
        meta: {version: 1},
    };
    const row = {id: 9, version: 1, spaceId: 1, name: "db", variant: SOURCE_CONTAINER_IMAGE, deployedVersion: "17", desiredRunning: false, runnerType: "container"};
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: row, deployment, validateSource: fake.validateSource});
    await settle();
    assert.equal(model.form.sourceType.val, SOURCE_CONTAINER_IMAGE);
    assert.equal(model.overallStatus(), "trusted");
    model.setDesiredRunning(true);
    assert.equal(model.runningInvalidReason(), "");
    assert.equal(model.toUpdatePayload(), null, "the version is unchanged");
    assert.deepEqual(model.toRunningPayload(null).update, {runningOnly: {desiredRunning: true}});
});


test("code mode: editing a saved document preserves its deployment identity", () => {
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment: nixDeployment(), validateSource: fakeValidate().validateSource});
    assert.equal(model.form.deploymentId.val, 7);
    const document = model.toDocument();
    document.spec.networking = {mode: 1, portForwarding: [{protocol: 1, hostPort: 8080, containerPort: 80, ipFilter: [{mode: 1, prefix: parseIpPrefix("192.0.2.1")}, {mode: 2, prefix: parseIpPrefix("192.0.2.0/24")}]}]};
    model.replaceDocument(document);
    assert.equal(model.form.deploymentId.val, 7);
    assert.equal(model.form.portForwarding.val[0].allow, "192.0.2.1", "allow entries edit as text");
    const update = model.toUpdatePayload();
    assert.equal(update.deploymentId, 7);
    assert.deepEqual(update.update.spec.spec.networking, document.spec.networking, "deny entries survive a form save");
    assert.deepEqual(Object.keys(update.update), ["spec"]);
});

test("the volume id of a deployment is not in the document and is not sent", () => {
    const deployment = nixDeployment();
    deployment.deployment.volumeId = 3;
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment, validateSource: fakeValidate().validateSource});
    const document = model.toDocument();
    assert.deepEqual(Object.keys(document).sort(), ["identity", "scheduling", "spec"]);
    assert.ok(!JSON.stringify(document).includes("volumeId"));
    document.spec.networking = {mode: 2};
    model.replaceDocument(document);
    const update = model.toUpdatePayload();
    assert.deepEqual(Object.keys(update).sort(), ["deploymentId", "expectedBlockSeq", "update"]);
    assert.deepEqual(Object.keys(update.update), ["spec"]);
    assert.ok(!JSON.stringify(update).includes("volumeId"));
    assert.deepEqual(Object.keys(model.toCreatePayload()).sort(), ["name", "scheduling", "spaceId", "spec"]);
});

test("a deployment name is taken across nodes in one space until deletion", () => {
    const {form} = new DeploymentCreationUpdate({mode: "create", validateSource: fakeValidate().validateSource});
    form.name.val = "web";
    form.spaceId.val = 1;
    form.nodeId.val = 12;
    form.sourceType.val = SOURCE_CONTAINER_IMAGE;
    form.containerImage.val = "nginx";
    const existing = nixDeployment();
    const reason = () => formInvalidReason(form, {deployments: [existing]});
    assert.equal(reason(), "A deployment with this name already exists in this space.");
    form.spaceId.val = 2;
    assert.equal(reason(), "");
    form.spaceId.val = 1;
    existing.meta.deleted = true;
    assert.equal(reason(), "");
});

test("form: allowed IPs must parse as addresses or prefixes", () => {
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment: nixDeployment(), validateSource: fakeValidate().validateSource});
    model.form.portForwarding.val = [{id: 1, protocol: 1, hostPort: "8080", containerPort: "80", allow: "192.0.2.1, nope", deny: []}];
    assert.match(formInvalidReason(model.form, {nodeOptions: [{id: 11, allowedSpaces: [1]}]}), /Allowed IP "nope"/);
    model.form.portForwarding.val = [{id: 1, protocol: 1, hostPort: "8080", containerPort: "80", allow: "192.0.2.1, 2001:db8::/32", deny: []}];
    assert.equal(formInvalidReason(model.form, {nodeOptions: [{id: 11, allowedSpaces: [1]}]}), "");
});

test("form: a rollover without a timeout sends an empty readiness signal", () => {
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment: nixDeployment(), validateSource: fakeValidate().validateSource});
    model.form.containerUpgradeStrategy.val = "2";
    model.form.containerReadinessTimeoutSeconds.val = "0";
    assert.deepEqual(containerOf(model.toDocument().spec).upgradeStrategy, {value: {rollover: {readinessSignal: {}}}});
    model.form.containerReadinessTimeoutSeconds.val = "45";
    assert.deepEqual(containerOf(model.toDocument().spec).upgradeStrategy, {value: {rollover: {readinessSignal: {timeoutSeconds: 45}}}});
});

test("the service account a deployment runs as is kept, changed and removed by the form", () => {
    const deployment = nixDeployment();
    deployment.deployment.spec.serviceAccount = {account: {value: {spaceServiceAccountId: 4}}};
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment, validateSource: fakeValidate().validateSource});
    assert.equal(model.form.serviceAccountKey.val, "space/4");
    assert.deepEqual(model.toDocument().spec.serviceAccount, deployment.deployment.spec.serviceAccount);
    assert.equal(model.toUpdatePayload(), null, "a form that changes nothing sends nothing");

    model.form.serviceAccountKey.val = "cluster/4";
    assert.deepEqual(model.toUpdatePayload().update.spec.spec.serviceAccount, {account: {value: {clusterServiceAccountId: 4}}});

    model.form.serviceAccountKey.val = "";
    assert.equal("serviceAccount" in model.toUpdatePayload().update.spec.spec, false);

    const document = model.toDocument();
    document.spec.serviceAccount = {account: {value: {clusterServiceAccountId: 6}}};
    model.replaceDocument(document);
    assert.equal(model.form.serviceAccountKey.val, "cluster/6");
});

test("the resources a deployment states are kept, changed and removed by the form", () => {
    const GiB = 1024 ** 3;
    const deployment = nixDeployment();
    containerOf(deployment.deployment.spec).runtime = {resources: {memoryBytes: 2 * GiB, cpuMillis: 500, cpuLimitMillis: 1500, devices: [{kind: 1, count: 1}]}};
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment, validateSource: fakeValidate().validateSource});
    const form = model.form;
    assert.deepEqual([form.containerMemoryValue.val, form.containerMemoryUnit.val, form.containerCpuValue.val, form.containerCpuLimitValue.val, form.containerGpuCount.val], ["2", "GiB", "0.5", "1.5", "1"]);
    assert.deepEqual(containerOf(model.toDocument().spec).runtime.resources, {memoryBytes: 2 * GiB, cpuMillis: 500, cpuLimitMillis: 1500, devices: [{kind: 1, count: 1}]});
    assert.equal(model.toUpdatePayload(), null, "a form that changes nothing sends nothing");

    form.containerMemoryValue.val = "512";
    form.containerMemoryUnit.val = "MiB";
    form.containerCpuValue.val = "0.25";
    form.containerCpuLimitOverride.val = false;
    form.containerGpuOverride.val = false;
    assert.deepEqual(containerOf(model.toUpdatePayload().update.spec.spec).runtime.resources, {memoryBytes: 512 * 1024 * 1024, cpuMillis: 250});

    form.containerMemoryOverride.val = false;
    form.containerCpuOverride.val = false;
    assert.equal("resources" in containerOf(model.toUpdatePayload().update.spec.spec).runtime, false);

    const document = model.toDocument();
    containerOf(document.spec).runtime.resources = {memoryBytes: 5000000, devices: [{kind: 1, count: 2}]};
    model.replaceDocument(document);
    assert.deepEqual([form.containerMemoryValue.val, form.containerMemoryUnit.val, form.containerGpuCount.val, form.containerCpuOverride.val], ["5000000", "B", "2", false]);
    assert.deepEqual(containerOf(model.toDocument().spec).runtime.resources, {memoryBytes: 5000000, devices: [{kind: 1, count: 2}]});
});

test("form: resources are checked by the value laws and against the capacity the node states", () => {
    const GiB = 1024 ** 3;
    const model = new DeploymentCreationUpdate({mode: "update", deploymentRow: nixRow(), deployment: nixDeployment(), validateSource: fakeValidate().validateSource});
    const form = model.form;
    const node = capacity => ({nodeOptions: [{id: 11, name: "worker-1", allowedSpaces: [1], capacity}]});
    const reason = (capacity) => formInvalidReason(form, node(capacity));
    assert.equal(reason(), "");

    form.containerMemoryOverride.val = true;
    form.containerMemoryValue.val = "3";
    assert.equal(reason(), "Memory must be at least 4 MiB.");
    form.containerMemoryValue.val = "1.5";
    assert.equal(reason(), "Memory must be a whole number.");
    form.containerMemoryValue.val = "32";
    form.containerMemoryUnit.val = "GiB";
    assert.equal(reason(), "");
    assert.equal(reason({cpuCount: 4, memoryBytes: 16 * GiB, devices: []}), "Memory is more than the 16.0 GiB of worker-1.");
    form.containerMemoryValue.val = "16";

    form.containerCpuOverride.val = true;
    form.containerCpuValue.val = "half";
    assert.match(reason(), /^The CPU reservation must be a number of CPUs/);
    form.containerCpuValue.val = "2";
    form.containerCpuLimitOverride.val = true;
    form.containerCpuLimitValue.val = "1.5";
    assert.equal(reason(), "The CPU limit must be at least the CPU reservation.");
    form.containerCpuLimitValue.val = "2";
    assert.equal(reason({cpuCount: 4, memoryBytes: 16 * GiB, devices: []}), "");
    assert.equal(reason({cpuCount: 1, memoryBytes: 16 * GiB, devices: []}), "The CPU reservation is more than the 1 CPU of worker-1.");

    form.containerGpuOverride.val = true;
    form.containerGpuCount.val = "0";
    assert.equal(reason(), "The number of GPUs must be at least 1.");
    form.containerGpuCount.val = "1";
    assert.equal(reason({cpuCount: 4, memoryBytes: 16 * GiB, devices: []}), "worker-1 has no NVIDIA GPU.");
    assert.equal(reason({cpuCount: 4, memoryBytes: 16 * GiB, devices: [{kind: 1, id: "GPU-a"}]}), "");
    form.containerUpgradeStrategy.val = "2";
    assert.match(reason(), /needs the Re-create upgrade strategy/);
});

test("a pinned private input can be supplied without registry discovery and changing the tag clears its evidence", async () => {
    const fake = fakeValidate({imageError: "private"});
    const model = new DeploymentCreationUpdate({mode: "create", validateSource: fake.validateSource});
    const form = model.form;
    form.sourceId.val = 8;
    form.sourceVersion.val = 3;
    form.sourceType.val = SOURCE_CONTAINER_IMAGE;
    form.containerImage.val = "ghcr.io/example/project";
    await settle();
    model.selectVersion("v1");
    assert.match(model.sourceInvalidReason(), /digest/);
    form.artifactSha256.val = "ab".repeat(32);
    form.inputSignature.val = "cd".repeat(64);
    assert.equal(model.sourceInvalidReason(), "");
    assert.equal(model.runningInvalidReason(), "");
    assert.equal(fake.requests.length, 0);
    const spec = model.toDocument().spec;
    assert.deepEqual(spec.sourceRef, {sourceId: 8, version: 3});
    assert.deepEqual(spec.artifactSha256, new Uint8Array(32).fill(0xab));
    assert.deepEqual(spec.inputSignature, new Uint8Array(64).fill(0xcd));
    model.selectVersion("v2");
    assert.equal(form.inputSignature.val, "");
    assert.equal(form.artifactSha256.val, "");
    model.selectVersion("sha256:" + "aa".repeat(32));
    assert.equal(model.sourceInvalidReason(), "");
    form.artifactSha256.val = "bb".repeat(32);
    assert.match(model.sourceInvalidReason(), /must match/);
});

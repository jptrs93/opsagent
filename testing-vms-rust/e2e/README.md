# Rust browser scenarios

From the parent directory run `./run.sh browser`. The launcher builds the
Rust binaries and `frontend-rust`, then starts an isolated self-hosted
primary. `flows/self-hosted.spec.js` runs shared cases from this fork with
a new root phrase, new browser data and a real Rust worker. Output from the
worker and Chromium is captured by the test runner. Traces can contain
temporary credentials and stay in ignored test output directories.

The suite checks that the WASM binary loaded and the page used the new
protocol. `helpers/tunnel.js` observes only frame sizes and message tags,
pairing requests and replies by exchange ID. Register the observer before
navigating. Invoke `nextReply` before the UI action, then await the function
it returns after the action. Shared operations use the tags from the
data model. Keep these in sync when operations are renumbered.

The larger flows are `bootstrap-enroll-nixdocker` and
`global-state-stream`. Run these through `./run.sh vm`, which supplies the
VM addresses and credentials. `flows/resume.spec.js` runs selected cases on
the cluster a run left behind. See the [harness notes](../README.md#extended-multi-vm-suite)
for the settings and for the cases that differ from the Go suite. The `/v1/*` routes in the protocol streaming fixture belong
to the deployed example service.

The deployment helpers create a source for each test origin and share it
with the fixture spaces. The VM runner pins container inputs to the
manifest actually served by its mirror. When running without the mirror,
supply `OPD_POSTGRES_IMAGE`, `OPD_DECLARATIVE_POSTGRES_IMAGE` and
`OPD_MINIO_IMAGE` as `registry/repository@sha256:<manifest digest>`
for any of these fixtures the flow starts.

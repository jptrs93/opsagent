# Container resources and GPUs

Start with the [deployment reference](../../user-docs/src/routes/reference/deployment/+page.svelte),
[deployment laws](../../datamodel/entities/core/deployment.dm) and
[scheduler](../../rust/crates/engine/src/operators/scheduler.rs).

## Verification still needed

On 8 December 2026 a training container detected an RTX 5090 through NVML
and ran a CUDA driver kernel whose sample matched the CPU result. Repeat
with a training framework in the image, two deployments competing for one
device and a worker restart. Check the reported device identity after
each transition. Device injection alone does not guarantee exclusivity.

The same review measured about 5 GB of host, proxy and kernel memory
outside instances on two 125 GB machines. Measure smaller hosts before
choosing a reserve floor. Test a request that fits total capacity but
cannot fit after the reserve, and a rolling upgrade without space for
both instances.

## Open choices

- Decide whether to separate requests from limits, require an explicit
  memory reservation and protect the worker and proxy under pressure.
- Size Nix builds from remaining capacity and account for them during
  scheduling. Decide whether the proxy also needs an explicit reservation.
- Consider device permissions, driver and toolkit management in a node
  profile, and how to account for shared GPUs and device memory.
- Evaluate scheduling across nodes, rolling upgrades with spare devices,
  prefetch for pending instances, writable layer and volume limits, and
  GPU utilisation, temperature and memory metrics.

//! Check a full payload once before resolving any private dependency indexes.
//! The public declaration is the authority for references and version pins.
use crate::entities::core::*;
use std::{collections::HashSet, hash::Hash};

fn distinct<T: Hash + Eq>(values: &[T]) -> bool {
    let mut seen = HashSet::new();
    values.iter().all(|v| seen.insert(v))
}

impl DeploymentDependencies {
    pub fn distinct(&self) -> bool {
        distinct(&self.secrets)
            && distinct(&self.plain_values)
            && distinct(&self.assets)
            && distinct(&self.addresses)
            && distinct(&self.volumes)
    }
}

// The indexes seen so far are always 0..next. A gap, an out-of-range
// reference, or an unused suffix cannot be a canonical declaration.
fn take(index: u32, next: &mut usize, len: usize) -> bool {
    let index = index as usize;
    if index > *next || index >= len {
        return false;
    }
    if index == *next {
        *next += 1;
    }
    true
}

impl Deployment {
    pub fn exact_dependencies(&self) -> bool {
        use ContainerRuntimeEnvVars::*;
        let d = &self.unredacted.dependencies;
        let runtime = &self.redacted.spec.as_container().container.runtime;
        let uses_host_mounts = !runtime.host_mounts.is_empty();
        if self.unredacted.spec.as_container().uses_host_mounts != uses_host_mounts || !d.distinct()
        {
            return false;
        }
        let (mut secrets, mut plain, mut assets, mut addresses, mut volumes) = (0, 0, 0, 0, 0);
        for env in runtime.env_vars.values() {
            let valid = match env {
                SecretEnv(v) => take(v.secret_index, &mut secrets, d.secrets.len()),
                PlainValueEnv(v) => take(v.plain_value_index, &mut plain, d.plain_values.len()),
                AssetEnv(v) => take(v.asset_index, &mut assets, d.assets.len()),
                AddressEnv(v) => take(v.address_index, &mut addresses, d.addresses.len()),
                LiteralEnv(_) | OwnAddressEnv(_) => true,
            };
            if !valid {
                return false;
            }
        }
        runtime
            .cross_deployment_mounts
            .iter()
            .all(|m| take(m.volume_index, &mut volumes, d.volumes.len()))
            && runtime
                .asset_mounts
                .iter()
                .all(|m| take(m.asset_index, &mut assets, d.assets.len()))
            && secrets == d.secrets.len()
            && plain == d.plain_values.len()
            && assets == d.assets.len()
            && addresses == d.addresses.len()
            && volumes == d.volumes.len()
    }
}

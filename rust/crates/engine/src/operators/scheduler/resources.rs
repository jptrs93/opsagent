//! A terminating instance holds its reservation until it is finalised.
use crate::{Result, WriteContext};
use datamodel::{
    entities::core::*,
    views::{
        core::NodeCapacityView,
        unredacted::{ContainerSpecView, DeploymentSpecView, NodeView},
    },
};

#[derive(Default)]
pub(crate) struct Amount {
    memory: u128,
    cpu: u64,
    gpus: u64,
}

impl Amount {
    pub(crate) fn reserve(&mut self, spec: &ContainerSpecView<&[u8]>) -> bool {
        let container = spec.container();
        let runtime = container.runtime();
        let Some(r) = runtime.resources() else {
            return false;
        };
        self.memory += r.memory_bytes().map_or(0, |n| u128::from(n.0));
        self.cpu += r.cpu_millis().map_or(0, |n| u64::from(n.0));
        for device in r.devices() {
            match device.kind() {
                DeviceKind::NvidiaGpu => self.gpus += u64::from(device.count().0),
            }
        }
        true
    }

    fn capacity(c: NodeCapacityView<&[u8]>) -> Self {
        let memory = c.memory_bytes().0;
        let reserve = (memory / 20).clamp(500 << 20, 8 << 30);
        Self {
            memory: memory.saturating_sub(reserve).into(),
            cpu: u64::from(c.cpu_count().0) * 1000,
            gpus: c
                .devices()
                .filter(|d| d.kind() == DeviceKind::NvidiaGpu)
                .count() as u64,
        }
    }
}

pub(super) fn shortage(
    block: &WriteContext<'_>,
    host: &NodeView<&[u8]>,
    spec: &ContainerSpecView<&[u8]>,
) -> Result<Option<PendingResource>> {
    let view = block.view();
    let mut used = Amount::default();
    for (id, version) in view.laws().deployments.reservations(host.id()) {
        let pinned = view.pinned_view::<Deployment>(id, version.0)?;
        let public = pinned.unredacted();
        let DeploymentSpecView::ContainerSpec(other) = public.spec();
        used.reserve(&other);
    }
    Ok(shortage_after(host, spec, used))
}

pub(crate) fn shortage_after(
    host: &NodeView<&[u8]>,
    spec: &ContainerSpecView<&[u8]>,
    used: Amount,
) -> Option<PendingResource> {
    let mut need = Amount::default();
    if !need.reserve(spec) {
        return None;
    }
    let room = host
        .reported()
        .capacity()
        .map(Amount::capacity)
        .unwrap_or_default();
    if need.memory > 0 && used.memory + need.memory > room.memory {
        Some(PendingResource::Memory)
    } else if need.cpu > 0 && used.cpu + need.cpu > room.cpu {
        Some(PendingResource::Cpu)
    } else if need.gpus > 0 && used.gpus + need.gpus > room.gpus {
        Some(PendingResource::NvidiaGpu)
    } else {
        None
    }
}

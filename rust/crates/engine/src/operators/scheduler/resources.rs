//! A terminating instance holds its reservation until it is finalised.
use crate::{Result, WriteContext, deployments::runtime};
use datamodel::entities::core::*;

#[derive(Default)]
struct Amount {
    memory: u128,
    cpu: u64,
    gpus: u64,
}

impl Amount {
    fn reserve(&mut self, r: &ContainerResources) {
        self.memory += r.memory_bytes.map_or(0, |n| u128::from(n.0));
        self.cpu += r.cpu_millis.map_or(0, |n| u64::from(n.0));
        for device in &r.devices {
            match device.kind {
                DeviceKind::NvidiaGpu => self.gpus += u64::from(device.count.0),
            }
        }
    }

    fn capacity(c: &NodeCapacity) -> Self {
        let memory = c.memory_bytes.0;
        let reserve = (memory / 20).clamp(500 << 20, 8 << 30);
        Self {
            memory: memory.saturating_sub(reserve).into(),
            cpu: u64::from(c.cpu_count.0) * 1000,
            gpus: c
                .devices
                .iter()
                .filter(|d| d.kind == DeviceKind::NvidiaGpu)
                .count() as u64,
        }
    }
}

pub(super) fn shortage(
    block: &WriteContext<'_>,
    host: &Node,
    deployment: &Deployment,
) -> Result<Option<PendingResource>> {
    let Some(request) = &runtime(deployment).resources else {
        return Ok(None);
    };
    let mut need = Amount::default();
    need.reserve(request);
    let room = host
        .unredacted
        .reported
        .capacity
        .as_ref()
        .map(Amount::capacity)
        .unwrap_or_default();
    let view = block.view();
    let mut used = Amount::default();
    for (id, version) in view.laws().deployments.reservations(host.unredacted.id) {
        let pinned = view.pinned::<Deployment>(id, version.0)?;
        if let Some(r) = &runtime(&pinned).resources {
            used.reserve(r);
        }
    }
    Ok(
        if need.memory > 0 && used.memory + need.memory > room.memory {
            Some(PendingResource::Memory)
        } else if need.cpu > 0 && used.cpu + need.cpu > room.cpu {
            Some(PendingResource::Cpu)
        } else if need.gpus > 0 && used.gpus + need.gpus > room.gpus {
            Some(PendingResource::NvidiaGpu)
        } else {
            None
        },
    )
}

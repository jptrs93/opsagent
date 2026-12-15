//! Offline replay of a trusted backup before installing a node.
use crate::backup;
use std::{io, path::Path};

pub fn restore(
    source: &Path,
    output: &Path,
    selection: backup::Selection,
) -> io::Result<Vec<blocklog::TenantId>> {
    backup::restore_with(source, output, selection, |dir, log| {
        for id in log.tenants() {
            let name = hex::encode(id);
            let mut engine = engine::Engine::create(
                dir.join(format!("{name}.mat")),
                matstate::PageSize::new(16384).unwrap(),
            )
            .map_err(io::Error::other)?;
            engine
                .recover_log(log, id, |_, _| Ok(()))
                .map_err(io::Error::other)?;
            engine.close().map_err(io::Error::other)?;
        }
        Ok(())
    })
}

//! The reconciler creates a file per deployment version. A reader can
//! reach EOF many times while the builder still owns the file.
use super::*;
use std::{collections::BTreeMap, time::Duration};
use tokio::{
    io::AsyncReadExt,
    time::{Instant, sleep},
};

#[derive(Debug, Default)]
pub(super) struct Builds {
    pub live: BTreeMap<u64, (u64, u32, bool)>,
}

impl Store {
    pub fn assignments(&self, live: BTreeMap<u64, (u64, u32, bool)>) {
        self.builds.lock().unwrap().live = live;
    }

    pub fn preparing(&self, instance: u64, active: bool) {
        if let Some(entry) = self.builds.lock().unwrap().live.get_mut(&instance) {
            entry.2 = active;
        }
    }

    pub(super) async fn output(
        &self,
        request: DeploymentVersion,
        mut emit: impl FnMut(Vec<u8>) -> io::Result<()>,
        closed: impl Fn() -> bool,
    ) -> io::Result<()> {
        let path = self
            .build
            .join(request.deployment_id.to_string())
            .join(format!("v{}.log", request.version));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut file = loop {
            match tokio::fs::File::open(&path).await {
                Ok(f) => break f,
                Err(e)
                    if e.kind() == io::ErrorKind::NotFound
                        && Instant::now() < deadline
                        && !closed() =>
                {
                    sleep(Duration::from_millis(200)).await;
                }
                Err(e) => return Err(e),
            }
        };
        let mut bytes = vec![0; 32768];
        loop {
            // Check the state before draining, including the final writes
            // made between the last read and the completion notification.
            let preparing = self
                .builds
                .lock()
                .unwrap()
                .live
                .values()
                .any(|&(dep, v, active)| {
                    active && dep == request.deployment_id && v == request.version
                });
            loop {
                let n = file.read(&mut bytes).await?;
                if n == 0 {
                    break;
                }
                emit(bytes[..n].to_vec())?;
            }
            if !preparing || closed() {
                return Ok(());
            }
            sleep(Duration::from_millis(500)).await;
        }
    }
}

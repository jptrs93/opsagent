//! Install the release the node states and restart into it. The node and
//! its reconciler change as one release. An install an installer made on the
//! machine is kept until the node states a release at a later time.
use crate::{Result, VERSION, enrollment::binary_hash, state::SelfState};
use datamodel::entities::{
    core::{NodeRelease, RunningRelease},
    reported::ReleaseFailure,
};
use installer::{BASE, EXTERNAL, Prepared, Source};
use std::{
    fs,
    future::pending,
    path::{Path, PathBuf},
    pin::Pin,
    time::Duration,
};
use tokio::{
    sync::watch,
    time::{Instant, sleep_until},
};

const RETRY: Duration = Duration::from_secs(300);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Working,
    Settled,
    Failed(ReleaseFailure),
}

/// The outcome is of one version of the node, zero before the first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) version: u32,
    pub(crate) outcome: Outcome,
    pub(crate) running: RunningRelease,
}

pub(crate) struct Release {
    source: Option<Source>,
    record: PathBuf,
    /// The running agent and reconciler.
    hashes: [[u8; 32]; 2],
    external: Option<i64>,
    version: u32,
    wanted: Option<NodeRelease>,
    deadline: Option<Instant>,
    running: Option<Pin<Box<dyn Future<Output = anyhow::Result<Prepared>> + Send>>>,
    failure: Option<ReleaseFailure>,
}

/// A node with no release source has nowhere to find a release.
pub(crate) fn no_source() -> installer::Error {
    installer::Error {
        cause: installer::Cause::NotFound,
        detail: anyhow::anyhow!("no installed release source"),
    }
}

// What is no failure of the installer is a step on the files of the node.
fn failure(error: &anyhow::Error) -> ReleaseFailure {
    use installer::Cause::*;
    match error.downcast_ref::<installer::Error>().map(|e| e.cause) {
        Some(NotFound) => ReleaseFailure::NotFound,
        Some(Download) => ReleaseFailure::DownloadFailed,
        Some(HashMismatch) => ReleaseFailure::HashMismatch,
        Some(VersionMismatch) => ReleaseFailure::VersionMismatch,
        Some(Install) | None => ReleaseFailure::InstallFailed,
    }
}

impl Release {
    pub(crate) fn open(source: Option<Source>, data: &Path, reconciler: &Path) -> Result<Self> {
        let running = crate::enrollment::release(data)?;
        Ok(Self {
            source,
            record: data.join(EXTERNAL),
            hashes: [running.sha256, binary_hash(reconciler)?],
            external: running.external_time,
            version: 0,
            wanted: None,
            deadline: None,
            running: None,
            failure: None,
        })
    }

    // A tie keeps the external install.
    fn held(&self) -> bool {
        matches!((&self.wanted, self.external), (Some(w), Some(at)) if w.time <= at)
    }

    fn differs(&self) -> bool {
        self.wanted.as_ref().is_some_and(|w| {
            w.version.0 != VERSION || [w.agent_sha256, w.reconciler_sha256] != self.hashes
        })
    }

    fn want(&mut self, version: u32, release: Option<NodeRelease>) -> Result<()> {
        let first = self.version == 0;
        self.version = version;
        if !first && self.wanted == release {
            return Ok(());
        }
        self.wanted = release;
        self.running = None;
        self.failure = None;
        self.deadline = None;
        if self.wanted.is_none() || self.held() {
            return Ok(());
        }
        if self.differs() {
            self.deadline = Some(Instant::now());
        } else if self.external.take().is_some() {
            fs::remove_file(&self.record)?;
        }
        Ok(())
    }

    pub(crate) fn report(&self) -> Report {
        let outcome = match &self.failure {
            Some(failure) => Outcome::Failed(*failure),
            None if self.version == 0 || self.deadline.is_some() => Outcome::Working,
            None => Outcome::Settled,
        };
        Report {
            version: self.version,
            outcome,
            running: RunningRelease {
                version: crate::running_version(),
                sha256: self.hashes[0],
                external_time: self.external,
            },
        }
    }

    // Keep a download across select turns. Changing the wanted release
    // drops its staging directory before it can ever become current.
    async fn install(&mut self) -> anyhow::Result<()> {
        let Some(at) = self.deadline else {
            return pending().await;
        };
        sleep_until(at).await;
        if self.running.is_none() {
            let source = self.source.clone();
            let wanted = self.wanted.clone().unwrap();
            self.running = Some(Box::pin(async move {
                let digests = [wanted.agent_sha256, wanted.reconciler_sha256];
                Ok(source
                    .ok_or_else(no_source)?
                    .prepare(Path::new(BASE), &wanted.version.0, Some(digests))
                    .await?)
            }));
        }
        let done = self.running.as_mut().unwrap().await;
        self.running = None;
        done?.activate()?;
        if self.external.take().is_some() {
            fs::remove_file(&self.record)?;
        }
        Ok(())
    }

    /// Returns once a release is activated, so the process ends and systemd
    /// starts the new one.
    pub(crate) async fn run(
        mut self,
        mut state: watch::Receiver<Option<SelfState>>,
        report: watch::Sender<Report>,
    ) -> Result<()> {
        loop {
            tokio::select! {
                changed = state.changed() => {
                    if changed.is_err() {
                        return pending().await;
                    }
                    let told = state.borrow_and_update().clone();
                    if let Some(s) = told {
                        self.want(s.version, s.node.release)?;
                    }
                }
                done = self.install() => match done {
                    Ok(()) => {
                        log::info!(target: "opendeploy", "Node release activated, restarting");
                        return Ok(());
                    }
                    Err(error) => {
                        let version = &self.wanted.as_ref().unwrap().version.0;
                        log::warn!(target: "opendeploy", "Node upgrade to {version} failed: {error:#}");
                        self.failure = Some(failure(&error));
                        self.deadline = Some(Instant::now() + RETRY);
                    }
                },
            }
            report.send_if_modified(|held| {
                let next = self.report();
                let changed = *held != next;
                *held = next;
                changed
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::entities::core::NonEmptyString;

    fn release(dir: &Path, external: Option<i64>) -> Release {
        let record = dir.join(EXTERNAL);
        if let Some(time) = external {
            fs::write(
                &record,
                format!(r#"{{"version":"{VERSION}","time":{time}}}"#),
            )
            .unwrap();
        }
        fs::write(dir.join("reconciler"), "own").unwrap();
        Release::open(None, dir, &dir.join("reconciler")).unwrap()
    }

    fn stated(r: &Release, version: &str, time: i64) -> NodeRelease {
        NodeRelease {
            version: NonEmptyString(version.into()),
            agent_sha256: r.hashes[0],
            reconciler_sha256: r.hashes[1],
            time,
        }
    }

    #[test]
    fn an_external_install_holds_until_a_later_statement() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut r = release(dir.path(), Some(100));
        assert_eq!(r.report().outcome, Outcome::Working);
        assert_eq!(r.report().running.external_time, Some(100));

        // An earlier statement and a tie leave the install, and the node has
        // nothing left to do.
        for time in [99, 100] {
            r.want(1, Some(stated(&r, "v-other", time)))?;
            assert_eq!(r.report().outcome, Outcome::Settled);
            assert!(r.deadline.is_none());
        }
        assert_eq!(r.report().running.external_time, Some(100));

        // A later statement of another release is installed.
        r.want(2, Some(stated(&r, "v-other", 101)))?;
        assert_eq!(r.report().outcome, Outcome::Working);
        assert!(r.deadline.is_some());
        assert!(dir.path().join(EXTERNAL).exists());

        // A later statement of the running release ends the hold and
        // installs nothing.
        r.want(3, Some(stated(&r, VERSION, 101)))?;
        assert_eq!(r.report().outcome, Outcome::Settled);
        assert!(r.deadline.is_none());
        assert_eq!(r.report().running.external_time, None);
        assert!(!dir.path().join(EXTERNAL).exists());
        Ok(())
    }

    #[test]
    fn no_statement_keeps_what_runs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut r = release(dir.path(), Some(100));
        r.want(1, None)?;
        assert_eq!(r.report().outcome, Outcome::Settled);
        assert_eq!(r.report().running.external_time, Some(100));
        let dir = tempfile::tempdir()?;
        let mut r = release(dir.path(), None);
        r.want(1, Some(stated(&r, "v-other", 1)))?;
        assert_eq!(r.report().outcome, Outcome::Working);
        Ok(())
    }

    #[tokio::test]
    async fn a_failed_install_is_reported_and_leaves_what_runs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut r = release(dir.path(), None);
        r.want(4, Some(stated(&r, "v-other", 1)))?;
        let no_source = r.install().await.unwrap_err();
        assert_eq!(failure(&no_source), ReleaseFailure::NotFound);
        assert_eq!(
            failure(&std::io::Error::other("the record stays").into()),
            ReleaseFailure::InstallFailed
        );
        r.failure = Some(ReleaseFailure::NotFound);
        assert_eq!(
            r.report().outcome,
            Outcome::Failed(ReleaseFailure::NotFound)
        );
        assert_eq!(r.report().version, 4);
        r.want(5, Some(stated(&r, VERSION, 2)))?;
        assert_eq!(r.report().outcome, Outcome::Settled);
        Ok(())
    }
}

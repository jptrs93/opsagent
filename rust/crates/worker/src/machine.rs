//! What the node runs on its machine. Each part follows the latest state
//! the node is told of itself and has an outcome of one version of it. The
//! node reports one status per version, once every part has its outcome.
use crate::{
    Config, Result,
    pipe::{Child, Frame, Process},
    release::{self, Outcome, Release},
    state::SelfState,
    store::Store,
};
use auth::node::MachineKeys;
use serde_json::{Value, json};
use std::{future::pending, path::Path};
use tokio::{process::Command, sync::watch};

pub(crate) enum Event {
    /// A release was activated, and the process ends.
    Restart,
    /// The release, or what the node reports of it, changed.
    Release,
    Host(Frame),
    Containers(Frame),
}

pub(crate) struct Machine {
    pub(crate) state: watch::Sender<Option<SelfState>>,
    pub(crate) release: watch::Receiver<release::Report>,
    installing: Option<tokio::task::JoinHandle<Result<()>>>,
    host: Option<Process>,
    pub(crate) child: Option<Child>,
    /// The containers half has no state from the feed yet.
    pub(crate) fresh: bool,
    host_status: Option<Value>,
    child_status: Option<Value>,
}

impl Machine {
    /// An observing node starts nothing and installs nothing.
    pub(crate) fn start(cfg: &Config, machine_keys: &MachineKeys) -> Result<Self> {
        let (state, told) = watch::channel(None);
        if cfg.observe_only {
            let (_, release) = watch::channel(release::Report {
                version: 0,
                outcome: Outcome::Working,
                running: crate::enrollment::release(&cfg.data)?,
            });
            return Ok(Self {
                state,
                release,
                installing: None,
                host: None,
                child: None,
                fresh: false,
                host_status: None,
                child_status: None,
            });
        }
        let installer = Release::open(cfg.releases.clone(), &cfg.data, &cfg.reconciler)?;
        let (report, release) = watch::channel(installer.report());
        let (installing, host) = {
            let mut command = Command::new(&cfg.reconciler);
            let runtime = Path::new(installer::BASE).join("runtime");
            if runtime.is_dir() {
                command.env("OPENDEPLOY_RUNTIME_DIR", runtime);
            }
            (
                Some(tokio::spawn(installer.run(told, report))),
                Some(Process::start(cfg, machine_keys, "host", &mut command)?),
            )
        };
        Ok(Self {
            state,
            release,
            installing,
            host,
            child: None,
            fresh: false,
            host_status: None,
            child_status: None,
        })
    }

    pub(crate) fn told(&self) -> Option<SelfState> {
        self.state.borrow().clone()
    }

    /// Hand every part the state. The containers half is told separately,
    /// with the projection.
    pub(crate) async fn tell(&mut self, state: SelfState) -> Result<()> {
        if let Some(host) = &self.host {
            host.send("desired", state.host()).await?;
        }
        self.state.send_replace(Some(state));
        Ok(())
    }

    /// Start the containers half once the node holds the capability and the
    /// host holds what it runs on. Returns whether it started now.
    pub(crate) async fn ready(&mut self, cfg: &Config, store: &Store) -> Result<bool> {
        let wanted = self.told().is_some_and(|s| s.containers());
        let held = self
            .host_status
            .as_ref()
            .is_some_and(|s| s["containers_ready"] == true);
        if self.child.is_some() || !wanted || !held {
            return Ok(false);
        }
        let child = Child::start(cfg, &store.machine_keys)?;
        child.send("inputs", store.inputs()?).await?;
        self.child = Some(child);
        self.fresh = true;
        Ok(true)
    }

    pub(crate) async fn next(&mut self) -> Result<Event> {
        let installing = async {
            match &mut self.installing {
                Some(task) => task.await,
                None => pending().await,
            }
        };
        let host = async {
            match &mut self.host {
                Some(host) => host.next().await,
                None => pending().await,
            }
        };
        let child = async {
            match &mut self.child {
                Some(child) => child.next().await,
                None => pending().await,
            }
        };
        // The release reconciler ends by returning, which the first branch
        // reads, and an agent that only observes has none.
        let released = async {
            if self.release.changed().await.is_err() {
                pending::<()>().await
            }
        };
        tokio::select! {
            done = installing => {
                done.map_err(|e| e.to_string())??;
                Ok(Event::Restart)
            }
            () = released => Ok(Event::Release),
            frame = host => Ok(Event::Host(frame?)),
            frame = child => Ok(Event::Containers(frame?)),
        }
    }

    pub(crate) fn host_status(&mut self, status: Value) {
        self.host_status = Some(status);
    }

    pub(crate) fn child_status(&mut self, status: Value) {
        self.child_status = Some(status);
    }

    /// The status of the version the node is told, once the release, the
    /// host and the containers each have an outcome of it. A node that keeps
    /// an external install has nothing left to do for its release.
    pub(crate) fn outcome(&self) -> Option<Value> {
        let state = self.told()?;
        let of = |status: &Option<Value>| {
            status
                .clone()
                .filter(|s| s["node_version"] == state.version)
        };
        let release = self.release.borrow().clone();
        if release.version != state.version {
            return None;
        }
        let failed = match release.outcome {
            Outcome::Working => return None,
            Outcome::Settled => None,
            Outcome::Failed(failure) => Some(failure as u32),
        };
        let host = of(&self.host_status)?;
        let containers = if state.containers() {
            Some(of(&self.child_status)?)
        } else {
            None
        };
        let proxy = containers.as_ref().map(|c| &c["failures"]["proxy"]);
        Some(json!({
            "node_version": state.version,
            "missing_accounts": host["missing_accounts"],
            "failures": {
                "release": failed,
                "proxy": proxy,
                "profile_ssh": host["failures"]["profile_ssh"],
                "profile_sudo": host["failures"]["profile_sudo"],
                "dependencies": host["failures"]["dependencies"],
            },
            "proxy": containers.as_ref().map(|c| &c["proxy"]),
            "runtime_versions": host["runtime_versions"],
            "nvidia_driver_version": host["nvidia_driver_version"],
            "nvidia_container_toolkit_version": host["nvidia_container_toolkit_version"],
        }))
    }

    pub(crate) async fn disconnected(&mut self) -> Result<()> {
        if let Some(host) = &mut self.host {
            host.exited()?;
        }
        if let Some(child) = &mut self.child {
            child.disconnected().await?;
        }
        Ok(())
    }

    // Reports already in either pipe and cached inputs in the child belong
    // to the old projection. Restart both halves before telling them a
    // potentially different assignment with the same ID and version.
    pub(crate) async fn rebase(&mut self, cfg: &Config, store: &Store) -> Result<()> {
        if cfg.observe_only {
            return Ok(());
        }
        if self.child.is_none() && store.had_containers()? {
            let child = Child::start(cfg, &store.machine_keys)?;
            child.send("inputs", json!([])).await?;
            self.child = Some(child);
        }
        if let Some(mut child) = self.child.take() {
            child.rebase().await?;
        }
        let next = Self::start(cfg, &store.machine_keys)?;
        if let Some(task) = self.installing.take() {
            task.abort();
        }
        *self = next;
        Ok(())
    }

    /// `held` says the node held the containers capability. A node evicted
    /// while it was stopped has not started the containers half, which
    /// removes what the node ran.
    pub(crate) async fn evict(&mut self, cfg: &Config, store: &Store, held: bool) -> Result<()> {
        if self.child.is_none() && held && !cfg.observe_only {
            let child = Child::start(cfg, &store.machine_keys)?;
            child.send("inputs", store.inputs()?).await?;
            self.child = Some(child);
        }
        let containers = match &mut self.child {
            Some(child) => child.evict().await,
            None => Ok(()),
        };
        let host = match &mut self.host {
            Some(host) => host.evict().await,
            None => Ok(()),
        };
        containers.and(host)
    }
}

//! Hold the binary of the proxy release the node states. A failure leaves
//! the proxy that runs and is published alongside the node's status.
use crate::{Result, VERSION, enrollment::binary_hash, pipe::Frame};
use datamodel::entities::{
    core::{NonEmptyString, ProxyRelease},
    reported::ProxyFailure,
};
use installer::Source;
use openssl::base64::encode_block;
use serde_json::{Value, json};
use std::{
    fs,
    future::pending,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    pin::Pin,
    time::Duration,
};
use tokio::time::{Instant, sleep_until};

const RETRY: Duration = Duration::from_secs(300);

pub(crate) struct Proxies {
    source: Option<Source>,
    /// One file per held proxy binary, named by its release. `current`
    /// links the one the node states to its reconciler.
    proxies: PathBuf,
    reconciler: PathBuf,
    own: [u8; 32],
    /// Nothing is fetched before the node states its proxy.
    told: bool,
    wanted: Option<ProxyRelease>,
    stated: ProxyRelease,
    deadline: Option<Instant>,
    running: Option<Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send>>>,
    failure: Option<ProxyFailure>,
    report: Option<Value>,
}

// What is no failure of the installer is a step on the files of the node.
fn failure(error: &anyhow::Error) -> ProxyFailure {
    use installer::Cause::*;
    match error.downcast_ref::<installer::Error>().map(|e| e.cause) {
        Some(NotFound) => ProxyFailure::NotFound,
        Some(Download) => ProxyFailure::DownloadFailed,
        Some(HashMismatch) => ProxyFailure::HashMismatch,
        Some(Install) | None => ProxyFailure::InstallFailed,
        Some(VersionMismatch) => ProxyFailure::Unknown,
    }
}

fn stated(proxies: &Path) -> Result<Option<ProxyRelease>> {
    let Ok(target) = fs::read_link(proxies.join("current")) else {
        return Ok(None);
    };
    Ok(Some(ProxyRelease {
        version: NonEmptyString(target.to_str().unwrap().to_owned()),
        sha256: binary_hash(&proxies.join(target))?,
    }))
}

// Others remain until the link names the new binary, so a stop in between
// leaves the proxy that runs with its binary.
fn state(proxies: &Path, version: &str) -> std::io::Result<()> {
    let link = proxies.join("current.new");
    let _ = fs::remove_file(&link);
    symlink(version, &link)?;
    fs::rename(link, proxies.join("current"))?;
    for entry in fs::read_dir(proxies)? {
        let name = entry?.file_name();
        if name != "current" && name != version {
            fs::remove_file(proxies.join(name))?;
        }
    }
    fs::File::open(proxies)?.sync_all()
}

impl Proxies {
    /// A node that never stated a proxy states the one of its own release.
    pub(crate) fn open(source: Option<Source>, data: &Path, reconciler: &Path) -> Result<Self> {
        let proxies = data.join("proxy");
        fs::create_dir_all(&proxies)?;
        let own = binary_hash(reconciler)?;
        let held = match stated(&proxies)? {
            Some(held) => held,
            None => {
                fs::copy(reconciler, proxies.join(VERSION))?;
                state(&proxies, VERSION)?;
                ProxyRelease {
                    version: NonEmptyString(VERSION.into()),
                    sha256: own,
                }
            }
        };
        Ok(Self {
            source,
            proxies,
            reconciler: reconciler.to_owned(),
            own,
            told: false,
            wanted: None,
            stated: held,
            deadline: None,
            running: None,
            failure: None,
            report: None,
        })
    }

    fn own(&self) -> ProxyRelease {
        ProxyRelease {
            version: NonEmptyString(VERSION.into()),
            sha256: self.own,
        }
    }

    // A node that states no proxy runs the proxy of its own release.
    fn proxy(&self) -> ProxyRelease {
        self.wanted.clone().unwrap_or_else(|| self.own())
    }

    pub(crate) fn want(&mut self, proxy: Option<ProxyRelease>) {
        if self.told && self.wanted == proxy {
            return;
        }
        self.told = true;
        self.wanted = proxy;
        self.running = None;
        self.failure = None;
        self.report = None;
        self.deadline = Some(Instant::now());
    }

    /// What the reconciler is told to run as the proxy.
    pub(crate) fn desired(&self) -> Value {
        json!({
            "version": self.stated.version.0,
            "sha256": encode_block(&self.stated.sha256),
            "binary": self.proxies.join(&self.stated.version.0),
        })
    }

    pub(crate) fn status(&mut self, data: &mut Value) -> bool {
        self.report = Some(data.clone());
        if let Some(failure) = self.failure {
            if !data["failures"].is_object() {
                data["failures"] = json!({});
            }
            data["failures"]["proxy"] = json!(failure as u32);
            return true;
        }
        // The child has an outcome, but the binary of the proxy is pending.
        !self.told || self.stated == self.proxy()
    }

    // Keep a download across select turns. Changing the wanted proxy drops
    // its staging file before it can ever become current.
    async fn attempt(&mut self) -> anyhow::Result<()> {
        let Some(at) = self.deadline else {
            return pending().await;
        };
        sleep_until(at).await;
        let proxy = self.proxy();
        if self.stated == proxy {
            self.deadline = None;
            return pending().await;
        }
        if self.running.is_none() {
            let source = self.source.clone();
            let (dir, own) = (self.proxies.clone(), self.reconciler.clone());
            let local = proxy == self.own();
            let proxy = proxy.clone();
            self.running = Some(Box::pin(async move {
                let version = &proxy.version.0;
                if local {
                    let stage = tempfile::NamedTempFile::new_in(&dir)?;
                    tokio::fs::copy(own, stage.path()).await?;
                    stage.persist(dir.join(version))?;
                } else {
                    source
                        .ok_or_else(crate::release::no_source)?
                        .reconciler(&dir, version, proxy.sha256)
                        .await?;
                }
                state(&dir, version)?;
                Ok(())
            }));
        }
        let done = self.running.as_mut().unwrap().await;
        self.running = None;
        done?;
        self.stated = proxy;
        Ok(())
    }

    // A proxy frame tells the session to state the proxy again.
    pub(crate) async fn poll(&mut self) -> Frame {
        loop {
            let Err(error) = self.attempt().await else {
                return Frame {
                    id: 0,
                    kind: "proxy".into(),
                    data: Value::Null,
                };
            };
            self.deadline = Some(Instant::now() + RETRY);
            let version = self.proxy().version.0;
            log::warn!(target: "opendeploy", "Proxy release {version} failed: {error:#}");
            self.failure = Some(failure(&error));
            if let Some(data) = &self.report {
                return Frame {
                    id: 0,
                    kind: "node_status".into(),
                    data: data.clone(),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    const ARCH: &str = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "amd64"
    };

    fn release(version: &str, sha256: [u8; 32]) -> ProxyRelease {
        ProxyRelease {
            version: NonEmptyString(version.into()),
            sha256,
        }
    }

    #[tokio::test]
    async fn the_proxy_store_holds_what_the_node_states() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (data, releases) = (dir.path().join("data"), dir.path().join("releases"));
        fs::create_dir_all(&releases)?;
        let own = dir.path().join("reconciler");
        fs::write(&own, "own")?;
        let own_hash: [u8; 32] = Sha256::digest("own").into();
        let next: [u8; 32] = Sha256::digest("next").into();
        fs::write(
            releases.join(format!("opendeploy-reconciler-v2-linux-{ARCH}")),
            "next",
        )?;
        let source = Some(Source::Directory(releases));
        let open = || Proxies::open(source.clone(), &data, &own);

        let mut u = open()?;
        assert_eq!(u.stated, release(VERSION, own_hash));
        assert!(u.status(&mut json!({"node_version":1})));
        u.want(Some(release("v2", next)));
        assert!(!u.status(&mut json!({"node_version":2})));
        assert_eq!(u.poll().await.kind, "proxy");
        assert_eq!(u.desired()["version"], "v2");
        assert_eq!(fs::read(u.desired()["binary"].as_str().unwrap())?, b"next");
        assert!(u.status(&mut json!({"node_version":2})));
        assert_eq!(fs::read_dir(data.join("proxy"))?.count(), 2);

        // A restart states the proxy held, and no stated proxy means its own.
        let mut u = open()?;
        assert_eq!(u.stated, release("v2", next));
        u.want(None);
        assert_eq!(u.poll().await.kind, "proxy");
        assert_eq!(u.stated, release(VERSION, own_hash));

        // A release that cannot be fetched leaves the proxy and is reported.
        u.want(Some(release("v3", [3; 32])));
        let mut body = json!({"failures":{"proxy":7}});
        assert!(!u.status(&mut body));
        let failed = u.poll().await;
        assert_eq!(failed.kind, "node_status");
        assert_eq!(u.stated.version.0, VERSION);
        let mut body = failed.data;
        assert!(u.status(&mut body));
        assert_eq!(body["failures"], json!({"proxy": 2}));
        u.want(Some(release("v3", [3; 32])));
        assert!(u.failure.is_some());
        u.want(Some(release("v2", next)));
        assert!(u.failure.is_none());
        Ok(())
    }
}

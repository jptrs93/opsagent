//! Upgrade the node and reconciler as one release. A failure leaves the
//! current pair running and is published alongside the machine's status.
use crate::{VERSION, pipe::Frame};
use datamodel::entities::core::NodeSoftware;
use installer::{BASE, Prepared, Source};
use serde_json::{Value, json};
use std::{future::pending, path::Path, pin::Pin, time::Duration};
use tokio::time::{Instant, sleep_until};

const RETRY: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(crate) struct Upgrade {
    wanted: Option<NodeSoftware>,
    deadline: Option<Instant>,
    source: Option<Source>,
    running: Option<Pin<Box<dyn Future<Output = anyhow::Result<Prepared>> + Send>>>,
    failure: Option<String>,
    report: Option<Value>,
}

impl Upgrade {
    pub(crate) fn new(source: Option<Source>) -> Self {
        Self {
            source,
            ..Default::default()
        }
    }

    pub(crate) fn want(
        &mut self,
        pair: Option<NodeSoftware>,
        agent: [u8; 32],
        reconciler: [u8; 32],
    ) {
        let pair = pair.filter(|p| {
            p.agent.version.0 != VERSION
                || p.agent.sha256 != Some(agent)
                || p.reconciler.sha256 != Some(reconciler)
        });
        if self.wanted == pair {
            return;
        }
        self.running = None;
        self.failure = None;
        self.report = None;
        self.deadline = pair.as_ref().map(|_| Instant::now());
        self.wanted = pair;
    }

    pub(crate) fn status(&mut self, data: &mut Value) -> bool {
        if self.wanted.is_none() {
            return true;
        }
        self.report = Some(data.clone());
        if let Some(reason) = &self.failure {
            if data["failures"].is_null() {
                data["failures"] = json!([]);
            }
            data["failures"]
                .as_array_mut()
                .unwrap()
                .insert(0, json!({"part":1,"reason":reason}));
            return true;
        }
        // The child has a machine outcome, but this release is pending.
        false
    }

    // Keep the download across select turns. Changing the desired version
    // drops its staging directory before it can ever become current.
    async fn attempt(&mut self) -> anyhow::Result<()> {
        let Some(at) = self.deadline else {
            return pending().await;
        };
        sleep_until(at).await;
        let task = self.running.get_or_insert_with(|| {
            let source = self.source.clone();
            let pair = self.wanted.clone().unwrap();
            Box::pin(async move {
                let source =
                    source.ok_or_else(|| anyhow::anyhow!("no installed release source"))?;
                let digests = [pair.agent.sha256.unwrap(), pair.reconciler.sha256.unwrap()];
                source
                    .prepare(Path::new(BASE), &pair.agent.version.0, Some(digests))
                    .await
            })
        });
        let prepared = task.await;
        self.running = None;
        prepared?.activate()
    }

    // None ends both roles so systemd starts the newly activated release.
    pub(crate) async fn poll(&mut self) -> Option<Frame> {
        loop {
            let Err(error) = self.attempt().await else {
                println!("Node release activated, restarting");
                return None;
            };
            self.deadline = Some(Instant::now() + RETRY);
            let version = &self.wanted.as_ref().unwrap().agent.version.0;
            let reason = format!("Node upgrade to {version} failed: {error}");
            eprintln!("{reason}");
            self.failure = Some(reason);
            if let Some(data) = &self.report {
                return Some(Frame {
                    id: 0,
                    kind: "node_status".into(),
                    data: data.clone(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::entities::core::{NonEmptyString, SoftwareRelease};

    #[test]
    fn reports_a_failure_until_the_request_changes() {
        let release = |n| SoftwareRelease {
            version: NonEmptyString("v1.5.0".into()),
            sha256: Some([n; 32]),
        };
        let pair = NodeSoftware {
            agent: release(1),
            reconciler: release(2),
        };
        let mut u = Upgrade::default();
        u.want(Some(pair.clone()), [1; 32], [2; 32]);
        assert!(!u.status(&mut json!({"node_version":1})));
        u.failure = Some("failed".into());
        let mut body = json!({"failures":[{"part":3,"reason":"ssh"}]});
        assert!(u.status(&mut body));
        assert_eq!(body["failures"][0]["part"], 1);
        assert_eq!(body["failures"][1]["part"], 3);
        u.want(Some(pair.clone()), [1; 32], [2; 32]);
        assert!(u.failure.is_some());
        u.want(
            Some(NodeSoftware {
                reconciler: release(3),
                ..pair
            }),
            [1; 32],
            [2; 32],
        );
        assert!(u.failure.is_none());
        assert!(u.deadline.is_some());
    }
}

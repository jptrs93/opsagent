//! Upgrade the worker and reconciler as one release. A failure leaves the
//! current pair running and is published alongside the machine's status.
use crate::{VERSION, pipe::Frame};
use datamodel::entities::core::NodeSoftware;
use serde_json::{Value, json};
use std::{future::pending, io, time::Duration};
use tokio::{
    process::{Child, Command},
    time::{Instant, sleep_until},
};

const RETRY: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(crate) struct Upgrade {
    wanted: Option<NodeSoftware>,
    deadline: Option<Instant>,
    running: Option<(NodeSoftware, Child)>,
    failure: Option<String>,
    report: Option<Value>,
}

fn installer(pair: &NodeSoftware) -> Command {
    // The engine accepts one version and requires both digests.
    let mut cmd = Command::new("/usr/local/lib/opendeploy/upgrade-worker");
    cmd.args([
        "--version",
        &pair.agent.version.0,
        "--sha256",
        &hex::encode(pair.agent.sha256.unwrap()),
        "--reconciler-sha256",
        &hex::encode(pair.reconciler.sha256.unwrap()),
    ])
    .env_remove("OPENDEPLOY_NODE_INVITE")
    .kill_on_drop(true);
    cmd
}

impl Upgrade {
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

    // Keep the child handle between polls. Projection updates and member
    // reconnects must not start another installer while it is activating.
    async fn attempt(&mut self) -> io::Result<()> {
        if self.running.is_none() {
            let Some(at) = self.deadline else {
                return pending().await;
            };
            sleep_until(at).await;
            self.deadline = None;
            let pair = self.wanted.clone().unwrap();
            let child = installer(&pair).spawn()?;
            self.running = Some((pair, child));
        }
        let status = self.running.as_mut().unwrap().1.wait().await;
        let (pair, _) = self.running.take().unwrap();
        if self.wanted.as_ref() != Some(&pair) {
            return Ok(());
        }
        let status = status?;
        if !status.success() {
            return Err(io::Error::other(status.to_string()));
        }
        // The installer has requested a systemd restart.
        Ok(())
    }

    pub(crate) async fn failed(&mut self) -> Frame {
        loop {
            if let Err(error) = self.attempt().await {
                self.deadline = Some(Instant::now() + RETRY);
                let version = &self.wanted.as_ref().unwrap().agent.version.0;
                let reason = format!("Worker upgrade to {version} failed: {error}");
                eprintln!("{reason}");
                self.failure = Some(reason);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::entities::core::{NonEmptyString, SoftwareRelease};

    #[test]
    fn passes_both_hashes_and_reports_a_failure_until_the_request_changes() {
        let release = |n| SoftwareRelease {
            version: NonEmptyString("v1.5.0".into()),
            sha256: Some([n; 32]),
        };
        let pair = NodeSoftware {
            agent: release(1),
            reconciler: release(2),
        };
        let cmd = installer(&pair);
        let args = cmd
            .as_std()
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            args,
            [
                "--version",
                "v1.5.0",
                "--sha256",
                &"01".repeat(32),
                "--reconciler-sha256",
                &"02".repeat(32)
            ]
        );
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

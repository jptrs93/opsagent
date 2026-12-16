//! Reconciler stdout and stdin are private to the child. The writer
//! serializes complete frames, including replies to concurrent fetches.
use crate::{Config, Result, VERSION, session, status};
use client::{http2::Member, payload::RuntimeInputRefs};
use datamodel::{entities::core::*, operations::Mutation};
use openssl::base64::{decode_block, encode_block};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{io, path::PathBuf, process::Stdio};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::mpsc,
};

#[derive(Deserialize)]
pub(crate) struct Frame {
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) id: u64,
    #[serde(default)]
    pub(crate) data: Value,
}

pub(crate) struct Child {
    process: tokio::process::Child,
    writes: mpsc::Sender<Value>,
    reads: mpsc::Receiver<Frame>,
    assets: tempfile::TempDir,
    pub(crate) upgrade: crate::upgrade::Upgrade,
    pub(crate) reconciler_hash: [u8; 32],
}

impl Child {
    pub(crate) fn start(cfg: &Config, identifier: &str) -> Result<Self> {
        let mut command = Command::new(&cfg.reconciler);
        // A local worker connects over loopback. Its advertised address
        // comes from this installation, including after a host restore.
        if let Some(addr) = cfg.underlay_address {
            command.env("OPENDEPLOY_UNDERLAY_ADDRESS", addr.to_string());
        }
        if let Some(ca) = &cfg.web_ca {
            command.env("OPENDEPLOY_WEB_CA", ca);
        }
        let mut process = command
            .arg("secondary")
            .env("OPENDEPLOY_DATA_DIR", &cfg.data)
            .env("OPENDEPLOY_PRIMARY_CLUSTER_ADDR", &cfg.cluster)
            .env("OPENDEPLOY_NODE_IDENTIFIER", identifier)
            .env("OPENDEPLOY_WORKER_VERSION", VERSION)
            .env_remove("OPENDEPLOY_NODE_INVITE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut out = process.stdin.take().unwrap();
        let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
        let (writes, mut rx) = mpsc::channel::<Value>(32);
        let (tx, reads) = mpsc::channel(128);
        tokio::spawn(async move {
            while let Some(message) = rx.recv().await {
                let mut encoded = serde_json::to_vec(&message).unwrap();
                encoded.push(b'\n');
                if out.write_all(&encoded).await.is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            while let Ok(Some(bytes)) = lines.next_line().await {
                match serde_json::from_str(&bytes) {
                    Ok(frame) => {
                        if tx.send(frame).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        eprintln!("Malformed reconciler frame: {e}");
                        break;
                    }
                }
            }
        });
        Ok(Self {
            process,
            writes,
            reads,
            assets: tempfile::tempdir_in(&cfg.data)?,
            upgrade: crate::upgrade::Upgrade::new(cfg.releases.clone()),
            reconciler_hash: crate::enrollment::binary_hash(&cfg.reconciler)?,
        })
    }

    pub(crate) async fn send(&self, kind: &str, data: Value) -> Result<()> {
        self.writes
            .send(json!({"kind":kind,"data":data}))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(())
    }

    pub(crate) async fn next(&mut self) -> Result<Option<Frame>> {
        loop {
            let mut frame = tokio::select! {
                f=self.reads.recv()=>f.ok_or("reconciler pipe closed")?,
                outcome=self.upgrade.poll()=>match outcome { Some(failure)=>failure,None=>return Ok(None) },
            };
            if frame.kind != "node_status" || self.upgrade.status(&mut frame.data) {
                return Ok(Some(frame));
            }
        }
    }

    pub(crate) async fn disconnected(&mut self) -> Result<()> {
        if let Some(code) = self.process.try_wait()? {
            return Err(format!("reconciler exited with {code}").into());
        }
        self.send("disconnected", Value::Null).await
    }

    pub(crate) async fn evict(&mut self) -> Result<()> {
        self.send("evicted", Value::Null).await?;
        // The child can report many stopped instances during teardown.
        // Drain those reports so a full stdout pipe cannot stall its exit.
        let status = loop {
            tokio::select! {
                Some(_) = self.reads.recv() => continue,
                status = self.process.wait() => break status?,
            }
        };
        if !status.success() {
            return Err("reconciler eviction failed".into());
        }
        Ok(())
    }

    pub(crate) fn request(
        &self,
        frame: Frame,
        member: Option<(Member, crate::custodian::Custodian)>,
        node: u64,
        signer: Option<std::sync::Arc<auth::authority::NodeSigner>>,
    ) {
        let tx = self.writes.clone();
        let assets = self.assets.path().to_owned();
        tokio::spawn(async move {
            let reply = match provide(&frame, member, node, assets, signer.as_deref()).await {
                Ok(data) => json!({"kind":"reply","id":frame.id,"data":data}),
                Err(e) => json!({"kind":"reply","id":frame.id,"error":e.to_string()}),
            };
            let _ = tx.send(reply).await;
        });
    }
}

#[derive(Deserialize)]
struct Pin {
    #[serde(rename = "ID")]
    id: u64,
    #[serde(rename = "Version")]
    version: u32,
}

async fn provide(
    frame: &Frame,
    member: Option<(Member, crate::custodian::Custodian)>,
    node: u64,
    assets: PathBuf,
    signer: Option<&auth::authority::NodeSigner>,
) -> Result<Value> {
    let (member, custody) = member.ok_or("worker is disconnected")?;
    let client = &member.client;
    match frame.kind.as_str() {
        "secrets" | "plain_values" => {
            let refs: Vec<Pin> = serde_json::from_value(frame.data.clone())?;
            let mut input = RuntimeInputRefs {
                secrets: vec![],
                plain_values: vec![],
            };
            for pin in refs {
                let version = PositiveU32(pin.version);
                if frame.kind == "secrets" {
                    input.secrets.push(SecretRef {
                        secret_id: pin.id,
                        version,
                    })
                } else {
                    input.plain_values.push(PlainValueRef {
                        plain_value_id: pin.id,
                        version,
                    })
                }
            }
            let result = client
                .runtime_inputs(node, input, |r, c, i| custody.input(r, c, i))
                .await?;
            let mut values = vec![];
            for mut item in result.secrets {
                if let Some(chain) = item.certificate_chain {
                    item.value = application::certificate::bundle(chain, &item.value)
                        .ok_or("issued certificate key mismatch")?;
                }
                values.push(json!({"ID":item.reference.secret_id,"Version":item.reference.version.0,"Value":encode_block(&item.value)}));
            }
            for item in result.plain_values {
                values.push(json!({"ID":item.reference.plain_value_id,"Version":item.reference.version.0,"Value":encode_block(item.value.as_bytes())}));
            }
            Ok(Value::Array(values))
        }
        "github" => Ok(match client.github_credentials().await? {
            Some(v) => json!({"Token":v.token,"ChangedAt":v.changed_at}),
            None => json!({}),
        }),
        "asset" => {
            let pin: Pin = serde_json::from_value(frame.data.clone())?;
            let file = tempfile::NamedTempFile::new_in(assets)?;
            let mut stream = tokio::fs::File::from_std(file.reopen()?);
            member
                .download(
                    AssetRef {
                        asset_id: pin.id,
                        version: PositiveU32(pin.version),
                    },
                    &mut stream,
                )
                .await?;
            stream.flush().await?;
            let (_, path) = file.keep()?;
            Ok(json!(path))
        }
        "instance_session" => {
            let body = &frame.data;
            let session = InstanceSession::from(LogicalInstanceSession {
                signing_public_key: body
                    .get("signing_public_key")
                    .and_then(Value::as_str)
                    .map(|s| {
                        decode_block(s)?.try_into().map_err(
                            |_| -> Box<dyn std::error::Error + Send + Sync> {
                                "invalid signing key".into()
                            },
                        )
                    })
                    .transpose()?,
                id: 0,
                node_id: node,
                instance_id: body["instance_id"].as_u64().ok_or("missing instance")?,
                service_account_id: body["service_account_id"]
                    .as_u64()
                    .ok_or("missing service account")?,
                secret_hash: decode_block(body["secret_hash"].as_str().ok_or("missing hash")?)?
                    .try_into()
                    .map_err(|_| "invalid secret digest")?,
            });
            let mut op = session::write(node, Mutation::Create(session.into()));
            if let Some(s) = signer {
                s.sign(
                    datamodel::operation_id::cluster::INSTANCE_SESSION,
                    &mut op,
                    None,
                )
                .ok_or("signing instance session")?;
            }
            let receipt = client.instance_session(op).await?;
            Ok(json!(receipt.entity_ids))
        }
        "acme" => status::acme(client, node, &frame.data, signer).await,
        _ => Err("unknown reconciler request".into()),
    }
}

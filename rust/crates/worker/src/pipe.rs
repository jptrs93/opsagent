//! The containers half of the reconciler. Its stdout and stdin are private
//! to the child. The writer serializes complete frames, including replies
//! to concurrent fetches.
use crate::{Config, Result, session, status};
use auth::node::Seed;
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

fn keys(seed: &Seed) -> Value {
    json!({"kind":"keys","data":{
        "wireguard": encode_block(&*seed.wireguard()),
        "inputs": encode_block(&*seed.machine_key()),
    }})
}

/// One mode of the reconciler binary as a child process, with its frames.
pub(crate) struct Process {
    process: tokio::process::Child,
    pub(crate) writes: mpsc::Sender<Value>,
    reads: mpsc::Receiver<Frame>,
}

impl Process {
    pub(crate) fn start(
        cfg: &Config,
        seed: &Seed,
        mode: &str,
        command: &mut Command,
    ) -> Result<Self> {
        // A local worker connects over loopback. Its advertised address
        // comes from this installation, including after a host restore.
        if let Some(addr) = cfg.underlay_address {
            command.env("OPENDEPLOY_UNDERLAY_ADDRESS", addr.to_string());
        }
        let mut process = command
            .arg(mode)
            .env("OPENDEPLOY_DATA_DIR", &cfg.data)
            .env("OPENDEPLOY_PRIMARY_CLUSTER_ADDR", &cfg.cluster)
            .env_remove("OPENDEPLOY_NODE_INVITE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut out = process.stdin.take().unwrap();
        let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
        let (writes, mut rx) = mpsc::channel::<Value>(32);
        let (tx, reads) = mpsc::channel(128);
        let mut next = Some(keys(seed));
        tokio::spawn(async move {
            while let Some(message) = next {
                let mut encoded = serde_json::to_vec(&message).unwrap();
                encoded.push(b'\n');
                if out.write_all(&encoded).await.is_err() {
                    break;
                }
                next = rx.recv().await;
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
                        log::warn!(target: "opendeploy", "Malformed reconciler frame: {e}");
                        break;
                    }
                }
            }
        });
        Ok(Self {
            process,
            writes,
            reads,
        })
    }

    pub(crate) async fn send(&self, kind: &str, data: Value) -> Result<()> {
        self.writes
            .send(json!({"kind":kind,"data":data}))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(())
    }

    pub(crate) async fn next(&mut self) -> Result<Frame> {
        Ok(self.reads.recv().await.ok_or("reconciler pipe closed")?)
    }

    pub(crate) fn exited(&mut self) -> Result<()> {
        match self.process.try_wait()? {
            Some(code) => Err(format!("reconciler exited with {code}").into()),
            None => Ok(()),
        }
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
}

pub(crate) struct Child {
    process: Process,
    assets: tempfile::TempDir,
    pub(crate) proxies: crate::proxy::Proxies,
}

impl Child {
    pub(crate) fn start(cfg: &Config, seed: &Seed) -> Result<Self> {
        let mut command = Command::new(&cfg.reconciler);
        if let Some(ca) = &cfg.web_ca {
            command.env("OPENDEPLOY_WEB_CA", ca);
        }
        command.env(
            "OPENDEPLOY_NODE_IDENTIFIER",
            seed.signing_key().fingerprint(),
        );
        Ok(Self {
            process: Process::start(cfg, seed, "containers", &mut command)?,
            assets: tempfile::tempdir_in(&cfg.data)?,
            proxies: crate::proxy::Proxies::open(cfg.releases.clone(), &cfg.data, &cfg.reconciler)?,
        })
    }

    pub(crate) async fn send(&self, kind: &str, data: Value) -> Result<()> {
        self.process.send(kind, data).await
    }

    pub(crate) async fn next(&mut self) -> Result<Frame> {
        loop {
            let mut frame = tokio::select! {
                f=self.process.next()=>f?,
                f=self.proxies.poll()=>f,
            };
            if frame.kind != "node_status" || self.proxies.status(&mut frame.data) {
                return Ok(frame);
            }
        }
    }

    pub(crate) async fn disconnected(&mut self) -> Result<()> {
        self.process.exited()?;
        self.send("disconnected", Value::Null).await
    }

    pub(crate) async fn evict(&mut self) -> Result<()> {
        self.process.evict().await
    }

    pub(crate) fn request(&self, frame: Frame, remote: Option<Remote>) {
        let tx = self.process.writes.clone();
        let assets = self.assets.path().to_owned();
        tokio::spawn(async move {
            let reply = match provide(&frame, remote, assets).await {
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

pub(crate) struct Remote {
    pub(crate) member: Member,
    pub(crate) custody: crate::custodian::Custodian,
    pub(crate) observed_block: u64,
    pub(crate) node: u64,
    pub(crate) signer: std::sync::Arc<auth::authority::NodeSigner>,
    pub(crate) control: datamodel::control::ControlState,
}

async fn provide(frame: &Frame, remote: Option<Remote>, assets: PathBuf) -> Result<Value> {
    let Remote {
        member,
        custody,
        observed_block,
        node,
        signer,
        control,
    } = remote.ok_or("worker is disconnected")?;
    let signer = signer.as_ref();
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
                .runtime_inputs(
                    input,
                    |reference, recipient| {
                        use datamodel::protocols::{ReleaseContext, ReleasePurpose, Requester};
                        let mut request = recipient.request(ReleaseContext {
                            cluster: signer.tenant,
                            requester: Requester::Node,
                            requester_id: node,
                            reference,
                            expires_at: crate::now() + 30_000,
                            observed_block,
                            purpose: ReleasePurpose::RuntimeInput,
                        });
                        signer.sign_release(&mut request)?;
                        Some(request)
                    },
                    |r, c, i| custody.input(r, c, i),
                    |key, c, digest| auth::custodian::signed_for_scope(&control, key, c, digest),
                )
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
            let tenant = encode_block(&signer.tenant);
            let op = instance_session(node, &frame.data, signer)?;
            let receipt = client.instance_session(op).await?;
            let [id] = receipt.entity_ids.as_slice() else {
                return Err("expected one instance session".into());
            };
            Ok(json!({"session_id": id, "tenant": tenant}))
        }
        "acme" => status::acme(client, node, &frame.data, signer).await,
        _ => Err("unknown reconciler request".into()),
    }
}

fn instance_session(
    node: u64,
    body: &Value,
    signer: &auth::authority::NodeSigner,
) -> Result<client::payload::ProposedWrite> {
    let digest = |field: &str| -> Result<[u8; 32]> {
        let text = body[field]
            .as_str()
            .ok_or_else(|| format!("missing {field}"))?;
        decode_block(text)?
            .try_into()
            .map_err(|_| format!("invalid {field}").into())
    };
    let session = InstanceSession::from(LogicalInstanceSession {
        signing_public_key: Some(digest("signing_public_key")?),
        id: 0,
        node_id: node,
        instance_id: body["instance_id"].as_u64().ok_or("missing instance")?,
        service_account_id: body["service_account_id"]
            .as_u64()
            .ok_or("missing service account")?,
        secret_hash: digest("secret_hash")?,
    });
    let mut op = session::write(
        node,
        datamodel::operation_id::cluster::INSTANCE_SESSION,
        Mutation::Create(session.into()),
    );
    signer
        .sign(&mut op, None)
        .ok_or("signing instance session")?;
    Ok(op)
}

#[tokio::test]
async fn the_keys_of_the_seed_are_the_first_frame_of_a_reconciler_process() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = crate::tests::config(&dir);
    let seed = Seed::from_file(&[9; 32]).unwrap();
    for mode in ["host", "containers"] {
        let mut echo = Command::new("sh");
        echo.args(["-c", "cat", "reconciler"]);
        let mut process = Process::start(&cfg, &seed, mode, &mut echo)?;
        process.send("inputs", json!([])).await?;
        let first = process.next().await?;
        assert_eq!(first.kind, "keys");
        assert_eq!(
            first.data,
            json!({
                "wireguard": encode_block(&*seed.wireguard()),
                "inputs": encode_block(&*seed.machine_key()),
            })
        );
        assert_eq!(
            decode_block(first.data["wireguard"].as_str().unwrap())?.len(),
            32
        );
        assert_eq!(process.next().await?.kind, "inputs");
    }
    Ok(())
}

#[test]
fn worker_endorses_the_public_key_for_the_local_instance() -> Result<()> {
    use auth::{authority::NodeSigner, vault::valid_signature};
    use datamodel::{Record, authority::WriteProof, operation_id::cluster::INSTANCE_SESSION};
    let signer = NodeSigner::new([8; 32], &Seed::from_file(&[9; 32]).unwrap());
    let mut data = json!({"instance_id":11, "service_account_id":4, "secret_hash":encode_block(&[5;32]), "signing_public_key":encode_block(&[6;32])});
    let op = instance_session(7, &data, &signer)?;
    assert_eq!(op.header.operation_id, INSTANCE_SESSION);
    let event = op.signing_event(None).unwrap();
    let proof = WriteProof::decode(&op.signature.unwrap().0).unwrap();
    let challenge = proof.challenge(&signer.tenant, &event, None).unwrap();
    assert!(valid_signature(
        signer.public_key(),
        &challenge,
        &proof.signature
    ));
    let session = datamodel::partitions::unredacted::InstanceSession::decode(
        event.mutations[0].unredacted.as_ref().unwrap(),
    )
    .unwrap();
    assert_eq!(
        (
            session.node_id,
            session.instance_id,
            session.service_account_id
        ),
        (7, 11, 4)
    );
    assert_eq!(session.signing_public_key, Some([6; 32]));
    data["signing_public_key"] = json!(encode_block(&[6; 31]));
    assert!(instance_session(7, &data, &signer).is_err());
    data.as_object_mut().unwrap().remove("signing_public_key");
    assert!(instance_session(7, &data, &signer).is_err());
    Ok(())
}

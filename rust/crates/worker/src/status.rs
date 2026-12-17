//! Translate the machine reports from the Go reconciler. Node facts use
//! optimistic updates of the node itself. Status streams have independent
//! durable version sequences, resumed from the primary's opening message.
use crate::{
    Result, desired, enrollment, machine::Machine, now, pipe::Frame, session::write, store::Store,
};
use client::{ClusterClient, cluster::NodeProjection, payload::NetworkProgress};
use datamodel::{
    entities::{core::*, reported::*},
    operations::{Entity, Mutation},
};
use openssl::base64::decode_block;
use serde_json::{Value, json};
use std::net::IpAddr;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}
fn strings(v: &Value) -> Vec<String> {
    list(v).iter().map(text).collect()
}
fn number(v: &Value) -> Result<u64> {
    v.as_u64()
        .ok_or_else(|| "missing number in reconciler report".into())
}
fn positive(v: &Value) -> Result<PositiveU32> {
    Ok(PositiveU32(number(v)?.try_into()?))
}
fn choice<T: Copy>(v: &Value, alternatives: &[T]) -> Result<T> {
    let id = usize::try_from(number(v)?)?;
    alternatives
        .get(id.wrapping_sub(1))
        .copied()
        .ok_or_else(|| format!("unknown reconciler discriminant {id}").into())
}
fn optional<T>(v: &Value, read: impl FnOnce(&Value) -> Result<T>) -> Result<Option<T>> {
    (!v.is_null()).then(|| read(v)).transpose()
}
fn millis(v: &Value) -> Result<i64> {
    let time = OffsetDateTime::parse(v.as_str().ok_or("missing timestamp")?, &Rfc3339)?;
    Ok((time.unix_timestamp_nanos() / 1_000_000).try_into()?)
}

pub(crate) fn preparing(p: &PreparerStatus) -> bool {
    p.inputs != InputsStatus::Failed
        && !matches!(p.image, Some(ImageStatus::Failed | ImageStatus::Ready))
}

fn output_activity(
    build: Option<&PreparerStatus>,
    run: Option<RunningStatus>,
) -> worker_logs::Activity {
    use RunningStatus::*;
    worker_logs::Activity {
        preparing: build.is_some_and(preparing),
        producing: matches!(run, Some(Starting | Running | Crashed)),
    }
}

pub(crate) fn activity(v: &Value) -> Result<worker_logs::Activity> {
    Ok(output_activity(
        optional(&v["preparer"], preparer)?.as_ref(),
        optional(&v["runner"], runner)?.map(|r| r.status),
    ))
}

fn preparer(v: &Value) -> Result<PreparerStatus> {
    use ImageStatus::*;
    Ok(PreparerStatus {
        artifact: text(&v["artifact"]),
        inputs: choice(
            &v["inputs"],
            &[
                InputsStatus::Resolving,
                InputsStatus::Ready,
                InputsStatus::Failed,
            ],
        )?,
        image: optional(&v["image"], |x| {
            choice(x, &[Building, Pulling, Downloading, Ready, Failed])
        })?,
    })
}

fn runner(v: &Value) -> Result<RunnerStatus> {
    use CrashReason::*;
    use RunningStatus::*;
    Ok(RunnerStatus {
        running_pid: optional(&v["running_pid"], positive)?,
        running_artifact: text(&v["running_artifact"]),
        status: choice(
            &v["status"],
            &[NoDeployment, Running, Stopped, Starting, Crashed],
        )?,
        number_of_restarts: v["number_of_restarts"].as_u64().unwrap_or(0).try_into()?,
        last_restart_at: optional(&v["last_restart_at"], millis)?,
        network_diagnostics: strings(&v["network_diagnostics"]),
        exit_code: v["exit_code"].as_i64().map(i32::try_from).transpose()?,
        crash_reason: match v["crash_reason"].as_u64() {
            None | Some(0) => None,
            _ => Some(choice(
                &v["crash_reason"],
                &[
                    NetworkRecoveryFailed,
                    NetworkPublishFailed,
                    ReadinessListenerFailed,
                    ReadinessTimedOut,
                    StartFailed,
                    OomKilled,
                    NodeOutOfMemory,
                    DeviceUnavailable,
                ],
            )?),
        },
        devices: strings(&v["devices"]),
    })
}

fn node_status(node: u64, v: &Value) -> Result<NodeReportedStatus> {
    use ReconcilePart::*;
    let mut failures = vec![];
    for failure in list(&v["failures"]) {
        failures.push(ReconcileFailure {
            part: choice(
                &failure["part"],
                &[Release, Proxy, ProfileSsh, ProfileSudo, Dependencies],
            )?,
            reason: text(&failure["reason"]),
        });
    }
    Ok(NodeReportedStatus::from(
        datamodel::entities::reported::LogicalNodeReportedStatus {
            node_id: node,
            node_version: positive(&v["node_version"])?,
            missing_accounts: strings(&v["missing_accounts"]),
            failures,
            proxy: optional(&v["proxy"], |p| {
                Ok(ProxyStatus {
                    version: text(&p["version"]),
                    preparer: optional(&p["preparer"], preparer)?,
                    runner: optional(&p["runner"], runner)?,
                })
            })?,
            runtime_versions: text(&v["runtime_versions"]),
        },
    ))
}

fn instance_status(id: u64, v: &Value) -> Result<InstanceStatus> {
    Ok(InstanceStatus::from(
        datamodel::entities::reported::LogicalInstanceStatus {
            instance_id: id,
            updated_at: optional(&v["updated_at"], millis)?.unwrap_or_else(now),
            preparer: optional(&v["preparer"], preparer)?,
            runner: optional(&v["runner"], runner)?,
        },
    ))
}

fn mutation(entity: Entity, version: u32) -> Mutation {
    if version == 1 {
        Mutation::Create(entity)
    } else {
        Mutation::Update { entity, version }
    }
}

pub(crate) async fn flush(client: &ClusterClient, store: &mut Store, instance: u64) -> Result<()> {
    for (version, v) in store.pending(instance)? {
        let report = if instance == 0 {
            let change = mutation(node_status(store.node, &v)?.into(), version);
            client.node_status(write(store.node, change)).await
        } else {
            let change = mutation(instance_status(instance, &v)?.into(), version);
            client.instance_statuses(write(store.node, change)).await
        };
        match report {
            Ok(_) => store.accepted(instance, version),
            // An assignment can be finalized between the observation and
            // the write. The next projection will no longer include it.
            Err(client::Error::Refused(e)) if instance != 0 => {
                log::warn!(target: "opendeploy", "Instance {instance} status refused: {e:?}");
                break;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

fn address(v: &Value) -> Result<IpAddr> {
    let a = &v["value"];
    let key = if a["ipv4"].is_null() { "ipv6" } else { "ipv4" };
    let raw = decode_block(a[key]["octets"].as_str().ok_or("missing address")?)?;
    match raw.as_slice() {
        x if x.len() == 4 => Ok(IpAddr::from(<[u8; 4]>::try_from(x)?)),
        x => Ok(IpAddr::from(<[u8; 16]>::try_from(x)?)),
    }
}

fn capacity(v: &Value) -> Result<NodeCapacity> {
    let mut devices = vec![];
    for device in list(&v["devices"]) {
        devices.push(NodeDevice {
            kind: choice(&device["kind"], &[DeviceKind::NvidiaGpu])?,
            id: NonEmptyString(text(&device["id"])),
            model: NonEmptyString(text(&device["model"])),
            memory_bytes: device["memory_bytes"].as_u64().map(PositiveU64),
        })
    }
    Ok(NodeCapacity {
        cpu_count: positive(&v["cpu_count"])?,
        memory_bytes: PositiveU64(number(&v["memory_bytes"])?),
        disk_bytes: PositiveU64(number(&v["disk_bytes"])?),
        devices,
    })
}

fn facts(
    n: &mut datamodel::partitions::unredacted::NodeReported,
    v: &Value,
    release: &RunningRelease,
) -> Result<()> {
    if let Some(addr) = optional(&v["underlay_address"], address)? {
        n.underlay_address = enrollment::underlay(addr)
    }
    if v["host_addresses_unknown"] != true {
        let mut hosts = list(&v["host_addresses"])
            .iter()
            .map(address)
            .collect::<Result<Vec<_>>>()?;
        hosts.sort_by_key(IpAddr::to_string);
        n.host_addresses = hosts
            .into_iter()
            .map(|addr| match enrollment::underlay(addr) {
                NodeReportedUnderlayAddress::IPv4Address(ip) => {
                    NodeReportedHostAddresses::IPv4Address(ip)
                }
                NodeReportedUnderlayAddress::IPv6Address(ip) => {
                    NodeReportedHostAddresses::IPv6Address(ip)
                }
            })
            .collect();
    }
    if let Some(key) = v["wg_public_key"].as_str() {
        n.wg_public_key = key.into()
    }
    if !v["architecture"].is_null() {
        n.architecture = Some(choice(
            &v["architecture"],
            &[CpuArchitecture::Amd64, CpuArchitecture::Arm64],
        )?)
    }
    if let Some(cap) = optional(&v["capacity"], capacity)? {
        n.capacity = Some(cap)
    }
    // The release is the Rust service, not the child that collected the facts.
    n.release = Some(release.clone());
    Ok(())
}

pub(crate) enum Action {
    Facts,
    Status(u64),
    Network(u64, Option<String>),
    None,
}

/// Record the status of the version the node is told once every part of
/// the machine has an outcome of it.
pub(crate) fn settle(store: &Store, machine: &Machine) -> Result<()> {
    if let Some(v) = machine.outcome() {
        node_status(store.node, &v)?;
        store.record(0, &v)?;
    }
    Ok(())
}

// Preserve the same durable report stream even during a disconnection.
pub(crate) async fn ingest(
    store: &mut Store,
    machine: &mut Machine,
    frame: Frame,
    logs: &worker_logs::Store,
) -> Result<Action> {
    let v = frame.data;
    Ok(match frame.kind.as_str() {
        "network" => Action::Network(
            number(&v["block_seq"])?,
            v["err"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(String::from),
        ),
        "node_status" => {
            machine.child_status(v);
            settle(store, machine)?;
            Action::Status(0)
        }
        "host_status" => {
            machine.host_status(v);
            settle(store, machine)?;
            Action::Status(0)
        }
        "instance" => {
            let id = number(&v["instance_id"])?;
            let status = instance_status(id, &v)?;
            logs.activity(
                id,
                output_activity(
                    status.redacted.preparer.as_ref(),
                    status.unredacted.runner.as_ref().map(|r| r.status),
                ),
            );
            store.record(id, &v)?;
            Action::Status(id)
        }
        "facts" => {
            store.facts = Some(v);
            Action::Facts
        }
        "input" => {
            store.save_input(&v)?;
            Action::None
        }
        "drop_input" => {
            store.drop_input(serde_json::from_value(v)?)?;
            Action::None
        }
        "metrics" | "node_metrics" => {
            if let Err(e) = logs.ingest(&frame.kind, v).await {
                log::warn!(target: "opendeploy", "Worker metric ingestion failed: {e}")
            }
            Action::None
        }
        _ => return Err(format!("unrecognized reconciler event {}", frame.kind).into()),
    })
}

pub(crate) async fn send_facts(
    client: &ClusterClient,
    store: &mut Store,
    p: &NodeProjection,
    release: &RunningRelease,
) -> Result<()> {
    let own = desired::self_node(p, store.node)?;
    let mut node = own.node;
    let prev = node.unredacted.reported.clone();
    let previous_keys = node.redacted.reported.clone();
    if own.version < store.sent_version {
        return Ok(());
    }
    if let Some(v) = &store.facts {
        facts(&mut node.unredacted.reported, v, release)?;
    }
    if let Some(status) = &store.inventory {
        node.redacted.reported.key_material = Some(status.clone());
    }
    if prev != node.unredacted.reported || previous_keys != node.redacted.reported {
        let change = Mutation::Update {
            entity: node.into(),
            version: own.version + 1,
        };
        let mut op = write(store.node, change);
        if let Some(s) = &store.signer {
            s.sign(datamodel::operation_id::cluster::NODE_REPORT, &mut op, None)
                .ok_or("signing node report")?;
        }
        client.node_report(op).await?;
        store.sent_version = own.version + 1;
    }
    Ok(())
}

pub(crate) async fn send(
    client: &ClusterClient,
    store: &mut Store,
    action: Action,
    p: &NodeProjection,
    release: &RunningRelease,
) -> Result<()> {
    match action {
        Action::Network(seq, error) => {
            client
                .network_status(NetworkProgress {
                    applied_seq: seq,
                    // The durable snapshot precedes this network command.
                    // A newer frame on the tunnel may have no local changes.
                    persisted_seq: seq,
                    reconciliation_error: error,
                })
                .await?;
        }
        Action::Status(id) if id == 0 || p.leaves.contains_key(&[2, store.node, 2, id][..]) => {
            flush(client, store, id).await?
        }
        Action::Facts => send_facts(client, store, p, release).await?,
        Action::None | Action::Status(_) => {}
    }
    Ok(())
}

fn attempt(v: &Value) -> Result<AcmeIssuanceAttempt> {
    use AcmeIssuanceState::*;
    let mut ready_reports = vec![];
    for report in list(&v["ready_reports"]) {
        ready_reports.push(AcmeChallengeReadyReport {
            node: number(&report["node"])?,
            time: millis(&report["time"])?,
        });
    }
    Ok(AcmeIssuanceAttempt {
        id: number(&v["id"])?,
        hostname: Hostname(text(&v["hostname"])),
        attempt: positive(&v["attempt"])?,
        method: choice(
            &v["method"],
            &[AcmeChallenge::Http01, AcmeChallenge::TlsAlpn01],
        )?,
        initiator: number(&v["initiator"])?,
        answering_nodes: list(&v["answering_nodes"])
            .iter()
            .map(number)
            .collect::<Result<_>>()?,
        state: choice(
            &v["state"],
            &[Requested, ChallengePosted, ChallengeReady, Issued, Failed],
        )?,
        challenge: optional(&v["challenge"], |x| {
            Ok(AcmeChallengeAnswer {
                token: NonEmptyString(text(&x["token"])),
                key_authorization: NonEmptyString(text(&x["key_authorization"])),
            })
        })?,
        certificate: optional(&v["certificate"], |x| {
            Ok(AcmeIssuedCertificate {
                certificate_chain: Vec::new(),
                secret: SecretRef {
                    secret_id: number(&x["secret"]["secret_id"])?,
                    version: positive(&x["secret"]["version"])?,
                },
                not_before: millis(&x["not_before"])?,
                not_after: millis(&x["not_after"])?,
            })
        })?,
        failure: optional(&v["failure"], |x| {
            Ok(AcmeIssuanceFailure {
                reason: text(&x["reason"]),
                retry_after: millis(&x["retry_after"])?,
            })
        })?,
        ready_reports,
    })
}

pub(crate) async fn acme(
    client: &ClusterClient,
    node: u64,
    input: &Value,
    signer: Option<&auth::authority::NodeSigner>,
) -> Result<Value> {
    use datamodel::operation_id::cluster;
    let (last, rest) = list(input).split_last().ok_or("empty ACME report")?;
    let payload = |v: &Value| v["body"]["payload"]["value"].clone();
    let version = |v: &Value| positive(&v["header"]["version"]).map(|n| n.0);
    let mut a = attempt(&payload(last)["acme_issuance_attempt"])?;
    let state = a.state;
    let receipt = if let [s] = rest {
        let v = &payload(s)["secret"];
        let bundle = application::Credential(decode_block(
            v["value"].as_str().ok_or("missing certificate")?,
        )?);
        let (chain, key) = application::certificate::split(&bundle.0)
            .ok_or("invalid issued certificate or key")?;
        a.certificate
            .as_mut()
            .ok_or("missing certificate reference")?
            .certificate_chain = chain;
        let public = client.ingress_key().await?;
        if public.key.space_id.is_some() {
            return Err("expected system custody key".into());
        }
        let secret = Secret::from(LogicalSecret {
            id: number(&v["id"])?,
            space_id: None,
            key: FileName(text(&v["fs"]["key"])),
            directory_id: None,
            value: None,
            sealed: None,
        });
        let mut op = write(node, mutation(a.into(), version(last)?));
        op.mutations
            .insert(0, mutation(secret.into(), version(s)?).into());
        let origin = op
            .custody_origin(datamodel::operation_id::cluster::ACME_ATTEMPT_CERTIFICATE)
            .unwrap();
        let parts =
            custody::encrypt(public, origin, &key.0).ok_or("failed to encrypt ingress key")?;
        if let Some(s) = signer {
            s.sign(cluster::ACME_ATTEMPT_CERTIFICATE, &mut op, Some(&parts))
                .ok_or("signing certificate")?;
        }
        client
            .acme_attempt_certificate(client::payload::CertificateWrite { write: op, parts })
            .await?
    } else if rest.is_empty() {
        let mut op = write(node, mutation(a.into(), version(last)?));
        if let Some(s) = signer {
            let id = if state == AcmeIssuanceState::Failed {
                cluster::ACME_ATTEMPT_FAILURE
            } else {
                cluster::ACME_ATTEMPT_REPORT
            };
            s.sign(id, &mut op, None)
                .ok_or("signing certificate report")?;
        }
        if state == AcmeIssuanceState::Failed {
            client.acme_attempt_failure(op).await?
        } else {
            client.acme_attempt_report(op).await?
        }
    } else {
        return Err("unexpected ACME mutations".into());
    };
    Ok(json!(receipt.entity_ids))
}

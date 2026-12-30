//! Translate the machine reports from the Go reconciler. Node facts use
//! optimistic updates of the node itself. Status streams have independent
//! durable version sequences, resumed from the primary's opening message.
use crate::{
    Result, desired, enrollment, machine::Machine, normal, now, pipe::Frame, session::write,
    store::Store,
};
use client::{ClusterClient, cluster::NodeProjection, payload::NetworkProgress};
use datamodel::{
    entities::{core::*, reported::*},
    operation_id::cluster,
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
fn image(v: &Value) -> Option<ImageReference> {
    let reference = v.as_str().filter(|s| normal::image_reference(s))?;
    Some(ImageReference(reference.into()))
}
fn version(v: &Value) -> Option<SoftwareVersion> {
    normal::software_version(v.as_str()?).map(SoftwareVersion)
}
fn devices(v: &Value) -> Vec<DeviceId> {
    let ids = list(v).iter().filter_map(Value::as_str);
    let ids = ids.filter(|id| normal::device_id(id));
    normal::first(
        ids.map(|id| DeviceId(id.into())).collect(),
        normal::MAX_DEVICES,
        Clone::clone,
    )
}
fn cause<T: Copy>(v: &Value, alternatives: &[T]) -> Result<Option<T>> {
    match v.as_u64() {
        None | Some(0) => Ok(None),
        _ => choice(v, alternatives).map(Some),
    }
}
// A status that an earlier release stored states a list or a text here.
fn record(v: &Value) -> Result<&Value> {
    if v.is_null() || v.is_object() {
        Ok(v)
    } else {
        Err("a status in the form of another release".into())
    }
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
        artifact: image(&v["artifact"]),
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
        running_artifact: image(&v["running_artifact"]),
        status: choice(
            &v["status"],
            &[NoDeployment, Running, Stopped, Starting, Crashed],
        )?,
        number_of_restarts: v["number_of_restarts"].as_u64().unwrap_or(0).try_into()?,
        last_restart_at: optional(&v["last_restart_at"], millis)?,
        exit_code: v["exit_code"].as_i64().map(i32::try_from).transpose()?,
        crash_reason: cause(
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
        )?,
        devices: devices(&v["devices"]),
    })
}

/// The status of the node of what the machine and the worker state. Every
/// value is given its form, so the primary refuses none.
pub(crate) fn node_status(node: u64, v: &Value) -> Result<NodeReportedStatus> {
    let failures = record(&v["failures"])?;
    let runtimes = record(&v["runtime_versions"])?;
    let accounts = list(&v["missing_accounts"])
        .iter()
        .filter_map(Value::as_str)
        .filter(|name| normal::account_name(name))
        .map(|name| AccountName(name.into()))
        .collect();
    let proxy = &v["proxy"];
    let proxy = match version(&proxy["version"]) {
        Some(version) => Some(ProxyStatus {
            version,
            preparer: optional(&proxy["preparer"], preparer)?,
            runner: optional(&proxy["runner"], runner)?,
        }),
        None => None,
    };
    Ok(NodeReportedStatus::from(
        datamodel::entities::reported::LogicalNodeReportedStatus {
            node_id: node,
            node_version: positive(&v["node_version"])?,
            missing_accounts: normal::first(accounts, normal::MAX_MISSING_ACCOUNTS, Clone::clone),
            failures: {
                ReconcileFailures {
                    release: cause(
                        &failures["release"],
                        &[
                            ReleaseFailure::Unknown,
                            ReleaseFailure::NotFound,
                            ReleaseFailure::DownloadFailed,
                            ReleaseFailure::HashMismatch,
                            ReleaseFailure::VersionMismatch,
                            ReleaseFailure::InstallFailed,
                        ],
                    )?,
                    proxy: cause(
                        &failures["proxy"],
                        &[
                            ProxyFailure::Unknown,
                            ProxyFailure::NotFound,
                            ProxyFailure::DownloadFailed,
                            ProxyFailure::HashMismatch,
                            ProxyFailure::InstallFailed,
                            ProxyFailure::ImageFailed,
                            ProxyFailure::Crashed,
                        ],
                    )?,
                    profile_ssh: cause(
                        &failures["profile_ssh"],
                        &[
                            ProfileSshFailure::Unknown,
                            ProfileSshFailure::NoMainConfig,
                            ProfileSshFailure::NoInclude,
                            ProfileSshFailure::WriteFailed,
                            ProfileSshFailure::CheckFailed,
                            ProfileSshFailure::Overridden,
                            ProfileSshFailure::ReloadFailed,
                        ],
                    )?,
                    profile_sudo: cause(
                        &failures["profile_sudo"],
                        &[
                            ProfileSudoFailure::Unknown,
                            ProfileSudoFailure::NoMainConfig,
                            ProfileSudoFailure::NoInclude,
                            ProfileSudoFailure::WriteFailed,
                            ProfileSudoFailure::CheckFailed,
                        ],
                    )?,
                    dependencies: cause(
                        &failures["dependencies"],
                        &[
                            DependenciesFailure::Unknown,
                            DependenciesFailure::DownloadFailed,
                            DependenciesFailure::HashMismatch,
                            DependenciesFailure::InstallFailed,
                            DependenciesFailure::StartFailed,
                        ],
                    )?,
                }
            },
            proxy,
            runtime_versions: RuntimeVersions {
                containerd: version(&runtimes["containerd"]),
                runc: version(&runtimes["runc"]),
            },
            nvidia_driver_version: version(&v["nvidia_driver_version"]),
            nvidia_container_toolkit_version: version(&v["nvidia_container_toolkit_version"]),
        },
    ))
}

/// A status that states no time is of the time `at`.
fn instance_status(id: u64, v: &Value, at: i64) -> Result<InstanceStatus> {
    Ok(InstanceStatus::from(
        datamodel::entities::reported::LogicalInstanceStatus {
            instance_id: id,
            updated_at: optional(&v["updated_at"], millis)?.unwrap_or(at),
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

/// How long the node waits before it sends again what the primary was too
/// busy for.
pub(crate) const BUSY_RETRY: std::time::Duration = std::time::Duration::from_secs(2);

/// The primary is over a limit and applied nothing of the request.
pub(crate) fn busy(e: &client::Error) -> bool {
    match e {
        client::Error::Refused(failure) => failure.reason == client::payload::Reason::Busy,
        client::Error::Rejected(error) => matches!(
            error.rejection,
            datamodel::wire::OperationErrorRejection::Busy(_)
        ),
        _ => false,
    }
}

/// Send the statuses of an instance, or of the node for instance 0. An
/// instance goes behind the instances that already wait for the primary.
pub(crate) async fn report(client: &ClusterClient, store: &mut Store, instance: u64) -> Result<()> {
    let behind = instance != 0 && !store.waiting.is_empty();
    if behind || !flush(client, store, instance).await? {
        store.wait(instance);
    }
    Ok(())
}

/// Send what the primary was too busy for: the status and the facts of the
/// node, then the instances, the one that waited longest first.
pub(crate) async fn retry(
    client: &ClusterClient,
    store: &mut Store,
    p: &NodeProjection,
    release: &RunningRelease,
) -> Result<()> {
    store.retry_at = None;
    if std::mem::take(&mut store.node_waits) {
        report(client, store, 0).await?;
    }
    if store.facts_wait {
        send_facts(client, store, p, release).await?;
    }
    while let Some(&instance) = store.waiting.front() {
        if p.leaves.contains_key(&[2, store.node, 2, instance][..])
            && !flush(client, store, instance).await?
        {
            store.retry_later();
            break;
        }
        store.waiting.pop_front();
    }
    Ok(())
}

fn subject(instance: u64) -> String {
    match instance {
        0 => "the node".into(),
        id => format!("instance {id}"),
    }
}

/// The primary holds the status as the latest version of its entity.
fn repeat(e: &client::Error) -> bool {
    use datamodel::wire::{OperationErrorRejection::RuleRejection, OperationRule::Unchanged};
    matches!(e, client::Error::Rejected(error)
        if matches!(&error.rejection, RuleRejection(r) if r.rule == Unchanged))
}

/// False when the primary was too busy for a version. It stays stored.
///
/// The primary refuses a status that states what it holds, and it compares
/// what a status states, which two bodies of the reconciler can state
/// alike. So a status is compared here as the primary compares it, and one
/// that states what the primary holds is not sent.
async fn flush(client: &ClusterClient, store: &mut Store, instance: u64) -> Result<bool> {
    let (node, at) = (store.node, now());
    let read = |v: &Value| -> Result<Entity> {
        Ok(if instance == 0 {
            node_status(node, v)?.into()
        } else {
            instance_status(instance, v, at)?.into()
        })
    };
    loop {
        let pending = store.pending(instance)?;
        let (Some((version, first)), Some((_, newest))) = (pending.first(), pending.last()) else {
            break;
        };
        let version = *version;
        let held = store.held(instance)?.and_then(|v| read(&v).ok());
        if held.is_some() && held == Some(read(newest)?) {
            store.settle(instance)?;
            break;
        }
        let entity = read(first)?;
        if held.as_ref() == Some(&entity) {
            store.repeats(instance, version)?;
            continue;
        }
        let operation = if instance == 0 {
            cluster::NODE_STATUS
        } else {
            cluster::INSTANCE_STATUSES
        };
        let mut op = write(node, operation, mutation(entity, version));
        store
            .signer()
            .sign(&mut op, None)
            .ok_or("signing status report")?;
        let before = store.sending(instance, version);
        let report = if instance == 0 {
            client.node_status(op).await
        } else {
            client.instance_statuses(op).await
        };
        match report {
            Ok(_) => store.accepted(instance, version),
            Err(e) if busy(&e) => {
                store.unsent(instance, before);
                return Ok(false);
            }
            // The primary holds what the status states, and this store
            // did not hold it to compare: the primary restated its history,
            // or the store is not the one that sent the version before.
            Err(e) if repeat(&e) => {
                log::warn!(target: "opendeploy", "The primary holds what version {version} of the status of {} states. The node keeps the version the primary holds.", subject(instance));
                store.unsent(instance, before);
                store.repeats(instance, version)?;
            }
            // An assignment can be finalized between the observation and
            // the write. The next projection will no longer include it.
            Err(client::Error::Refused(e)) if instance != 0 => {
                log::warn!(target: "opendeploy", "Instance {instance} status refused: {e:?}");
                break;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(true)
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
        let id = device["id"].as_str().filter(|id| normal::device_id(id));
        let model = device["model"].as_str().and_then(normal::device_model);
        let (Some(id), Some(model)) = (id, model) else {
            continue;
        };
        devices.push(NodeDevice {
            kind: choice(&device["kind"], &[DeviceKind::NvidiaGpu])?,
            id: DeviceId(id.into()),
            model: DeviceModel(model),
            memory_bytes: device["memory_bytes"].as_u64().map(PositiveU64),
        })
    }
    Ok(NodeCapacity {
        cpu_count: positive(&v["cpu_count"])?,
        memory_bytes: PositiveU64(number(&v["memory_bytes"])?),
        disk_bytes: PositiveU64(number(&v["disk_bytes"])?),
        devices: normal::first(devices, normal::MAX_DEVICES, |d| (d.kind, d.id.clone())),
    })
}

pub(crate) fn facts(n: &mut NodeReported, v: &Value, release: &RunningRelease) -> Result<()> {
    if let Some(addr) = optional(&v["underlay_address"], address)? {
        n.underlay_address = enrollment::underlay(addr)
    }
    if v["host_addresses_unknown"] != true {
        let hosts = list(&v["host_addresses"])
            .iter()
            .map(address)
            .collect::<Result<Vec<_>>>()?;
        n.host_addresses = normal::first(hosts, normal::MAX_HOST_ADDRESSES, IpAddr::to_string)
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
        n.wg_public_key = decode_block(key)?
            .try_into()
            .map_err(|_| "WireGuard key is not 32 bytes")?;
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
    Network(u64, bool),
    None,
}

/// Record the status of the version the node is told once every part of
/// the machine has an outcome of it.
pub(crate) fn settle(store: &mut Store, machine: &Machine) -> Result<()> {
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
    let mut v = frame.data;
    normal::exact(&frame.kind, &mut v);
    Ok(match frame.kind.as_str() {
        "network" => Action::Network(
            number(&v["block_seq"])?,
            v["err"].as_str().is_some_and(|s| !s.is_empty()),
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
            let status = instance_status(id, &v, now())?;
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

async fn report_inventory(client: &ClusterClient, store: &mut Store) -> Result<()> {
    let Some(mut material) = store
        .replica_inventory
        .clone()
        .or_else(|| store.inventory.clone())
    else {
        return Ok(());
    };
    let control = &store.control()?.state;
    let Some(p) = control::principal_by_key(control, &store.machine_keys.principal_key()) else {
        return Ok(());
    };
    if !control::is_member(control, p.id) && control::entitlement(control, p.id).is_none() {
        return Ok(());
    }
    if store.replica_inventory.is_some()
        && let Some(entitled) = &store.inventory
    {
        material.private_keys.extend(&entitled.private_keys);
        material.custodian_shares.extend(&entitled.custodian_shares);
        material.private_keys.sort_unstable();
        material.private_keys.dedup();
        material.custodian_shares.sort_unstable();
        material.custodian_shares.dedup();
    }
    use datamodel::Record;
    use sha2::{Digest, Sha256};
    let engine::verifier::InventoryPosition {
        id,
        version,
        commitment,
    } = store.inventory_position.unwrap_or_default();
    if store
        .sent_inventory
        .is_some_and(|pending| pending > version)
    {
        return Ok(());
    }
    let report = PrincipalInventory::from(LogicalPrincipalInventory {
        id,
        principal_id: p.id,
        signing_key: p.keys.signing_key.clone(),
        material,
    });
    if commitment == Some(Sha256::digest(report.redacted.encoded()).into()) {
        return Ok(());
    }
    let next = version
        .checked_add(1)
        .ok_or("inventory version exhausted")?;
    let entity = report.into();
    let change = if id == 0 {
        Mutation::Create(entity)
    } else {
        Mutation::Update {
            entity,
            version: next,
        }
    };
    let mut op = write(u64::from(p.id), cluster::REPORT_INVENTORY, change);
    op.header.author_kind = datamodel::block::AuthorKind::ControlPrincipal;
    store
        .signer()
        .sign(&mut op, None)
        .ok_or("signing inventory")?;
    client.report_inventory(op).await?;
    store.sent_inventory = Some(next);
    Ok(())
}

pub(crate) async fn send_facts(
    client: &ClusterClient,
    store: &mut Store,
    p: &NodeProjection,
    release: &RunningRelease,
) -> Result<()> {
    report_inventory(client, store).await?;
    if engine::hosting::standalone(store.node) {
        return Ok(());
    }
    let own = desired::self_node(p, store.node)?;
    let mut node = own.node;
    let prev = node.unredacted.reported.clone();
    store.facts_wait = false;
    if own.version < store.sent_version {
        return Ok(());
    }
    if let Some(v) = &store.facts {
        facts(&mut node.unredacted.reported, v, release)?;
    }
    if prev != node.unredacted.reported {
        let change = Mutation::Update {
            entity: node.into(),
            version: own.version + 1,
        };
        let mut op = write(store.node, cluster::NODE_REPORT, change);
        store
            .signer()
            .sign(&mut op, None)
            .ok_or("signing node report")?;
        match client.node_report(op).await {
            Ok(_) => store.sent_version = own.version + 1,
            Err(e) if busy(&e) => {
                store.facts_wait = true;
                store.retry_later();
            }
            Err(e) => return Err(e.into()),
        }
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
        Action::Network(seq, failed) => {
            client
                .network_status(NetworkProgress {
                    applied_seq: seq,
                    // The durable snapshot precedes this network command.
                    // A newer frame on the tunnel may have no local changes.
                    persisted_seq: seq,
                    reconciliation_error: failed,
                })
                .await?;
        }
        Action::Status(id) if id == 0 || p.leaves.contains_key(&[2, store.node, 2, id][..]) => {
            report(client, store, id).await?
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
                token: AcmeToken(
                    x["token"]
                        .as_str()
                        .filter(|s| normal::acme_token(s))
                        .ok_or("the token of the challenge is outside its form")?
                        .into(),
                ),
                key_authorization: AcmeKeyAuthorization(
                    x["key_authorization"]
                        .as_str()
                        .filter(|s| normal::acme_key_authorization(s))
                        .ok_or("the key authorization of the challenge is outside its form")?
                        .into(),
                ),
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
            use AcmeFailureReason::*;
            Ok(AcmeIssuanceFailure {
                reason: choice(
                    &x["reason"],
                    &[
                        Unknown,
                        HostnameUnclaimed,
                        PublisherChanged,
                        DeadlineExceeded,
                        InitiatorDisconnected,
                        OrderLost,
                        CaUnreachable,
                        RateLimited,
                        OrderRefused,
                        ChallengeNotOffered,
                        ValidationFailed,
                    ],
                )?,
                retry_after: millis(&x["retry_after"])?,
            })
        })?,
        ready_reports,
    })
}

/// The write of the reconciler on an ACME attempt. A write the primary
/// refuses as stale is answered as such, and the reconciler makes it again
/// on the attempt it reads next.
pub(crate) async fn acme(
    client: &ClusterClient,
    node: u64,
    input: &Value,
    signer: &auth::authority::NodeSigner,
) -> Result<Value> {
    use datamodel::wire::OperationErrorRejection::Stale;
    let (last, rest) = list(input).split_last().ok_or("empty ACME report")?;
    let payload = |v: &Value| v["body"]["payload"]["value"].clone();
    let version = |v: &Value| positive(&v["header"]["version"]).map(|n| n.0);
    let mut a = attempt(&payload(last)["acme_issuance_attempt"])?;
    let written = if let [s] = rest {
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
        if public.key.scope() != datamodel::custody::Scope::Ingress {
            return Err("expected the key of the ingress scope".into());
        }
        let secret = Secret::from(LogicalSecret {
            id: number(&v["id"])?,
            space_id: None,
            purpose: Some(SystemSecretPurpose::IngressCertificate),
            ingress_hostname: Some(a.hostname.clone()),
            sealed: None,
        });
        let mut op = write(
            node,
            cluster::ACME_ATTEMPT_CERTIFICATE,
            mutation(a.into(), version(last)?),
        );
        op.mutations
            .insert(0, mutation(secret.into(), version(s)?).into());
        let origin = op.custody_origin().unwrap();
        let parts =
            custody::encrypt(public, origin, &key.0).ok_or("failed to encrypt ingress key")?;
        signer
            .sign(&mut op, Some(&parts))
            .ok_or("signing certificate")?;
        client
            .acme_attempt_certificate(client::payload::CertificateWrite { write: op, parts })
            .await
    } else if rest.is_empty() {
        // The failure of an attempt is a report too. The operation for the
        // failure of an attempt takes the node of the primary alone.
        let mut op = write(
            node,
            cluster::ACME_ATTEMPT_REPORT,
            mutation(a.into(), version(last)?),
        );
        signer
            .sign(&mut op, None)
            .ok_or("signing certificate report")?;
        client.acme_attempt_report(op).await
    } else {
        return Err("unexpected ACME mutations".into());
    };
    match written {
        Ok(_) => Ok(json!({})),
        Err(client::Error::Rejected(e)) if matches!(e.rejection, Stale(_)) => {
            Ok(json!({"stale": true}))
        }
        Err(e) => Err(e.into()),
    }
}

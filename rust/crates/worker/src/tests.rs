use super::*;
use client::cluster::NodeProjection;
use datamodel::{
    Record,
    control::{
        BlockReference, EntityVersion, RootSigning, SignatureRole, SigningKey, VerificationLevel,
        VerificationPolicy, WriteTrust,
    },
    entities::core::*,
    projections::*,
    wire::{ApiEndpoint, ControlSequence, StatusWatermark, WriteStreamOpening},
};
use serde_json::json;
use std::{collections::BTreeMap, net::IpAddr};

pub(super) fn config(dir: &tempfile::TempDir) -> Config {
    Config {
        data: dir.path().to_owned(),
        cluster: "primary:9443".into(),
        primary: None,
        underlay_address: None,
        web_ca: None,
        recovery_endpoint: None,
        releases: None,
        invite: None,
        reconciler: "opendeploy-reconciler".into(),
        enroll_only: false,
        observe_only: false,
    }
}

fn node_signer() -> auth::authority::NodeSigner {
    auth::authority::NodeSigner::new(
        [11; 32],
        &auth::node::MachineKeys::from_file(&[9; 128]).unwrap(),
    )
}

fn reporting_config(dir: &tempfile::TempDir) -> Config {
    Config {
        primary: Some(std::sync::Arc::new(node_signer())),
        ..config(dir)
    }
}

fn check_signed(write: &datamodel::protocols::ProposedWrite, signer: &auth::authority::NodeSigner) {
    let proof =
        datamodel::authority::WriteProof::decode(&write.signature.as_ref().unwrap().0).unwrap();
    let event = write.signing_event(None).unwrap();
    let digest = proof.challenge(&signer.tenant, &event, None).unwrap();
    assert_eq!(proof.key_id, write.header.author);
    assert!(auth::vault::valid_signature(
        signer.public_key(),
        &digest,
        &proof.signature,
    ));
}

#[test]
fn a_pinned_worker_signs_with_or_without_authenticated_replay() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    initialize_identity(&cfg.data)?;
    let tenant = [4; 32];
    configure_trust(&cfg.data, None, Some(&hex::encode(tenant)), None, false)?;
    let store = store::Store::open(&cfg, 2)?;
    assert_eq!(store.signer().tenant, tenant);
    assert!(!store.entities);
    drop(store);
    configure_trust(&cfg.data, None, None, None, true)?;
    let store = store::Store::open(&cfg, 2)?;
    assert_eq!(store.signer().tenant, tenant);
    assert_eq!(store.trust.genesis, Some(tenant));
    assert!(store.entities);
    Ok(())
}

#[test]
fn accepted_report_whose_reply_was_lost_is_skipped_after_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let ack = |version| WriteStreamOpening {
        node_status_version: 2,
        status_watermarks: vec![StatusWatermark {
            instance_id: 9,
            version,
        }],
    };
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(ack(6));
    let starting = json!({"instance_id":9,"runner":{"status":4}});
    let running = json!({"instance_id":9,"runner":{"status":2,"running_pid":1}});
    s.record(9, &starting)?;
    s.record(9, &starting)?;
    s.sending(9, 7);
    s.record(9, &running)?;
    assert_eq!(s.pending(9)?, vec![(7, starting), (8, running.clone())]);
    drop(s);
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(ack(7));
    assert_eq!(s.pending(9)?, vec![(8, running.clone())]);
    s.accepted(9, 8);
    assert_eq!(
        s.db.keys(worker_store::series::REPORTS, &9u64.to_be_bytes())?
            .len(),
        2
    );
    s.record(9, &running)?;
    assert!(s.pending(9)?.is_empty());
    assert_eq!(s.latest(9)?, Some(running.clone()));
    s.resume(ack(15));
    s.record(9, &running)?;
    assert_eq!(s.pending(9)?, vec![(16, running)]);
    Ok(())
}

// The primary of a test: it reads the next write of statuses and answers it.
async fn answer_statuses(
    driver: &mut client::Driver,
    busy: bool,
) -> (u64, u32, datamodel::entities::reported::InstanceStatus) {
    use client::{Frame, Message, msg};
    use datamodel::wire::{Busy, OperationError, OperationErrorRejection};
    let frame = Frame::decode(&driver.outgoing.next_bytes().await.unwrap()).unwrap();
    let Message::InstanceStatuses(msg::InstanceStatuses::Request(write)) = frame.message else {
        panic!()
    };
    check_signed(&write, &node_signer());
    assert_eq!(
        write.header.operation_id,
        datamodel::operation_id::cluster::INSTANCE_STATUSES
    );
    let [change] = write.mutations.as_slice() else {
        panic!()
    };
    let answer = if busy {
        msg::InstanceStatuses::Refused(OperationError {
            rejection: OperationErrorRejection::Busy(Busy {}),
        })
    } else {
        msg::InstanceStatuses::Written(client::payload::NodeReceipt {
            entity_ids: vec![change.header.entity_id],
        })
    };
    let reply = Frame {
        id: frame.id,
        message: answer.into(),
    };
    assert!(driver.receive(reply).unwrap().is_none());
    let status = Record::decode(change.body.payload.as_ref().unwrap()).unwrap();
    (change.header.entity_id, change.header.version, status)
}

#[tokio::test]
async fn a_busy_primary_gets_the_newest_status_of_each_instance_at_the_next_try() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = store::Store::open(&reporting_config(&dir), 2)?;
    s.resume(WriteStreamOpening {
        node_status_version: 0,
        status_watermarks: vec![StatusWatermark {
            instance_id: 9,
            version: 6,
        }],
    });
    let (client, mut driver) = client::ClusterClient::pair();
    let status = |id: u64, second: u8, pid: u64| {
        json!({
            "instance_id": id,
            "updated_at": format!("2026-12-18T00:00:{second:02}Z"),
            "runner": {"status": 2, "running_pid": pid},
        })
    };
    let at = |second: i64| 1_797_552_000_000 + second * 1000;

    s.record(9, &status(9, 1, 100))?;
    let (sent, primary) = tokio::join!(
        status::report(&client, &mut s, 9),
        answer_statuses(&mut driver, true)
    );
    sent?;
    assert_eq!((primary.0, primary.1), (9, 7));
    assert_eq!(
        (s.waiting.clone(), s.retry_at.is_some()),
        ([9].into(), true)
    );

    // Later statuses take the place of the one that waits, and an
    // instance behind it sends nothing.
    for second in 2..40 {
        s.record(9, &status(9, second, 100 + u64::from(second)))?;
    }
    assert_eq!(s.pending(9)?, vec![(7, status(9, 39, 139))]);
    s.record(10, &status(10, 5, 500))?;
    status::report(&client, &mut s, 10).await?;
    status::report(&client, &mut s, 10).await?;
    assert!(driver.outgoing.try_recv().is_err());
    assert_eq!(s.waiting, [9, 10]);

    let projection = NodeProjection {
        block_seq: 1,
        leaves: BTreeMap::from([(vec![2, 2, 2, 9], vec![]), (vec![2, 2, 2, 10], vec![])]),
    };
    let release = RunningRelease {
        version: SoftwareVersion("1".into()),
        sha256: [1; 32],
        external_time: None,
    };
    let (sent, primary) = tokio::join!(
        status::retry(&client, &mut s, &projection, &release),
        async {
            let first = answer_statuses(&mut driver, false).await;
            (first, answer_statuses(&mut driver, true).await)
        }
    );
    sent?;
    let ((id, version, newest), (behind, ..)) = primary;
    assert_eq!((id, version, newest.unredacted.updated_at), (9, 7, at(39)));
    assert_eq!(behind, 10);
    assert!(s.pending(9)?.is_empty());
    assert_eq!(
        (s.waiting.clone(), s.retry_at.is_some()),
        ([10].into(), true)
    );

    s.record(9, &status(9, 40, 140))?;
    let (sent, primary) = tokio::join!(
        status::retry(&client, &mut s, &projection, &release),
        async { answer_statuses(&mut driver, false).await }
    );
    sent?;
    assert_eq!((primary.0, primary.1), (10, 1));
    assert_eq!((s.waiting.is_empty(), s.retry_at), (true, None));
    let (sent, primary) = tokio::join!(
        status::report(&client, &mut s, 9),
        answer_statuses(&mut driver, false)
    );
    sent?;
    assert_eq!((primary.1, primary.2.unredacted.updated_at), (8, at(40)));

    // A version that left stays. One version waits behind it, and none
    // when the status is again the one that left.
    let (left, next) = (json!({"node_version": 1}), json!({"node_version": 2}));
    s.record(0, &left)?;
    s.sending(0, 1);
    s.record(0, &next)?;
    s.record(0, &json!({"node_version": 3}))?;
    s.record(0, &next)?;
    assert_eq!(s.pending(0)?, vec![(1, left.clone()), (2, next)]);
    s.record(0, &left)?;
    assert_eq!(s.pending(0)?, vec![(1, left)]);
    Ok(())
}

async fn answer_write(driver: &mut client::Driver, busy: bool) -> u32 {
    use client::{Frame, Message, msg};
    use datamodel::operation_id::cluster;
    use datamodel::wire::{Busy, OperationError, OperationErrorRejection};
    let frame = Frame::decode(&driver.outgoing.next_bytes().await.unwrap()).unwrap();
    let refused = || OperationError {
        rejection: OperationErrorRejection::Busy(Busy {}),
    };
    let written = || client::payload::NodeReceipt { entity_ids: vec![] };
    let (operation, answer): (u32, Message) = match (frame.message, busy) {
        (Message::InstanceStatuses(_), true) => (
            cluster::INSTANCE_STATUSES,
            msg::InstanceStatuses::Refused(refused()).into(),
        ),
        (Message::InstanceStatuses(_), false) => (
            cluster::INSTANCE_STATUSES,
            msg::InstanceStatuses::Written(written()).into(),
        ),
        (Message::NodeStatus(_), true) => (
            cluster::NODE_STATUS,
            msg::NodeStatus::Refused(refused()).into(),
        ),
        (Message::NodeStatus(_), false) => (
            cluster::NODE_STATUS,
            msg::NodeStatus::Written(written()).into(),
        ),
        (Message::NodeReport(_), true) => (
            cluster::NODE_REPORT,
            msg::NodeReport::Refused(refused()).into(),
        ),
        (Message::NodeReport(_), false) => (
            cluster::NODE_REPORT,
            msg::NodeReport::Written(written()).into(),
        ),
        _ => panic!(),
    };
    let reply = Frame {
        id: frame.id,
        message: answer,
    };
    assert!(driver.receive(reply).unwrap().is_none());
    operation
}

#[tokio::test]
async fn statuses_that_wait_do_not_hold_back_the_status_and_the_report_of_the_node() -> Result<()> {
    use datamodel::operation_id::cluster::{INSTANCE_STATUSES, NODE_REPORT, NODE_STATUS};
    let dir = tempfile::tempdir()?;
    let mut s = store::Store::open(&reporting_config(&dir), 2)?;
    s.resume(WriteStreamOpening {
        node_status_version: 0,
        status_watermarks: vec![],
    });
    let (client, mut driver) = client::ClusterClient::pair();
    let own = NodeEntityLeaf {
        node: worker_node(),
        version: 3,
    };
    let projection = NodeProjection {
        block_seq: 1,
        leaves: BTreeMap::from([(vec![2, 2, 5], own.encoded()), (vec![2, 2, 2, 9], vec![])]),
    };
    let release = RunningRelease {
        version: SoftwareVersion("1".into()),
        sha256: [1; 32],
        external_time: None,
    };

    s.record(
        9,
        &json!({"instance_id":9,"runner":{"status":2,"running_pid":1}}),
    )?;
    let (sent, operation) = tokio::join!(
        status::report(&client, &mut s, 9),
        answer_write(&mut driver, true)
    );
    sent?;
    assert_eq!(
        (operation, s.waiting.clone()),
        (INSTANCE_STATUSES, [9].into())
    );

    s.record(0, &json!({"node_version": 1}))?;
    let (sent, operation) = tokio::join!(
        status::report(&client, &mut s, 0),
        answer_write(&mut driver, false)
    );
    sent?;
    assert_eq!((operation, s.node_waits), (NODE_STATUS, false));
    assert!(s.pending(0)?.is_empty());

    s.record(0, &json!({"node_version": 2}))?;
    let (sent, operation) = tokio::join!(
        status::report(&client, &mut s, 0),
        answer_write(&mut driver, true)
    );
    sent?;
    assert_eq!((operation, s.node_waits), (NODE_STATUS, true));
    let key = openssl::base64::encode_block(&[9; 32]);
    s.facts = Some(json!({"host_addresses_unknown": true, "wg_public_key": key}));
    let (sent, operation) = tokio::join!(
        status::send_facts(&client, &mut s, &projection, &release),
        answer_write(&mut driver, true)
    );
    sent?;
    assert_eq!((operation, s.facts_wait), (NODE_REPORT, true));
    assert_eq!(s.waiting, [9]);

    let (sent, order) = tokio::join!(
        status::retry(&client, &mut s, &projection, &release),
        async {
            let mut order = vec![];
            for _ in 0..3 {
                order.push(answer_write(&mut driver, false).await);
            }
            order
        }
    );
    sent?;
    assert_eq!(order, [NODE_STATUS, NODE_REPORT, INSTANCE_STATUSES]);
    assert_eq!(
        (s.node_waits, s.facts_wait, s.retry_at),
        (false, false, None)
    );
    assert!(s.waiting.is_empty() && s.pending(0)?.is_empty() && s.pending(9)?.is_empty());
    assert!(driver.outgoing.try_recv().is_err());
    Ok(())
}

// The primary of a test: it reads the next write of the node and answers
// it with `answer`.
async fn written(
    driver: &mut client::Driver,
    answer: impl FnOnce(&client::Message) -> client::Message,
) -> (u32, datamodel::protocols::ProposedWrite) {
    use client::{Frame, Message, msg};
    use datamodel::operation_id::cluster;
    let frame = Frame::decode(&driver.outgoing.next_bytes().await.unwrap()).unwrap();
    let reply = Frame {
        id: frame.id,
        message: answer(&frame.message),
    };
    assert!(driver.receive(reply).unwrap().is_none());
    let (operation, write) = match frame.message {
        Message::InstanceStatuses(msg::InstanceStatuses::Request(w)) => {
            (cluster::INSTANCE_STATUSES, w)
        }
        Message::NodeStatus(msg::NodeStatus::Request(w)) => (cluster::NODE_STATUS, w),
        Message::NodeReport(msg::NodeReport::Request(w)) => (cluster::NODE_REPORT, w),
        Message::AcmeAttemptReport(msg::AcmeAttemptReport::Request(w)) => {
            (cluster::ACME_ATTEMPT_REPORT, w)
        }
        Message::AcmeAttemptFailure(msg::AcmeAttemptFailure::Request(w)) => {
            (cluster::ACME_ATTEMPT_FAILURE, w)
        }
        _ => panic!(),
    };
    assert_eq!(write.header.operation_id, operation);
    check_signed(&write, &node_signer());
    (operation, write)
}

fn accept(message: &client::Message) -> client::Message {
    use client::{Message, msg};
    let receipt = client::payload::NodeReceipt { entity_ids: vec![] };
    match message {
        Message::InstanceStatuses(_) => msg::InstanceStatuses::Written(receipt).into(),
        Message::NodeStatus(_) => msg::NodeStatus::Written(receipt).into(),
        Message::NodeReport(_) => msg::NodeReport::Written(receipt).into(),
        Message::AcmeAttemptReport(_) => msg::AcmeAttemptReport::Written(receipt).into(),
        _ => panic!(),
    }
}

fn stated(write: &datamodel::protocols::ProposedWrite) -> datamodel::operations::Entity {
    let [change] = write.mutations.as_slice() else {
        panic!()
    };
    datamodel::operations::Entity::decode(
        change.header.entity_type,
        change.body.payload.as_ref().unwrap(),
    )
    .unwrap()
}

fn told(version: u32) -> state::SelfState {
    state::SelfState {
        node: worker_node().unredacted,
        version,
        prefix: [0; 6],
        profile: None,
        stored: false,
    }
}

fn settled(
    version: u32,
    outcome: release::Outcome,
) -> tokio::sync::watch::Receiver<release::Report> {
    let running = RunningRelease {
        version: SoftwareVersion("1".into()),
        sha256: [1; 32],
        external_time: None,
    };
    let report = release::Report {
        version,
        outcome,
        running,
    };
    tokio::sync::watch::channel(report).1
}

#[tokio::test]
async fn what_the_reconciler_states_outside_its_form_reaches_the_primary_inside_the_laws()
-> Result<()> {
    use datamodel::entities::reported::*;
    use datamodel::operations::Entity;
    let dir = tempfile::tempdir()?;
    let mut cfg = reporting_config(&dir);
    cfg.observe_only = true;
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(WriteStreamOpening {
        node_status_version: 0,
        status_watermarks: vec![],
    });
    let logs = worker_logs::Store::new(&cfg.data, 2, s.db.clone())?;
    let mut machine = machine::Machine::start(&cfg, &s.machine_keys)?;
    machine.tell(told(3)).await?;
    machine.release = settled(3, release::Outcome::Failed(ReleaseFailure::HashMismatch));
    let (client, mut driver) = client::ClusterClient::pair();
    let frame = |kind: &str, data| pipe::Frame {
        id: 0,
        kind: kind.into(),
        data,
    };

    let long = "x".repeat(600);
    let mut accounts: Vec<String> = (0..300).rev().map(|n| format!("user{n:03}")).collect();
    accounts.extend(["zed", "Root", "ops", "zed", "a b", "", "ops\nroot"].map(String::from));
    let mut ids: Vec<String> = (0..70).rev().map(|n| format!("GPU-{n:02}")).collect();
    ids.extend(["GPU 70", "", "GPU-00", "nvidia.com/gpu=0"].map(String::from));
    let host = json!({
        "node_version": 3,
        "containers_ready": true,
        "missing_accounts": accounts,
        "failures": {"profile_ssh": 6, "profile_sudo": 0, "dependencies": 5},
        "runtime_versions": {"containerd": "2.3.7 (go1.24)\n", "runc": " \t"},
        "nvidia_driver_version": format!("570.86.16{long}"),
        "nvidia_container_toolkit_version": " 1:1.17.4~rc.1-1\n",
    });
    let run = json!({
        "preparer": {"artifact": "an image", "inputs": 2, "image": 4},
        "runner": {
            "status": 2,
            "running_pid": 7,
            "running_artifact": long,
            "devices": ids,
        },
    });
    let mut proxy = run.clone();
    proxy["version"] = "v1.2 (proxy)".into();
    let containers = json!({"node_version": 3, "failures": {"proxy": 7}, "proxy": proxy});
    let mut instance = run.clone();
    instance["instance_id"] = 9.into();
    instance["runner"]["running_artifact"] = "docker.io/library/a:1".into();
    let devices: Vec<_> = ids
        .iter()
        .map(|id| json!({"kind": 1, "id": id, "model": " NVIDIA\u{ae} RTX\t4090  ", "memory_bytes": 1}))
        .chain([json!({"kind": 1, "id": "GPU-zz", "model": "\u{663e}\u{5361}"})])
        .collect();
    let address = |n: u16| {
        let octets = openssl::base64::encode_block(&[10, 0, (n >> 8) as u8, n as u8]);
        json!({"value": {"ipv4": {"octets": octets}}})
    };
    let facts = json!({
        "host_addresses": (0..300).rev().chain([7]).map(address).collect::<Vec<_>>(),
        "wg_public_key": openssl::base64::encode_block(&[9; 32]),
        "capacity": {"cpu_count": 4, "memory_bytes": 8, "disk_bytes": 16, "devices": devices},
    });
    for (kind, data) in [
        ("host_status", host),
        ("node_status", containers),
        ("instance", instance),
        ("facts", facts),
    ] {
        status::ingest(&mut s, &mut machine, frame(kind, data), &logs).await?;
    }

    let (sent, (operation, write)) = tokio::join!(
        status::report(&client, &mut s, 0),
        written(&mut driver, accept)
    );
    sent?;
    assert_eq!(operation, datamodel::operation_id::cluster::NODE_STATUS);
    let entity = stated(&write);
    engine::check_value(&entity, None).map_err(|e| format!("{e:?}"))?;
    let Entity::NodeReportedStatus(status) = entity else {
        panic!()
    };
    let status = status.redacted;
    assert_eq!(status.missing_accounts.len(), 256);
    assert_eq!(status.missing_accounts[0].0, "ops");
    assert_eq!(status.missing_accounts[255].0, "user254");
    assert_eq!(
        status.failures,
        ReconcileFailures {
            release: Some(ReleaseFailure::HashMismatch),
            proxy: Some(ProxyFailure::Crashed),
            profile_ssh: Some(ProfileSshFailure::Overridden),
            profile_sudo: None,
            dependencies: Some(DependenciesFailure::StartFailed),
        }
    );
    let version = |text: &str| Some(SoftwareVersion(text.into()));
    assert_eq!(
        status.runtime_versions,
        RuntimeVersions {
            containerd: version("2.3.7go1.24"),
            runc: None,
        }
    );
    assert_eq!(
        status.nvidia_driver_version,
        version(&format!("570.86.16{}", "x".repeat(55)))
    );
    assert_eq!(
        status.nvidia_container_toolkit_version,
        version("1:1.17.4~rc.1-1")
    );
    let proxy = status.proxy.unwrap();
    assert_eq!(proxy.version.0, "v1.2proxy");
    assert_eq!(proxy.preparer.unwrap().artifact, None);
    let runner = proxy.runner.unwrap();
    assert_eq!(runner.running_artifact, None);
    assert_eq!(runner.devices.len(), 64);
    assert_eq!(
        (&*runner.devices[0].0, &*runner.devices[63].0),
        ("GPU-00", "GPU-63")
    );

    let projection = NodeProjection {
        block_seq: 1,
        leaves: BTreeMap::from([(vec![2, 2, 2, 9], vec![])]),
    };
    let (sent, (_, write)) = tokio::join!(
        status::report(&client, &mut s, 9),
        written(&mut driver, accept)
    );
    sent?;
    let entity = stated(&write);
    engine::check_value(&entity, None).map_err(|e| format!("{e:?}"))?;
    let Entity::InstanceStatus(status) = entity else {
        panic!()
    };
    assert_eq!(status.redacted.preparer.unwrap().artifact, None);
    let runner = status.redacted.runner.unwrap();
    assert_eq!(
        runner.running_artifact,
        Some(ImageReference("docker.io/library/a:1".into()))
    );
    assert_eq!(runner.devices.len(), 64);

    let own = NodeEntityLeaf {
        node: worker_node(),
        version: 3,
    };
    let projection = NodeProjection {
        leaves: BTreeMap::from([(vec![2, 2, 5], own.encoded())]),
        ..projection
    };
    let release = machine.release.borrow().running.clone();
    let (sent, (_, write)) = tokio::join!(
        status::send_facts(&client, &mut s, &projection, &release),
        written(&mut driver, accept)
    );
    sent?;
    let entity = stated(&write);
    engine::check_value(&entity, None).map_err(|e| format!("{e:?}"))?;
    let Entity::Node(node) = entity else { panic!() };
    let reported = node.unredacted.reported;
    assert_eq!(reported.host_addresses.len(), 256);
    let capacity = reported.capacity.unwrap();
    assert_eq!(capacity.devices.len(), 64);
    assert_eq!(capacity.devices[0].id.0, "GPU-00");
    assert_eq!(capacity.devices[0].model.0, "NVIDIA RTX4090");
    Ok(())
}

fn order(
    state: u32,
    challenge: serde_json::Value,
    failure: serde_json::Value,
) -> serde_json::Value {
    json!([{
        "header": {"version": 2},
        "body": {"payload": {"value": {"acme_issuance_attempt": {
            "id": 5,
            "hostname": "example.org",
            "attempt": 1,
            "method": 1,
            "initiator": 2,
            "answering_nodes": [2],
            "state": state,
            "challenge": challenge,
            "failure": failure,
            "ready_reports": [],
        }}}},
    }])
}

#[tokio::test]
async fn a_node_states_the_failure_of_its_order_as_a_report_and_a_stale_write_as_stale()
-> Result<()> {
    use client::{Message, msg};
    use datamodel::operation_id::cluster::ACME_ATTEMPT_REPORT;
    use datamodel::operations::Entity;
    use datamodel::wire::{OperationError, OperationErrorRejection, Stale};
    let (client, mut driver) = client::ClusterClient::pair();
    let signer = node_signer();
    let failed = order(
        5,
        serde_json::Value::Null,
        json!({"reason": 9, "retry_after": "2026-12-18T00:00:00Z"}),
    );
    let (reply, (operation, write)) = tokio::join!(
        status::acme(&client, 2, &failed, &signer),
        written(&mut driver, accept)
    );
    assert_eq!(reply?, json!({}));
    assert_eq!(operation, ACME_ATTEMPT_REPORT);
    let Entity::AcmeIssuanceAttempt(attempt) = stated(&write) else {
        panic!()
    };
    assert_eq!(attempt.state, AcmeIssuanceState::Failed);
    assert_eq!(
        attempt.failure.as_ref().unwrap().reason,
        AcmeFailureReason::OrderRefused
    );

    let refuse = |rejection| {
        move |_: &Message| -> Message {
            msg::AcmeAttemptReport::Refused(OperationError { rejection }).into()
        }
    };
    let stale = OperationErrorRejection::Stale(Stale { mutations: vec![] });
    let (reply, _) = tokio::join!(
        status::acme(&client, 2, &failed, &signer),
        written(&mut driver, refuse(stale))
    );
    assert_eq!(reply?, json!({"stale": true}));
    let busy = OperationErrorRejection::Busy(datamodel::wire::Busy {});
    let (reply, _) = tokio::join!(
        status::acme(&client, 2, &failed, &signer),
        written(&mut driver, refuse(busy))
    );
    assert!(reply.is_err());

    // A challenge outside its form is not stated.
    let thumbprint = "t".repeat(43);
    for (token, key_authorization) in [
        ("to ken", format!("token.{thumbprint}")),
        ("token", "token.short".to_owned()),
    ] {
        let challenge = json!({"token": token, "key_authorization": key_authorization});
        let posted = order(2, challenge, serde_json::Value::Null);
        assert!(status::acme(&client, 2, &posted, &signer).await.is_err());
    }
    assert!(driver.outgoing.try_recv().is_err());
    let challenge = json!({"token": "token", "key_authorization": format!("token.{thumbprint}")});
    let posted = order(2, challenge, serde_json::Value::Null);
    let (reply, (_, write)) = tokio::join!(
        status::acme(&client, 2, &posted, &signer),
        written(&mut driver, accept)
    );
    reply?;
    let Entity::AcmeIssuanceAttempt(posted) = stated(&write) else {
        panic!()
    };
    let mut requested = posted.clone();
    requested.state = AcmeIssuanceState::Requested;
    requested.challenge = None;
    engine::check_value(
        &Entity::AcmeIssuanceAttempt(posted),
        Some(&Entity::AcmeIssuanceAttempt(requested)),
    )
    .map_err(|e| format!("{e:?}"))?;
    Ok(())
}

#[tokio::test]
async fn a_status_of_another_form_or_of_the_same_meaning_does_not_hold_the_node_back() -> Result<()>
{
    use client::{Message, msg};
    use datamodel::operations::Entity;
    use datamodel::wire::{OperationError, OperationErrorRejection, OperationRule, RuleRejection};
    let dir = tempfile::tempdir()?;
    let cfg = reporting_config(&dir);
    let readable = |v: &serde_json::Value| status::node_status(2, v).is_ok();
    let old = |version: u32, reason: &str| {
        json!({
            "node_version": version,
            "missing_accounts": [],
            "failures": [{"part": 3, "reason": reason}],
            "proxy": {"version": "v1", "runner": {"status": 2, "running_artifact": "", "network_diagnostics": []}},
            "runtime_versions": "containerd 2.3.7, runc 1.5.3",
        })
    };
    let new = |version: u32| {
        json!({
            "node_version": version,
            "failures": {"profile_ssh": 2},
            "runtime_versions": {"containerd": "2.3.7", "runc": "1.5.3"},
        })
    };
    let old_instance = json!({
        "instance_id": 9,
        "preparer": {"artifact": "", "inputs": 2, "image": 4},
        "runner": {
            "status": 2,
            "running_pid": 1,
            "running_artifact": "docker.io/library/a:1",
            "network_diagnostics": ["a text"],
            "devices": ["GPU-1"],
        },
    });
    let opening = |node_status_version| WriteStreamOpening {
        node_status_version,
        status_watermarks: vec![StatusWatermark {
            instance_id: 9,
            version: 3,
        }],
    };

    // What the release before this one left: an accepted status of the
    // node, two that wait, and a status of an instance that waits.
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(opening(4));
    s.record(0, &old(5, "accepted"))?;
    s.accepted(0, 5);
    s.record(0, &old(6, "waits"))?;
    s.sending(0, 6);
    s.record(0, &old(7, "waits behind"))?;
    s.record(9, &old_instance)?;
    assert_eq!(
        s.pending(0)?,
        vec![(6, old(6, "waits")), (7, old(7, "waits behind"))]
    );
    drop(s);

    // This release starts. The statuses that wait are dropped, and the
    // accepted one still says what the proxy last ran as.
    let mut s = store::Store::open(&cfg, 2)?;
    assert!(!s.drop_unreadable()?);
    s.resume(opening(5));
    assert!(s.drop_unreadable_statuses(readable)?);
    assert!(s.pending(0)?.is_empty());
    assert_eq!(s.latest(0)?, Some(old(5, "accepted")));
    assert_eq!(
        s.proxy(json!({"version": "v1"}))?["status"]["runner"]["status"],
        2
    );
    drop(s);

    // The reconciler of this release states a status before the session
    // opens. It takes the version of the first one that is dropped.
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(opening(5));
    s.record(0, &old(6, "waits"))?;
    s.sending(0, 6);
    s.record(0, &old(7, "waits behind"))?;
    drop(s);
    let mut s = store::Store::open(&cfg, 2)?;
    s.record(0, &new(8))?;
    s.resume(opening(5));
    assert_eq!(s.pending(0)?.len(), 3);
    assert!(s.drop_unreadable_statuses(readable)?);
    assert!(!s.drop_unreadable_statuses(readable)?);
    assert_eq!(s.pending(0)?, vec![(6, new(8))]);
    assert_eq!(s.latest(0)?, Some(new(8)));
    let (client, mut driver) = client::ClusterClient::pair();
    let unchanged = |_: &Message| -> Message {
        msg::NodeStatus::Refused(OperationError {
            rejection: OperationErrorRejection::RuleRejection(RuleRejection {
                operation_id: datamodel::operation_id::cluster::NODE_STATUS,
                rule: OperationRule::Unchanged,
                mutations: vec![],
                entities: vec![],
            }),
        })
        .into()
    };

    // The primary restated its history and holds, as version 5, what the
    // status states. This store holds that version in the form of the
    // release before, which it cannot compare. The node keeps the status
    // as version 5, and the next one is version 6.
    let (sent, (_, write)) = tokio::join!(
        status::report(&client, &mut s, 0),
        written(&mut driver, unchanged)
    );
    sent?;
    assert_eq!(write.mutations[0].header.version, 6);
    engine::check_value(&stated(&write), None).map_err(|e| format!("{e:?}"))?;
    assert!(s.pending(0)?.is_empty() && !s.node_waits);
    assert_eq!(s.latest(0)?, Some(new(8)));
    s.record(0, &new(8))?;
    assert!(s.pending(0)?.is_empty());

    // The status of the instance that waited is read in the form of the
    // release before.
    let (sent, (_, write)) = tokio::join!(
        status::report(&client, &mut s, 9),
        written(&mut driver, accept)
    );
    sent?;
    assert_eq!(write.mutations[0].header.version, 4);
    let entity = stated(&write);
    engine::check_value(&entity, None).map_err(|e| format!("{e:?}"))?;
    let Entity::InstanceStatus(status) = entity else {
        panic!()
    };
    assert_eq!(status.redacted.preparer.unwrap().artifact, None);
    assert_eq!(
        status.redacted.runner.unwrap().devices,
        [DeviceId("GPU-1".into())]
    );
    assert!(s.pending(9)?.is_empty());

    // A status in other bytes that states what the primary holds is not
    // sent, alone or ahead of a later one.
    let mut same = new(8);
    same["runtime_versions"]["runc"] = "1.5.3 ".into();
    s.record(0, &same)?;
    assert_eq!(s.pending(0)?, vec![(6, same.clone())]);
    status::report(&client, &mut s, 0).await?;
    assert!(driver.outgoing.try_recv().is_err());
    assert!(s.pending(0)?.is_empty() && !s.node_waits);
    assert_eq!(s.latest(0)?, Some(same.clone()));
    s.record(0, &new(8))?;
    s.sending(0, 6);
    s.record(0, &new(9))?;
    s.unsent(0, 5);
    assert_eq!(s.pending(0)?, vec![(6, new(8)), (7, new(9))]);
    let (sent, (_, write)) = tokio::join!(
        status::report(&client, &mut s, 0),
        written(&mut driver, accept)
    );
    sent?;
    assert_eq!(write.mutations[0].header.version, 6);
    assert_eq!(stated(&write), status::node_status(2, &new(9))?.into());
    assert!(driver.outgoing.try_recv().is_err());
    assert!(s.pending(0)?.is_empty());
    assert_eq!(s.latest(0)?, Some(new(9)));
    Ok(())
}

#[tokio::test]
async fn an_instance_status_that_states_what_the_primary_holds_is_not_sent() -> Result<()> {
    use client::{Message, msg};
    use datamodel::wire::{OperationError, OperationErrorRejection, OperationRule, RuleRejection};
    let dir = tempfile::tempdir()?;
    let cfg = reporting_config(&dir);
    let opening = |version| WriteStreamOpening {
        node_status_version: 0,
        status_watermarks: vec![StatusWatermark {
            instance_id: 9,
            version,
        }],
    };
    let status = |time: &str, pid: u64| {
        json!({
            "instance_id": 9,
            "updated_at": format!("2026-12-18T00:00:{time}Z"),
            "preparer": {"inputs": 2, "image": 4},
            "runner": {
                "status": 2,
                "running_pid": pid,
                "running_artifact": "docker.io/library/a:1",
                "devices": ["GPU-1"],
            },
        })
    };
    let unchanged = |_: &Message| -> Message {
        msg::InstanceStatuses::Refused(OperationError {
            rejection: OperationErrorRejection::RuleRejection(RuleRejection {
                operation_id: datamodel::operation_id::cluster::INSTANCE_STATUSES,
                rule: OperationRule::Unchanged,
                mutations: vec![],
                entities: vec![],
            }),
        })
        .into()
    };
    let (client, mut driver) = client::ClusterClient::pair();

    // The release before this one sent a status in its form, and the
    // primary holds it as version 3.
    let mut before = status("01", 100);
    before["preparer"]["artifact"] = "".into();
    before["runner"]["network_diagnostics"] = json!(["a text"]);
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(opening(2));
    s.record(9, &before)?;
    let (sent, (_, write)) = tokio::join!(
        status::report(&client, &mut s, 9),
        written(&mut driver, accept)
    );
    sent?;
    assert_eq!(write.mutations[0].header.version, 3);
    let held = stated(&write);
    drop(s);

    // This release starts, and its reconciler states the same status in
    // its own form. Nothing is sent, and the stored version takes the form.
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(opening(3));
    s.record(9, &status("01", 100))?;
    assert_eq!(s.pending(9)?, vec![(4, status("01", 100))]);
    status::report(&client, &mut s, 9).await?;
    assert!(s.pending(9)?.is_empty() && s.waiting.is_empty());
    assert_eq!(s.latest(9)?, Some(status("01", 100)));

    // The reconciler starts again and states every instance, in the same
    // bytes, in a time of the same millisecond, and with a device and a
    // list this release does not state.
    let mut same = status("01.000400", 100);
    same["runner"]["devices"] = json!(["GPU-1", "GPU 2"]);
    same["runner"]["network_diagnostics"] = json!([]);
    for restated in [status("01", 100), same.clone(), same, status("01", 100)] {
        s.record(9, &restated)?;
        status::report(&client, &mut s, 9).await?;
        assert!(s.pending(9)?.is_empty() && s.waiting.is_empty());
        assert_eq!(s.latest(9)?, Some(restated));
    }
    drop(s);

    // The worker starts again.
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(opening(3));
    s.record(9, &status("01", 100))?;
    status::report(&client, &mut s, 9).await?;
    assert!(s.pending(9)?.is_empty());

    // A status left for the primary and its answer was lost. The primary
    // holds it: the status is not sent again. The primary does not hold
    // it: the status is sent once.
    s.record(9, &status("02", 100))?;
    s.sending(9, 4);
    s.resume(opening(4));
    s.record(9, &status("02", 100))?;
    status::report(&client, &mut s, 9).await?;
    assert!(s.pending(9)?.is_empty());
    s.record(9, &status("03", 100))?;
    s.sending(9, 5);
    s.resume(opening(4));
    s.record(9, &status("03", 100))?;
    let (sent, (_, write)) = tokio::join!(
        status::report(&client, &mut s, 9),
        written(&mut driver, accept)
    );
    sent?;
    assert_eq!(write.mutations[0].header.version, 5);
    assert!(s.pending(9)?.is_empty());

    // The primary is too busy for a status, and the instance is again as
    // the primary holds it, in other bytes. Nothing waits.
    let busy = |_: &Message| -> Message {
        msg::InstanceStatuses::Refused(OperationError {
            rejection: OperationErrorRejection::Busy(datamodel::wire::Busy {}),
        })
        .into()
    };
    s.record(9, &status("04", 200))?;
    let (sent, (_, write)) = tokio::join!(
        status::report(&client, &mut s, 9),
        written(&mut driver, busy)
    );
    sent?;
    assert_eq!(write.mutations[0].header.version, 6);
    assert_eq!(s.waiting, [9]);
    s.record(9, &status("03.000900", 100))?;
    assert_eq!(s.pending(9)?, vec![(6, status("03.000900", 100))]);
    let projection = NodeProjection {
        block_seq: 1,
        leaves: BTreeMap::from([(vec![2, 2, 2, 9], vec![])]),
    };
    let release = RunningRelease {
        version: SoftwareVersion("1".into()),
        sha256: [1; 32],
        external_time: None,
    };
    status::retry(&client, &mut s, &projection, &release).await?;
    assert!(s.pending(9)?.is_empty() && s.waiting.is_empty());
    assert_eq!(s.latest(9)?, Some(status("03.000900", 100)));

    // A status left for the primary, the session ended, and the instance
    // is again as the primary holds it. Neither is sent.
    s.record(9, &status("05", 300))?;
    s.sending(9, 6);
    s.record(9, &status("03", 100))?;
    s.resume(opening(5));
    assert_eq!(s.pending(9)?.len(), 2);
    status::report(&client, &mut s, 9).await?;
    assert!(s.pending(9)?.is_empty());
    assert_eq!(s.latest(9)?, Some(status("03", 100)));

    // The primary holds a version this store does not, and it states what
    // the node states. The primary refuses the status as unchanged. The
    // node keeps the status as the version the primary holds and carries
    // on: the next status takes the version after it.
    s.resume(opening(9));
    s.record(9, &status("06", 100))?;
    let (sent, (_, write)) = tokio::join!(
        status::report(&client, &mut s, 9),
        written(&mut driver, unchanged)
    );
    sent?;
    assert_eq!(write.mutations[0].header.version, 10);
    assert!(s.pending(9)?.is_empty() && s.waiting.is_empty());
    s.record(9, &status("06", 100))?;
    status::report(&client, &mut s, 9).await?;
    assert!(s.pending(9)?.is_empty());
    s.record(9, &status("07", 100))?;
    let (sent, (_, write)) = tokio::join!(
        status::report(&client, &mut s, 9),
        written(&mut driver, accept)
    );
    sent?;
    assert_eq!(write.mutations[0].header.version, 10);
    assert_ne!(stated(&write), held);
    assert!(driver.outgoing.try_recv().is_err());
    Ok(())
}

fn proxy() -> serde_json::Value {
    json!({
        "version": "v1.0.0",
        "sha256": "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=",
        "binary": "/var/lib/opendeploy/proxy/v1.0.0",
    })
}

fn assigned_source() -> AssignedSource {
    AssignedSource {
        instance_id: 9,
        version: PositiveU32(1),
        available: true,
        current_credential: None,
        definition: Source {
            id: 1,
            name: Label("alpine".into()),
            space_id: Some(SpaceNumber(1)),
            available_to: vec![],
            origin: SourceOrigin::SourceImage(SourceImage {
                image: NonEmptyString("alpine".into()),
            }),
            verification: SourceVerification::PinnedInput(PinnedInput {}),
            credential: None,
        },
    }
}

fn assigned() -> Assignment {
    let env = ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index: 0 });
    let container = Container {
        source: ContainerSource::RemoteImage(RemoteImage {
            image: NonEmptyString("alpine".into()),
            version: Some(NonEmptyString("3.21".into())),
        }),
        runtime: ContainerRuntime {
            user: None,
            env_vars: BTreeMap::from([(EnvKey("TOKEN".into()), env)]),
            override_command: vec!["sleep".into(), "30".into()],
            override_working_dir: None,
            default_volume: ContainerRuntimeDefaultVolume::NoVolume(NoVolume {}),
            cross_deployment_mounts: vec![],
            host_mounts: vec![],
            asset_mounts: vec![],
            dev_shm_size_bytes: None,
            file_descriptor_limit: None,
            resources: None,
        },
    };
    Assignment {
        instance_id: 9,
        instance: Instance {
            id: 9,
            node_id: 2,
            instance_ordinal: 0,
            state: InstanceTarget::RunServing,
            deployment: DeploymentRef {
                deployment_id: 12,
                version: PositiveU32(5),
            },
            pending_resource: None,
            ending: None,
        },
        config: Deployment::from(LogicalDeployment {
            id: 12,
            name: DeploymentName("api".into()),
            space_id: SpaceNumber(1),
            volume_id: None,
            spec: DeploymentSpec::ContainerSpec(ContainerSpec {
                source_ref: SourceRef {
                    source_id: 1,
                    version: PositiveU32(1),
                },
                input_digest: datamodel::signing::input_digest(&container.source),
                artifact_sha256: Some([0xAB; 32]),
                input_signature: None,
                uses_host_mounts: false,
                container,
                upgrade_strategy: ContainerSpecUpgradeStrategy::Recreate(Recreate {}),
                networking: NetworkingConfig {
                    connects_to: vec![],
                    mode: NetworkingMode::Virtual,
                    port_forwarding: vec![],
                },
                service_account: Some(ServiceAccountRef::cluster(77)),
            }),
            scheduling: Scheduling {
                running: true,
                restart_generation: 2,
                placement: SchedulingPlacement::DedicatedNodesScheduling(
                    DedicatedNodesScheduling { nodes: vec![2] },
                ),
            },
            dependencies: DeploymentDependencies {
                secrets: vec![SecretRef {
                    secret_id: 25,
                    version: PositiveU32(3),
                }],
                ..Default::default()
            },
        }),
    }
}

fn worker_node() -> Node {
    Node::from(LogicalNode {
        signing_key: NodeSigningKey::ed25519(&[1; 32]),
        enrollment_signature: None,
        id: 2,
        status: NodeLifecycleStatus::MemberActive,
        operator: NodeOperator {
            name: Label("worker".into()),
            enrolled_time: Some(100),
        },
        reported: NodeReported {
            tls_key_fingerprint: [3; 32],
            underlay_address: enrollment::underlay(IpAddr::from([10, 0, 0, 2])),
            wg_public_key: [2; 32],
            host_addresses: vec![],
            architecture: Some(CpuArchitecture::Arm64),
            capacity: None,
            release: None,
        },
        profile: None,
        invite: None,
        release: None,
        capabilities: NodeCapabilities::of(true),
    })
}

fn system_config() -> SystemConfig {
    SystemConfig::from(LogicalSystemConfig {
        custody_suite: CustodySuite::Standard,
        id: SingletonId(1),
        network_ula_prefix: [253, 1, 2, 3, 4, 5],
        settings: ClusterSettings {
            discovery: None,
            retention: RetentionPolicy::forever(),
            assets: ClusterSettingsAssets::HostStore(HostStore {}),
            archive: ClusterSettingsArchive::ArchiveOff(ArchiveOff {}),
            auth: AuthSettings {
                public_origin: None,
            },
            host: ClusterSettingsHost::ManagedHost(ManagedHost {}),
        },
    })
}

#[test]
fn the_facts_of_the_reconciler_state_the_wireguard_key_as_base64_of_32_bytes() -> Result<()> {
    let release = RunningRelease {
        version: SoftwareVersion("1".into()),
        sha256: [1; 32],
        external_time: None,
    };
    let stated = |key: &str| {
        let mut reported = worker_node().unredacted.reported;
        let facts = json!({"host_addresses_unknown": true, "wg_public_key": key});
        status::facts(&mut reported, &facts, &release).map(|()| reported.wg_public_key)
    };
    assert_eq!(stated(&openssl::base64::encode_block(&[9; 32]))?, [9; 32]);
    for refused in [
        openssl::base64::encode_block(&[9; 31]),
        openssl::base64::encode_block(&[9; 33]),
        "not base64".into(),
    ] {
        assert!(stated(&refused).is_err());
    }
    Ok(())
}

#[test]
fn assignment_resolves_shared_slots_and_rejects_an_unused_pin() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let (store, _) = custody_store(&cfg)?;
    let logs = worker_logs::Store::new(&cfg.data, 2, store.db.clone())?;
    let api = ApiEndpoint {
        scheme: "https".into(),
        host: "example.org".into(),
        port: 443,
        ca_pem: String::new(),
    };
    let mut a = assigned();
    let deps = &mut a.config.unredacted.dependencies;
    deps.addresses.push(DeploymentAddress {
        deployment_id: 75,
        space_id: SpaceNumber(1),
    });
    deps.volumes.push(DeploymentVolume { deployment_id: 76 });
    deps.assets.push(AssetRef {
        asset_id: 77,
        version: PositiveU32(2),
    });
    deps.plain_values.push(PlainValueRef {
        plain_value_id: 78,
        version: PositiveU32(4),
    });
    let r = &mut a.config.redacted.spec.as_container_mut().container.runtime;
    r.env_vars.extend([
        (
            EnvKey("PEER".into()),
            ContainerRuntimeEnvVars::AddressEnv(AddressEnv { address_index: 0 }),
        ),
        (
            EnvKey("FILE".into()),
            ContainerRuntimeEnvVars::AssetEnv(AssetEnv { asset_index: 0 }),
        ),
        (
            EnvKey("LABEL".into()),
            ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
                plain_value_index: 0,
            }),
        ),
    ]);
    r.asset_mounts.push(AssetMount {
        asset_index: 0,
        permission: FilePermission::ReadOnly,
        container_path: ContainerPath("/asset".into()),
    });
    r.cross_deployment_mounts.push(CrossDeploymentMount {
        volume_index: 0,
        permission: FilePermission::ReadOnly,
        container_path: ContainerPath("/peer".into()),
    });
    let projection = |a: &Assignment| NodeProjection {
        block_seq: 19,
        leaves: BTreeMap::from([
            (
                vec![1],
                ClusterULA {
                    ula_prefix: [0xfd, 1, 2, 3, 4, 5],
                }
                .encoded(),
            ),
            (vec![2, 2, 2, 9], a.encode_leaf()),
            (vec![2, 2, 8, 9], assigned_source().encode_leaf()),
            (
                vec![2, 2, 5],
                NodeEntityLeaf {
                    node: worker_node(),
                    version: 2,
                }
                .encoded(),
            ),
        ]),
    };
    let live = desired::build(&projection(&a), &api, &store, &logs, proxy())?;
    let runtime = &live["state"]["instances"][0]["config"]["deployment"]["spec"]["workload"]["value"]
        ["container"]["runtime"];
    let env = &runtime["env_vars"];
    assert_eq!(
        env["PEER"]["value"]["address"],
        json!({"deployment_id":75,"space_id":1})
    );
    assert_eq!(
        env["LABEL"]["value"]["plain_value"]["plain_value"],
        json!({"plain_value_id":78,"version":4})
    );
    let asset = &env["FILE"]["value"]["asset"]["asset"];
    assert_eq!(asset, &json!({"asset_id":77,"version":2}));
    assert_eq!(&runtime["asset_mounts"][0]["asset"], asset);
    assert_eq!(runtime["cross_deployment_mounts"][0]["deployment_id"], 76);
    a.config.unredacted.dependencies.secrets.push(SecretRef {
        secret_id: 80,
        version: PositiveU32(1),
    });
    assert_eq!(
        desired::build(&projection(&a), &api, &store, &logs, proxy())
            .unwrap_err()
            .to_string(),
        "invalid deployment dependency declaration"
    );
    Ok(())
}

// This fixture is consumed by TestRustProjection in the Go child.
#[test]
fn rust_projection_matches_reconciler_fixture() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let (s, _) = custody_store(&cfg)?;
    let logs = worker_logs::Store::new(&cfg.data, 2, s.db.clone())?;
    let peer = |n| PeerNode {
        underlay_address: Some(PeerNodeUnderlayAddress::IPv4Address(IPv4Address {
            octets: [10, 0, 0, n],
        })),
        wg_public_key: [n; 32],
        wg_listen_port: Port(51820),
    };
    let node = worker_node();
    let local = |ports: &[u32]| {
        SelfNode {
            peer_node: peer(2),
            ingress_publish: ports
                .iter()
                .map(|&p| IngressPublish {
                    address: None,
                    port: Port(p),
                })
                .collect(),
        }
        .encoded()
    };
    let mut projection = NodeProjection {
        block_seq: 19,
        leaves: BTreeMap::from([
            (
                vec![1],
                ClusterULA {
                    ula_prefix: [0xfd, 1, 2, 3, 4, 5],
                }
                .encoded(),
            ),
            (vec![2, 2, 2, 9], assigned().encode_leaf()),
            (vec![2, 2, 8, 9], assigned_source().encode_leaf()),
            (
                vec![2, 2, 3],
                vec![LiveDeployment {
                    deployment_id: 12,
                    volume_id: 42,
                }]
                .encoded(),
            ),
            (vec![2, 2, 4], local(&[80, 443])),
            (vec![2, 2, 5], NodeEntityLeaf { node, version: 2 }.encoded()),
            (
                vec![2, 2, 7, 11],
                NodeIngress {
                    version: 6,
                    ingress: Ingress {
                        id: 11,
                        hostname: Hostname("cache.example.org".into()),
                        listen: vec![],
                        config: IngressConfig::HttpsConfig(HttpsConfig {
                            cert_source: Some(HttpsConfigCertSource::SecretCertSource(
                                SecretCertSource {
                                    secret: SecretRef {
                                        secret_id: 27,
                                        version: PositiveU32(2),
                                    },
                                },
                            )),
                            routes: [("/", 8080), ("/api", 9090)]
                                .into_iter()
                                .map(|(path, port)| HttpsRoute {
                                    path_prefix: path.into(),
                                    target: IngressTarget {
                                        deployment_id: 13,
                                        container_port: Port(port),
                                    },
                                    strip_prefix: path != "/",
                                    backend_protocol: HttpBackendProtocol::Http1,
                                    max_request_body_bytes: Some(PositiveU64(2048)),
                                    flush_interval_ms: Some(PositiveU32(15)),
                                })
                                .collect(),
                        }),
                    },
                }
                .encoded(),
            ),
            (
                vec![3, 1, 1, 1],
                Peer {
                    node_id: 1,
                    peer_node: peer(1),
                }
                .encode_leaf(),
            ),
            (
                vec![3, 1, 2, 1],
                Peer {
                    node_id: 1,
                    peer_node: peer(1),
                }
                .encode_leaf(),
            ),
            (vec![4, 1, 13, 3, 0, 1], vec![]),
            (
                vec![4, 2, 14, 2, 18],
                Placement {
                    instance_id: 18,
                    hosting_node_id: 1,
                    ordinal: 2,
                    deployment_version: PositiveU32(3),
                    state: InstanceTarget::RunDraining,
                    destinations: vec![PermittedDestination {
                        space_id: SpaceNumber(1),
                        deployment_id: 12,
                        ports: vec![NetPortMatch {
                            protocol: NetProtocol::Tcp,
                            range: PortRange {
                                start: Port(5432),
                                end: Port(5432),
                            },
                        }],
                    }],
                }
                .encode_leaf(),
            ),
            (
                vec![5, 1, 13],
                DnsService {
                    deployment_id: 13,
                    name: "cache".into(),
                    ordinals: vec![0],
                }
                .encode_leaf(),
            ),
        ]),
    };
    let api = ApiEndpoint {
        scheme: "https".into(),
        host: "example.org".into(),
        port: 443,
        ca_pem: String::new(),
    };
    let live = desired::build(&projection, &api, &s, &logs, proxy())?;
    s.snapshot(&live)?;
    let stored = s.stored(proxy())?.unwrap();
    assert_eq!(stored["proxy"], proxy());
    assert_eq!(stored["state"]["stored"], true);
    assert_eq!(stored["state"]["acme"]["live"], false);
    assert_eq!(stored["state"]["live"], serde_json::Value::Null);
    assert_eq!(stored["state"]["instances"], live["state"]["instances"]);
    assert_eq!(stored["state"]["ingress"], live["state"]["ingress"]);
    let fixture = include_str!("../../../reconciler/cmd/reconciler/testdata/desired.json");
    assert_eq!(live, serde_json::from_str::<serde_json::Value>(fixture)?);
    let path = vec![2, 2, 7, 11];
    let mut next = NodeIngress::decode(&projection.leaves[&path]).unwrap();
    next.version += 1;
    next.ingress.config = IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
        host_port: Some(Port(443)),
        target: IngressTarget {
            deployment_id: 13,
            container_port: Port(5432),
        },
    });
    projection.block_seq += 1;
    projection.leaves.insert(path.clone(), next.encoded());
    assert!(desired::build(&projection, &api, &s, &logs, proxy()).is_err());
    projection.leaves.insert(vec![2, 2, 4], local(&[443]));
    let updated = desired::build(&projection, &api, &s, &logs, proxy())?;
    let published = &updated["state"]["ingress"][0];
    assert_eq!(published["version"], 7);
    assert_eq!(
        published["ingress"]["config"]["tls_passthrough"]["target"]["container_port"],
        5432
    );
    assert_eq!(updated["state"]["instances"], live["state"]["instances"]);

    // Two hostnames on the same proxy port cannot have different scopes.
    let address = IPv4Address {
        octets: [10, 0, 0, 2],
    };
    let mut host = worker_node();
    host.unredacted
        .reported
        .host_addresses
        .push(NodeReportedHostAddresses::IPv4Address(address.clone()));
    projection.leaves.insert(
        vec![2, 2, 5],
        NodeEntityLeaf {
            node: host,
            version: 3,
        }
        .encoded(),
    );
    let mut restricted = next.clone();
    restricted.ingress.id = 12;
    restricted.ingress.hostname = Hostname("private.example.org".into());
    restricted.ingress.listen = vec![IngressListen {
        node: None,
        addresses: vec![IngressListenAddresses::IPv4Prefix(IPv4Prefix {
            address: address.clone(),
            prefix_length: 32,
        })],
    }];
    let private = vec![2, 2, 7, 12];
    projection
        .leaves
        .insert(private.clone(), restricted.encoded());
    assert!(desired::build(&projection, &api, &s, &logs, proxy()).is_err());
    projection.block_seq += 1;
    projection.leaves.remove(&path);
    projection.leaves.insert(
        vec![2, 2, 4],
        SelfNode {
            peer_node: peer(2),
            ingress_publish: vec![IngressPublish {
                address: Some(IngressPublishAddress::IPv4Address(address)),
                port: Port(443),
            }],
        }
        .encoded(),
    );
    desired::build(&projection, &api, &s, &logs, proxy())?;
    projection.leaves.remove(&private);
    projection.leaves.insert(vec![2, 2, 4], local(&[]));
    let withdrawn = desired::build(&projection, &api, &s, &logs, proxy())?;
    assert_eq!(withdrawn["state"]["ingress"], json!([]));
    assert_eq!(withdrawn["state"]["instances"], live["state"]["instances"]);
    Ok(())
}

#[test]
fn sealed_inputs_are_keyed_by_kind_id_and_version_and_removed_on_eviction() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let s = store::Store::open(&cfg, 2)?;
    let row = |kind, version| json!({"Kind":kind,"RefID":25,"RefVersion":version,"Nonce":"YWJj","Ciphertext":"eHl6"});
    s.save_input(&row(1, 3))?;
    s.save_input(&row(2, 3))?;
    s.save_input(&row(1, 4))?;
    drop(s);
    let mut s = store::Store::open(&cfg, 2)?;
    assert_eq!(s.inputs()?.as_array().unwrap().len(), 3);
    s.drop_input([1, 25, 3])?;
    let bodies = s.inputs()?;
    let rows = bodies.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.contains(&row(2, 3)) && rows.contains(&row(1, 4)));
    let logs = worker_logs::Store::new(&cfg.data, 2, s.db.clone())?;
    logs.instance(25, 11, 3, 1)?;
    s.evict()?;
    drop(logs);
    drop(s);
    let s = store::Store::open(&cfg, 2)?;
    assert!(
        s.db.get(worker_store::series::INSTANCES, &25u64.to_be_bytes())?
            .is_some()
    );
    assert_eq!(s.inputs()?, json!([]));
    Ok(())
}

/// The cluster of the core frames of these tests: one root signer and the
/// node of a seed as the leader on node 1.
struct Cluster {
    keys: auth::vault::RootKeys,
    first: ControlWrite,
    genesis: control::Verified,
    /// The founding write as an engine states it: the decision and the
    /// node of the leader, bound to its principal.
    event: datamodel::wire::CoreEvent,
}

const LEADER: u8 = 7;

fn cluster(write_trust: WriteTrust) -> Cluster {
    struct Log([u8; 32], auth::node::MachineKeys);
    impl engine::BlockLog for Log {
        fn sign(&mut self, p: &engine::Proposal) -> std::io::Result<NonEmptyBytes> {
            let seal = self.1.signer().sign(&p.seal_digest(&self.0));
            Ok(NonEmptyBytes(seal.as_ref().to_vec()))
        }
        fn append(&mut self, _: &datamodel::block::Block) -> std::io::Result<()> {
            Ok(())
        }
    }
    let keys = root();
    let (first, genesis) = founded(&founding(LEADER, write_trust, keys.bundle()));
    let seed = auth::node::MachineKeys::from_file(&[LEADER; 128]).unwrap();
    let mut leader = worker_node();
    leader.unredacted.id = 1;
    leader.unredacted.signing_key = seed.signing_key();
    leader.unredacted.operator.name = Label("leader".into());
    leader.unredacted.reported.tls_key_fingerprint = [4; 32];
    leader.unredacted.reported.underlay_address = enrollment::underlay(IpAddr::from([10, 0, 0, 1]));
    leader.unredacted.reported.wg_public_key = [5; 32];
    let dir = tempfile::tempdir().unwrap();
    let page = matstate::PageSize::new(16384).unwrap();
    let mut engine = engine::Engine::create(dir.path().join("state.mat"), page).unwrap();
    engine.start_primary(1, 1, 10).unwrap();
    let input = engine::control::ControlInput {
        nodes: vec![leader],
        leader: None,
    };
    engine.apply_control(10, 1, first.clone(), input).unwrap();
    let mut log = Log(genesis.cluster_id, seed);
    let block = engine.commit(&mut log).unwrap().unwrap();
    let event = datamodel::wire::CoreStreamFrame::from_block(&block)
        .events
        .remove(0);
    Cluster {
        keys,
        first,
        genesis,
        event,
    }
}

static CLUSTER: std::sync::LazyLock<Cluster> =
    std::sync::LazyLock::new(|| cluster(WriteTrust::TrustedLeader));

fn core_frame(seq: u64) -> datamodel::wire::CoreStreamFrame {
    datamodel::wire::CoreStreamFrame {
        block_seq: seq,
        write_seq: seq,
        epoch: 1,
        time: 10,
        reported_head_hash: [0; 32],
        signature: vec![],
        core_head: datamodel::block::StreamHead {
            hash: [0; 32],
            state_root: [2; 32],
        },
        events: vec![],
    }
}

fn batch(
    seq: u64,
    changes: Vec<datamodel::operations::Mutation>,
) -> datamodel::protocols::ReplayBatch {
    use datamodel::protocols::{BatchFormat, ReplayBatch};
    let frame = verified_frame(seq, None, vec![(0, changes)]);
    ReplayBatch {
        first: seq,
        format: BatchFormat::Plain,
        through: seq,
        data: vec![frame].encoded(),
    }
}

#[test]
fn redacted_core_resumes_after_reported_only_blocks_and_tracks_custodial_keys() -> Result<()> {
    use datamodel::{
        operations::Mutation as Change,
        protocols::{BatchFormat, ReplayBatch},
    };
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = store::Store::open(&cfg, 2)?;
    store.save_replay(
        batch(
            1,
            vec![Change::Create(
                CustodialKey {
                    id: 9,
                    scope: datamodel::custody::Scope::Space(SpaceNumber(9)).into(),
                    epoch: PositiveU64(1),
                    state: CustodialKeyState::Established(Established {
                        public_key: [4; 32],
                    }),
                }
                .into(),
            )],
        ),
        |_| Ok(()),
    )?;
    let mut reported = ReplayBatch {
        first: 2,
        through: 4,
        format: BatchFormat::Plain,
        data: vec![],
    };
    assert!(store.save_replay(reported.clone(), |_| Ok(())).is_err());
    reported.data = vec![core_frame(3)].encoded();
    assert!(store.save_replay(reported.clone(), |_| Ok(())).is_err());
    reported.data = vec![core_frame(4)].encoded();
    store.save_replay(reported.clone(), |_| Ok(()))?;
    drop(store);
    let mut store = store::Store::open(&cfg, 2)?;
    assert_eq!(store.core_cursor()?, 4);
    // Block 1 founds the cluster, and no later block holds a decision.
    assert_eq!(store.control()?, &CLUSTER.genesis);
    let cursor = store.core_subscription_cursor()?.unwrap();
    assert_eq!(
        (cursor.block_seq.0, cursor.control_head),
        (4, CLUSTER.genesis.control_head)
    );
    let kind = datamodel::operations::EntityType::CustodialKey;
    assert_eq!(store.custody_records::<CustodialKey>(kind)?[0].id, 9);
    assert!(store.save_replay(reported, |_| Ok(())).is_err());
    let valid = batch(
        5,
        vec![Change::Delete {
            entity_type: kind,
            id: 9,
            version: 2,
        }],
    );
    let mut duplicate = valid.clone();
    duplicate.data.extend_from_slice(&valid.data);
    assert!(store.save_replay(duplicate, |_| Ok(())).is_err());
    let mut gap = valid.clone();
    gap.first = 6;
    gap.through = 6;
    gap.data.clear();
    assert!(store.save_replay(gap, |_| Ok(())).is_err());
    let mut truncated = valid.clone();
    truncated.data.pop();
    assert!(store.save_replay(truncated, |_| Ok(())).is_err());
    assert_eq!(store.core_cursor()?, 4);
    assert_eq!(store.custody_records::<CustodialKey>(kind)?[0].id, 9);
    store.save_replay(valid, |_| Ok(()))?;
    assert!(store.custody_records::<CustodialKey>(kind)?.is_empty());
    assert_eq!(store.core_cursor()?, 5);
    assert!(store.save_core(7, [core_frame(6), core_frame(8)]).is_err());
    assert!(store.save_core(7, [core_frame(6)]).is_err());
    assert_eq!(store.core_cursor()?, 5);
    store.save_core(6, [core_frame(6)])?;
    let mut saved = Vec::new();
    store.read_core(|f| {
        saved.push(f.block_seq);
        Ok(())
    })?;
    assert_eq!(saved, [1, 4, 5, 6]);
    let mut tx = worker_store::Batch::default();
    tx.delete(worker_store::series::CORE, 6u64.to_be_bytes());
    store.db.commit(tx)?;
    assert!(store.read_core(|_| Ok(())).is_err());
    Ok(())
}

/// The keys of one phrase.
pub(crate) fn root() -> auth::vault::RootKeys {
    auth::vault::RootKeys::of(&auth::vault::Phrase::generate().unwrap())
}

pub(crate) fn member_key(seed: u8) -> SigningKey {
    auth::node::MachineKeys::from_file(&[seed; 128])
        .unwrap()
        .principal_key()
}

/// A cluster of one root signer that the node of a seed leads.
pub(crate) fn founding(
    leader: u8,
    write_trust: WriteTrust,
    bundle: RootBundle,
) -> control::Founding {
    control::Founding {
        bundle,
        leader: datamodel::control::ParticipantKeys::member(member_key(leader), [4; 32]),
        standbys: vec![],
        leader_entitlement: None,
        verification: VerificationPolicy {
            write_trust,
            leader_projections: true,
            worker_minimum: VerificationLevel::Projection,
        },
        nonce: [1; 32],
    }
}

/// The founding decision and the position that it leads to.
pub(crate) fn founded(founding: &control::Founding) -> (ControlWrite, control::Verified) {
    let write = ControlWrite {
        changes: founding.changes(),
        signatures: vec![],
    };
    let position = control::genesis(&write.changes, &write.signatures).unwrap();
    (write, position)
}

/// The decision that follows a position, with the signature of each signer
/// for the role that it states.
pub(crate) fn decided(
    previous: &control::Verified,
    signers: &[(&auth::vault::RootSigner, SignatureRole)],
    build: impl FnOnce(&mut control::Decision<'_>),
) -> (ControlWrite, control::Verified) {
    let mut decision = control::Decision::new(&previous.state);
    build(&mut decision);
    let mut submission = auth::vault::propose(previous, decision.finish()).unwrap();
    let mut accepted = None;
    for (signer, role) in signers {
        accepted = auth::vault::countersign(previous, &mut submission, signer, *role)
            .unwrap()
            .accepted;
    }
    (submission.write, accepted.unwrap())
}

/// A decision that the laws of control refuse, as a leader can still send
/// it. Its signature is over no head.
pub(crate) fn refused(
    previous: &control::Verified,
    signer: &auth::vault::RootSigner,
    build: impl FnOnce(&mut control::Decision<'_>),
) -> ControlWrite {
    let mut decision = control::Decision::new(&previous.state);
    build(&mut decision);
    ControlWrite {
        changes: decision.finish(),
        signatures: vec![signer.sign_head(&[0; 32], SignatureRole::Root)],
    }
}

/// The decisions from `first` as a leader sends them, with no checkpoint.
pub(crate) fn sequence(first: u32, writes: &[ControlWrite]) -> ControlSequence {
    ControlSequence {
        checkpoint: None,
        first: EntityVersion(first),
        writes: writes.to_vec(),
    }
}

fn law(result: Result<()>) -> control::Error {
    *result
        .unwrap_err()
        .downcast_ref::<control::Error>()
        .expect("a refusal of the control laws")
}

fn boundary(position: &control::Verified) -> BlockReference {
    let seq = u64::from(position.control_seq);
    BlockReference {
        block_seq: 10 * seq,
        write_seq: 15 * seq,
        core_head_hash: [4; 32],
        reported_head_hash: [5; 32],
    }
}

#[test]
fn projection_controls_survive_reconnect_and_reject_a_fork() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let keys = root();
    let (first, genesis) = founded(&founding(7, WriteTrust::VerifiedWrites, keys.bundle()));
    let root = keys.signer(&genesis.state).unwrap();
    let signers = [(&root, SignatureRole::Root)];
    let mut store = store::Store::open(&cfg, 2)?;
    store.save_control(Some(&sequence(1, std::slice::from_ref(&first))), true)?;
    assert_eq!(store.control()?, &genesis);
    let (second, changed) = decided(&genesis, &signers, |d| d.set_leader_transport([43; 32]));
    let pin = genesis.cluster_id;
    let verify = |cluster: &[u8; 32], writes: &[ControlWrite]| {
        store::verify(Some(cluster), None, &sequence(1, writes), |_| ())
    };
    assert_eq!(verify(&pin, &[first.clone(), second.clone()])?, changed);
    assert_eq!(
        ::control::leader(&changed.state)
            .keys
            .tls_key_fingerprint
            .unwrap(),
        [43; 32]
    );
    assert!(verify(&pin, &[]).is_err());
    assert!(verify(&pin, std::slice::from_ref(&second)).is_err());
    assert!(verify(&[1; 32], std::slice::from_ref(&first)).is_err());
    // A founding decision that carries a signature is not the pinned one.
    let mut countersigned = first.clone();
    countersigned.signatures = second.signatures.clone();
    assert!(verify(&pin, &[countersigned]).is_err());
    // A key outside the root, a missing signature and a changed one are
    // refused.
    let stranger = auth::vault::RootSigner::new(root.id, self::root().signing);
    let mut forged = second.clone();
    forged.signatures = vec![stranger.sign_head(&changed.control_head, SignatureRole::Root)];
    assert_eq!(
        verify(&pin, &[first.clone(), forged])
            .unwrap_err()
            .downcast_ref(),
        Some(&control::Error::Access(
            &datamodel::laws::CONTROL_WRITE_VALID_SIGNATURES
        ))
    );
    let mut unsigned = second.clone();
    unsigned.signatures.clear();
    assert!(verify(&pin, &[first.clone(), unsigned]).is_err());
    let mut bad = second.clone();
    bad.signatures[0].signature[0] ^= 1;
    assert!(
        store
            .save_control(Some(&sequence(2, &[bad])), false)
            .is_err()
    );
    // A decision that does not follow the stored one leaves a gap.
    let (third, _) = decided(&changed, &signers, |d| d.set_leader_transport([44; 32]));
    let gap = store.save_control(Some(&sequence(3, &[third])), false);
    assert_eq!(gap.unwrap_err().to_string(), "control history gap");
    assert_eq!(store.control()?, &genesis);
    store.save_control(Some(&sequence(2, std::slice::from_ref(&second))), false)?;
    assert_eq!(store.control()?, &changed);
    assert!(store.check_replayed_control(None).is_err());
    assert!(store.check_replayed_control(Some(&genesis)).is_err());
    store.check_replayed_control(Some(&changed))?;
    drop(store);
    let mut store = store::Store::open(&cfg, 2)?;
    assert_eq!(store.control()?, &changed);
    // A snapshot that ends before the stored head omits a decision, and
    // another second decision is a fork.
    assert!(
        store
            .save_control(Some(&sequence(1, std::slice::from_ref(&first))), true)
            .is_err()
    );
    let (fork, _) = decided(&genesis, &signers, |d| d.set_leader_transport([45; 32]));
    let forked = store.save_control(Some(&sequence(1, &[first.clone(), fork])), true);
    assert_eq!(
        forked.unwrap_err().to_string(),
        "conflicting control history"
    );
    assert!(store.save_control(None, true).is_err());
    store.save_control(None, false)?;
    store.prepare_signer()?;
    assert!(!store.entities);
    let signer = store.signer();
    assert_eq!(signer.tenant, genesis.cluster_id);
    let mut report = session::write(
        store.node,
        datamodel::operation_id::cluster::NODE_REPORT,
        datamodel::operations::Mutation::Update {
            entity: worker_node().into(),
            version: 2,
        },
    );
    signer.sign(&mut report, None).unwrap();
    check_signed(&report, signer);
    store.save_control(Some(&sequence(1, &[first, second])), true)?;
    assert_eq!(store.control()?, &changed);
    assert_eq!(store.core_cursor()?, 0);
    Ok(())
}

/// The node follows a change of the signers of the root and never accepts
/// a retired signer again.
#[test]
fn a_projection_follows_a_change_of_root_signers_and_keeps_a_retired_signer_out() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let keys = root();
    let next_keys = self::root();
    let (first, genesis) = founded(&founding(7, WriteTrust::VerifiedWrites, keys.bundle()));
    let root = keys.signer(&genesis.state).unwrap();
    let mut store = store::Store::open(&cfg, 2)?;
    store.save_control(Some(&sequence(1, &[first])), true)?;
    // The incoming signer signs as the principal that the decision creates.
    let next = auth::vault::RootSigner::new(
        genesis.state.last_allocated.principal + 1,
        next_keys.signing.clone(),
    );
    let (second, changed) = decided(
        &genesis,
        &[
            (&root, SignatureRole::Root),
            (&next, SignatureRole::IncomingRoot),
        ],
        |d| {
            let id = d.create_principal(next_keys.signing_key());
            d.set_root_signing(RootSigning {
                signers: vec![id],
                threshold: 1,
            });
        },
    );
    store.save_control(Some(&sequence(2, &[second])), false)?;
    let position = store.control()?;
    assert_eq!(position, &changed);
    let signers: Vec<_> = control::root_signers(&position.state)
        .map(|signer| signer.id)
        .collect();
    assert_eq!(signers, [next.id]);
    assert_eq!(position.history.retired_root_signers, [keys.signing_key()]);
    // The retired signer signs no decision and does not return.
    let by_retired = refused(&changed, &root, |d| d.set_leader_transport([43; 32]));
    assert_eq!(
        law(store.save_control(Some(&sequence(3, &[by_retired])), false)),
        control::Error::Access(&datamodel::laws::CONTROL_WRITE_ROOT_SIGNATURE_NEEDS_SIGNER)
    );
    let back = refused(&changed, &next, |d| {
        d.set_root_signing(RootSigning {
            signers: vec![root.id],
            threshold: 1,
        })
    });
    assert_eq!(
        law(store.save_control(Some(&sequence(3, &[back])), false)),
        control::Error::Law(&datamodel::laws::CONTROL_HISTORY_RETIRED_ROOT_KEY)
    );
    assert_eq!(store.control()?, &changed);
    assert_eq!(store.core_cursor()?, 0);
    Ok(())
}

#[test]
fn worker_storage_is_exclusive_and_snapshots_respect_replay_mode() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = store::Store::open(&cfg, 2)?;
    assert!(store::Store::open(&cfg, 2).is_err());
    store.entities = false;
    store.snapshot(&json!({}))?;
    store.record(
        0,
        &json!({"proxy":{"version":"v1.0.0","runner":{"status":2}}}),
    )?;
    drop(store);
    let mut store = store::Store::open(&cfg, 2)?;
    assert_eq!(
        store.stored(proxy())?.unwrap()["proxy"]["status"]["runner"]["status"],
        2
    );
    let changed = json!({"version":"v2.0.0"});
    assert_eq!(store.stored(changed.clone())?.unwrap()["proxy"], changed);
    store.entities = true;
    assert!(store.stored(proxy())?.is_none());
    store.snapshot(&json!({}))?;
    assert!(store.stored(proxy())?.is_none());
    Ok(())
}

fn with_field(bytes: &[u8], path: &[u32], value: &[u8]) -> Vec<u8> {
    use datamodel::codec::{Reader, put_len_field, put_varint_field};
    let mut out = vec![];
    let mut r = Reader::new(bytes);
    while let Some(tag) = r.next_tag().unwrap() {
        if r.varint().unwrap() & 7 == 0 {
            put_varint_field(&mut out, tag, r.varint().unwrap());
            continue;
        }
        let body = r.len_prefixed().unwrap();
        match path {
            [at] if *at == tag => put_len_field(&mut out, tag, value),
            [at, rest @ ..] if *at == tag => {
                put_len_field(&mut out, tag, &with_field(body, rest, value))
            }
            _ => put_len_field(&mut out, tag, body),
        }
    }
    out
}

#[test]
fn a_stored_value_of_another_form_drops_what_the_primary_sends_again() -> Result<()> {
    use datamodel::operations::Mutation as Change;
    use worker_store::series::*;
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = store::Store::open(&cfg, 2)?;
    let leaves = |node: Vec<u8>| state::Leaves {
        prefix: ClusterULA {
            ula_prefix: [0xfd, 1, 2, 3, 4, 5],
        }
        .encoded(),
        node,
        profile: None,
    };
    let leaf = NodeEntityLeaf {
        node: worker_node(),
        version: 3,
    }
    .encoded();
    let own = Change::Update {
        entity: worker_node().into(),
        version: 2,
    };
    store.save_self(&leaves(leaf.clone()))?;
    store.snapshot(&json!({}))?;
    let report = Change::Create(
        datamodel::entities::reported::UserSession::from(
            datamodel::entities::reported::LogicalUserSession {
                id: 1,
                user_id: 1,
                session_id: NonEmptyString("login".into()),
                lifetime: 999,
                status: datamodel::entities::reported::UserSessionStatus::Active,
                requesting_address: "private address".into(),
                user_agent: "private browser".into(),
                token_hash: Some(NonEmptyBytes(vec![17; 32])),
                user_key_id: None,
            },
        )
        .into(),
    );
    let cached = batch(1, vec![own, report]);
    store.save_replay(cached.clone(), |_| Ok(()))?;
    store.record(0, &json!({"proxy":{}}))?;
    store.save_input(&json!({"Kind":1,"RefID":2,"RefVersion":3}))?;
    store.db.put(MATERIAL, 1u64.to_be_bytes(), vec![1])?;
    let db = store.db.clone();
    let held = |series| db.keys(series, &[]).unwrap().len();
    assert!(!store.drop_unreadable()?);
    assert_eq!([SNAPSHOT, CORE, CURSOR, CUSTODY].map(held), [2, 1, 2, 1]);

    let key = openssl::base64::encode_block(&[2; 32]);
    let stored = store
        .db
        .get(CUSTODY, &store.db.keys(CUSTODY, &[])?[0])?
        .unwrap();
    for (series, row, bytes) in [
        (
            SNAPSHOT,
            vec![1],
            serde_json::to_vec(&leaves(with_field(&leaf, &[1, 3, 4, 3], key.as_bytes())))?,
        ),
        (
            CUSTODY,
            store.db.keys(CUSTODY, &[])?.remove(0),
            with_field(&stored, &[4, 3], key.as_bytes()),
        ),
        (CURSOR, vec![0], 1_u64.to_be_bytes().to_vec()),
        (
            CURSOR,
            vec![0],
            [4_u16.to_be_bytes().as_slice(), &1_u64.to_be_bytes()].concat(),
        ),
        (CURSOR, vec![0], vec![1]),
        (CORE, 1u64.to_be_bytes().to_vec(), vec![0xff]),
    ] {
        let before = store.db.get(series, &row)?.unwrap();
        store.db.put(series, row.clone(), bytes)?;
        assert!(store.drop_unreadable()?);
        assert_eq!([SNAPSHOT, CORE, CURSOR, CUSTODY].map(held), [1, 0, 0, 0]);
        assert_eq!([CONTROL, MATERIAL, INPUTS, REPORTS].map(held), [1; 4]);
        assert!(store.kept_self()?.is_none() && store.dropped_self()?);
        assert!(!store.drop_unreadable()?);

        store.save_self(&leaves(leaf.clone()))?;
        assert!(!store.dropped_self()?);
        store.snapshot(&json!({}))?;
        store.save_replay(cached.clone(), |_| Ok(()))?;
        assert_eq!(store.db.get(series, &row)?.unwrap(), before);
    }

    store.db.put(CURSOR, vec![0], vec![1])?;
    assert!(store.drop_unreadable()?);
    store.db.put(CURSOR, vec![0], vec![1])?;
    assert!(store.drop_unreadable()?);
    assert!(store.dropped_self()?);

    let unseen = tempfile::tempdir()?;
    let store = store::Store::open(&config(&unseen), 2)?;
    store.db.put(CURSOR, vec![0], vec![1])?;
    assert!(store.drop_unreadable()?);
    assert!(!store.dropped_self()?);
    Ok(())
}

#[test]
fn core_has_no_worker_projection_and_requires_every_live_frame() -> Result<()> {
    use client::{msg::ClusterSubscribe as C, payload::SubscriptionMode::*};
    use subscription::Subscription;
    let dir = tempfile::tempdir()?;
    let mut store = store::Store::open(&config(&dir), engine::hosting::principal_route(2))?;
    store.trust.genesis = Some(CLUSTER.genesis.cluster_id);
    for mode in [Entities, Projection] {
        assert!(Subscription::open(&store, mode, 1).is_err());
    }
    let first = verified_frame(1, None, vec![]);
    let core = |seq| C::Core(verified_frame(seq, Some(&first), vec![]));
    store.save_core(1, [first.clone()])?;
    let mut sub = Subscription::open(&store, Core, 1)?;
    let snapshot = || {
        C::Snapshot(datamodel::wire::ProjectionFrame {
            snapshot: true,
            block_seq: 1,
            entries: vec![],
            control: None,
        })
    };
    assert!(sub.receive(&mut store, snapshot()).is_err());
    assert!(sub.receive(&mut store, C::CaughtUp(2)).is_err());
    assert!(sub.receive(&mut store, core(2)).is_err());
    let initial = sub.receive(&mut store, C::CaughtUp(1))?;
    assert!(!initial.desired && initial.custody);
    assert!(sub.receive(&mut store, C::CaughtUp(1)).is_err());
    assert!(sub.receive(&mut store, core(3)).is_err());
    assert_eq!(store.core_cursor()?, 1);
    let noop = sub.receive(&mut store, core(2))?;
    assert!(!noop.desired && !noop.custody);
    assert_eq!(sub.block_seq, 2);
    assert_eq!(sub.projection.block_seq, 0);
    assert_eq!(store.core_cursor()?, 2);

    let worker = tempfile::tempdir()?;
    let mut store = replay_store(&config(&worker), Entities)?;
    let mut sub = Subscription::open(&store, Entities, 1)?;
    assert!(sub.receive(&mut store, snapshot()).is_err());
    assert!(sub.receive(&mut store, C::CaughtUp(1)).is_err());
    assert!(!sub.live);
    Ok(())
}

fn replay_store(cfg: &Config, mode: client::payload::SubscriptionMode) -> Result<store::Store> {
    use client::payload::SubscriptionMode::*;
    let node = if mode == Core {
        engine::hosting::principal_route(2)
    } else {
        2
    };
    let mut store = store::Store::open(cfg, node)?;
    store.trust.genesis = Some(CLUSTER.genesis.cluster_id);
    Ok(store)
}

fn verified_frame(
    seq: u64,
    previous: Option<&datamodel::wire::CoreStreamFrame>,
    writes: Vec<(u32, Vec<datamodel::operations::Mutation>)>,
) -> datamodel::wire::CoreStreamFrame {
    cluster_frame(&CLUSTER, seq, previous, writes)
}

/// A frame of a cluster. Block 1 opens with the founding write.
fn cluster_frame(
    cluster: &Cluster,
    seq: u64,
    previous: Option<&datamodel::wire::CoreStreamFrame>,
    writes: Vec<(u32, Vec<datamodel::operations::Mutation>)>,
) -> datamodel::wire::CoreStreamFrame {
    use datamodel::{block::*, wire::CoreEvent};
    let mut frame = core_frame(seq);
    // Count one reported write in each skipped or reported-only block.
    let first = previous.map_or(seq, |prev| prev.write_seq + (seq - prev.block_seq));
    frame
        .events
        .extend((seq == 1).then(|| cluster.event.clone()));
    for (operation_id, changes) in writes {
        let mut event = CoreEvent::from_full(&WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::Node,
                author: 1,
                session: None,
                author_time: 10,
                nonce: Some(datamodel::protocols::ProposedWrite::fresh_nonce()),
                operation_id,
            },
            signature: None,
            mutations: changes.into_iter().map(Into::into).collect(),
        });
        event.write_seq = first + frame.events.len() as u64;
        frame.events.push(event);
    }
    frame.write_seq = first + frame.events.len().saturating_sub(1) as u64;
    frame.core_head.hash =
        frame.history_hash(&previous.map_or([0; 32], |prev| prev.core_head.hash));
    frame
}

#[test]
fn sparse_replay_reopens_and_refuses_a_missing_core_write() -> Result<()> {
    use client::{
        msg::ClusterSubscribe,
        payload::SubscriptionMode::{Core, Entities},
    };
    use datamodel::{
        operation_id::client::ENTITY_WRITES,
        operations::Mutation::Create,
        protocols::{BatchFormat, ReplayBatch},
    };
    use subscription::Subscription;
    let space = |id, name: &str| {
        (
            ENTITY_WRITES,
            vec![Create(
                Space {
                    id: SpaceNumber(id),
                    name: Label(name.into()),
                }
                .into(),
            )],
        )
    };
    let first = verified_frame(1, None, vec![space(1, "global")]);
    let third = verified_frame(3, Some(&first), vec![space(2, "example")]);
    let tip = verified_frame(5, Some(&third), vec![]);
    let batch = ReplayBatch {
        first: 1,
        through: 5,
        format: BatchFormat::Plain,
        data: vec![first, third, tip].encoded(),
    };
    for mode in [Core, Entities] {
        let dir = tempfile::tempdir()?;
        let cfg = config(&dir);
        let mut store = replay_store(&cfg, mode)?;
        let mut sub = Subscription::open(&store, mode, 5)?;
        sub.receive(&mut store, ClusterSubscribe::Replay(batch.clone()))?;
        assert_eq!(store.core_cursor()?, 5);
        drop(store);
        let store = replay_store(&cfg, mode)?;
        assert!(!store.drop_unreadable()?);
        Subscription::open(&store, mode, 5)?;
        let mut tx = worker_store::Batch::default();
        tx.delete(worker_store::series::CORE, 3u64.to_be_bytes());
        store.db.commit(tx)?;
        assert!(Subscription::open(&store, mode, 5).is_err());
    }
    Ok(())
}

#[test]
fn invalid_history_cannot_advance_worker_replay_or_resume() -> Result<()> {
    use client::{
        msg::ClusterSubscribe,
        payload::SubscriptionMode::{Core, Entities},
    };
    use datamodel::{
        operation_id::client::ENTITY_WRITES,
        operations::Mutation::Create,
        protocols::{BatchFormat, ReplayBatch},
    };
    use subscription::Subscription;
    let space = || {
        let global = Space {
            id: SpaceNumber(1),
            name: Label("global".into()),
        };
        (ENTITY_WRITES, vec![Create(global.into())])
    };
    let first = verified_frame(1, None, vec![space()]);
    // The second block creates the space of the first again.
    let second = verified_frame(2, Some(&first), vec![space()]);
    let batch = ReplayBatch {
        first: 1,
        through: 2,
        format: BatchFormat::Plain,
        data: vec![first.clone(), second.clone()].encoded(),
    };
    for mode in [Core, Entities] {
        let dir = tempfile::tempdir()?;
        let mut store = replay_store(&config(&dir), mode)?;
        let mut sub = Subscription::open(&store, mode, 2)?;
        assert!(
            sub.receive(&mut store, ClusterSubscribe::Replay(batch.clone()))
                .is_err()
        );
        assert!(!sub.live);
        assert_eq!(store.core_cursor()?, 0);
        // Simulate a cached prefix from before validation was introduced.
        store.save_core(1, [first.clone()])?;
        Subscription::open(&store, mode, 1)?;
        store.save_core(2, [second.clone()])?;
        assert!(Subscription::open(&store, mode, 2).is_err());
    }
    Ok(())
}

#[test]
fn entity_snapshot_and_atomic_updates_rebuild_the_same_desired_state_on_reconnect() -> Result<()> {
    use client::{
        msg::ClusterSubscribe,
        payload::{EntityEntry, EntityFrame, EntityUpdate, SubscriptionMode::Entities},
    };
    use datamodel::operations::{EntityType, Mutation::Create};
    use subscription::Subscription;
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = replay_store(&cfg, Entities)?;
    let mut sub = Subscription::open(&store, Entities, 1)?;
    let system = system_config();
    let profile = NodeProfile::from(LogicalNodeProfile {
        id: 1,
        name: Label("worker-profile".into()),
        ssh: None,
        sudo: None,
    });
    let profile_entry = EntityEntry {
        entity_type: EntityType::NodeProfile as u32,
        entity_id: profile.unredacted.id,
        version: 1,
        payload: Some(profile.encoded()),
    };
    let mut node = worker_node();
    node.set_profile_reference(profile.unredacted.id, 1);
    let own = EntityEntry {
        entity_type: EntityType::Node as u32,
        entity_id: 2,
        version: 1,
        payload: Some(node.encoded()),
    };
    use datamodel::{
        operation_id::{SYSTEM, client as op},
        protocols::{BatchFormat, ReplayBatch},
    };
    let secret = Secret::from(LogicalSecret {
        id: 1,
        space_id: Some(SpaceNumber(1)),
        purpose: None,
        ingress_hostname: None,
        sealed: Some(CustodialSealed {
            key_id: 1,
            encrypted_value: NonEmptyBytes(vec![1]),
            wrap_hash: [0; 32],
            sealed_dek_wrap: GuardSeal {
                guard_key_version: PositiveU32(1),
                ciphertext: NonEmptyBytes(vec![1]),
                nonce: NonEmptyBytes(vec![1]),
            },
        }),
    });
    // Authenticated replay checks both placement and publication permissions.
    let placement = NodeAccessPolicy {
        id: 1,
        name: Name("all_spaces_everywhere".into()),
        disabled: false,
        builtin: NodeAccessBuiltin::Default,
        nodes: NodeAccessPolicyNodes::AllNodes(AllNodes { excluding: vec![] }),
        rule: NodeAccessRule {
            effect: NodeAccessEffect::Allow,
            selector: NodeAccessSelector {
                permissions: NodeAccessSelectorPermissions::ExactNodePermissions(
                    ExactNodePermissions {
                        permissions: vec![NodePermission::RunDeployments],
                    },
                ),
                spaces: NodeAccessSelectorSpaces::AuthzAllSpaces(AuthzAllSpaces {}),
            },
        },
    };
    let ingress = DomainAllocation {
        id: 1,
        space_id: SpaceNumber(1),
        domains: vec![DomainPattern("api.example.org".into())],
    };
    let frame = verified_frame(
        1,
        None,
        vec![
            (SYSTEM | 15, vec![Create(system.into())]),
            (op::ENTITY_WRITES, vec![Create(profile.into())]),
            (
                SYSTEM | 9,
                vec![
                    Create(node.clone().into()),
                    Create(placement.into()),
                    Create(
                        Space {
                            id: SpaceNumber(1),
                            name: Label("global".into()),
                        }
                        .into(),
                    ),
                ],
            ),
            (
                op::ENTITY_WRITES,
                vec![
                    Create(ingress.into()),
                    Create(assigned_source().definition.into()),
                ],
            ),
            (
                op::SECRET_VALUE,
                vec![
                    Create(secret.into()),
                    Create(
                        SecretPlacement::from(LogicalSecretPlacement {
                            secret_id: 1,
                            space_id: Some(SpaceNumber(1)),
                            key: FileName("token".into()),
                            directory_id: None,
                        })
                        .into(),
                    ),
                ],
            ),
        ],
    );
    let replay = ReplayBatch {
        first: 1,
        through: 1,
        format: BatchFormat::Plain,
        data: vec![frame.clone()].encoded(),
    };
    sub.receive(&mut store, ClusterSubscribe::Replay(replay))?;
    assert!(!sub.live);
    sub.receive(
        &mut store,
        ClusterSubscribe::EntitySnapshot(EntityFrame {
            block_seq: 1,
            entries: vec![own.clone(), profile_entry.clone()],
        }),
    )?;
    assert_eq!(desired::self_node(&sub.projection, 2)?.node, node);

    let mut assignment = assigned();
    assignment.instance_id = 2;
    assignment.instance.id = 2;
    assignment.instance.deployment.deployment_id = 2;
    assignment.config.unredacted.id = 2;
    assignment.instance.deployment.version = PositiveU32(1);
    assignment
        .config
        .unredacted
        .spec
        .as_container_mut()
        .service_account = None;
    assignment.config.unredacted.dependencies.secrets = vec![SecretRef {
        secret_id: 1,
        version: PositiveU32(1),
    }];
    let payload = EntityEntry {
        entity_type: EntityType::Deployment as u32,
        entity_id: assignment.config.unredacted.id,
        version: 1,
        payload: Some(assignment.config.encoded()),
    };
    let route = Ingress {
        id: 1,
        hostname: Hostname("api.example.org".into()),
        listen: vec![],
        config: IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
            host_port: None,
            target: IngressTarget {
                deployment_id: assignment.config.unredacted.id,
                container_port: Port(9001),
            },
        }),
    };
    let core = verified_frame(
        2,
        Some(&frame),
        vec![
            (
                op::ENTITY_WRITES,
                vec![Create(assignment.config.clone().into())],
            ),
            (SYSTEM | 2, vec![Create(assignment.instance.clone().into())]),
            (op::ENTITY_WRITES, vec![Create(route.into())]),
        ],
    );
    let pair = EntityUpdate {
        core: core.clone(),
        entities: EntityFrame {
            block_seq: 2,
            entries: vec![payload.clone()],
        },
    };
    let mut invalid = pair.clone();
    invalid.core.events[1].mutations[0].header.version = 3;
    invalid.core.core_head.hash = invalid.core.history_hash(&frame.core_head.hash);
    let saved = sub.projection.leaves.clone();
    assert!(
        sub.receive(
            &mut store,
            ClusterSubscribe::EntityUpdate(Box::new(invalid))
        )
        .is_err()
    );
    assert_eq!(store.core_cursor()?, 1);
    assert_eq!(sub.projection.leaves, saved);
    let result = sub.receive(&mut store, ClusterSubscribe::EntityUpdate(Box::new(pair)))?;
    assert!(result.desired);
    assert_eq!(store.core_cursor()?, 2);
    assert_eq!(
        sub.projection.leaves[&vec![2, 2, 2, 2]],
        assignment.encode_leaf()
    );
    let previous = sub.projection.leaves.clone();
    let reports = verified_frame(3, Some(&core), vec![]);
    let empty = EntityUpdate {
        core: reports.clone(),
        entities: EntityFrame {
            block_seq: 3,
            entries: vec![],
        },
    };
    assert!(
        !sub.receive(&mut store, ClusterSubscribe::EntityUpdate(Box::new(empty)))?
            .desired
    );
    assert_eq!(store.core_cursor()?, 3);
    drop(store);

    let mut store = replay_store(&cfg, Entities)?;
    let mut resumed = Subscription::open(&store, Entities, 3)?;
    resumed.receive(
        &mut store,
        ClusterSubscribe::EntitySnapshot(EntityFrame {
            block_seq: 3,
            entries: vec![payload, own, profile_entry],
        }),
    )?;
    assert_eq!(resumed.projection.leaves, previous);
    let api = ApiEndpoint {
        scheme: "https".into(),
        host: "example.org".into(),
        port: 443,
        ca_pem: String::new(),
    };
    let logs = worker_logs::Store::new(&cfg.data, 2, store.db.clone())?;
    let machine = desired::build(&resumed.projection, &api, &store, &logs, proxy())?;
    let state = &machine["state"];
    assert!(state.get("profile").is_none());
    let own =
        crate::state::SelfState::resolve(&desired::self_leaves(&resumed.projection, 2)?, false)?;
    assert_eq!(own.version, 1);
    assert_eq!(
        own.profile,
        Some(InlineNodeProfile {
            ssh: None,
            sudo: None
        })
    );
    assert_eq!(state["live"]["live"][0]["deployment_id"], 2);
    assert_eq!(
        state["ingress"][0]["ingress"]["hostname"],
        "api.example.org"
    );
    let spec = &state["instances"][0]["config"]["deployment"]["spec"];
    let runtime = &spec["workload"]["value"]["container"]["runtime"];
    assert_eq!(
        runtime["env_vars"]["TOKEN"]["value"]["secret"]["secret"]["secret_id"],
        1
    );
    assert!(
        machine["network"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["dns"]["name"] == "api")
    );
    // A standalone ingress deletion needs no deployment supplement.
    let removal = datamodel::operations::Mutation::Delete {
        entity_type: EntityType::Ingress,
        id: 1,
        version: 2,
    };
    let withdrawn_frame =
        verified_frame(4, Some(&reports), vec![(op::ENTITY_WRITES, vec![removal])]);
    let pair = EntityUpdate {
        core: withdrawn_frame.clone(),
        entities: EntityFrame {
            block_seq: 4,
            entries: vec![],
        },
    };
    assert!(
        resumed
            .receive(&mut store, ClusterSubscribe::EntityUpdate(Box::new(pair)))?
            .desired
    );
    let withdrawn = desired::build(&resumed.projection, &api, &store, &logs, proxy())?;
    assert_eq!(withdrawn["state"]["ingress"], json!([]));
    assert_eq!(withdrawn["state"]["instances"], state["instances"]);
    let mismatched = EntityUpdate {
        core: verified_frame(5, Some(&withdrawn_frame), vec![]),
        entities: EntityFrame {
            block_seq: 6,
            entries: vec![],
        },
    };
    assert!(
        resumed
            .receive(
                &mut store,
                ClusterSubscribe::EntityUpdate(Box::new(mismatched))
            )
            .is_err()
    );
    assert_eq!(store.core_cursor()?, 4);
    Ok(())
}

#[test]
fn pinned_workers_recheck_the_cache_and_reject_unsigned_history_and_downgrades() -> Result<()> {
    use client::payload::SubscriptionMode::{Core, Entities, Projection};
    use subscription::Subscription;
    let cluster = cluster(WriteTrust::VerifiedWrites);
    let tenant = cluster.genesis.cluster_id;
    let dir = tempfile::tempdir()?;
    let mut store = store::Store::open(&config(&dir), 2)?;
    store.entities = true;
    store.snapshot(&json!({}))?;
    store.trust.genesis = Some(tenant);
    assert!(store.stored(proxy())?.is_none());
    for mode in [Core, Projection] {
        assert!(Subscription::open(&store, mode, 1).is_err());
    }
    let unsigned = cluster_frame(&cluster, 1, None, vec![]);
    let mut signed = unsigned.clone();
    signed.signature = auth::node::MachineKeys::from_file(&[LEADER; 128])
        .unwrap()
        .signer()
        .sign(&signed.seal_digest(&tenant))
        .as_ref()
        .to_vec();
    store.save_core(1, [unsigned])?;
    assert!(Subscription::open(&store, Entities, 1).is_err());
    let row = 1u64.to_be_bytes();
    store
        .db
        .put(worker_store::series::CORE, row, signed.encoded())?;
    Subscription::open(&store, Entities, 1)?;
    // The same history is not that of another pinned cluster.
    store.trust.genesis = Some([7; 32]);
    assert!(Subscription::open(&store, Entities, 1).is_err());
    Ok(())
}

/// The node follows a replaced leader and never accepts the old key again,
/// also after a restart and one decision at a time.
#[test]
fn a_projection_follows_a_replaced_leader_and_keeps_its_old_key_out() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let keys = root();
    let (first, genesis) = founded(&founding(7, WriteTrust::TrustedLeader, keys.bundle()));
    let root = keys.signer(&genesis.state).unwrap();
    let signers = [(&root, SignatureRole::Root)];
    let leader = control::leader(&genesis.state).id;
    let replace = |d: &mut control::Decision<'_>, position: &control::Verified, seed| {
        d.replace_principal_key(leader, member_key(seed));
        d.set_leader(leader, boundary(position));
        d.set_effects([3; 32]);
    };
    let (second, replaced) = decided(&genesis, &signers, |d| replace(d, &genesis, 8));
    let mut store = store::Store::open(&cfg, 2)?;
    store.save_control(Some(&sequence(1, &[first])), true)?;
    store.save_control(Some(&sequence(2, &[second])), false)?;
    drop(store);
    let mut store = store::Store::open(&cfg, 2)?;
    let position = store.control()?;
    assert_eq!(position, &replaced);
    assert_eq!(
        control::leader(&position.state).keys.signing_key,
        member_key(8)
    );
    assert_eq!(control::leadership_epoch(&position.state), 2);
    assert_eq!(position.history.retired_member_keys, [member_key(7)]);
    let back = refused(&replaced, &root, |d| replace(d, &replaced, 7));
    assert_eq!(
        law(store.save_control(Some(&sequence(3, &[back])), false)),
        control::Error::Law(&datamodel::laws::CONTROL_HISTORY_REKEY_NEEDS_FRESH_KEY)
    );
    let standby = refused(&replaced, &root, |d| {
        let id = d.create_participant(datamodel::control::ParticipantKeys::member(
            member_key(7),
            [33; 32],
        ));
        d.create_standby(id);
    });
    assert_eq!(
        law(store.save_control(Some(&sequence(3, &[standby])), false)),
        control::Error::Law(&datamodel::laws::CONTROL_HISTORY_RETIRED_MEMBER_KEY)
    );
    let (third, _) = decided(&replaced, &signers, |d| replace(d, &replaced, 9));
    store.save_control(Some(&sequence(3, &[third])), false)
}

/// The block of a decision as a store reads it. No verifier accepts it: it
/// holds none of the effects of the decision.
fn decision_frame(
    cluster: &Cluster,
    previous: &datamodel::wire::CoreStreamFrame,
    control_seq: u32,
    write: &ControlWrite,
) -> datamodel::wire::CoreStreamFrame {
    let decision = datamodel::operations::Mutation::Update {
        entity: write.clone().into(),
        version: control_seq,
    };
    cluster_frame(
        cluster,
        previous.block_seq + 1,
        Some(previous),
        vec![(engine::control::APPLY_CONTROL, vec![decision])],
    )
}

fn transport(fingerprint: u8) -> impl FnOnce(&mut control::Decision<'_>) {
    move |decision| decision.set_leader_transport([fingerprint; 32])
}

#[test]
fn a_worker_resumes_from_a_pinned_checkpoint_and_refuses_another_digest() -> Result<()> {
    use datamodel::control::ControlCheckpoint;
    use worker_store::series::CONTROL;
    let cluster = cluster(WriteTrust::TrustedLeader);
    let (first, genesis) = (cluster.first.clone(), &cluster.genesis);
    let root = cluster.keys.signer(&genesis.state).unwrap();
    let signers = [(&root, SignatureRole::Root)];
    let (second, at_second) = decided(genesis, &signers, transport(43));
    let (third, at_third) = decided(&at_second, &signers, transport(44));
    let (fourth, at_fourth) = decided(&at_third, &signers, transport(45));
    let checkpoint = control::checkpoint(&at_second, boundary(&at_second));
    let digest = control::checkpoint_digest(&checkpoint);
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    initialize_identity(&cfg.data)?;
    let pin = format!("2:{}", hex::encode(digest));
    configure_trust(&cfg.data, None, None, Some(&pin), false)?;
    let from = |checkpoint: &ControlCheckpoint, first, writes: &[ControlWrite]| ControlSequence {
        checkpoint: Some(checkpoint.clone()),
        ..sequence(first, writes)
    };
    let whole = sequence(1, &[first, second.clone(), third.clone()]);
    // The same position at another block has another digest.
    let other = from(
        &control::checkpoint(&at_second, boundary(&at_third)),
        3,
        std::slice::from_ref(&third),
    );
    let later = from(
        &control::checkpoint(&at_third, boundary(&at_third)),
        4,
        std::slice::from_ref(&fourth),
    );
    let mut store = store::Store::open(&cfg, 2)?;
    let gap = from(&checkpoint, 4, &[]);
    for refused in [&whole, &other, &later, &gap] {
        assert!(store.save_control(Some(refused), true).is_err());
    }
    assert!(store.control().is_err());
    store.save_control(
        Some(&from(&checkpoint, 3, std::slice::from_ref(&third))),
        true,
    )?;
    assert_eq!(store.control()?, &at_third);
    let rows = |store: &store::Store| -> Vec<u64> {
        let keys = store.db.keys(CONTROL, &[]).unwrap();
        keys.iter()
            .map(|key| u64::from_be_bytes(key.as_slice().try_into().unwrap()))
            .collect()
    };
    assert_eq!(rows(&store), [0, 3]);
    for refused in [&whole, &other, &gap] {
        assert!(store.save_control(Some(refused), true).is_err());
    }
    drop(store);

    let mut store = store::Store::open(&cfg, 2)?;
    assert_eq!(store.control()?, &at_third);
    assert_eq!(store.trust.checkpoint.as_ref().unwrap().digest, digest);
    // The core stream starts at block 1 whatever the worker pinned. A
    // replay that stopped below the checkpoint starts again.
    let founded = cluster_frame(&cluster, 1, None, vec![]);
    let decided_second = decision_frame(&cluster, &founded, 2, &second);
    let decided_third = decision_frame(&cluster, &decided_second, 3, &third);
    let decided_fourth = decision_frame(&cluster, &decided_third, 4, &fourth);
    store.save_core(1, [founded.clone()])?;
    assert!(store.core_subscription_cursor()?.is_none());
    assert_eq!(store.core_cursor()?, 0);
    let cursor = |store: &store::Store| {
        let cursor = store.core_subscription_cursor().unwrap().unwrap();
        (cursor.block_seq.0, cursor.control_head)
    };
    store.save_core(2, [founded, decided_second])?;
    assert_eq!(cursor(&store), (2, at_second.control_head));
    store.save_core(3, [decided_third])?;
    assert_eq!(cursor(&store), (3, at_third.control_head));
    assert_eq!(rows(&store), [0, 3]);
    assert!(store.check_replayed_control(Some(&at_second)).is_err());
    store.check_replayed_control(Some(&at_third))?;
    store.save_core(4, [decided_fourth])?;
    assert_eq!(cursor(&store), (4, at_fourth.control_head));
    assert_eq!(rows(&store), [0, 3, 4]);
    store.save_control(Some(&from(&checkpoint, 3, &[third, fourth])), true)?;
    assert_eq!(store.control()?, &at_fourth);
    drop(store);

    // The stored anchor is not that of another pin.
    let moved = format!("2:{}", hex::encode([9; 32]));
    std::fs::write(cfg.data.join("member/checkpoint"), moved)?;
    assert!(store::Store::open(&cfg, 2).is_err());
    Ok(())
}

#[test]
fn a_sequence_that_rewrites_a_stored_decision_is_refused() -> Result<()> {
    use worker_store::series::CONTROL;
    let genesis = &CLUSTER.genesis;
    let founding = CLUSTER.first.clone();
    let root = CLUSTER.keys.signer(&genesis.state).unwrap();
    let signers = [(&root, SignatureRole::Root)];
    let (second, changed) = decided(genesis, &signers, transport(43));
    let (third, _) = decided(&changed, &signers, transport(44));
    // The root signs another second decision and a third that follows it.
    let (other, forked) = decided(genesis, &signers, transport(45));
    let (after, _) = decided(&forked, &signers, transport(46));
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = store::Store::open(&cfg, 2)?;
    store.save_control(
        Some(&sequence(1, &[founding.clone(), second.clone()])),
        true,
    )?;
    let rows = |store: &store::Store| store.db.records(CONTROL, &[]).unwrap();
    let stored: Vec<_> = rows(&store).into_iter().map(|row| row.bytes).collect();
    let refounded = founded(&control::Founding {
        nonce: [2; 32],
        ..self::founding(LEADER, WriteTrust::TrustedLeader, CLUSTER.keys.bundle())
    })
    .0;
    for (rewritten, snapshot) in [
        (sequence(1, &[founding.clone(), other.clone()]), true),
        (sequence(1, &[refounded, second.clone()]), true),
        (sequence(2, std::slice::from_ref(&other)), false),
        (sequence(2, &[other.clone(), after.clone()]), false),
    ] {
        let refused = store.save_control(Some(&rewritten), snapshot);
        assert_eq!(
            refused.unwrap_err().to_string(),
            "conflicting control history"
        );
    }
    // A decision that follows the other second decision does not follow
    // the stored one.
    assert_eq!(
        law(store.save_control(Some(&sequence(3, &[after])), false)),
        control::Error::Access(&datamodel::laws::CONTROL_WRITE_VALID_SIGNATURES)
    );
    // The core stream cannot rewrite the decision either.
    let block = verified_frame(1, None, vec![]);
    let rewriting = decision_frame(&CLUSTER, &block, 2, &other);
    let refused = store.save_core(2, [block.clone(), rewriting]);
    assert_eq!(
        refused.unwrap_err().to_string(),
        "conflicting control history"
    );
    assert_eq!(store.core_cursor()?, 0);
    let kept: Vec<_> = rows(&store).into_iter().map(|row| row.bytes).collect();
    assert_eq!(kept, stored);
    assert_eq!(store.control()?, &changed);
    drop(store);
    let mut store = store::Store::open(&cfg, 2)?;
    assert_eq!(store.control()?, &changed);
    // A control extension alone cannot authorise a rewind.
    store.save_core(1, [block])?;
    let rewritten = sequence(1, &[founding.clone(), other]);
    assert!(store.rebase(&rewritten).is_err());
    assert_eq!(store.core_cursor()?, 1);
    assert!(
        store
            .rebase(&sequence(1, &[founding, second, third]))
            .is_err()
    );
    assert_eq!(store.core_cursor()?, 1);
    assert_eq!(store.control()?.control_seq, 3);
    Ok(())
}

fn handover(
    position: &control::Verified,
    seed: u8,
    parent: BlockReference,
) -> (ControlWrite, control::Verified) {
    let root = CLUSTER.keys.signer(&position.state).unwrap();
    let leader = control::leader(&position.state).id;
    decided(position, &[(&root, SignatureRole::Root)], |d| {
        d.replace_principal_key(leader, member_key(seed));
        d.set_leader(leader, parent);
        d.set_effects([3; 32]);
    })
}

#[test]
fn a_rebase_requires_a_signed_handover_at_the_common_prefix() -> Result<()> {
    let first = verified_frame(1, None, vec![]);
    let old = verified_frame(2, Some(&first), vec![]);
    for mismatch in [true, false] {
        let dir = tempfile::tempdir()?;
        let mut store = store::Store::open(&config(&dir), 2)?;
        store.save_core(2, [first.clone(), old.clone()])?;
        store.accept_view(2, false)?;
        let mut parent = BlockReference {
            block_seq: 1,
            core_head_hash: datamodel::redacted::head_digest(&first.core_head),
            reported_head_hash: first.reported_head_hash,
            write_seq: first.write_seq,
        };
        if mismatch {
            parent.reported_head_hash[0] ^= 1;
        }
        let (decision, _) = handover(&CLUSTER.genesis, 8, parent);
        let result = store.rebase(&sequence(1, &[CLUSTER.first.clone(), decision]));
        if mismatch {
            assert!(result.is_err());
            assert_eq!(store.core_cursor()?, 2);
        } else {
            result?;
            assert!(store.core_subscription_cursor()?.is_none());
            assert!(store.superseded(None)?);
            assert!(
                store
                    .check_replayed_control(Some(&CLUSTER.genesis))
                    .is_err()
            );
        }
    }
    Ok(())
}

#[test]
fn superseded_reports_and_inputs_do_not_follow_a_reused_instance_id() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = store::Store::open(&cfg, 2)?;
    let genesis = &CLUSTER.genesis;
    store.save_control(
        Some(&sequence(1, std::slice::from_ref(&CLUSTER.first))),
        true,
    )?;
    let opening = |version| WriteStreamOpening {
        node_status_version: version,
        status_watermarks: vec![StatusWatermark {
            instance_id: 42,
            version,
        }],
    };
    store.resume(opening(11));
    store.accept_view(11, false)?;
    let old = json!({"runner":{"status":2,"running_pid":1}});
    store.record(42, &old)?;
    store.record(0, &old)?;
    store.save_input(&json!({"Kind":1,"RefID":42,"RefVersion":1}))?;
    store.snapshot(&json!({"state":{"block_seq":11}}))?;
    let (second, next) = handover(genesis, 8, boundary(genesis));
    // The second parent is at 20, ahead of our old view at 11. The first
    // parent was at 10. A restart between control and replay must retain it.
    let (third, last) = handover(&next, 9, boundary(&next));
    store.save_control(Some(&sequence(2, &[second, third])), true)?;
    drop(store);
    let mut store = store::Store::open(&cfg, 2)?;
    assert!(store.superseded(None)?);
    assert!(store.stored(json!(null))?.is_none());
    store.resume(opening(9));
    assert!(store.superseded(Some(20)).is_err());
    let rebuild = store.superseded(Some(21))?;
    assert!(rebuild);
    store.accept_view(21, rebuild)?;
    assert_eq!(store.control()?, &last);
    assert_eq!(store.inputs()?, json!([]));
    for id in [0, 42] {
        assert!(store.latest(id)?.is_none());
        assert!(store.pending(id)?.is_empty());
        // Even an unchanged observation must follow the new watermark.
        let fresh = if id == 42 {
            old.clone()
        } else {
            json!({"status":"fresh"})
        };
        store.record(id, &fresh)?;
        assert_eq!(store.pending(id)?, vec![(10, fresh)]);
    }
    store.record(43, &old)?;
    assert_eq!(store.pending(43)?, vec![(1, old)]);
    drop(store);
    let mut store = store::Store::open(&cfg, 2)?;
    store.resume(opening(9));
    assert!(!store.superseded(None)?);
    assert_eq!(store.pending(42)?.len(), 1);
    Ok(())
}

#[test]
fn a_handover_at_the_workers_head_keeps_queued_observations() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut store = store::Store::open(&config(&dir), 2)?;
    store.save_control(
        Some(&sequence(1, std::slice::from_ref(&CLUSTER.first))),
        true,
    )?;
    store.accept_view(10, false)?;
    assert!(store.superseded(Some(9)).is_err());
    let observation = json!({"runner":{"status":2}});
    store.record(42, &observation)?;
    let (second, _) = handover(&CLUSTER.genesis, 8, boundary(&CLUSTER.genesis));
    store.save_control(Some(&sequence(2, &[second])), true)?;
    assert!(!store.superseded(None)?);
    store.accept_view(11, false)?;
    assert_eq!(store.pending(42)?, vec![(1, observation)]);
    Ok(())
}

/// The decision that gives a key a principal with an entitlement for the
/// keys of every space.
fn seat(position: &control::Verified, key: SigningKey) -> (ControlWrite, control::Verified) {
    use datamodel::control::{AllSpaces, CustodyEntitlementSelectors};
    let root = CLUSTER.keys.signer(&position.state).unwrap();
    decided(position, &[(&root, SignatureRole::Root)], |d| {
        let principal = d.create_principal(key);
        let every_space = CustodyEntitlementSelectors::AllSpaces(AllSpaces {});
        d.create_entitlement(principal, vec![every_space]);
    })
}

#[test]
fn a_worker_checks_the_policy_and_custody_requires_entities_under_either_write_trust() -> Result<()>
{
    use client::payload::SubscriptionMode::*;
    use session::check_minimum;
    let genesis = &CLUSTER.genesis;
    let root = CLUSTER.keys.signer(&genesis.state).unwrap();
    let signers = [(&root, SignatureRole::Root)];
    for trust in [WriteTrust::TrustedLeader, WriteTrust::VerifiedWrites] {
        let dir = tempfile::tempdir()?;
        let cfg = config(&dir);
        let mut store = replay_store(&cfg, Entities)?;
        store.save_control(
            Some(&sequence(1, std::slice::from_ref(&CLUSTER.first))),
            true,
        )?;
        check_minimum(&cfg, &store, Projection)?;
        assert!(check_minimum(&cfg, &store, Core).is_err());
        let policy = |worker_minimum| VerificationPolicy {
            write_trust: trust,
            leader_projections: true,
            worker_minimum,
        };
        let (second, raised) = decided(genesis, &signers, |d| {
            d.set_verification_policy(policy(VerificationLevel::Entities))
        });
        store.save_control(Some(&sequence(2, &[second])), false)?;
        assert!(check_minimum(&cfg, &store, Projection).is_err());
        check_minimum(&cfg, &store, Entities)?;
        let (third, lowered) = decided(&raised, &signers, |d| {
            d.set_verification_policy(policy(VerificationLevel::Projection))
        });
        store.save_control(Some(&sequence(3, &[third])), false)?;
        check_minimum(&cfg, &store, Projection)?;
        let (fourth, _) = seat(&lowered, store.machine_keys.principal_key());
        store.save_control(Some(&sequence(4, &[fourth])), false)?;
        assert!(check_minimum(&cfg, &store, Projection).is_err());
        check_minimum(&cfg, &store, Entities)?;
        check_minimum(&reporting_config(&dir), &store, Projection)?;
        store.trust.genesis = None;
        store.trust.checkpoint = Some(datamodel::wire::CheckpointPin {
            control_seq: EntityVersion(1),
            digest: [0; 32],
        });
        assert!(subscription::Subscription::open(&store, Entities, 1).is_err());
    }
    Ok(())
}

/// The snapshot of a projection stream at block 2: the control sequence and
/// the record of node 2 with the material that it states.
fn projected(
    _key_material: Option<KeyMaterialStatus>,
    control: ControlSequence,
) -> client::msg::ClusterSubscribe {
    use datamodel::wire::{
        ProjectionEntry, ProjectionFrame, ProjectionNode, ProjectionNodeKind, ProjectionPath,
    };
    let node = worker_node();
    client::msg::ClusterSubscribe::Snapshot(ProjectionFrame {
        snapshot: true,
        block_seq: 2,
        entries: vec![ProjectionEntry {
            path: ProjectionPath {
                elements: vec![2, 2, 5],
            },
            removed: false,
            node: Some(ProjectionNode {
                key: 5,
                kind: ProjectionNodeKind::Leaf,
                leaf: NodeEntityLeaf { node, version: 1 }.encoded(),
                children: vec![],
            }),
        }],
        control: Some(control),
    })
}

#[test]
fn a_projection_delta_cannot_replace_a_superseded_view() -> Result<()> {
    use client::{msg::ClusterSubscribe, payload::SubscriptionMode::Projection};
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = store::Store::open(&cfg, 2)?;
    let custody = custodian::Custodian::default();
    let mut sub = subscription::Subscription::open(&store, Projection, 2)?;
    let snapshot = projected(None, sequence(1, std::slice::from_ref(&CLUSTER.first)));
    session::receive(&cfg, &mut store, &custody, &mut sub, snapshot)?;
    store.accept_view(2, false)?;
    let mut parent = boundary(&CLUSTER.genesis);
    parent.block_seq = 1;
    parent.write_seq = 1;
    let (second, _) = handover(&CLUSTER.genesis, 8, parent);
    let update = ClusterSubscribe::Update(datamodel::wire::ProjectionFrame {
        snapshot: false,
        block_seq: 3,
        entries: vec![],
        control: Some(sequence(2, &[second])),
    });
    let error = session::receive(&cfg, &mut store, &custody, &mut sub, update)
        .err()
        .unwrap();
    assert_eq!(
        error.to_string(),
        "superseded projection requires a fresh snapshot"
    );
    assert!(store.superseded(Some(2))?);
    Ok(())
}

/// A decision that raises the minimum stops a live worker that is below it.
#[test]
fn a_live_worker_is_held_to_the_minimum_of_each_decision() -> Result<()> {
    use client::{msg::ClusterSubscribe, payload::SubscriptionMode::Projection};
    use datamodel::wire::ProjectionFrame;
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = store::Store::open(&cfg, 2)?;
    let custodian = custodian::Custodian::default();
    let mut sub = subscription::Subscription::open(&store, Projection, 2)?;
    store.snapshot(&json!({}))?;
    assert!(store.stored(proxy())?.is_some());
    let mut receive =
        |message| session::receive(&cfg, &mut store, &custodian, &mut sub, message).map(drop);
    receive(projected(
        None,
        sequence(1, std::slice::from_ref(&CLUSTER.first)),
    ))?;
    let update = |block_seq, control| {
        ClusterSubscribe::Update(ProjectionFrame {
            snapshot: false,
            block_seq,
            entries: vec![],
            control,
        })
    };
    let genesis = &CLUSTER.genesis;
    let root = CLUSTER.keys.signer(&genesis.state).unwrap();
    let signers = [(&root, SignatureRole::Root)];
    let (second, renewed) = decided(genesis, &signers, |d| {
        d.create_principal(member_key(8));
    });
    receive(update(3, Some(sequence(2, &[second]))))?;
    let (third, _) = decided(&renewed, &signers, |d| {
        d.set_verification_policy(VerificationPolicy {
            write_trust: WriteTrust::TrustedLeader,
            leader_projections: true,
            worker_minimum: VerificationLevel::Entities,
        })
    });
    let stopped = receive(update(4, Some(sequence(3, &[third]))));
    assert!(
        stopped
            .unwrap_err()
            .to_string()
            .contains("worker requires Entities")
    );
    assert!(store.stored(proxy())?.is_none());
    drop(store);
    let reopened = store::Store::open(&cfg, 2)?;
    assert!(reopened.stored(proxy())?.is_none());
    Ok(())
}

const KEY: u64 = 9;

fn pending_key() -> CustodialKey {
    CustodialKey {
        id: KEY,
        scope: datamodel::custody::Scope::Space(SpaceNumber(2)).into(),
        epoch: PositiveU64(1),
        state: CustodialKeyState::Pending(Pending {}),
    }
}

/// The store of node 2 after block 1 of the cluster, with what its
/// custodian reads from the redacted replay: the configuration, the record
/// of the node and a pending key of space 2.
fn custody_store(cfg: &Config) -> Result<(store::Store, datamodel::wire::CoreStreamFrame)> {
    use datamodel::operations::Mutation::Create;
    let mut store = store::Store::open(cfg, 2)?;
    let records = vec![
        Create(system_config().into()),
        Create(worker_node().into()),
        Create(
            Space {
                id: SpaceNumber(2),
                name: Label("example".into()),
            }
            .into(),
        ),
        Create(pending_key().into()),
    ];
    let first = verified_frame(1, None, vec![(0, records)]);
    store.save_core(1, [first.clone()])?;
    Ok((store, first))
}

/// Block 2 records the signing key of the test store on node 2.
fn bind(
    store: &mut store::Store,
    previous: &datamodel::wire::CoreStreamFrame,
) -> Result<datamodel::wire::CoreStreamFrame> {
    let mut node = worker_node();
    node.unredacted.signing_key = store.machine_keys.signing_key();
    let bound = datamodel::operations::Mutation::Update {
        entity: node.into(),
        version: 2,
    };
    let frame = verified_frame(2, Some(previous), vec![(0, vec![bound])]);
    store.save_core(2, [frame.clone()])?;
    Ok(frame)
}

/// The leader of a test reads the next key request of the node.
async fn key_request(
    driver: &mut client::Driver,
) -> (client::ExchangeId, client::payload::AcquireRequest) {
    use client::{Frame, Message, msg::AcquireCustody};
    let frame = Frame::decode(&driver.outgoing.next_bytes().await.unwrap()).unwrap();
    let Message::AcquireCustody(AcquireCustody::Request(request)) = frame.message else {
        panic!()
    };
    (frame.id, request)
}

/// Whether the principal that a key request names signed it under the
/// control head of a position.
fn signed_under(request: &client::payload::KeyRequest, position: &control::Verified) -> bool {
    request.control_head == position.control_head
        && control::principal(&position.state, request.principal_id).is_some_and(|principal| {
            auth::vault::verify_control_key(
                &principal.keys.signing_key,
                &request.digest(&position.cluster_id),
                &request.signature,
            )
        })
}

fn answer(
    driver: &mut client::Driver,
    id: client::ExchangeId,
    message: client::msg::AcquireCustody,
) {
    let message = message.into();
    let frame = client::Frame { id, message };
    assert!(driver.receive(frame).unwrap().is_none());
}

/// The leader of a test, at a position, offers the mint of the key that
/// the node asks for and reads its confirmation. Returns the exchange, the
/// request and the key that the node made.
async fn offer(
    driver: &mut client::Driver,
    position: &control::Verified,
) -> (
    client::ExchangeId,
    client::payload::AcquireRequest,
    client::payload::CustodyKeyContext,
) {
    use client::{Frame, Message, msg::AcquireCustody, payload::*};
    let (id, asked) = key_request(driver).await;
    let entitlement = asked.scope_share().unwrap().entitlement_id;
    let state = &position.state;
    let pending = CustodyKeyContext {
        cluster: position.cluster_id,
        suite: CustodySuite::Standard,
        key: pending_key(),
    };
    let (_, mut offer) = custody::mint_offer(
        pending,
        control::custody_recipient(state),
        control::leader(state).id,
        EntityVersion(control::leadership_epoch(state)),
        datamodel::custody::Holder::Entitlement(entitlement),
    )
    .unwrap();
    let leader = auth::node::MachineKeys::from_file(&[LEADER; 128]).unwrap();
    let signature = leader.signer().sign(&offer.terms.digest());
    offer.signature = signature.as_ref().try_into().unwrap();
    answer(driver, id, AcquireCustody::Mint(offer.clone()));
    let frame = Frame::decode(&driver.outgoing.next_bytes().await.unwrap()).unwrap();
    let Message::AcquireCustody(AcquireCustody::ConfirmMint(confirmed)) = frame.message else {
        panic!()
    };
    // The leader refuses a write that states a time after its own, and its
    // clock can be behind the one of the node.
    assert!(confirmed.write.header.author_time <= now() - 1_000);
    let evidence = confirmed.evidence().unwrap();
    let (key, _) = custody::confirm_mint(
        &offer,
        None,
        &evidence.confirmation(),
        position.control_head,
    )
    .unwrap();
    (id, asked, key)
}

/// The leader of a test, at a position, mints the key that the node asks
/// for with it. Returns the request and the established key.
async fn mint(
    driver: &mut client::Driver,
    position: &control::Verified,
) -> (
    client::payload::KeyRequest,
    client::payload::CustodyKeyContext,
) {
    use client::{msg::AcquireCustody, payload::*};
    let (id, asked, key) = offer(driver, position).await;
    let source = CustodySource {
        holder: CustodySourceHolder::CustodyEntitlementId(
            asked.scope_share().unwrap().entitlement_id,
        ),
    };
    answer(driver, id, AcquireCustody::Acquired(source));
    (asked.request, key)
}

fn no_material() -> KeyMaterialStatus {
    KeyMaterialStatus {
        guard_keys: vec![],
        private_keys: vec![],
        leader_shares: vec![],
        custodian_shares: vec![],
    }
}

/// The node learns its principal and its entitlement from the decisions
/// that it verified and from its own record, and loses them the same way.
#[tokio::test]
async fn a_node_without_an_entitlement_drops_its_material() -> Result<()> {
    use client::payload::{KeyRequestMaterial, Reason, RewrapRequest, ScopeShare};
    use custodian::{Custodian, State};
    use worker_store::series::MATERIAL;
    let dir = tempfile::tempdir()?;
    let (mut store, _first) = custody_store(&config(&dir))?;
    let (client, mut driver) = client::ClusterClient::pair();
    let custodian = Custodian::default();
    let idle = |store: &store::Store, driver: &mut client::Driver| {
        driver.outgoing.try_recv().is_err()
            && store.inventory == Some(no_material())
            && store.db.keys(MATERIAL, &[]).unwrap().is_empty()
    };
    // No principal has the key of the node.
    let state = custodian.reconcile(&client, &mut store, &State::Unassigned);
    assert!(state.await? == State::Unassigned);
    assert!(idle(&store, &mut driver));

    // A control decision alone gives this key custody, without a Node.
    let key = store.machine_keys.principal_key();
    let (second, seated) = seat(&CLUSTER.genesis, key.clone());
    store.save_control(Some(&sequence(2, &[second])), false)?;
    let principal = control::principal_by_key(&seated.state, &key).unwrap().id;
    let entitlement = control::entitlement(&seated.state, principal).unwrap();
    let (state, (request, established)) = tokio::join!(
        custodian.reconcile(&client, &mut store, &State::Unassigned),
        mint(&mut driver, &seated)
    );
    assert!(state? == State::Ready);
    assert!(signed_under(&request, &seated));
    assert_eq!(request.principal_id, principal);
    assert_eq!(
        request.material,
        KeyRequestMaterial::ScopeShare(ScopeShare {
            entitlement_id: entitlement.value.id,
            key_id: KEY,
        })
    );
    assert_eq!(request.standby_assignment_id, None);
    let held = KeyMaterialStatus {
        private_keys: vec![KEY],
        ..no_material()
    };
    assert_eq!(store.inventory, Some(held));
    assert_eq!(store.db.keys(MATERIAL, &[])?.len(), 1);
    let copy = RewrapRequest {
        custody: established,
        recipient: control::custody_recipient(&seated.state).into(),
        pair: None,
    };
    assert!(custodian.rewrap(&store, &copy).is_ok());

    // A decision takes the entitlement away.
    let root = CLUSTER.keys.signer(&seated.state).unwrap();
    let (third, _) = decided(&seated, &[(&root, SignatureRole::Root)], |d| {
        d.delete_entitlement(principal)
    });
    store.save_control(Some(&sequence(3, &[third])), false)?;
    let state = custodian.reconcile(&client, &mut store, &State::Ready);
    assert!(state.await? == State::Unassigned);
    assert!(idle(&store, &mut driver));
    assert_eq!(
        custodian.rewrap(&store, &copy).unwrap_err().reason,
        Reason::Missing
    );
    Ok(())
}

/// A worker whose principal holds an entitlement and whose record states
/// that principal, at the position that seats it.
fn seated(cfg: &Config) -> Result<(store::Store, control::Verified)> {
    let (mut store, first) = custody_store(cfg)?;
    let key = store.machine_keys.principal_key();
    let (second, seated) = seat(&CLUSTER.genesis, key.clone());
    store.save_control(Some(&sequence(2, &[second])), false)?;
    let _principal = control::principal_by_key(&seated.state, &key).unwrap().id;
    bind(&mut store, &first)?;
    Ok((store, seated))
}

#[tokio::test]
async fn a_key_request_refused_as_stale_is_signed_again_under_the_new_control_head() -> Result<()> {
    use client::{
        Frame,
        msg::AcquireCustody,
        payload::{Failure, Reason},
    };
    use custodian::{Custodian, State};
    let dir = tempfile::tempdir()?;
    let (mut store, seated) = seated(&config(&dir))?;
    let (client, mut driver) = client::ClusterClient::pair();
    let custodian = Custodian::default();
    // The leader is one decision ahead of the node.
    let root = CLUSTER.keys.signer(&seated.state).unwrap();
    let (third, moved) = decided(&seated, &[(&root, SignatureRole::Root)], |d| {
        d.create_principal(member_key(8));
    });
    let refuse = async {
        let (id, asked) = key_request(&mut driver).await;
        let stale = AcquireCustody::Refused(Failure {
            reason: Reason::Stale,
            detail: "the control head has advanced".into(),
        });
        let message = stale.into();
        assert!(driver.receive(Frame { id, message }).unwrap().is_none());
        asked.request
    };
    let (state, first) = tokio::join!(
        custodian.reconcile(&client, &mut store, &State::Unassigned),
        refuse
    );
    let state = state?;
    assert!(matches!(state, State::Missing { after: KEY, .. }));
    assert!(signed_under(&first, &seated) && !signed_under(&first, &moved));
    assert!(
        store
            .db
            .keys(worker_store::series::MATERIAL, &[])?
            .is_empty()
    );

    store.save_control(Some(&sequence(3, &[third])), false)?;
    let (state, (second, _)) = tokio::join!(
        custodian.reconcile(&client, &mut store, &state),
        mint(&mut driver, &moved)
    );
    assert!(state? == State::Ready);
    assert!(signed_under(&second, &moved) && !signed_under(&second, &seated));
    assert_eq!(second.principal_id, first.principal_id);
    assert_ne!(second.signature, first.signature);
    Ok(())
}

/// A decision between the offer and the confirmation: the leader refuses
/// the confirmation, and the next pass mints under the new head.
#[tokio::test]
async fn a_confirmation_refused_as_stale_ends_the_pass_and_not_the_session() -> Result<()> {
    use client::{
        msg::AcquireCustody,
        payload::{Failure, Reason},
    };
    use custodian::{Custodian, State};
    let dir = tempfile::tempdir()?;
    let (mut store, seated) = seated(&config(&dir))?;
    let (client, mut driver) = client::ClusterClient::pair();
    let custodian = Custodian::default();
    let root = CLUSTER.keys.signer(&seated.state).unwrap();
    let (third, moved) = decided(&seated, &[(&root, SignatureRole::Root)], |d| {
        d.create_principal(member_key(8));
    });
    let refuse = async {
        let (id, _, key) = offer(&mut driver, &seated).await;
        let stale = Failure {
            reason: Reason::Stale,
            detail: "the control head has advanced".into(),
        };
        answer(&mut driver, id, AcquireCustody::Refused(stale));
        key
    };
    let (state, refused) = tokio::join!(
        custodian.reconcile(&client, &mut store, &State::Unassigned),
        refuse
    );
    let state = state?;
    assert!(matches!(state, State::Missing { after: KEY, .. }));
    assert_eq!(store.inventory, Some(no_material()));

    store.save_control(Some(&sequence(3, &[third])), false)?;
    let (state, (request, established)) = tokio::join!(
        custodian.reconcile(&client, &mut store, &state),
        mint(&mut driver, &moved)
    );
    assert!(state? == State::Ready);
    assert!(signed_under(&request, &moved));
    assert_ne!(established.key, refused.key);
    let copy = client::payload::RewrapRequest {
        custody: established,
        recipient: control::custody_recipient(&moved.state).into(),
        pair: None,
    };
    assert!(custodian.rewrap(&store, &copy).is_ok());
    Ok(())
}

#[tokio::test]
async fn a_holder_rewraps_only_for_the_recipient_of_its_own_state() -> Result<()> {
    use client::payload::{CustodyKeyContext, Reason, RewrapRequest};
    use custodian::{Custodian, State};
    use datamodel::{block::AuthorKind, operation_id::cluster::REWRAP_CUSTODY, operations::Entity};
    let dir = tempfile::tempdir()?;
    let (mut store, seated) = seated(&config(&dir))?;
    let (client, mut driver) = client::ClusterClient::pair();
    let custodian = Custodian::default();
    let cluster = seated.cluster_id;
    let asked = |position: &control::Verified, custody: &CustodyKeyContext| RewrapRequest {
        custody: custody.clone(),
        recipient: control::custody_recipient(&position.state).into(),
        pair: None,
    };
    // The holder of the recovery key of a position opens the copy as the
    // whole key.
    let opens = |write: &datamodel::protocols::ProposedWrite,
                 keys: &auth::vault::RootKeys,
                 position: &control::Verified,
                 custody: &CustodyKeyContext| {
        let Entity::CustodialKeyRecovery(copy) = stated(write) else {
            panic!()
        };
        let recipient = control::custody_recipient(&position.state);
        assert_eq!(copy.unredacted.key_id, KEY);
        auth::vault::recovered_keys(
            cluster,
            custody.suite,
            &[*copy],
            &keys.custody,
            recipient,
            std::slice::from_ref(&custody.key),
        )
        .keys
        .contains_key(&KEY)
    };

    // The node holds no key yet.
    let pending = CustodyKeyContext {
        cluster,
        suite: CustodySuite::Standard,
        key: pending_key(),
    };
    let declined = custodian.rewrap(&store, &asked(&seated, &pending));
    assert_eq!(declined.unwrap_err().reason, Reason::Missing);

    let (state, (_, custody)) = tokio::join!(
        custodian.reconcile(&client, &mut store, &State::Unassigned),
        mint(&mut driver, &seated)
    );
    assert!(state? == State::Ready);
    let current = asked(&seated, &custody);
    let write = custodian.rewrap(&store, &current).unwrap();
    let principal = u64::from(
        control::principal_by_key(&seated.state, &store.machine_keys.principal_key())
            .unwrap()
            .id,
    );
    assert_eq!(
        (
            write.header.author_kind,
            write.header.author,
            write.header.operation_id
        ),
        (AuthorKind::ControlPrincipal, principal, REWRAP_CUSTODY)
    );
    let proof =
        datamodel::authority::WriteProof::decode(&write.signature.as_ref().unwrap().0).unwrap();
    let event = write.signing_event(None).unwrap();
    assert_eq!(proof.key_id, principal);
    assert!(auth::vault::valid_signature(
        &store.machine_keys.signing_key().public_key.0,
        &proof.challenge(&cluster, &event, None).unwrap(),
        &proof.signature,
    ));
    assert!(opens(&write, &CLUSTER.keys, &seated, &custody));
    let mut other = current.clone();
    other.custody.key.id += 1;
    let declined = custodian.rewrap(&store, &other);
    assert_eq!(declined.unwrap_err().reason, Reason::Missing);

    // The leader is one decision ahead: the root replaced the key of the
    // custody recipient. The node declines the reference that it has not
    // verified, and after the decision it declines the one that went.
    let next_keys = root();
    let root = CLUSTER.keys.signer(&seated.state).unwrap();
    let recipient = control::custody_recipient(&seated.state).value.id;
    let (third, replaced) = decided(&seated, &[(&root, SignatureRole::Root)], |d| {
        d.replace_recipient_key(recipient, next_keys.custody.wrapping_key())
    });
    let next = asked(&replaced, &custody);
    assert_ne!(next.recipient, current.recipient);
    let declined = custodian.rewrap(&store, &next);
    assert_eq!(declined.unwrap_err().reason, Reason::Stale);
    store.save_control(Some(&sequence(3, &[third])), false)?;
    let declined = custodian.rewrap(&store, &current);
    assert_eq!(declined.unwrap_err().reason, Reason::Stale);
    let write = custodian.rewrap(&store, &next).unwrap();
    assert!(opens(&write, &next_keys, &replaced, &custody));
    assert!(!opens(&write, &CLUSTER.keys, &replaced, &custody));

    // The exchange as the leader opens it and ends it.
    use client::{ExchangeId, Frame, Message, cluster::ReverseRequest, msg::RewrapCustody};
    let mut exchange = |id, request: &RewrapRequest, written: bool| -> Result<bool> {
        let message = RewrapCustody::Request(request.clone()).into();
        let opening = driver.receive(Frame { id, message })?.unwrap();
        let ReverseRequest::Rewrap(call, response) = client.reverse(opening)? else {
            panic!()
        };
        response.send(match custodian.rewrap(&store, &call) {
            Ok(write) => RewrapCustody::Write(write),
            Err(declined) => RewrapCustody::Declined(declined),
        })?;
        let answer = driver.outgoing.try_recv()?;
        assert_eq!(answer.id, id);
        let Message::RewrapCustody(RewrapCustody::Write(_)) = answer.message else {
            return Ok(false);
        };
        let end = match written {
            true => RewrapCustody::Written(client::payload::NodeReceipt {
                entity_ids: vec![7],
            }),
            false => RewrapCustody::Refused(datamodel::wire::OperationError {
                rejection: datamodel::wire::OperationErrorRejection::Busy(datamodel::wire::Busy {}),
            }),
        };
        let message = end.into();
        let ended = driver.receive(Frame { id, message })?.unwrap();
        let ReverseRequest::Rewrapped(result) = client.reverse(ended)? else {
            panic!()
        };
        assert_eq!(
            result.map(|receipt| receipt.entity_ids).ok(),
            written.then(|| vec![7])
        );
        Ok(true)
    };
    assert!(exchange(ExchangeId(2), &next, true)?);
    assert!(exchange(ExchangeId(4), &next, false)?);
    assert!(!exchange(ExchangeId(6), &current, true)?);
    Ok(())
}

/// The refused key is asked for again. The session and its workloads go on.
#[tokio::test]
async fn a_refused_confirmation_ends_the_attempt_and_not_the_session() -> Result<()> {
    use client::{
        msg::AcquireCustody,
        payload::{Failure, Reason},
    };
    use custodian::{Custodian, State};
    for reason in [Reason::Denied, Reason::Invalid] {
        let dir = tempfile::tempdir()?;
        let (mut store, seated) = seated(&config(&dir))?;
        let (client, mut driver) = client::ClusterClient::pair();
        let custodian = Custodian::default();
        let refuse = async {
            let (id, ..) = offer(&mut driver, &seated).await;
            let refused = Failure {
                reason,
                detail: "the write states a time after the time of the leader".into(),
            };
            answer(&mut driver, id, AcquireCustody::Refused(refused));
        };
        let (state, ()) = tokio::join!(
            custodian.reconcile(&client, &mut store, &State::Unassigned),
            refuse
        );
        let state = state?;
        assert!(matches!(state, State::Missing { after: KEY, .. }));
        let (state, _) = tokio::join!(
            custodian.reconcile(&client, &mut store, &state),
            mint(&mut driver, &seated)
        );
        assert!(state? == State::Ready);
    }
    Ok(())
}

/// The connection ends after the proof of a mint. The next session reads
/// the key as pending until the block that establishes it arrives.
#[tokio::test]
async fn a_minted_key_is_kept_until_its_state_is_known() -> Result<()> {
    use client::msg::AcquireCustody;
    use custodian::{Custodian, State};
    use datamodel::operations::Mutation;
    use worker_store::series::MATERIAL;
    let dir = tempfile::tempdir()?;
    let (mut store, first) = custody_store(&config(&dir))?;
    let key = store.machine_keys.principal_key();
    let (second, seated) = seat(&CLUSTER.genesis, key.clone());
    store.save_control(Some(&sequence(2, &[second])), false)?;
    let _principal = control::principal_by_key(&seated.state, &key).unwrap().id;
    let bound = bind(&mut store, &first)?;

    let (client, mut driver) = client::ClusterClient::pair();
    let lost = async {
        let (_, _, minted) = offer(&mut driver, &seated).await;
        drop(driver);
        minted
    };
    let custodian = Custodian::default();
    let (ended, minted) = tokio::join!(
        custodian.reconcile(&client, &mut store, &State::Unassigned),
        lost
    );
    assert!(ended.is_err());

    // The commit of the leader takes longer than the reconnect.
    let (client, mut driver) = client::ClusterClient::pair();
    let custodian = Custodian::default();
    let later = async {
        let (id, _) = key_request(&mut driver).await;
        answer(&mut driver, id, AcquireCustody::RetryAfter(1));
    };
    let (state, ()) = tokio::join!(
        custodian.reconcile(&client, &mut store, &State::Unassigned),
        later
    );
    let state = state?;
    assert!(matches!(state, State::Missing { .. }));
    assert_eq!(store.db.keys(MATERIAL, &[])?.len(), 1);

    let established = Mutation::Update {
        entity: minted.key.into(),
        version: 2,
    };
    let frame = verified_frame(3, Some(&bound), vec![(0, vec![established])]);
    store.save_core(3, [frame.clone()])?;
    let state = custodian.reconcile(&client, &mut store, &state).await?;
    assert!(state == State::Ready);
    assert!(driver.outgoing.try_recv().is_err());

    // Deletion leaves a held key available for recovery. A machine
    // without that key no longer attempts to acquire it.
    let delete = Mutation::Delete {
        entity_type: datamodel::operations::EntityType::Space,
        id: 2,
        version: 2,
    };
    store.save_core(
        4,
        [verified_frame(4, Some(&frame), vec![(0, vec![delete])])],
    )?;
    drop(driver);
    assert!(custodian.reconcile(&client, &mut store, &state).await? == State::Ready);
    assert_eq!(store.inventory.as_ref().unwrap().private_keys, [KEY]);
    let mut batch = worker_store::Batch::default();
    for key in store.db.keys(MATERIAL, &[])? {
        batch.delete(MATERIAL, key);
    }
    store.db.commit(batch)?;
    let empty = Custodian::default();
    assert!(empty.reconcile(&client, &mut store, &state).await? == State::Ready);
    assert!(store.inventory.as_ref().unwrap().private_keys.is_empty());
    Ok(())
}

/// A worker reads no custody records on a projection stream, where a
/// decision that ended its entitlement leaves it.
#[tokio::test]
async fn a_projection_drops_the_material_of_an_entitlement_that_ended() -> Result<()> {
    use client::payload::SubscriptionMode::Projection;
    use custodian::{Custodian, State};
    use worker_store::series::MATERIAL;
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let (mut store, seated) = seated(&cfg)?;
    let (client, mut driver) = client::ClusterClient::pair();
    let custodian = Custodian::default();
    let (state, _) = tokio::join!(
        custodian.reconcile(&client, &mut store, &State::Unassigned),
        mint(&mut driver, &seated)
    );
    assert!(state? == State::Ready);
    let held = store.inventory.take();
    assert_eq!(held.as_ref().unwrap().private_keys, [KEY]);
    assert_eq!(store.db.keys(MATERIAL, &[])?.len(), 1);

    let root = CLUSTER.keys.signer(&seated.state).unwrap();
    let principal = control::principal_by_key(&seated.state, &store.machine_keys.principal_key());
    let principal = principal.unwrap().id;
    let (third, _) = decided(&seated, &[(&root, SignatureRole::Root)], |d| {
        d.delete_entitlement(principal)
    });
    let snapshot = projected(held, sequence(3, &[third]));
    let custodian = Custodian::default();
    let mut sub = subscription::Subscription::open(&store, Projection, 2)?;
    session::receive(&cfg, &mut store, &custodian, &mut sub, snapshot)?;
    assert!(store.db.keys(MATERIAL, &[])?.is_empty());
    assert!(store.inventory.is_none());
    Ok(())
}

/// The leader refuses to evict the node of an appointed principal, so the
/// node of one deletes nothing on the word of a leader.
#[tokio::test]
async fn an_eviction_against_the_verified_state_deletes_nothing() -> Result<()> {
    use custodian::{Custodian, State};
    use worker_store::series::MATERIAL;
    let dir = tempfile::tempdir()?;
    let mut cfg = config(&dir);
    cfg.observe_only = true;
    enrollment::initialize_identity(&cfg.data)?;
    let seed = cfg.data.join(auth::node::MachineKeys::FILE);
    let marker = cfg.data.join("member").join("evicted");
    let (mut store, seated) = seated(&cfg)?;
    let (client, mut driver) = client::ClusterClient::pair();
    let custodian = Custodian::default();
    let (state, _) = tokio::join!(
        custodian.reconcile(&client, &mut store, &State::Unassigned),
        mint(&mut driver, &seated)
    );
    assert!(state? == State::Ready);
    let mut machine = machine::Machine::start(&cfg, &store.machine_keys)?;
    let root = CLUSTER.keys.signer(&seated.state).unwrap();
    let signers = [(&root, SignatureRole::Root)];
    let principal = control::principal_by_key(&seated.state, &store.machine_keys.principal_key());
    let principal = principal.unwrap().id;
    // First an entitlement, then a standby assignment.
    let (third, standby) = decided(&seated, &signers, |d| {
        d.delete_entitlement(principal);
        d.replace_keys(
            principal,
            datamodel::control::ParticipantKeys::member(
                store.machine_keys.principal_key(),
                enrollment::tls_key(&store.machine_keys).fingerprint,
            ),
        );
        d.create_standby(principal);
    });
    let (fourth, _) = decided(&standby, &signers, |d| d.delete_standby(principal));
    for (control_seq, decision) in [(3, third), (4, fourth)] {
        let refused = session::evict(&cfg, &mut store, &mut machine).await;
        let refused = refused.unwrap_err().to_string();
        assert!(refused.contains(&format!("still appoints its principal {principal}")));
        assert!(refused.ends_with(&cfg.data.display().to_string()));
        assert!(seed.exists() && !marker.exists());
        assert_eq!(store.db.keys(MATERIAL, &[])?.len(), 1);
        store.save_control(Some(&sequence(control_seq, &[decision])), false)?;
    }
    session::evict(&cfg, &mut store, &mut machine).await?;
    assert!(!seed.exists() && marker.exists());
    assert!(store.db.keys(MATERIAL, &[])?.is_empty());
    Ok(())
}

#[test]
fn every_fetch_and_cached_start_requires_the_live_assignment_and_source() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (store, _) = custody_store(&config(&dir))?;
    let mut assignment = assigned();
    let mut source = assigned_source();
    let frame = |kind: &str, version| crate::pipe::Frame {
        kind: kind.into(),
        id: 1,
        data: json!({"InstanceID":9, "DeploymentID":12, "Version":version}),
    };
    let allows = |a: &Assignment, s: &AssignedSource, version| {
        let view = NodeProjection {
            block_seq: 20,
            leaves: BTreeMap::from([
                (vec![2, 2, 2, 9], a.encode_leaf()),
                (vec![2, 2, 8, 9], s.encode_leaf()),
            ]),
        };
        let check =
            |purpose| desired::source_for(&view, &store, &frame(purpose, version)).is_some();
        let available = check("source_available");
        assert_eq!(available, check("source_credential"));
        available
    };
    assert!(allows(&assignment, &source, 5));
    assert!(!allows(&assignment, &source, 4));
    source.available = false;
    assert!(!allows(&assignment, &source, 5));
    source.available = true;
    source.version = PositiveU32(2);
    assert!(!allows(&assignment, &source, 5));
    source.version = PositiveU32(1);
    assignment
        .config
        .unredacted
        .spec
        .as_container_mut()
        .input_digest[0] ^= 1;
    assert!(!allows(&assignment, &source, 5));
    assignment = assigned();
    assignment.instance.state = InstanceTarget::Terminate;
    assert!(!allows(&assignment, &source, 5));
    Ok(())
}

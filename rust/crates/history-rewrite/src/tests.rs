use crate::{
    field::{self, Miss},
    legacy::{self, REPORTED_FIELD},
    plan::CHUNK,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use blocklog::Log;
use datamodel::{
    block::{AuthorKind, EventHeader, WriteEvent},
    entities::{core::*, reported::*},
    operation_id::{client::ENTITY_WRITES, cluster::NODE_STATUS},
    operations::{Entity, EntityType, Mutation as Change},
};
use std::path::Path;

fn event(
    author_kind: AuthorKind,
    author: u64,
    operation_id: u32,
    changes: Vec<Change>,
) -> WriteEvent {
    WriteEvent {
        header: EventHeader {
            author_kind,
            author,
            session: None,
            author_time: 5,
            nonce: None,
            operation_id,
        },
        mutations: changes.into_iter().map(Into::into).collect(),
        signature: None,
    }
}

fn previous_log(directory: &Path) {
    // One format 4 core write creates a ControlRecord (tag 42). Keep the
    // original envelope and stream hash independent of the current codec.
    let bytes = bytes_of(concat!(
        "080110011a200a1e1d0a080803200a2894800c1211100a08082a10011801200112040a02",
        "0801280a326c0a4608011220f6de5136938c70671697e05375bbbefa3b204a2150ee5c09",
        "5d8e5d7f31965af91a200101010101010101010101010101010101010101010101010101",
        "01010101010112221a200101010101010101010101010101010101010101010101010101",
        "010101010101",
    ));
    let record = blocklog::Record::encode([3; 32], 1, crate::plan::PREVIOUS, |out| {
        out.extend_from_slice(&bytes)
    })
    .unwrap();
    Log::open(directory, CHUNK)
        .unwrap()
        .append(&[record])
        .unwrap();
}

#[test]
fn unsupported_control_history_is_refused_before_creating_output() {
    let dir = tempfile::tempdir().unwrap();
    previous_log(dir.path());
    let out = dir.path().join("out");
    let refusal = format!("block 1: {}", legacy::NOT_WRITTEN);
    assert_eq!(
        crate::dry_run(dir.path(), None).unwrap_err().to_string(),
        refusal
    );
    assert_eq!(
        crate::run(dir.path(), &out, None).unwrap_err().to_string(),
        refusal
    );
    assert!(!out.exists());
}

#[test]
fn legacy_reported_hash_uses_the_format_four_preimage() {
    let mut head = legacy::Head::default();
    let status = event(
        AuthorKind::Node,
        1,
        NODE_STATUS,
        vec![Change::Create(no_failure())],
    );
    head.advance(REPORTED_FIELD, 7, 1000, &[status]).unwrap();
    assert_eq!(
        head.hash.as_slice(),
        bytes_of("ca3587bb8cb3e852753386a88f45f93f54abc43bb096a028557bf62ec60aaaf5")
    );
}
#[test]
fn a_log_a_primary_holds_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    previous_log(dir.path());
    let held = Log::open(dir.path(), CHUNK).unwrap();
    let error = crate::dry_run(dir.path(), None).unwrap_err().to_string();
    assert!(
        error
            .ends_with("is in use: stop the primary, or read a copy of its *.log files and log.id")
    );
    drop(held);

    let empty = tempfile::tempdir().unwrap();
    let error = crate::dry_run(empty.path(), None).unwrap_err().to_string();
    assert!(error.ends_with("holds no block log"));
    assert_eq!(std::fs::read_dir(empty.path()).unwrap().count(), 0);
}

#[test]
fn a_field_is_replaced_or_left_out_at_its_path_alone() {
    use datamodel::codec::{put_len_field, put_varint_field};
    let record = |key: Option<&[u8]>| {
        let (mut reported, mut unredacted, mut payload) = (vec![], vec![], vec![]);
        put_len_field(&mut reported, 1, b"machine");
        if let Some(key) = key {
            put_len_field(&mut reported, 3, key);
        }
        put_varint_field(&mut reported, 5, 2);
        put_varint_field(&mut unredacted, 2, 3);
        put_len_field(&mut unredacted, 4, &reported);
        put_len_field(&mut payload, 2, &[3; 300]);
        put_len_field(&mut payload, 3, &unredacted);
        payload
    };
    let leaf = crate::steps::STEPS[0].leaf;
    let old = record(Some(STANDARD.encode([6; 32]).as_bytes()));
    assert_eq!(
        field::replace(&old, &[3, 4, 3], &leaf),
        Ok(record(Some(&[6; 32])))
    );
    let zero = record(Some(STANDARD.encode([0; 32]).as_bytes()));
    assert_eq!(field::replace(&zero, &[3, 4, 3], &leaf), Ok(record(None)));
    assert_eq!(
        field::replace(&record(None), &[3, 4, 3], &leaf),
        Err(Miss::Absent)
    );
    assert_eq!(
        field::replace(&record(Some(&[6; 32])), &[3, 4, 3], &leaf),
        Err(Miss::Form("not the base64 text of 32 bytes"))
    );
    assert_eq!(field::without(&old, &[3, 4, 3]), Ok(record(None)));
    assert_eq!(
        field::replace(&old[1..], &[3, 4, 3], &leaf),
        Err(Miss::Malformed)
    );
}

fn with_field(record: &[u8], path: &[u32], value: &[u8]) -> Vec<u8> {
    use datamodel::codec::{Reader, put_len_field, put_varint_field};
    let (&at, rest) = path.split_first().unwrap();
    let set = |out: &mut Vec<u8>, held: &[u8]| {
        if rest.is_empty() {
            put_len_field(out, at, value);
        } else {
            put_len_field(out, at, &with_field(held, rest, value));
        }
    };
    let mut out = vec![];
    let mut placed = false;
    let mut reader = Reader::new(record);
    while let Some(tag) = reader.next_tag().unwrap() {
        if !placed && tag > at {
            set(&mut out, &[]);
            placed = true;
        }
        if reader.varint().unwrap() & 7 == 0 {
            put_varint_field(&mut out, tag, reader.varint().unwrap());
            continue;
        }
        let body = reader.len_prefixed().unwrap();
        if tag == at {
            set(&mut out, body);
            placed = true;
        } else {
            put_len_field(&mut out, tag, body);
        }
    }
    if !placed {
        set(&mut out, &[]);
    }
    out
}
#[test]
fn split_writes_preserve_both_orders_and_get_one_nonce_per_write() {
    let core = |author| {
        event(
            AuthorKind::User,
            author,
            ENTITY_WRITES,
            vec![Change::Create(
                Space {
                    id: SpaceNumber(author),
                    name: Label("test".into()),
                }
                .into(),
            )],
        )
    };
    let report = |author| {
        event(
            AuthorKind::User,
            author,
            ENTITY_WRITES,
            vec![Change::Create(no_failure())],
        )
    };
    let mut writes = crate::requests::merge(
        vec![core(1), core(2), core(3), core(4), core(5), core(5)],
        vec![report(8), report(2), report(9), report(4), report(6)],
    )
    .unwrap();
    let mut requests = crate::Requests::default();
    requests.translate(300_006, &mut writes).unwrap();
    assert_eq!(requests.assigned, 9);
    assert_eq!(requests.retimed, 9);
    let ids: Vec<_> = writes.iter().map(|e| e.header.author).collect();
    assert_eq!(ids, [1, 8, 2, 3, 9, 4, 5, 5, 6]);
    for (i, write) in writes.iter().enumerate() {
        assert_eq!(write.header.author_time, 300_006);
        assert_eq!(write.header.nonce, Some((i as u64 + 1).to_be_bytes()));
        if matches!(write.header.author, 2 | 4) {
            assert_eq!(write.mutations.len(), 2);
            assert_eq!(
                write.mutations[0].header.entity_type,
                EntityType::Space as u32
            );
            assert_eq!(
                write.mutations[1].header.entity_type,
                EntityType::NodeReportedStatus as u32
            );
        } else {
            assert_eq!(write.mutations.len(), 1);
        }
    }
}

#[test]
fn ambiguous_or_inconsistent_split_writes_are_refused() {
    use crate::requests::merge;
    let change = |author| event(AuthorKind::User, author, ENTITY_WRITES, vec![]);
    let a = || change(1);
    let b = || change(2);
    let duplicate = || vec![a(), a()];
    assert!(merge(duplicate(), vec![a()]).is_err());
    assert!(merge(vec![a()], duplicate()).is_err());
    assert!(merge(duplicate(), duplicate()).is_err());
    assert!(merge(vec![a(), b()], vec![b(), a()]).is_err());
    let mut signed = a();
    signed.signature = Some(NonEmptyBytes(vec![42; 64]));
    assert!(merge(vec![signed], vec![a()]).is_err());
}

#[test]
fn signed_custody_acquisitions_cannot_reuse_the_same_author_and_time() {
    let acquire = |author| {
        let mut e = event(
            AuthorKind::Node,
            author,
            datamodel::operation_id::cluster::ACQUIRE_CUSTODY,
            vec![],
        );
        e.signature = Some(NonEmptyBytes(vec![5; 64]));
        e
    };
    let mut requests = crate::Requests::default();
    let mut first = [acquire(2), acquire(3)];
    requests.translate(10, &mut first).unwrap();
    assert_eq!(first[0].header.nonce, Some([0; 8]));
    let error = requests.translate(11, &mut [acquire(2)]).unwrap_err();
    assert!(error.to_string().contains("duplicate custody request"));
}

#[test]
fn a_link_key_create_has_its_own_operation() {
    let key = UserInviteKey {
        id: 1,
        invite_id: 2,
        issuer_signing_key_id: 3,
        public_key: [1; 32],
    };
    let mut core = [event(
        AuthorKind::User,
        2,
        ENTITY_WRITES,
        vec![Change::Create(key.into())],
    )];
    let mut requests = crate::Requests::default();
    requests.translate(10, &mut core).unwrap();
    assert_eq!(requests.links, 1);
    assert_eq!(
        core[0].header.operation_id,
        datamodel::operation_id::client::REGISTER_LINK_KEY
    );
}

const STATUS_OF_EVERY_FAILURE: &str = "12d5011a07066465706c6f792278200801121c7468652072656c65617365206973206e6f74207075626c697368656415080212117468652070726f78792063726173686564100803120c737368642072656675736573120804120e76697375646f20726566757365731c08051218636f6e7461696e65726420646964206e6f742073746172742a320a0876302e302e36363612090a03696d67100218041a1b08071203696d6718022002320605726f7574654a06054750552d31321c636f6e7461696e65726420322e332e372c2072756e6320312e352e331a0408011003";
const STATUS_OF_ONE_FAILURE: &str = "127a1a07066465706c6f792231300802122c74686520696d616765206f66207468652070726f787920636f756c64206e6f742062652070726570617265642a2a0a0876302e302e36363612090a03696d67100218041a1308071203696d67180220024a06054750552d313210636f6e7461696e65726420322e332e371a0408011003";
const STATUS_OF_NO_FAILURE: &str = "12351a07066465706c6f792a2a0a0876302e302e36363612090a03696d67100218041a1308071203696d67180220024a06054750552d311a0408011003";
const INSTANCE_STATUS: &str =
    "1217221508071203696d673204016101624a06054750552d311a0b080910d00f220418022002";
const FAILED_ATTEMPT: &str = "0804120d612e6578616d706c652e636f6d180120012801320101380552240a1f74686520617474656d7074207061737365642069747320646561646c696e6510904e";

const EVERY_FAILURE: &[(u64, &str)] = &[
    (1, "the release is not published"),
    (2, "the proxy crashed"),
    (3, "sshd refuses"),
    (4, "visudo refuses"),
    (5, "containerd did not start"),
];
const IMAGE_FAILURE: &[(u64, &str)] = &[(2, "the image of the proxy could not be prepared")];

fn bytes_of(hex: &str) -> Vec<u8> {
    let digits = hex.as_bytes().chunks(2);
    digits
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn version(text: &str) -> Option<SoftwareVersion> {
    Some(SoftwareVersion(text.into()))
}

fn runner() -> RunnerStatus {
    RunnerStatus {
        running_pid: Some(PositiveU32(7)),
        running_artifact: Some(ImageReference("img".into())),
        status: RunningStatus::Running,
        number_of_restarts: 2,
        last_restart_at: None,
        exit_code: None,
        crash_reason: None,
        devices: vec![DeviceId("GPU-1".into())],
    }
}

fn node_status(failures: ReconcileFailures, runtime_versions: RuntimeVersions) -> Entity {
    NodeReportedStatus::from(LogicalNodeReportedStatus {
        node_id: 1,
        node_version: PositiveU32(3),
        missing_accounts: vec![AccountName("deploy".into())],
        failures,
        proxy: Some(ProxyStatus {
            version: SoftwareVersion("v0.0.666".into()),
            preparer: Some(PreparerStatus {
                artifact: Some(ImageReference("img".into())),
                inputs: InputsStatus::Ready,
                image: Some(ImageStatus::Ready),
            }),
            runner: Some(runner()),
        }),
        runtime_versions,
        nvidia_driver_version: None,
        nvidia_container_toolkit_version: None,
    })
    .into()
}

fn every_failure() -> Entity {
    let failures = ReconcileFailures {
        release: Some(ReleaseFailure::Unknown),
        proxy: Some(ProxyFailure::Crashed),
        profile_ssh: Some(ProfileSshFailure::Unknown),
        profile_sudo: Some(ProfileSudoFailure::Unknown),
        dependencies: Some(DependenciesFailure::Unknown),
    };
    let runtimes = RuntimeVersions {
        containerd: version("2.3.7"),
        runc: version("1.5.3"),
    };
    node_status(failures, runtimes)
}

fn one_failure() -> Entity {
    let failures = ReconcileFailures {
        proxy: Some(ProxyFailure::ImageFailed),
        ..ReconcileFailures::default()
    };
    let runtimes = RuntimeVersions {
        containerd: version("2.3.7"),
        runc: None,
    };
    node_status(failures, runtimes)
}

fn no_failure() -> Entity {
    node_status(ReconcileFailures::default(), RuntimeVersions::default())
}

fn instance_status() -> Entity {
    InstanceStatus::from(LogicalInstanceStatus {
        instance_id: 9,
        updated_at: 1000,
        preparer: None,
        runner: Some(runner()),
    })
    .into()
}

fn attempt(reason: AcmeFailureReason) -> Entity {
    AcmeIssuanceAttempt {
        id: 4,
        hostname: Hostname("a.example.com".into()),
        attempt: PositiveU32(1),
        method: AcmeChallenge::Http01,
        initiator: 1,
        answering_nodes: vec![1],
        state: AcmeIssuanceState::Failed,
        challenge: None,
        certificate: None,
        failure: Some(AcmeIssuanceFailure {
            reason,
            retry_after: 5000,
        }),
        ready_reports: vec![],
    }
    .into()
}

fn old_texts(texts: &[&str]) -> Vec<u8> {
    let mut list = vec![];
    for text in texts {
        datamodel::codec::put_len_prefixed(&mut list, text.as_bytes());
    }
    list
}

/// The payload of a status as v0.0.666 wrote it: the failures as a list of
/// a part and a text, the runtimes as a line and the diagnostics of the
/// runner of the proxy.
fn old_status(
    new: &[u8],
    failures: &[(u64, &str)],
    runtimes: &str,
    diagnostics: &[&str],
) -> Vec<u8> {
    use datamodel::codec::{put_len_field, put_len_prefixed, put_varint_field};
    let mut old = new.to_vec();
    if !failures.is_empty() {
        let mut list = vec![];
        for (part, text) in failures {
            let mut item = vec![];
            put_varint_field(&mut item, 1, *part);
            put_len_field(&mut item, 2, text.as_bytes());
            put_len_prefixed(&mut list, &item);
        }
        old = with_field(&old, &[2, 4], &list);
    }
    if !runtimes.is_empty() {
        old = with_field(&old, &[2, 6], runtimes.as_bytes());
    }
    if !diagnostics.is_empty() {
        old = with_field(&old, &[2, 5, 3, 6], &old_texts(diagnostics));
    }
    old
}

fn old_instance_status(new: &[u8], diagnostics: &[&str]) -> Vec<u8> {
    with_field(new, &[2, 4, 6], &old_texts(diagnostics))
}

fn old_attempt(new: &[u8], reason: &str) -> Vec<u8> {
    use datamodel::codec::{put_len_field, put_varint_field, zigzag};
    let mut failure = vec![];
    put_len_field(&mut failure, 1, reason.as_bytes());
    put_varint_field(&mut failure, 2, zigzag(5000));
    with_field(new, &[10], &failure)
}

/// The payload after every step of its entity type whose field it holds.
fn stepped(entity_type: EntityType, old: &[u8]) -> Result<Vec<u8>, Miss> {
    let mut payload = old.to_vec();
    let steps = crate::steps::STEPS.iter();
    for step in steps.filter(|step| step.entity_type == entity_type as u32) {
        match field::replace(&payload, step.path, &step.leaf) {
            Ok(new) => payload = new,
            Err(Miss::Absent) => {}
            Err(miss) => return Err(miss),
        }
    }
    Ok(payload)
}

#[test]
fn the_steps_read_the_payloads_of_the_release_before_them() {
    use EntityType::{AcmeIssuanceAttempt, InstanceStatus, NodeReportedStatus};
    let statuses = [
        (
            every_failure(),
            STATUS_OF_EVERY_FAILURE,
            EVERY_FAILURE,
            "containerd 2.3.7, runc 1.5.3",
            &["route"][..],
        ),
        (
            one_failure(),
            STATUS_OF_ONE_FAILURE,
            IMAGE_FAILURE,
            "containerd 2.3.7",
            &[],
        ),
        (no_failure(), STATUS_OF_NO_FAILURE, &[], "", &[]),
    ];
    for (new, written, failures, runtimes, diagnostics) in statuses {
        let old = bytes_of(written);
        assert_eq!(
            old_status(&new.encoded(), failures, runtimes, diagnostics),
            old
        );
        assert_eq!(stepped(NodeReportedStatus, &old), Ok(new.encoded()));
    }
    assert_eq!(bytes_of(STATUS_OF_NO_FAILURE), no_failure().encoded());

    let (new, old) = (instance_status().encoded(), bytes_of(INSTANCE_STATUS));
    assert_eq!(old_instance_status(&new, &["a", "b"]), old);
    assert_eq!(stepped(InstanceStatus, &old), Ok(new));

    let new = attempt(AcmeFailureReason::DeadlineExceeded).encoded();
    let old = bytes_of(FAILED_ATTEMPT);
    assert_eq!(old_attempt(&new, "the attempt passed its deadline"), old);
    assert_eq!(stepped(AcmeIssuanceAttempt, &old), Ok(new));
}

#[test]
fn a_text_of_a_failure_is_the_value_of_its_whole_text_or_unknown() {
    use AcmeFailureReason::*;
    let texts = [
        ("no route claims the hostname", HostnameUnclaimed),
        (
            "the challenge method or publisher changed",
            PublisherChanged,
        ),
        (
            "the routes of the hostname state another method",
            PublisherChanged,
        ),
        ("the attempt passed its deadline", DeadlineExceeded),
        ("the initiator disconnected", InitiatorDisconnected),
        ("the initiator holds no order for this attempt", OrderLost),
        ("the attempt passed its deadline.", Unknown),
        ("urn:ietf:params:acme:error:rateLimited", Unknown),
    ];
    let step = &crate::steps::STEPS[5];
    assert_eq!(step.name, "acme-failure-reason");
    for (text, reason) in texts {
        let old = old_attempt(&attempt(Unknown).encoded(), text);
        assert_eq!(
            field::replace(&old, step.path, &step.leaf),
            Ok(attempt(reason).encoded()),
            "{text}"
        );
        let failure = Entity::decode(EntityType::AcmeIssuanceAttempt as u32, &old).is_err();
        assert!(failure, "{text}");
        let unknown = step.unknown.unwrap();
        assert_eq!(unknown(&old_attempt(&[], text)[2..]), reason == Unknown);
    }
    let new = attempt(OrderRefused).encoded();
    assert_eq!(
        field::replace(&new, step.path, &step.leaf),
        Err(Miss::Form("not a failure with the text of its reason"))
    );

    let step = &crate::steps::STEPS[1];
    assert_eq!(step.name, "node-status-failures");
    let failures = |proxy| ReconcileFailures {
        proxy: Some(proxy),
        ..ReconcileFailures::default()
    };
    let none = RuntimeVersions::default;
    for (text, proxy) in [
        ("the proxy crashed", ProxyFailure::Crashed),
        (
            "the image of the proxy could not be prepared",
            ProxyFailure::ImageFailed,
        ),
        ("the proxy crashed: exit status 2", ProxyFailure::Unknown),
        ("", ProxyFailure::Unknown),
    ] {
        let new = node_status(failures(proxy), none()).encoded();
        let old = old_status(&new, &[(2, text)], "", &[]);
        assert_eq!(
            field::replace(&old, step.path, &step.leaf),
            Ok(new),
            "{text}"
        );
    }
    let new = every_failure().encoded();
    let twice = old_status(&new, &[(1, "a"), (1, "b")], "", &[]);
    assert_eq!(
        field::replace(&twice, step.path, &step.leaf),
        Err(Miss::Form("two failures of one part"))
    );
    let other = old_status(&new, &[(6, "a")], "", &[]);
    assert_eq!(
        field::replace(&other, step.path, &step.leaf),
        Err(Miss::Form("a failure of no part of a node"))
    );
    assert_eq!(
        field::replace(&new, step.path, &step.leaf),
        Err(Miss::Form("not a list of failures of a part and a text"))
    );
}

#[test]
fn a_line_of_runtimes_is_the_version_of_each_or_no_line_of_the_old_form() {
    let step = &crate::steps::STEPS[2];
    assert_eq!(step.name, "node-status-runtime-versions");
    let record = |containerd: Option<&str>, runc: Option<&str>| {
        let runtimes = RuntimeVersions {
            containerd: containerd.and_then(version),
            runc: runc.and_then(version),
        };
        node_status(ReconcileFailures::default(), runtimes).encoded()
    };
    let new = record(Some("2.3.7"), Some("1.5.3"));
    let stepped = |line: &str| {
        let old = old_status(&new, &[], line, &[]);
        field::replace(&old, step.path, &step.leaf)
    };
    assert_eq!(stepped("containerd 2.3.7, runc 1.5.3"), Ok(new.clone()));
    assert_eq!(stepped("containerd 2.3.7"), Ok(record(Some("2.3.7"), None)));
    assert_eq!(stepped("runc 1.5.3"), Ok(record(None, Some("1.5.3"))));
    let line = || Miss::Form("not the line of the versions of containerd and runc");
    for old in [
        "runc 1.5.3, containerd 2.3.7",
        "containerd 2.3.7, runc 1.5.3, crun 1.0",
        "containerd",
        "2.3.7",
    ] {
        assert_eq!(stepped(old), Err(line()), "{old}");
    }
    let outside = || Miss::Form("a version outside the form of a software version");
    for old in [
        "containerd 2.3/7",
        "containerd ",
        "runc  1.5.3",
        "containerd 2.3.7,runc 1.5.3",
    ] {
        assert_eq!(stepped(old), Err(outside()), "{old}");
    }
    assert_eq!(field::replace(&new, step.path, &step.leaf), Err(line()));
}

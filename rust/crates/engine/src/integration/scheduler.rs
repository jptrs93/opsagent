use super::*;
use crate::tests::deployment;
use InstanceTarget::*;

fn bootstrap(b: &mut OpenBlock<'_>, host: Node) -> Result<()> {
    b.operate(header(), |_| {
        Ok(vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(host.into()),
            Mutation::Create(allow_nodes().into()),
        ])
    })?;
    Ok(())
}

pub(super) fn report(group: u32, mutations: Vec<Mutation>) -> Operation {
    let mut request = op(mutations);
    request.header = EventHeader {
        author_kind: AuthorKind::Node,
        author: 1,
        session: None,
        author_time: 1,
        operation_group_id: group,
    };
    request
}

pub(super) fn status(id: u64, version: u32, state: RunningStatus) -> Mutation {
    let entity = InstanceStatus {
        instance_id: id,
        updated_at: i64::from(version),
        preparer: None,
        runner: Some(RunnerStatus {
            status: state,
            running_pid: None,
            running_artifact: String::new(),
            number_of_restarts: 0,
            last_restart_at: None,
            network_diagnostics: vec![],
            exit_code: None,
            crash_reason: None,
            devices: vec![],
        }),
    }
    .into();
    if version == 1 {
        Mutation::Create(entity)
    } else {
        Mutation::Update { entity, version }
    }
}

fn restart(rollover: bool) -> Mutation {
    let mut d = deployment(2, 1, 1);
    d.scheduling.restart_generation = 1;
    if rollover {
        let DeploymentSpecWorkload::ContainerSpec(c) = &mut d.spec.workload;
        c.upgrade_strategy = ContainerUpgradeStrategy::Rollover;
    }
    Mutation::Update {
        entity: d.into(),
        version: 2,
    }
}

#[test]
fn recreate_finishes_and_replaces_in_one_primary_event_before_the_next_operation() -> Result<()> {
    let (file, mut e) = File::create("recreate");
    let mut b = e.begin(1, 100)?;
    bootstrap(&mut b, node())?;
    b.submit(
        op(vec![Mutation::Create(deployment(0, 1, 1).into())]),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().require::<Instance>(2)?.state, RunServing);
    b.submit(op(vec![restart(false)]), |_, _| Ok(()))?;
    assert_eq!(b.view().require::<Instance>(2)?.state, Terminate);
    assert_eq!(b.next_id(INSTANCE), 3);

    let stopped = report(
        submission::INSTANCE_STATUSES,
        vec![status(2, 1, RunningStatus::Stopped)],
    );
    let headers = b.submit(stopped, |_, _| Ok(()))?;
    assert_eq!(headers.len(), 1);
    let old = b.latest::<Instance>(2)?.unwrap();
    assert_eq!(old.value.unwrap().ending, Some(InstanceEnding::Confirmed));
    let new = b.latest::<Instance>(3)?.unwrap();
    assert_eq!(old.metadata.acceptance, new.metadata.acceptance);
    assert_eq!(new.value.unwrap().deployment.version, PositiveU32(2));
    b.submit(
        report(
            submission::INSTANCE_STATUSES,
            vec![status(3, 1, RunningStatus::Running)],
        ),
        |_, _| Ok(()),
    )?;

    let block = b.commit(&mut Log::default())?;
    let events = &block.core.as_ref().unwrap().events;
    assert_eq!(events.len(), 6);
    for idx in [2, 4, 5] {
        assert_eq!(
            events[idx].header,
            EventHeader {
                author_kind: AuthorKind::Node,
                author: 1,
                session: None,
                author_time: 100,
                operation_group_id: 0,
            }
        );
        assert!(events[idx].signature.is_none());
    }
    assert_eq!(events[5].mutations.len(), 2);
    let history = e.history::<Instance>(2)?;
    drop(e);
    let mut recovered = file.reopen();
    recovered.replay(&block)?;
    assert_eq!(recovered.history::<Instance>(2)?, history);
    assert_eq!(recovered.indexes().laws.deployments.serving[&(2, 0)], 3);
    Ok(())
}

pub(super) fn rollover(e: &mut Engine) -> Result<()> {
    let mut b = e.begin(1, 100)?;
    bootstrap(&mut b, node())?;
    b.submit(
        op(vec![Mutation::Create(deployment(0, 1, 1).into())]),
        |_, _| Ok(()),
    )?;
    b.submit(op(vec![restart(true)]), |_, _| Ok(()))?;
    assert_eq!(b.view().require::<Instance>(3)?.state, RunStandby);
    // Only the last report in this operation can trigger promotion.
    b.submit(
        report(
            submission::INSTANCE_STATUSES,
            vec![
                status(3, 1, RunningStatus::Running),
                status(3, 2, RunningStatus::Starting),
            ],
        ),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().require::<Instance>(2)?.state, RunServing);
    assert_eq!(b.view().require::<Instance>(3)?.state, RunStandby);
    b.submit(
        report(
            submission::INSTANCE_STATUSES,
            vec![status(3, 3, RunningStatus::Running)],
        ),
        |_, _| Ok(()),
    )?;
    b.record_applied(1, 0)?;
    b.sweep_draining()?;
    assert_eq!(b.view().require::<Instance>(2)?.state, RunDraining);
    assert_eq!(b.view().require::<Instance>(3)?.state, RunServing);
    b.commit(&mut Log::default())?;
    Ok(())
}

#[test]
fn draining_waits_for_published_routes_and_connected_nodes() -> Result<()> {
    let (_file, mut e) = File::create("drain-routes");
    rollover(&mut e)?;
    {
        let mut b = e.begin(1, 101)?;
        b.sweep_draining()?;
        assert!(b.is_empty());
    }
    e.routes_published(&[1, 2], &[]);
    let mut b = e.begin(1, 102)?;
    b.record_applied(2, 0)?;
    b.record_applied(1, 1)?;
    assert!(b.is_empty());
    b.forget_node(2)?;
    assert_eq!(b.view().require::<Instance>(2)?.state, Terminate);
    b.commit(&mut Log::default())?;
    assert!(e.indexes().laws.deployments.draining.is_empty());
    Ok(())
}

#[test]
fn adopted_drain_waits_from_primary_start_and_sweeps_do_not_reset_its_deadline() -> Result<()> {
    let (file, mut e) = File::create("drain-boot");
    rollover(&mut e)?;
    e.close()?;
    let mut e = file.reopen();
    e.start_primary(1, 1, 50_000)?;
    let mut b = e.begin(1, 79_999)?;
    b.schedule_all()?;
    b.record_applied(1, 1)?;
    assert!(b.is_empty());
    drop(b);
    let mut b = e.begin(1, 80_000)?;
    b.sweep_draining()?;
    assert_eq!(b.view().require::<Instance>(2)?.state, Terminate);
    b.commit(&mut Log::default())?;
    Ok(())
}

fn capacity(memory_mb: u64, cpus: u32) -> Node {
    let mut host = node();
    host.reported.capacity = Some(NodeCapacity {
        memory_bytes: PositiveU64(memory_mb << 20),
        disk_bytes: PositiveU64(1 << 30),
        cpu_count: PositiveU32(cpus),
        devices: vec![],
    });
    host
}

fn reserved(id: u64, name: &str) -> Deployment {
    let mut d = deployment(id, 1, 1);
    d.name = NonEmptyString(name.into());
    let DeploymentSpecWorkload::ContainerSpec(c) = &mut d.spec.workload;
    c.runtime.resources = Some(ContainerResources {
        memory_bytes: Some(PositiveU64(512 << 20)),
        cpu_millis: Some(PositiveU32(600)),
        cpu_limit_millis: None,
        devices: vec![],
    });
    d
}

#[test]
fn capacity_and_finalization_wake_pending_deployments_in_id_order() -> Result<()> {
    let (file, mut e) = File::create("capacity");
    let mut b = e.begin(1, 100)?;
    bootstrap(&mut b, capacity(1024, 1))?;
    b.operate(header(), |_| {
        Ok(vec![
            Mutation::Create(reserved(3, "b").into()),
            Mutation::Create(reserved(2, "a").into()),
        ])
    })?;
    assert_eq!(b.view().require::<Instance>(2)?.deployment.deployment_id, 2);
    assert_eq!(
        b.view().require::<Instance>(3)?.pending_resource,
        Some(PendingResource::Memory)
    );
    b.commit(&mut Log::default())?;
    e.close()?;
    let mut e = file.reopen();
    e.start_primary(1, 1, 110)?;
    let mut b = e.begin(1, 110)?;
    b.submit(
        report(
            submission::NODE_REPORT,
            vec![Mutation::Update {
                entity: capacity(2048, 1).into(),
                version: 2,
            }],
        ),
        |_, _| Ok(()),
    )?;
    assert_eq!(
        b.view().require::<Instance>(3)?.pending_resource,
        Some(PendingResource::Cpu)
    );
    b.submit(
        op(vec![Mutation::Delete {
            entity_type: EntityType::Deployment,
            id: 2,
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().require::<Instance>(2)?.state, Terminate);
    assert_eq!(b.view().require::<Instance>(3)?.state, Pending);
    b.submit(
        report(
            submission::INSTANCE_STATUSES,
            vec![status(2, 1, RunningStatus::NoDeployment)],
        ),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().require::<Instance>(3)?.state, RunServing);
    b.commit(&mut Log::default())?;
    let index = &e.indexes().laws.deployments;
    assert!(index.pending.is_empty());
    assert_eq!(index.placed.len(), 1);
    Ok(())
}

#[test]
fn failed_internal_write_aborts_block_and_releases_all_claims() -> Result<()> {
    let (_file, mut e) = File::create("scheduler-abort");
    let mut b = e.begin(1, 100)?;
    bootstrap(&mut b, node())?;
    let last = Instance {
        id: u64::MAX - 1,
        node_id: 1,
        instance_ordinal: 0,
        deployment: DeploymentRef {
            deployment_id: 2,
            version: PositiveU32(1),
        },
        state: RunServing,
        pending_resource: None,
        ending: None,
    };
    b.operate(header(), |_| {
        Ok(vec![
            Mutation::Create(deployment(2, 1, 1).into()),
            Mutation::Create(last.into()),
        ])
    })?;
    let mut d = deployment(0, 1, 1);
    d.name = NonEmptyString("overflow".into());
    assert!(matches!(
        b.submit(op(vec![Mutation::Create(d.into())]), |_, _| Ok(())),
        Err(Error::Invalid("ID space exhausted"))
    ));
    let mut log = Log::default();
    assert!(matches!(b.commit(&mut log), Err(Error::BlockAborted)));
    assert!(log.blocks.is_empty());
    let b = e.begin(1, 101)?;
    assert_eq!(b.next_id(INSTANCE), 2);
    assert_eq!(b.view().pins().len(), 0);
    Ok(())
}

#[test]
fn a_drain_with_no_changed_routes_can_end_in_the_next_block() -> Result<()> {
    let (_file, mut e) = File::create("no-routes");
    rollover(&mut e)?;
    assert_eq!(e.next_wakeup(), Some(30_100));
    e.routes_published(&[], &[]);
    assert_eq!(e.next_wakeup(), Some(100));
    e.wake(101)?;
    assert_eq!(e.next_wakeup(), None);
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<Instance>(2)?.unwrap().value.unwrap().state, Terminate);
    e.routes_published(&[], &[]);
    assert_eq!(e.next_wakeup(), None);
    Ok(())
}

#[test]
fn a_pending_rollover_reserves_nothing_and_is_retired_when_superseded() -> Result<()> {
    let (_file, mut e) = File::create("rollover-gpu");
    let mut b = e.begin(1, 100)?;
    let mut host = capacity(4096, 4);
    host.reported
        .capacity
        .as_mut()
        .unwrap()
        .devices
        .push(NodeDevice {
            kind: DeviceKind::NvidiaGpu,
            id: NonEmptyString("gpu-0".into()),
            model: NonEmptyString("device".into()),
            memory_bytes: None,
        });
    bootstrap(&mut b, host)?;
    let mut d = reserved(2, "gpu");
    let DeploymentSpecWorkload::ContainerSpec(c) = &mut d.spec.workload;
    c.upgrade_strategy = ContainerUpgradeStrategy::Rollover;
    c.runtime
        .resources
        .as_mut()
        .unwrap()
        .devices
        .push(DeviceRequest {
            kind: DeviceKind::NvidiaGpu,
            count: PositiveU32(1),
        });
    b.operate(header(), |_| Ok(vec![Mutation::Create(d.clone().into())]))?;
    d.scheduling.restart_generation = 1;
    b.submit(
        op(vec![Mutation::Update {
            entity: d.clone().into(),
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    assert_eq!(
        b.view().require::<Instance>(3)?.pending_resource,
        Some(PendingResource::NvidiaGpu)
    );
    assert_eq!(b.view().laws().deployments.reservations(1).count(), 1);
    let DeploymentSpecWorkload::ContainerSpec(c) = &mut d.spec.workload;
    c.runtime.resources.as_mut().unwrap().devices.clear();
    b.submit(
        op(vec![Mutation::Update {
            entity: d.into(),
            version: 3,
        }]),
        |_, _| Ok(()),
    )?;
    assert_eq!(
        b.view().require::<Instance>(3)?.ending,
        Some(InstanceEnding::NeverPlaced)
    );
    assert_eq!(b.view().require::<Instance>(4)?.state, RunStandby);
    b.submit(
        report(
            submission::INSTANCE_STATUSES,
            vec![status(2, 1, RunningStatus::Stopped)],
        ),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().require::<Instance>(4)?.state, RunServing);
    assert_eq!(b.view().require::<Instance>(2)?.state, RunDraining);
    b.commit(&mut Log::default())?;
    Ok(())
}

#[test]
fn eviction_finalizes_placements_even_after_deployment_deletion() -> Result<()> {
    let (_file, mut e) = File::create("scheduler-eviction");
    let mut b = e.begin(1, 100)?;
    bootstrap(&mut b, node())?;
    let mut worker = node();
    worker.id = 7;
    worker.operator.roles = vec![NodeRole::Secondary];
    worker.operator.name = Label("worker".into());
    worker.reported.identifier = "worker".into();
    b.operate(header(), |_| {
        Ok(vec![
            Mutation::Create(worker.clone().into()),
            Mutation::Create(deployment(2, 1, 7).into()),
        ])
    })?;
    b.submit(
        op(vec![Mutation::Delete {
            entity_type: EntityType::Deployment,
            id: 2,
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().require::<Instance>(2)?.state, Terminate);
    let chunk = |id, archive| LogChunk {
        id, node_id: 7, deployment_id: 2, day: 12, level: 1, seq: id as i64,
        min_time: 0, max_time: 1, row_count: ChunkRows(1), size_bytes: ChunkBytes(20), sha256: [0;32],
        location: ChunkLocation { local: true, archive }
    };
    b.operate(header(), |_| Ok(vec![
        status(2, 1, RunningStatus::Running),
        Mutation::Create(SecretKeyslot {
            id:1, smk_version: PositiveU32(1), wrapped_smk: NonEmptyBytes(vec![1]), nonce: NonEmptyBytes(vec![2]),
            wrapping: SecretKeyslotWrapping::MachineKey(MachineKey {node_id:7}),
        }.into()),
        Mutation::Create(chunk(1,None).into()),
        Mutation::Create(chunk(2,Some(ChunkLocationArchive::S3Archive(S3Archive {}))).into()),
    ]))?;
    worker.status = NodeLifecycleStatus::MemberEvicted;
    b.submit(
        op(vec![Mutation::Update {
            entity: worker.into(),
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    assert_eq!(
        b.view().require::<Instance>(2)?.ending,
        Some(InstanceEnding::NodeEvicted)
    );
    assert!(!b.exists(SECRET_KEYSLOT,1));
    assert!(!b.exists(LOG_CHUNK,1));
    let location = b.view().require::<LogChunk>(2)?.location;
    assert!(!location.local && location.archive.is_some());
    assert!(b.view().require::<InstanceStatus>(2)?.runner.is_none());
    assert!(!b.view().require::<NodeObservedStatus>(7)?.is_connected);
    b.commit(&mut Log::default())?;
    assert!(e.indexes().laws.deployments.placed.is_empty());
    Ok(())
}

#[test]
fn cutting_between_operations_preserves_the_authored_and_scheduled_events() -> Result<()> {
    fn walk(name: &str, cut: bool) -> Result<Vec<datamodel::block::WriteEvent>> {
        let (_file, mut e) = File::create(name);
        let mut log = Log::default();
        let mut b = e.begin(1, 100)?;
        bootstrap(&mut b, node())?;
        b.submit(
            op(vec![Mutation::Create(deployment(0, 1, 1).into())]),
            |_, _| Ok(()),
        )?;
        if cut {
            b.commit(&mut log)?;
            b = e.begin(1, 100)?;
        }
        b.submit(op(vec![restart(false)]), |_, _| Ok(()))?;
        if cut {
            b.commit(&mut log)?;
            b = e.begin(1, 100)?;
        }
        b.submit(
            report(
                submission::INSTANCE_STATUSES,
                vec![status(2, 1, RunningStatus::Stopped)],
            ),
            |_, _| Ok(()),
        )?;
        b.commit(&mut log)?;
        Ok(log
            .blocks
            .into_iter()
            .flat_map(|block| block.core.unwrap().events)
            .collect())
    }
    assert_eq!(walk("cut", true)?, walk("uncut", false)?);
    Ok(())
}

#[test]
fn catch_up_preserves_recorded_history_and_startup_reconciles_once() -> Result<()> {
    let (file, mut e) = File::create("startup-schedule");
    let mut b = e.begin(1, 100)?;
    bootstrap(&mut b, node())?;
    // A log produced before automatic scheduling was introduced.
    let delta = b.prepare_changes([Mutation::Create(deployment(2, 1, 1).into())])?;
    b.stage(header(), None, delta, crate::validation::validate_proposal)?;
    let block = b.commit(&mut Log::default())?;
    drop(e);

    let mut recovered = file.reopen();
    recovered.catch_up([&block])?;
    assert!(recovered.latest::<Instance>(2)?.is_none());
    recovered.start_primary(1, 1, 200)?;
    let mut b = recovered.begin(2, 201)?;
    b.schedule_all()?;
    assert_eq!(b.view().require::<Instance>(2)?.state, RunServing);
    b.schedule_all()?;
    let scheduled = b.commit(&mut Log::default())?;
    assert_eq!(scheduled.core.unwrap().events.len(), 1);
    assert_eq!(recovered.history::<Instance>(2)?.len(), 1);
    Ok(())
}

use super::*;
use crate::tests::deployment;
use InstanceTarget::*;

fn bootstrap(b: &mut WriteContext<'_>) -> Result<()> {
    fixture(
        b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(crate::tests::source(&[1]).into()),
        ],
    )
}

pub(super) fn report(operation_id: u32, mutations: Vec<Mutation>) -> Operation {
    let mut request = op(mutations);
    request.header = EventHeader {
        author_kind: AuthorKind::Node,
        author: 1,
        session: None,
        author_time: 1,
        nonce: Some(datamodel::protocols::ProposedWrite::fresh_nonce()),
        operation_id,
    };
    request
}

pub(super) fn status(id: u64, version: u32, state: RunningStatus) -> Mutation {
    let entity = InstanceStatus::from(datamodel::entities::reported::LogicalInstanceStatus {
        instance_id: id,
        updated_at: i64::from(version),
        preparer: None,
        runner: Some(RunnerStatus {
            status: state,
            running_pid: None,
            running_artifact: None,
            number_of_restarts: 0,
            last_restart_at: None,
            exit_code: None,
            crash_reason: None,
            devices: vec![],
        }),
    })
    .into();
    if version == 1 {
        Mutation::Create(entity)
    } else {
        Mutation::Update { entity, version }
    }
}

fn restart(rollover: bool) -> Mutation {
    let mut d = deployment(2, 1, 1);
    d.unredacted.scheduling.restart_generation = 1;
    if rollover {
        let c = d.unredacted.spec.as_container_mut();
        c.upgrade_strategy = ContainerSpecUpgradeStrategy::Rollover(Rollover {
            readiness_signal: None,
        });
    }
    Mutation::Update {
        entity: d.into(),
        version: 2,
    }
}

#[test]
fn rotating_a_secret_and_repinning_a_deployment_schedules_after_both_changes() -> Result<()> {
    let (_file, mut e) = File::create("secret-repin");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    fixture_keys(&mut b, 1)?;
    let mut secret = Secret::from(LogicalSecret {
        id: 0,
        space_id: Some(SpaceNumber(1)),
        purpose: None,
        ingress_hostname: None,
        sealed: None,
    });
    let values = std::cell::Cell::new(0);
    let seal = |_, _: &mut Secret| {
        values.set(values.get() + 1);
        Ok(CustodialSealed {
            encrypted_value: NonEmptyBytes(vec![values.get()]),
            ..crate::tests::content(Some(SpaceNumber(1)))
        })
    };
    let mut create = op(vec![
        Mutation::Create(secret.clone().into()),
        Mutation::Create(secret_placement(0, Some(SpaceNumber(1)), "token").into()),
    ]);
    create.header.operation_id = submission::SECRET_VALUE;
    b.submit_value(create, |_, _| Ok(()), seal)?;
    let pinned = |id, version| {
        let mut d = deployment(id, 1, 1);
        d.unredacted.dependencies.secrets.push(SecretRef {
            secret_id: 1,
            version: PositiveU32(version),
        });
        let spec = d.redacted.spec.as_container_mut();
        spec.container.runtime.env_vars.insert(
            EnvKey("TOKEN".into()),
            ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index: 0 }),
        );
        d
    };
    b.submit(op(vec![Mutation::Create(pinned(0, 1).into())]), |_, _| {
        Ok(())
    })?;
    assert_eq!(b.view().require::<Instance>(2)?.state, RunServing);
    b.submit(
        op(vec![Mutation::Update {
            entity: secret_placement(1, Some(SpaceNumber(1)), "renamed").into(),
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().require::<Deployment>(2)?, pinned(2, 1));
    assert_eq!(b.view().require::<Instance>(2)?.state, RunServing);
    secret.unredacted.id = 1;
    let mut rotate = op(vec![
        Mutation::Update {
            entity: secret.into(),
            version: 2,
        },
        Mutation::Update {
            entity: pinned(2, 2).into(),
            version: 2,
        },
    ]);
    rotate.header.operation_id = submission::SECRET_VALUE;
    b.submit_value(rotate, |_, _| Ok(()), seal)?;
    assert_eq!(b.view().require::<Instance>(2)?.state, Terminate);
    let events = b.commit(&mut Log::default())?.writes;
    let [rotation, scheduled] = events.last_chunk().unwrap();
    assert_eq!(rotation.header.operation_id, submission::SECRET_VALUE);
    assert_eq!(rotation.mutations.len(), 2);
    assert_eq!(scheduled.mutations[0].header.entity_type, INSTANCE);
    Ok(())
}

#[test]
fn recreate_finishes_and_replaces_in_one_primary_event_before_the_next_operation() -> Result<()> {
    let (file, mut e) = File::create("recreate");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    b.submit(
        op(vec![Mutation::Create(deployment(0, 1, 1).into())]).at(100),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().require::<Instance>(2)?.state, RunServing);
    b.submit(op(vec![restart(false)]).at(100), |_, _| Ok(()))?;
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
    let events = &block.writes;
    assert_eq!(events.len(), 8);
    for idx in [5, 7] {
        assert_eq!(
            events[idx].header.operation_id,
            submission::INSTANCE_STATUSES
        );
    }
    for idx in [2, 4, 6] {
        assert_eq!(
            events[idx].header,
            EventHeader {
                author_kind: AuthorKind::ControlPrincipal,
                author: 2,
                session: None,
                author_time: 100,
                nonce: None,
                operation_id: crate::operations::system::SCHEDULE_INSTANCES,
            }
        );
        assert!(events[idx].signature.is_none());
    }
    assert_eq!(events[6].mutations.len(), 2);
    let history = e.history::<Instance>(2)?;
    drop(e);
    let mut recovered = file.reopen();
    recovered.replay(&block)?;
    assert_eq!(recovered.history::<Instance>(2)?, history);
    assert_eq!(recovered.indexes().laws.deployments.serving[&(2, 0)], 3);
    Ok(())
}

pub(super) fn rollover(e: &mut Engine) -> Result<()> {
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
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
    b.sweep_draining()?;
    assert_eq!(b.view().require::<Instance>(2)?.state, RunDraining);
    assert_eq!(b.view().require::<Instance>(3)?.state, RunServing);
    b.commit(&mut Log::default())?;
    Ok(())
}

#[test]
fn unreleased_drain_waits_until_its_original_deadline() -> Result<()> {
    let (_file, mut e) = File::create("drain-routes");
    rollover(&mut e)?;
    e.wake(30_099)?;
    assert!(!e.has_pending_writes());
    e.wake(30_100)?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Instance>(2)?.unwrap().value.unwrap().state,
        Terminate
    );
    Ok(())
}

#[test]
fn startup_terminates_an_inherited_drain_before_its_original_deadline() -> Result<()> {
    let (file, mut e) = File::create("drain-boot");
    rollover(&mut e)?;
    e.close()?;
    let mut e = file.reopen();
    e.start_primary(1, 1, 101)?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Instance>(2)?.unwrap().value.unwrap().state,
        Terminate
    );
    assert_eq!(e.next_wakeup(), None);
    Ok(())
}

#[test]
fn startup_keeps_an_unready_replacement_on_standby() -> Result<()> {
    let (file, mut e) = File::create("standby-boot");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    b.submit(
        op(vec![Mutation::Create(deployment(0, 1, 1).into())]),
        |_, _| Ok(()),
    )?;
    b.submit(op(vec![restart(true)]), |_, _| Ok(()))?;
    b.commit(&mut Log::default())?;
    e.close()?;
    let mut e = file.reopen();
    e.start_primary(1, 1, 101)?;
    assert!(!e.has_pending_writes());
    assert_eq!(
        e.latest::<Instance>(2)?.unwrap().value.unwrap().state,
        RunServing
    );
    assert_eq!(
        e.latest::<Instance>(3)?.unwrap().value.unwrap().state,
        RunStandby
    );
    Ok(())
}

fn capacity(memory_mb: u64, cpus: u32) -> Node {
    let mut host = stored_node();
    host.unredacted.reported.capacity = Some(NodeCapacity {
        memory_bytes: PositiveU64(memory_mb << 20),
        disk_bytes: PositiveU64(1 << 30),
        cpu_count: PositiveU32(cpus),
        devices: vec![],
    });
    host
}

fn reserved(id: u64, name: &str) -> Deployment {
    let mut d = deployment(id, 1, 1);
    d.unredacted.name = DeploymentName(name.into());
    let c = d.unredacted.spec.as_container_mut();
    c.container.runtime.resources = Some(ContainerResources {
        memory_bytes: Some(PositiveU64(512 << 20)),
        cpu_millis: Some(PositiveU32(600)),
        cpu_limit_millis: None,
        devices: vec![],
    });
    d
}

#[test]
fn reversed_deployment_updates_compete_in_one_scheduler_pass() -> Result<()> {
    let (_file, mut e) = File::create("batch-order");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    fixture(
        &mut b,
        vec![Mutation::Update {
            entity: capacity(1024, 1).into(),
            version: 2,
        }],
    )?;
    let stopped = |name| {
        let mut d = reserved(0, name);
        d.unredacted.scheduling.running = false;
        Mutation::Create(d.into())
    };
    b.submit(op(vec![stopped("a"), stopped("b")]), |_, _| Ok(()))?;
    b.commit(&mut Log::default())?;

    let start = |id, name| Mutation::Update {
        entity: reserved(id, name).into(),
        version: 2,
    };
    let changes = vec![start(3, "b"), start(2, "a")];
    let proposal = op(changes);
    let submitted = proposal.header.clone();
    let accepted = e.submit_fixture(101, proposal, |_, _| Ok(()))?;
    assert_eq!(accepted.len(), 2);
    let block = e.commit(&mut Log::default())?.unwrap();
    let events = block.writes;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].header, submitted);
    assert_eq!(events[1].header.author_kind, AuthorKind::ControlPrincipal);
    assert_eq!(events[1].mutations.len(), 2);
    let first = e.latest::<Instance>(2)?.unwrap().value.unwrap();
    let second = e.latest::<Instance>(3)?.unwrap().value.unwrap();
    assert_eq!(
        (first.deployment.deployment_id, first.state),
        (2, RunServing)
    );
    assert_eq!(
        (second.deployment.deployment_id, second.state),
        (3, Pending)
    );
    Ok(())
}

#[test]
fn capacity_and_finalization_wake_pending_deployments_in_id_order() -> Result<()> {
    let (file, mut e) = File::create("capacity");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    fixture(
        &mut b,
        vec![Mutation::Update {
            entity: capacity(1024, 1).into(),
            version: 2,
        }],
    )?;
    fixture(
        &mut b,
        vec![
            Mutation::Create(reserved(3, "b").into()),
            Mutation::Create(reserved(2, "a").into()),
        ],
    )?;
    b.schedule_all()?;
    assert_eq!(b.view().require::<Instance>(2)?.deployment.deployment_id, 2);
    assert_eq!(
        b.view().require::<Instance>(3)?.pending_resource,
        Some(PendingResource::Memory)
    );
    b.commit(&mut Log::default())?;
    e.close()?;
    let mut e = file.reopen();
    e.start_primary(1, 1, 110)?;
    let mut b = e.open_block(1, 110)?;
    b.submit(
        report(
            submission::NODE_REPORT,
            vec![Mutation::Update {
                entity: capacity(2048, 1).into(),
                version: 3,
            }],
        )
        .at(110),
        |_, _| Ok(()),
    )?;
    assert_eq!(
        b.view().require::<Instance>(3)?.pending_resource,
        Some(PendingResource::Cpu)
    );
    let mut stopped = reserved(2, "a");
    stopped.unredacted.scheduling.running = false;
    b.submit(
        op(vec![Mutation::Update {
            entity: stopped.into(),
            version: 2,
        }])
        .at(110),
        |_, _| Ok(()),
    )?;
    b.submit(
        op(vec![Mutation::Delete {
            entity_type: EntityType::Deployment,
            id: 2,
            version: 3,
        }])
        .at(110),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().require::<Instance>(2)?.state, Terminate);
    assert_eq!(b.view().require::<Instance>(3)?.state, Pending);
    b.submit(
        report(
            submission::INSTANCE_STATUSES,
            vec![status(2, 1, RunningStatus::NoDeployment)],
        )
        .at(110),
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
    e.write(100, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(crate::tests::source(&[1]).into()),
                Mutation::Create(deployment(2, 1, 1).into()),
                Mutation::Create(last.into()),
            ],
        )
    })?;
    let mut d = deployment(0, 1, 1);
    d.unredacted.name = DeploymentName("overflow".into());
    assert!(matches!(
        e.submit_fixture(101,op(vec![Mutation::Create(d.into())]), |_, _| Ok(())),
        Err(Error::Operator(cause)) if matches!(*cause, Error::Exhausted("ID space exhausted"))
    ));
    let mut log = Log::default();
    assert!(!e.has_pending_writes());
    assert!(e.commit(&mut log)?.is_none());
    assert!(log.blocks.is_empty());
    e.write(102, |w| {
        assert_eq!(w.next_id(INSTANCE), 2);
        assert_eq!(w.view().pins().len(), 0);
        Ok(())
    })?;
    Ok(())
}

#[test]
fn a_drain_with_no_changed_routes_can_end_in_the_next_block() -> Result<()> {
    let (_file, mut e) = File::create("no-routes");
    rollover(&mut e)?;
    assert_eq!(e.next_wakeup(), Some(30_100));
    e.wake_with_releases(101, [2])?;
    assert_eq!(e.next_wakeup(), None);
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Instance>(2)?.unwrap().value.unwrap().state,
        Terminate
    );
    assert!(e.scheduler.as_ref().unwrap().released.is_empty());
    assert_eq!(e.next_wakeup(), None);
    Ok(())
}

#[test]
fn a_pending_rollover_reserves_nothing_and_is_retired_when_superseded() -> Result<()> {
    let (_file, mut e) = File::create("rollover-memory");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    fixture(
        &mut b,
        vec![Mutation::Update {
            entity: capacity(1200, 4).into(),
            version: 2,
        }],
    )?;
    let mut d = reserved(0, "large");
    let c = d.unredacted.spec.as_container_mut();
    c.upgrade_strategy = ContainerSpecUpgradeStrategy::Rollover(Rollover {
        readiness_signal: None,
    });
    b.submit(op(vec![Mutation::Create(d.clone().into())]), |_, _| Ok(()))?;
    d.unredacted.id = 2;
    d.unredacted.scheduling.restart_generation = 1;
    b.submit(
        op(vec![Mutation::Update {
            entity: d.clone().into(),
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    assert_eq!(
        b.view().require::<Instance>(3)?.pending_resource,
        Some(PendingResource::Memory)
    );
    assert_eq!(b.view().laws().deployments.reservations(1).count(), 1);
    let c = d.unredacted.spec.as_container_mut();
    c.container.runtime.resources.as_mut().unwrap().memory_bytes = Some(PositiveU64(128 << 20));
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

fn secondary() -> Node {
    let mut worker = node();
    worker.unredacted.id = 7;
    worker.unredacted.signing_key = cluster::node_key(&cluster::pair(7));
    worker.unredacted.capabilities = NodeCapabilities::of(true);
    worker.unredacted.operator.name = Label("worker".into());
    worker.unredacted.reported.tls_key_fingerprint = [7; 32];
    worker.unredacted.reported.wg_public_key = [2; 32];
    worker
}

#[test]
fn eviction_waits_for_the_whole_proposal_and_skips_rejected_writes() -> Result<()> {
    let (_file, mut e) = File::create("batch-evict");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    let mut worker = secondary();
    fixture(&mut b, vec![Mutation::Create(worker.clone().into())])?;
    b.submit(
        op(vec![Mutation::Create(deployment(0, 1, 7).into())]),
        |_, _| Ok(()),
    )?;
    let mut stopped = deployment(2, 1, 7);
    stopped.unredacted.scheduling.running = false;
    b.submit(
        op(vec![Mutation::Update {
            entity: stopped.into(),
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    b.commit(&mut Log::default())?;

    worker.unredacted.status = NodeLifecycleStatus::MemberEvicted;
    let evict = Mutation::Update {
        entity: worker.into(),
        version: 2,
    };
    // The node still has a deployment. No cleanup may have been staged.
    assert!(matches!(
        e.submit_fixture(101, op(vec![evict.clone()]), |_, _| Ok(())),
        Err(Error::Referenced {
            series: NODE,
            id: 7,
            ..
        })
    ));
    assert!(!e.has_pending_writes());
    assert_eq!(e.next_wakeup(), None);

    let delete = Mutation::Delete {
        entity_type: EntityType::Deployment,
        id: 2,
        version: 3,
    };
    e.submit_fixture(102, op(vec![evict, delete]), |_, _| Ok(()))?;
    let block = e.commit(&mut Log::default())?.unwrap();
    assert_eq!(block.writes.len(), 3);
    assert_eq!(block.writes[0].mutations.len(), 2);
    assert!(block.writes[1].touches_reported());
    assert!(block.writes[2].touches_core());
    let instance = e.latest::<Instance>(2)?.unwrap();
    assert_eq!(instance.metadata.authorship.version, PositiveU32(3));
    assert_eq!(
        instance.value.unwrap().ending,
        Some(InstanceEnding::NodeEvicted)
    );
    Ok(())
}

#[test]
fn eviction_finalizes_placements_even_after_deployment_deletion() -> Result<()> {
    let (_file, mut e) = File::create("scheduler-eviction");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    let mut worker = secondary();
    fixture(
        &mut b,
        vec![
            Mutation::Create(worker.clone().into()),
            Mutation::Create(deployment(2, 1, 7).into()),
        ],
    )?;
    b.schedule_all()?;
    let mut stopped = deployment(2, 1, 7);
    stopped.unredacted.scheduling.running = false;
    b.submit(
        op(vec![Mutation::Update {
            entity: stopped.into(),
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    b.submit(
        op(vec![Mutation::Delete {
            entity_type: EntityType::Deployment,
            id: 2,
            version: 3,
        }]),
        |_, _| Ok(()),
    )?;
    assert_eq!(b.view().require::<Instance>(2)?.state, Terminate);
    let chunk = |id, archive| {
        LogChunk::from(datamodel::entities::reported::LogicalLogChunk {
            id,
            node_id: 7,
            deployment_id: 2,
            day: 12,
            level: 1,
            seq: id as i64,
            min_time: 0,
            max_time: 1,
            row_count: ChunkRows(1),
            size_bytes: ChunkBytes(20),
            sha256: [0; 32],
            location: ChunkLocation {
                local: true,
                archive,
            },
        })
    };
    fixture(
        &mut b,
        vec![
            status(2, 1, RunningStatus::Running),
            Mutation::Create(chunk(1, None).into()),
            Mutation::Create(
                chunk(
                    2,
                    Some(ChunkArchive {
                        settings_version: PositiveU32(1),
                    }),
                )
                .into(),
            ),
        ],
    )?;
    worker.unredacted.status = NodeLifecycleStatus::MemberEvicted;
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
    assert!(!b.exists(LOG_CHUNK, 1));
    let location = b.view().require::<LogChunk>(2)?.redacted.location;
    assert!(!location.local && location.archive.is_some());
    assert!(
        b.view()
            .require::<InstanceStatus>(2)?
            .unredacted
            .runner
            .is_none()
    );
    assert!(
        !b.view()
            .require::<NodeObservedStatus>(7)?
            .unredacted
            .is_connected
    );
    b.commit(&mut Log::default())?;
    assert!(e.indexes().laws.deployments.placed.is_empty());
    Ok(())
}

#[test]
fn cutting_between_operations_preserves_the_authored_and_scheduled_events() -> Result<()> {
    fn walk(name: &str, cut: bool) -> Result<Vec<datamodel::block::WriteEvent>> {
        let (_file, mut e) = File::create(name);
        let mut log = Log::default();
        let mut b = e.open_block(1, 100)?;
        bootstrap(&mut b)?;
        b.submit(
            op(vec![Mutation::Create(deployment(0, 1, 1).into())]),
            |_, _| Ok(()),
        )?;
        if cut {
            b.commit(&mut log)?;
            b = e.open_block(1, 100)?;
        }
        b.submit(op(vec![restart(false)]), |_, _| Ok(()))?;
        if cut {
            b.commit(&mut log)?;
            b = e.open_block(1, 100)?;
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
            .flat_map(|block| block.writes)
            // The two runs construct independent proposals.
            .map(|mut event| {
                event.header.nonce = event.header.nonce.map(|_| [0; 8]);
                event
            })
            .collect())
    }
    assert_eq!(walk("cut", true)?, walk("uncut", false)?);
    Ok(())
}

#[test]
fn catch_up_preserves_recorded_history_and_startup_reconciles_once() -> Result<()> {
    let cluster::Cluster {
        file,
        engine: mut e,
        mut log,
        ..
    } = cluster::default_cluster("startup-schedule");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    // A log produced before automatic scheduling was introduced.
    let delta = b.prepare_changes([Mutation::Create(deployment(2, 1, 1).into())])?;
    let authored = EventHeader {
        author_time: 100,
        ..header()
    };
    b.apply(authored, None, delta)?;
    b.commit(&mut log)?;
    drop(e);

    let mut recovered = file.reopen();
    recovered.catch_up(&log.blocks)?;
    assert!(recovered.latest::<Instance>(2)?.is_none());
    recovered.start_primary(1, 1, 200)?;
    let mut b = recovered.open_block(1, 201)?;
    b.schedule_all()?;
    assert_eq!(b.view().require::<Instance>(2)?.state, RunServing);
    b.schedule_all()?;
    let scheduled = b.commit(&mut Log::default())?;
    assert_eq!(scheduled.writes.len(), 1);
    assert_eq!(recovered.history::<Instance>(2)?.len(), 1);
    Ok(())
}

#[test]
fn dynamic_placement_checks_storage_capacity_and_reassigns_after_eviction() -> Result<()> {
    let (_file, mut e) = File::create("dynamic-worker");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    let mut worker = secondary();
    worker.unredacted.reported.capacity = capacity(2048, 4).unredacted.reported.capacity;
    fixture(&mut b, vec![Mutation::Create(worker.clone().into())])?;
    let mut d = reserved(0, "dynamic");
    d.unredacted.scheduling.placement =
        SchedulingPlacement::DynamicScheduling(DynamicScheduling {});
    let create = |d: &Deployment| op(vec![Mutation::Create(d.clone().into())]);
    assert!(
        matches!(b.submit(create(&d), |_,_| Ok(())), Err(Error::Law(l)) if l == &law::DEPLOYMENT_DYNAMIC_STORAGE)
    );
    let mut config = LogicalDeployment::try_from(d).unwrap();
    config
        .spec
        .as_container_mut()
        .container
        .runtime
        .default_volume = ContainerRuntimeDefaultVolume::NoVolume(NoVolume {});
    b.submit(create(&config.into()), |_, _| Ok(()))?;
    let i = b.view().require::<Instance>(2)?;
    assert_eq!((i.node_id, i.state), (7, RunServing));
    fixture(
        &mut b,
        vec![Mutation::Update {
            entity: capacity(2048, 4).into(),
            version: 2,
        }],
    )?;
    worker.unredacted.status = NodeLifecycleStatus::MemberEvicted;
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
    let next = b.view().require::<Instance>(3)?;
    assert_eq!((next.node_id, next.state), (1, RunServing));
    assert_eq!(i.deployment, next.deployment);
    Ok(())
}

#[test]
fn a_dynamic_listener_reserves_only_the_selected_host() -> Result<()> {
    let (_file, mut e) = File::create("dynamic-listener");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    fixture(&mut b, vec![Mutation::Create(secondary().into())])?;
    let listener = |name: &str, node| {
        let mut d = LogicalDeployment::try_from(deployment(0, 1, node)).unwrap();
        d.name = DeploymentName(name.into());
        let c = d.spec.as_container_mut();
        c.networking.port_forwarding.push(PortForward {
            protocol: PortForwardProtocol::Tcp,
            host_port: Port(8443),
            container_port: Port(5000),
            ip_filter: vec![],
        });
        if node == 0 {
            c.container.runtime.default_volume =
                ContainerRuntimeDefaultVolume::NoVolume(NoVolume {});
            d.scheduling.placement = SchedulingPlacement::DynamicScheduling(DynamicScheduling {});
        }
        op(vec![Mutation::Create(Deployment::from(d).into())])
    };
    b.submit(listener("first", 0), |_, _| Ok(()))?;
    assert_eq!(b.view().require::<Instance>(2)?.node_id, 1);
    assert!(
        matches!(b.submit(listener("clash",1), |_,_| Ok(())), Err(Error::Law(l)) if l == &law::DEPLOYMENT_HOST_PORT_FORWARDED_ONCE)
    );
    b.submit(listener("second", 0), |_, _| Ok(()))?;
    assert_eq!(b.view().require::<Instance>(3)?.node_id, 7);
    Ok(())
}

#[test]
fn a_new_exact_dependency_requires_a_live_virtual_target() -> Result<()> {
    let (_file, mut e) = File::create("declared-peer");
    let mut b = e.open_block(1, 100)?;
    bootstrap(&mut b)?;
    let mut d = deployment(0, 1, 1);
    d.unredacted
        .spec
        .as_container_mut()
        .networking
        .connects_to
        .push(NetworkingConfigConnectsTo::DeploymentTarget(
            DeploymentTarget { deployment_id: 42 },
        ));
    assert!(matches!(
        b.submit(op(vec![Mutation::Create(d.into())]), |_, _| Ok(())),
        Err(Error::Missing {
            series: DEPLOYMENT,
            id: 42
        })
    ));
    assert_eq!(b.next_id(DEPLOYMENT), 2);
    Ok(())
}

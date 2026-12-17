use super::*;
use crate::{operations::system, verifier::CoreVerifier};
use Mutation::*;
use datamodel::{
    block::{StreamHead, WriteEvent},
    operation_id::client::ENTITY_WRITES,
    wire::{CoreEvent, CoreStreamFrame},
};

fn frame(seq: u64, previous: u64, writes: Vec<(u32, Vec<Mutation>)>) -> CoreStreamFrame {
    CoreStreamFrame {
        block_seq: seq,
        time: 23,
        epoch: 1,
        signature: vec![],
        reported_head_hash: [0; 32],
        core_head: StreamHead {
            write_seq: previous + writes.len() as u64,
            hash: [0; 32],
            state_root: [0; 32],
        },
        events: writes
            .into_iter()
            .map(|(operation_id, changes)| {
                CoreEvent::from_full(&WriteEvent {
                    header: EventHeader {
                        operation_id,
                        ..header()
                    },
                    mutations: changes.into_iter().map(Into::into).collect(),
                    signature: None,
                })
            })
            .collect(),
    }
}

#[test]
fn committed_blocks_replay_without_private_payloads() -> Result<()> {
    let (_file, mut e) = File::create("verify-replay");
    e.provision_defaults(10)?;
    e.bootstrap_cluster(10, node(), true, |_, _| {
        Ok(SecretSealed::PrimarySealed(PrimarySealed {
            master_key_version: PositiveU32(1),
            nonce: NonEmptyBytes(vec![4]),
            ciphertext: NonEmptyBytes(vec![5]),
        }))
    })?;
    e.provision_settings(10, config())?;
    let mut log = Log::default();
    e.commit(&mut log)?;
    e.submit_fixture(
        11,
        op(vec![Create(crate::tests::deployment(0, 1, 1).into())]),
        |_, _| Ok(()),
    )?;
    e.commit(&mut log)?;
    let mut v = CoreVerifier::default();
    for b in &log.blocks {
        v.apply(&CoreStreamFrame::from_block(b))?;
    }
    assert_eq!(log.blocks.len(), 2);
    Ok(())
}

#[test]
fn check_final_proposal_and_roll_back_the_entire_frame() -> Result<()> {
    let mut v = CoreVerifier::default();
    let initial = frame(
        1,
        0,
        vec![(
            system::BOOTSTRAP_CLUSTER,
            vec![
                Create(space(1, "global").into()),
                Create(space(2, "a").into()),
                Create(space(3, "b").into()),
            ],
        )],
    );
    v.apply(&initial)?;
    let swap = vec![rename(2, "b", 2), rename(3, "a", 2)];
    let bad = frame(
        2,
        1,
        vec![
            (ENTITY_WRITES, swap.clone()),
            (ENTITY_WRITES, vec![rename(3, "b", 3)]),
        ],
    );
    assert!(v.apply(&bad).is_err());
    // The same swap across separate writes leaves a duplicate after the first write.
    assert!(
        v.apply(&frame(
            2,
            1,
            vec![
                (ENTITY_WRITES, vec![rename(2, "b", 2)]),
                (ENTITY_WRITES, vec![rename(3, "a", 2)])
            ]
        ))
        .is_err()
    );
    v.apply(&frame(2, 1, vec![(ENTITY_WRITES, swap)]))?;
    let delete = Delete {
        entity_type: EntityType::Space,
        id: 3,
        version: 3,
    };
    v.apply(&frame(3, 2, vec![(ENTITY_WRITES, vec![delete])]))?;
    for mutation in [
        Create(space(3, "c").into()),
        rename(3, "c", 4),
        rename(2, "c", 4),
    ] {
        assert!(
            v.apply(&frame(4, 3, vec![(ENTITY_WRITES, vec![mutation])]))
                .is_err()
        );
    }
    v.apply(&frame(
        4,
        3,
        vec![(ENTITY_WRITES, vec![Create(space(4, "a").into())])],
    ))
}

#[test]
fn rejects_mismatched_frames_operations_and_disclosures() -> Result<()> {
    let mut v = CoreVerifier::default();
    let first = frame(
        1,
        0,
        vec![(system::BOOTSTRAP_CLUSTER, vec![Create(node().into())])],
    );
    for n in 0..8 {
        let mut bad = first.clone();
        let event = &mut bad.events[0];
        let m = &mut event.mutations[0];
        match n {
            0 => bad.block_seq += 1,
            1 => bad.core_head.write_seq += 1,
            2 => event.header.operation_id = ENTITY_WRITES,
            3 => m.header.entity_id += 1,
            4 => m.header.source_id = 1,
            5 => m.commitments.clear(),
            6 => m.unredacted = None,
            _ => m.header.version = 2,
        }
        assert!(v.apply(&bad).is_err(), "case {n}");
    }
    v.apply(&first)?;
    let mut empty = frame(2, 1, vec![]);
    empty.core_head.hash[0] = 1;
    assert!(v.apply(&empty).is_err());
    v.apply(&frame(2, 1, vec![]))
}

#[test]
fn instance_keeps_its_version_dependencies_until_finalized() -> Result<()> {
    let mut v = CoreVerifier::default();
    let file = PlainValue::from(LogicalPlainValue {
        id: 1,
        space_id: SpaceNumber(1),
        key: FileName("file".into()),
        directory_id: None,
        value: "hidden".into(),
    });
    v.apply(&frame(
        1,
        0,
        vec![
            (
                system::BOOTSTRAP_CLUSTER,
                vec![Create(node().into()), Create(space(1, "global").into())],
            ),
            (ENTITY_WRITES, vec![Create(file.into())]),
        ],
    ))?;
    let mut d = crate::tests::deployment(2, 1, 1);
    for version in [2, 1] {
        d.unredacted.dependencies.plain_values = vec![PlainValueRef {
            plain_value_id: 1,
            version: PositiveU32(version),
        }];
        let result = v.apply(&frame(
            2,
            2,
            vec![(ENTITY_WRITES, vec![Create(d.clone().into())])],
        ));
        if version == 2 {
            assert!(result.is_err());
        } else {
            result?;
        }
    }
    let mut i = Instance {
        id: 2,
        node_id: 1,
        instance_ordinal: 0,
        state: InstanceTarget::RunServing,
        deployment: DeploymentRef {
            deployment_id: 2,
            version: PositiveU32(1),
        },
        pending_resource: None,
        ending: None,
    };
    let schedule = |i: Instance| {
        frame(
            3,
            3,
            vec![(system::SCHEDULE_INSTANCES, vec![Create(i.into())])],
        )
    };
    assert!(
        v.apply(&schedule(Instance {
            node_id: 2,
            ..i.clone()
        }))
        .is_err()
    );
    v.apply(&schedule(i.clone()))?;
    d.unredacted.dependencies.plain_values.clear();
    v.apply(&frame(
        4,
        4,
        vec![(
            ENTITY_WRITES,
            vec![Update {
                entity: d.into(),
                version: 2,
            }],
        )],
    ))?;
    let delete = Delete {
        entity_type: EntityType::PlainValue,
        id: 1,
        version: 2,
    };
    assert!(
        v.apply(&frame(5, 5, vec![(ENTITY_WRITES, vec![delete.clone()])]))
            .is_err()
    );
    i.state = InstanceTarget::Terminate;
    let stop = Update {
        entity: i.clone().into(),
        version: 2,
    };
    i.state = InstanceTarget::Finalized;
    i.ending = Some(InstanceEnding::Confirmed);
    v.apply(&frame(
        5,
        5,
        vec![
            (
                system::SCHEDULE_INSTANCES,
                vec![
                    stop,
                    Update {
                        entity: i.into(),
                        version: 3,
                    },
                ],
            ),
            (ENTITY_WRITES, vec![delete]),
        ],
    ))
}

#[test]
fn a_move_must_rewrite_all_referrers_and_preserve_unrelated_fields() -> Result<()> {
    let mut v = CoreVerifier::default();
    let mut file = PlainValue::from(LogicalPlainValue {
        id: 1,
        space_id: SpaceNumber(1),
        directory_id: None,
        key: FileName("value".into()),
        value: "data".into(),
    });
    let mut d = crate::tests::deployment(2, 2, 1);
    d.unredacted.dependencies.plain_values.push(PlainValueRef {
        plain_value_id: 1,
        version: PositiveU32(1),
    });
    v.apply(&frame(
        1,
        0,
        vec![
            (
                system::BOOTSTRAP_CLUSTER,
                vec![
                    Create(node().into()),
                    Create(space(1, "global").into()),
                    Create(space(2, "apps").into()),
                ],
            ),
            (ENTITY_WRITES, vec![Create(file.clone().into())]),
            (ENTITY_WRITES, vec![Create(d.clone().into())]),
        ],
    ))?;
    file.unredacted.id = 2;
    file.unredacted.space_id = SpaceNumber(2);
    d.unredacted.dependencies.plain_values[0].plain_value_id = 2;
    let valid = frame(
        2,
        3,
        vec![(
            datamodel::operation_id::client::PLAIN_VALUE_MOVE,
            vec![
                Clone {
                    entity: file.into(),
                    source_id: 1,
                },
                Update {
                    entity: d.into(),
                    version: 2,
                },
                Delete {
                    entity_type: EntityType::PlainValue,
                    id: 1,
                    version: 2,
                },
            ],
        )],
    );
    let mut missing = valid.clone();
    missing.events[0].mutations.remove(1);
    assert!(v.apply(&missing).is_err());
    for index in [0, 1] {
        let mut altered = valid.clone();
        altered.events[0].mutations[index].commitments[0][0] ^= 1;
        assert!(v.apply(&altered).is_err());
    }
    v.apply(&valid)
}

#[test]
fn ingress_and_forward_share_the_node_port_namespace() -> Result<()> {
    let mut v = CoreVerifier::default();
    let app = crate::tests::deployment(2, 1, 1);
    let mut other = crate::tests::deployment(3, 1, 1);
    other.unredacted.name = DeploymentName("api".into());
    let route = Ingress {
        id: 1,
        hostname: Hostname("example.org".into()),
        listen: vec![],
        config: IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
            host_port: Some(Port(8443)),
            target: IngressTarget {
                deployment_id: 2,
                container_port: Port(8000),
            },
        }),
    };
    v.apply(&frame(
        1,
        0,
        vec![
            (
                system::BOOTSTRAP_CLUSTER,
                vec![Create(node().into()), Create(space(1, "global").into())],
            ),
            (
                ENTITY_WRITES,
                vec![Create(app.into()), Create(other.clone().into())],
            ),
            (ENTITY_WRITES, vec![Create(route.into())]),
        ],
    ))?;
    other
        .unredacted
        .spec
        .as_container_mut()
        .networking
        .port_forwarding
        .push(PortForward {
            protocol: PortForwardProtocol::Tcp,
            host_port: Port(8443),
            container_port: Port(5000),
            ip_filter: vec![],
        });
    let forward = Update {
        entity: other.into(),
        version: 2,
    };
    assert!(
        v.apply(&frame(2, 3, vec![(ENTITY_WRITES, vec![forward.clone()])]))
            .is_err()
    );
    v.apply(&frame(
        2,
        3,
        vec![(
            ENTITY_WRITES,
            vec![
                forward,
                Delete {
                    entity_type: EntityType::Ingress,
                    id: 1,
                    version: 2,
                },
            ],
        )],
    ))
}

#[test]
fn hidden_profile_edits_are_allowed_but_a_referenced_profile_is_required() -> Result<()> {
    let mut v = CoreVerifier::default();
    let mut profile = NodeProfile::from(LogicalNodeProfile {
        id: 1,
        name: Label("dev".into()),
        ssh: None,
        sudo: None,
    });
    let mut n = node();
    n.set_profile_reference(1, 1);
    v.apply(&frame(
        1,
        0,
        vec![
            (ENTITY_WRITES, vec![Create(profile.clone().into())]),
            (system::BOOTSTRAP_CLUSTER, vec![Create(n.into())]),
        ],
    ))?;
    profile.redacted.name = Label("prod".into());
    v.apply(&frame(
        2,
        2,
        vec![(
            ENTITY_WRITES,
            vec![Update {
                entity: profile.into(),
                version: 2,
            }],
        )],
    ))?;
    let unlink = Delete {
        entity_type: EntityType::NodeProfile,
        id: 1,
        version: 3,
    };
    assert!(
        v.apply(&frame(3, 3, vec![(ENTITY_WRITES, vec![unlink.clone()])]))
            .is_err()
    );
    v.apply(&frame(
        3,
        3,
        vec![(
            ENTITY_WRITES,
            vec![
                unlink,
                Update {
                    entity: node().into(),
                    version: 2,
                },
            ],
        )],
    ))
}

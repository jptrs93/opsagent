mod entity_replay;
mod ingress;
use super::*;
use datamodel::{
    Record,
    block::AuthorKind,
    entities::reported::InstanceStatus,
    materialised::{Acceptance, Authorship, WriteMetadata},
    storage::Element,
};
use engine::{Entity, EntityChange};
use matstate::{Changes, Database, PageSize};
use std::path::PathBuf;

fn node() -> Node {
    Node::from(LogicalNode {
        signing_key: NodeSigningKey::ed25519(&[1; 32]),
        enrollment_signature: None,
        id: 1,
        status: NodeLifecycleStatus::MemberActive,

        operator: NodeOperator {
            name: Label("primary".into()),
            enrolled_time: Some(0),
        },
        reported: NodeReported {
            tls_key_fingerprint: [1; 32],
            underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                octets: [127, 0, 0, 1],
            }),
            wg_public_key: [7; 32],
            host_addresses: vec![],
            architecture: None,
            capacity: None,
            release: None,
        },
        invite: None,
        release: None,
        profile: None,
        capabilities: NodeCapabilities { containers: None },
    })
}

fn deployment(id: u64, space: u64, node: u64) -> Deployment {
    let source = ContainerSource::RemoteImage(RemoteImage {
        image: NonEmptyString("nginx".into()),
        version: Some(NonEmptyString("1".into())),
    });
    Deployment::from(LogicalDeployment {
        id,
        name: DeploymentName("web".into()),
        space_id: SpaceNumber(space),
        volume_id: None,
        scheduling: Scheduling {
            running: true,
            placement: SchedulingPlacement::DedicatedNodesScheduling(DedicatedNodesScheduling {
                nodes: vec![node],
            }),
            restart_generation: 0,
        },
        spec: DeploymentSpec::ContainerSpec(ContainerSpec {
            source_ref: SourceRef {
                source_id: 1,
                version: PositiveU32(1),
            },
            input_digest: datamodel::signing::input_digest(&source),
            artifact_sha256: Some([0xAB; 32]),
            input_signature: None,
            uses_host_mounts: false,
            service_account: None,
            networking: NetworkingConfig {
                connects_to: vec![],
                mode: NetworkingMode::Virtual,
                port_forwarding: vec![],
            },
            upgrade_strategy: ContainerSpecUpgradeStrategy::Recreate(Recreate {}),
            container: Container {
                source,
                runtime: ContainerRuntime {
                    user: None,
                    env_vars: Default::default(),
                    override_command: vec!["private!".into()],
                    override_working_dir: None,
                    default_volume: ContainerRuntimeDefaultVolume::DefaultPath(DefaultPath {}),
                    cross_deployment_mounts: vec![],
                    host_mounts: vec![],
                    asset_mounts: vec![],
                    dev_shm_size_bytes: None,
                    file_descriptor_limit: None,
                    resources: None,
                },
            },
        }),
        dependencies: Default::default(),
    })
}

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn with_source(f: &Forest, mut records: Vec<(u32, Entity)>) -> Vec<(u32, Entity)> {
    if !f.branches.contains_key(&(SOURCE, 1))
        && records.iter().any(|(_, v)| v.series() == DEPLOYMENT)
        && records.iter().all(|(_, v)| v.series() != SOURCE)
    {
        records.push((
            1,
            datamodel::entities::core::Source {
                id: 1,
                name: Label("image".into()),
                space_id: None,
                available_to: vec![SpaceNumber(1), SpaceNumber(2), SpaceNumber(3)],
                origin: SourceOrigin::SourceImage(SourceImage {
                    image: NonEmptyString("nginx".into()),
                }),
                verification: SourceVerification::PinnedInput(PinnedInput {}),
                credential: None,
            }
            .into(),
        ));
    }
    records
}

impl Fixture {
    // Use the physical store directly to supply a scheduler and reporter fixture
    // without introducing privileged test operations into the public engine.
    fn publish(&self, f: &mut Forest, records: Vec<(u32, Entity)>) -> Result<Delta> {
        self.commit(f, records, false)
    }

    fn commit(&self, f: &mut Forest, records: Vec<(u32, Entity)>, deleted: bool) -> Result<Delta> {
        let page = PageSize::new(16384).unwrap();
        let mut db = Database::open(&self.0, page, &engine::series())?;
        let records = with_source(f, records);
        let mut changed = EntityChanges::new();
        let mut w = db.begin_write();
        let mut groups = BTreeMap::new();
        for (version, v) in records {
            let (s, id) = (v.series(), v.id());
            let metadata = WriteMetadata {
                acceptance: Acceptance {
                    block_seq: 1,
                    write_seq: 1,
                    time: 1,
                },
                authorship: Authorship {
                    author_kind: AuthorKind::Node,
                    author: 1,
                    session: None,
                    version: PositiveU32(version),
                    time: 1,
                },
            };
            let row = Element {
                metadata: NonEmptyBytes(metadata.encoded()),
                value: (!deleted).then(|| NonEmptyBytes(v.encoded())),
            };
            let mut buf = vec![];
            row.encode(&mut buf);
            groups
                .entry(s)
                .or_insert_with(Vec::new)
                .push((engine::key(id, version), buf));
            changed.entry(s).or_default().insert(
                id,
                EntityChange {
                    version,
                    previous: (version > 1).then_some(version - 1),
                    deleted,
                },
            );
        }
        for (s, items) in groups {
            let adds: Vec<_> = items
                .iter()
                .map(|(k, b)| (k.as_slice(), b.as_slice()))
                .collect();
            w.apply(
                s,
                Changes {
                    adds: &adds,
                    ..Default::default()
                },
            )?;
        }
        w.commit(vec![])?;
        db.sync()?;
        drop(db);
        let e = Engine::open(&self.0, page)?;
        let delta = f.apply(&e, &changed)?;
        assert_eq!(*f, Forest::build(&e)?);
        Ok(delta)
    }
}

fn sealed() -> CustodialSealed {
    CustodialSealed {
        key_id: 1,
        encrypted_value: NonEmptyBytes(vec![9; 512]),
        wrap_hash: [1; 32],
        sealed_dek_wrap: GuardSeal {
            guard_key_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(vec![2]),
            nonce: NonEmptyBytes(vec![7; 24]),
        },
    }
}

#[test]
fn value_leaves_keep_public_metadata_and_omit_private_storage_and_secret_fields() -> Result<()> {
    let file =
        Fixture(std::env::temp_dir().join(format!("projection-values-{}.mat", std::process::id())));
    Engine::create(&file.0, PageSize::new(16384).unwrap())?.close()?;
    let mut forest = Forest::default();
    let secret = Secret::from(LogicalSecret {
        id: 1,
        space_id: None,
        purpose: Some(SystemSecretPurpose::Administrator),
        ingress_hostname: None,
        sealed: Some(sealed()),
    });
    let mut name = SecretPlacement::from(LogicalSecretPlacement {
        secret_id: 1,
        key: FileName("api-token".into()),
        space_id: None,
        directory_id: None,
    });
    let asset = Asset {
        id: 2,
        space_id: SpaceNumber(3),
        content_id: 4,
    };
    let asset_name = AssetPlacement::from(LogicalAssetPlacement {
        asset_id: 2,
        space_id: SpaceNumber(3),
        key: FileName("logo.png".into()),
        directory_id: None,
    });
    let content = AssetContent::from(LogicalAssetContent {
        id: 4,
        storage_key: NonEmptyString("private-key".into()),
        archive: None,
        state: AssetContentState::Attached(Attached {}),
        sha256: [3; 32],
        size_bytes: 2048,
    });
    file.publish(
        &mut forest,
        vec![
            (1, secret.clone().into()),
            (1, name.clone().into()),
            (1, asset.clone().into()),
            (1, asset_name.into()),
            (1, content.into()),
        ],
    )?;
    let C::SecretWrapper(s) = forest.branches[&(SECRET, 1)].core[&vec![1, 15, 1, 2, 1]].as_ref()
    else {
        panic!("missing system secret");
    };
    assert_eq!(s.value.unredacted, secret.unredacted);
    assert!(s.value.redacted.sealed.is_none());
    let C::AssetViewWrapper(a) =
        forest.branches[&(ASSET, 2)].core[&vec![2, 3, 6, 2, 2, 1]].as_ref()
    else {
        panic!("missing asset");
    };
    assert_eq!(a.value.asset, asset);
    assert_eq!(a.value.sha256, [3; 32]);
    assert_eq!(a.value.size_bytes, 2048);
    assert!(!forest.branches.contains_key(&(ASSET_CONTENT, 4)));
    assert!(
        forest.branches[&(ASSET_PLACEMENT, 2)]
            .core
            .contains_key(&vec![2, 3, 6, 2, 3])
    );

    name.redacted.key = FileName("renamed".into());
    let delta = file.publish(&mut forest, vec![(2, name.clone().into())])?;
    assert!(!delta.before.contains_key(&(SECRET, 1)));
    let C::SecretPlacementWrapper(entry) =
        forest.branches[&(SECRET_PLACEMENT, 1)].core[&vec![1, 15, 1, 3]].as_ref()
    else {
        panic!("missing system placement")
    };
    assert_eq!(entry.value, name);
    assert_eq!(entry.metadata.authorship.version.0, 2);
    Ok(())
}

#[test]
fn rebuilding_matches_incremental_pins_statuses_and_membership() -> Result<()> {
    let file = Fixture(std::env::temp_dir().join(format!("projection-{}.mat", std::process::id())));
    let page = PageSize::new(16384).unwrap();
    let e = Engine::create(&file.0, page)?;
    let mut forest = Forest::build(&e)?;
    e.close()?;
    let mut peer = node();
    peer.unredacted.id = 2;
    peer.unredacted.operator.name = Label("other".into());
    peer.unredacted.signing_key = NodeSigningKey::ed25519(&[2; 32]);
    peer.unredacted.reported.tls_key_fingerprint = [2; 32];
    peer.unredacted.reported.wg_public_key = [2; 32];
    let mut d = deployment(3, 2, 1);
    d.unredacted.dependencies.plain_values.push(PlainValueRef {
        plain_value_id: 4,
        version: PositiveU32(1),
    });
    let spec = d.redacted.spec.as_container_mut();
    spec.container.runtime.env_vars.insert(
        EnvKey("URL".into()),
        ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
            plain_value_index: 0,
        }),
    );
    let mut i = Instance {
        id: 5,
        node_id: 1,
        instance_ordinal: 0,
        state: InstanceTarget::RunServing,
        deployment: DeploymentRef {
            deployment_id: 3,
            version: PositiveU32(1),
        },
        pending_resource: None,
        ending: None,
    };
    let mut status = InstanceStatus::from(datamodel::entities::reported::LogicalInstanceStatus {
        instance_id: 5,
        updated_at: 1,
        preparer: None,
        runner: None,
    });
    let mut plain = PlainValue::from(LogicalPlainValue {
        id: 4,
        space_id: SpaceNumber(2),
        value: "first".into(),
    });
    let placement = PlainValuePlacement::from(LogicalPlainValuePlacement {
        plain_value_id: 4,
        space_id: SpaceNumber(2),
        key: FileName("url".into()),
        directory_id: None,
    });
    file.publish(
        &mut forest,
        vec![
            (1, node().into()),
            (1, peer.into()),
            (1, d.into()),
            (1, i.clone().into()),
            (1, status.clone().into()),
            (1, plain.clone().into()),
            (1, placement.into()),
        ],
    )?;
    let mut nodes = NodeForest::build(&forest);
    let mut held = nodes.snapshot(1, 1).unwrap().entries;
    assert!(held.contains_key(&vec![2, 1, 2, 5]));
    let keys = |entries: &BTreeMap<_, Option<std::sync::Arc<NodeLeaf>>>| {
        let mut keys: Vec<_> = entries
            .values()
            .filter_map(|leaf| match leaf.as_deref()? {
                NodeLeaf::Local(v) => Some((0, v.peer_node.wg_public_key)),
                NodeLeaf::Peer(v) => Some((v.node_id, v.peer_node.wg_public_key)),
                _ => None,
            })
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(keys(&held), [(0, [7; 32]), (1, [7; 32])]);
    assert!(held.contains_key(&vec![4, 2, 3, 3, 0, 1]));
    assert!(
        !nodes
            .snapshot(2, 1)
            .unwrap()
            .entries
            .contains_key(&vec![2, 1, 2, 5])
    );
    assert!(nodes.snapshot(9, 1).is_none());
    plain.redacted.value = "second".into();
    let mut next = deployment(3, 2, 1);
    next.unredacted.name = DeploymentName("renamed".into());
    let delta = file.publish(&mut forest, vec![(2, next.into()), (2, plain.into())])?;
    assert_eq!(forest.branches[&(PLAIN_VALUE, 4)].core.len(), 3);
    assert!(
        nodes.apply(&forest, &delta, [1].into_iter(), 2)[&1]
            .entries
            .is_empty()
    );
    assert_eq!(nodes, NodeForest::build(&forest));
    let NodeLeaf::Assignment(a) = held[&vec![2, 1, 2, 5]].as_deref().unwrap() else {
        panic!()
    };
    assert_eq!(a.config.unredacted.name.0, "web");
    status.unredacted.updated_at = 3;
    let delta = file.publish(&mut forest, vec![(2, status.into())])?;
    assert!(
        nodes.apply(&forest, &delta, [1].into_iter(), 3)[&1]
            .entries
            .is_empty()
    );
    assert!(
        forest.branches[&(INSTANCE_STATUS, 5)]
            .reported
            .contains_key(&vec![1, 2, 2, 3, 2, 5, 2, 2])
    );
    i.state = InstanceTarget::Finalized;
    i.ending = Some(InstanceEnding::Confirmed);
    let delta = file.publish(&mut forest, vec![(2, i.into())])?;
    assert!(!forest.branches.contains_key(&(INSTANCE_STATUS, 5)));
    assert_eq!(forest.branches[&(PLAIN_VALUE, 4)].core.len(), 2);
    let mut frames = nodes.apply(&forest, &delta, [1].into_iter(), 4);
    for (path, leaf) in frames.remove(&1).unwrap().entries {
        if leaf.is_none() {
            held.remove(&path);
        } else {
            held.insert(path, leaf);
        }
    }
    assert_eq!(
        held,
        NodeForest::build(&forest).snapshot(1, 4).unwrap().entries
    );
    let mut evicted = node();
    evicted.unredacted.status = NodeLifecycleStatus::MemberEvicted;
    let delta = file.publish(&mut forest, vec![(2, evicted.into())])?;
    assert!(nodes.apply(&forest, &delta, [1].into_iter(), 5).is_empty());
    assert!(nodes.snapshot(1, 5).is_none());
    Ok(())
}

fn apply_and_check(forest: &Forest, nodes: &mut NodeForest, delta: &Delta, seq: u64) {
    let rebuilt = NodeForest::build(forest);
    let mut expected = BTreeMap::new();
    let mut following = Vec::new();
    for n in 1..=3 {
        let Some(before) = nodes.snapshot(n, seq - 1) else {
            continue;
        };
        following.push(n);
        let Some(mut after) = rebuilt.snapshot(n, seq) else {
            continue;
        };
        after.snapshot = false;
        if before.resets == after.resets {
            after.resets = None;
        }
        for (path, old) in before.entries {
            if after.entries.get(&path) == Some(&old) {
                after.entries.remove(&path);
            } else {
                after.entries.entry(path).or_insert(None);
            }
        }
        expected.insert(n, after);
    }
    assert_eq!(
        nodes.apply(forest, delta, following.into_iter(), seq),
        expected
    );
    assert_eq!(*nodes, rebuilt);
}

#[test]
fn topology_tracks_scope_changes_shared_edges_and_independent_publishers() -> Result<()> {
    use std::sync::Arc;
    let file = Fixture(std::env::temp_dir().join(format!("topology-{}.mat", std::process::id())));
    let e = Engine::create(&file.0, PageSize::new(16384).unwrap())?;
    let mut forest = Forest::build(&e)?;
    e.close()?;
    let mut file = entity_replay::Paired::new(file);
    let host = |id| {
        let mut n = node();
        n.unredacted.id = id;
        n.unredacted.operator.name = Label(format!("host-{id}"));
        n.unredacted.signing_key = NodeSigningKey::ed25519(&[id as u8; 32]);
        n.unredacted.reported.tls_key_fingerprint = [id as u8; 32];
        n.unredacted.reported.wg_public_key = [id as u8; 32];
        n
    };
    let instance = |id, node_id, deployment_id| Instance {
        id,
        node_id,
        instance_ordinal: 0,
        state: InstanceTarget::RunServing,
        deployment: DeploymentRef {
            deployment_id,
            version: PositiveU32(1),
        },
        pending_resource: None,
        ending: None,
    };
    let policy = |id| NetworkPolicy {
        space_id: SpaceNumber(3),
        id,
        action: NetworkPolicyAction::Allow,
        source: NetworkPolicyPeer {
            target: NetworkPolicyPeerTarget::SpacePeer(SpacePeer {
                space_id: SpaceNumber(2),
            }),
        },
        destination: NetworkPolicyPeer {
            target: NetworkPolicyPeerTarget::DeploymentPeer(DeploymentPeer { deployment_id: 4 }),
        },
        ports: vec![],
    };
    let mut client = deployment(3, 2, 1);
    client
        .unredacted
        .spec
        .as_container_mut()
        .networking
        .connects_to = vec![
        NetworkingConfigConnectsTo::DeploymentTarget(DeploymentTarget { deployment_id: 4 }),
        NetworkingConfigConnectsTo::DeploymentTarget(DeploymentTarget { deployment_id: 5 }),
    ];
    let mut ingress = ingress::https(3);
    let attempt = ingress::attempt(&ingress);
    let acme = vec![7, hostname_key(&ingress.hostname.0), 2, 1];
    file.publish(
        &mut forest,
        vec![
            (1, host(1).into()),
            (1, host(2).into()),
            (1, host(3).into()),
            (1, client.into()),
            (1, deployment(4, 3, 2).into()),
            (1, deployment(5, 1, 3).into()),
            (1, ingress.clone().into()),
            (1, attempt.into()),
            (1, instance(6, 1, 3).into()),
            (1, instance(7, 2, 4).into()),
            (1, instance(8, 3, 5).into()),
        ],
    )?;
    let mut nodes = NodeForest::build(&forest);
    let first = nodes.snapshot(1, 1).unwrap();
    assert!(first.entries.contains_key(&acme));
    assert!(matches!(
        first.entries[&vec![2, 1, 7, 1]].as_deref(),
        Some(NodeLeaf::Ingress(i)) if i.version == 1 && i.ingress == ingress
    ));
    let other = nodes.snapshot(2, 1).unwrap();
    assert!(!other.entries.contains_key(&acme));
    assert!(!other.entries.contains_key(&vec![2, 1, 7, 1]));
    let unchanged = nodes.snapshot(3, 1).unwrap().entries[&vec![2, 3, 2, 8]]
        .clone()
        .unwrap();
    assert!(
        !nodes
            .snapshot(3, 1)
            .unwrap()
            .entries
            .contains_key(&vec![4, 3, 4, 2, 7])
    );
    assert!(
        !nodes
            .snapshot(1, 1)
            .unwrap()
            .entries
            .contains_key(&vec![5, 3, 4])
    );
    let delta = file.publish(
        &mut forest,
        vec![(1, policy(1).into()), (1, policy(2).into())],
    )?;
    apply_and_check(&forest, &mut nodes, &delta, 2);
    assert!(
        nodes
            .snapshot(1, 2)
            .unwrap()
            .entries
            .contains_key(&vec![5, 3, 4])
    );
    assert!(
        !nodes
            .snapshot(2, 2)
            .unwrap()
            .entries
            .contains_key(&vec![5, 2, 3])
    );
    let delta = file.commit(&mut forest, vec![(2, policy(1).into())], true)?;
    apply_and_check(&forest, &mut nodes, &delta, 3);
    assert!(
        nodes
            .snapshot(1, 3)
            .unwrap()
            .entries
            .contains_key(&vec![5, 3, 4])
    );

    // An updated host and policy redirection in one block must not send leaves
    // that are no longer visible. Check all frames against independent snapshots.
    let mut second = host(2);
    second.unredacted.reported.wg_public_key = [9; 32];
    let mut redirected = policy(2);
    redirected.destination.target = NetworkPolicyPeerTarget::SpacePeer(SpacePeer {
        space_id: SpaceNumber(1),
    });
    ingress.config = IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
        host_port: Some(Port(444)),
        target: IngressTarget {
            deployment_id: 3,
            container_port: Port(443),
        },
    });
    let delta = file.publish(
        &mut forest,
        vec![
            (2, second.clone().into()),
            (2, redirected.into()),
            (2, deployment(3, 2, 1).into()),
            (2, ingress.clone().into()),
        ],
    )?;
    apply_and_check(&forest, &mut nodes, &delta, 4);
    let one = nodes.snapshot(1, 4).unwrap();
    assert!(!one.entries.contains_key(&vec![5, 3, 4]));
    assert!(one.entries.contains_key(&vec![3, 2, 3, 1]));
    assert!(!one.entries.contains_key(&acme));
    assert!(matches!(
        one.entries[&vec![2, 1, 7, 1]].as_deref(),
        Some(NodeLeaf::Ingress(i)) if i.version == 2 && i.ingress == ingress
    ));
    let mut standby = instance(9, 1, 3);
    standby.deployment.version = PositiveU32(2);
    standby.state = InstanceTarget::RunStandby;
    let mut draining = instance(6, 1, 3);
    // The standby cannot take traffic until the atomic promotion.
    let delta = file.publish(
        &mut forest,
        vec![(2, draining.clone().into()), (1, standby.clone().into())],
    )?;
    file.assert_deployment_delta(1, 3, 2, true);
    apply_and_check(&forest, &mut nodes, &delta, 5);
    assert!(
        nodes
            .snapshot(1, 5)
            .unwrap()
            .entries
            .contains_key(&vec![4, 2, 3, 3, 0, 1])
    );
    draining.state = InstanceTarget::Finalized;
    draining.ending = Some(InstanceEnding::Confirmed);
    standby.state = InstanceTarget::RunServing;
    let delta = file.publish(
        &mut forest,
        vec![
            (3, draining.into()),
            (2, standby.into()),
            (3, ingress::https(3).into()),
        ],
    )?;
    apply_and_check(&forest, &mut nodes, &delta, 6);
    file.assert_deployment_delta(1, 3, 1, false);
    let before = nodes.snapshot(1, 6).unwrap();
    assert!(before.entries.contains_key(&vec![2, 1, 7, 1]));
    assert!(before.entries.contains_key(&acme));

    // A retarget to a stopped deployment takes effect without an instance
    // or assignment change. Only its placement can bind the selected IP.
    let mut stopped = deployment(6, 2, 3);
    stopped.unredacted.scheduling.running = false;
    stopped.unredacted.name = DeploymentName("stopped".into());
    let ip = IPv4Address {
        octets: [192, 0, 2, 5],
    };
    let mut third = host(3);
    third.unredacted.reported.host_addresses =
        vec![NodeReportedHostAddresses::IPv4Address(ip.clone())];
    let mut ingress = ingress::https(6);
    ingress.listen = vec![IngressListen {
        node: Some(IngressListenNode::SpecificNode(SpecificNode { node_id: 3 })),
        addresses: vec![IngressListenAddresses::IPv4Prefix(IPv4Prefix {
            address: ip.clone(),
            prefix_length: 32,
        })],
    }];
    let delta = file.publish(
        &mut forest,
        vec![
            (2, third.clone().into()),
            (1, stopped.into()),
            (4, ingress.clone().into()),
        ],
    )?;
    apply_and_check(&forest, &mut nodes, &delta, 7);
    let publisher = nodes.snapshot(3, 7).unwrap();
    assert!(matches!(
        publisher.entries[&vec![2, 3, 7, 1]].as_deref(),
        Some(NodeLeaf::Ingress(i)) if i.version == 4 && i.ingress == ingress
    ));
    assert!(publisher.entries.contains_key(&acme));
    let Some(NodeLeaf::Local(local)) = publisher.entries[&vec![2, 3, 4]].as_deref() else {
        panic!()
    };
    assert_eq!(
        local.ingress_publish,
        [Port(80), Port(443)].map(|port| datamodel::projections::IngressPublish {
            address: Some(datamodel::projections::IngressPublishAddress::IPv4Address(
                ip.clone()
            )),
            port,
        })
    );
    let former = nodes.snapshot(1, 7).unwrap();
    assert!(!former.entries.contains_key(&vec![2, 1, 7, 1]));
    assert!(!former.entries.contains_key(&vec![3, 2, 3, 1]));
    assert!(!former.entries.contains_key(&acme));

    second.unredacted.status = NodeLifecycleStatus::MemberEvicted;
    let delta = file.publish(&mut forest, vec![(3, second.into())])?;
    apply_and_check(&forest, &mut nodes, &delta, 8);
    assert!(
        !nodes
            .snapshot(3, 8)
            .unwrap()
            .entries
            .contains_key(&vec![4, 3, 4, 2, 7])
    );
    assert!(Arc::ptr_eq(
        &unchanged,
        nodes.snapshot(3, 8).unwrap().entries[&vec![2, 3, 2, 8]]
            .as_ref()
            .unwrap()
    ));
    let delta = file.publish(&mut forest, vec![(3, host(3).into())])?;
    apply_and_check(&forest, &mut nodes, &delta, 9);
    let offline = nodes.snapshot(3, 9).unwrap();
    assert!(!offline.entries.contains_key(&vec![2, 3, 7, 1]));
    assert!(!offline.entries.contains_key(&acme));
    let delta = file.publish(&mut forest, vec![(4, third.into())])?;
    apply_and_check(&forest, &mut nodes, &delta, 10);
    assert!(nodes.snapshot(3, 10).unwrap().entries.contains_key(&acme));
    let delta = file.commit(&mut forest, vec![(5, ingress.into())], true)?;
    apply_and_check(&forest, &mut nodes, &delta, 11);
    let after = nodes.snapshot(3, 11).unwrap();
    assert!(!after.entries.contains_key(&vec![2, 3, 7, 1]));
    assert!(!after.entries.contains_key(&acme));
    assert!(matches!(
        after.entries[&vec![2, 3, 4]].as_deref(),
        Some(NodeLeaf::Local(v)) if v.ingress_publish.is_empty()
    ));
    Ok(())
}

#[test]
fn members_receive_reset_versions_on_change_and_reconnect() -> Result<()> {
    let file =
        Fixture(std::env::temp_dir().join(format!("projection-resets-{}.mat", std::process::id())));
    Engine::create(&file.0, PageSize::new(16384).unwrap())?.close()?;
    let mut forest = Forest::default();
    let mut peer = node();
    peer.unredacted.id = 2;
    peer.unredacted.operator.name = Label("other".into());
    peer.unredacted.signing_key = NodeSigningKey::ed25519(&[3; 32]);
    peer.unredacted.reported.tls_key_fingerprint = [3; 32];
    peer.unredacted.reported.wg_public_key = [2; 32];
    file.publish(&mut forest, vec![(1, node().into()), (1, peer.into())])?;
    let mut nodes = NodeForest::build(&forest);
    assert!(nodes.snapshot(1, 1).unwrap().resets.unwrap().is_empty());
    let reset = NixStoreGeneration {
        id: 1,
        repo: NonEmptyString("org/repo".into()),
    };
    for version in 1..=2 {
        let seq = u64::from(version) + 1;
        let delta = file.publish(&mut forest, vec![(version, reset.clone().into())])?;
        let frames = nodes.apply(&forest, &delta, [1, 2].into_iter(), seq);
        let resets = frames[&1].resets.as_ref().unwrap();
        assert!(std::sync::Arc::ptr_eq(
            resets,
            frames[&2].resets.as_ref().unwrap()
        ));
        assert_eq!(
            **resets,
            [StoreReset {
                repo: reset.repo.0.clone(),
                version,
                requested_at: 1
            }]
        );
        let reopened = NodeForest::build(&forest);
        assert_eq!(frames[&1].resets, reopened.snapshot(1, seq).unwrap().resets);
    }
    let unchanged = nodes.apply(&forest, &Delta::default(), [1].into_iter(), 4);
    assert!(unchanged[&1].resets.is_none());
    Ok(())
}

#[test]
fn a_promotion_waits_for_former_viewers_only_when_the_target_disappears() -> Result<()> {
    use NetworkingMode::{Host, Virtual};
    for (from, to) in [
        (Virtual, Virtual),
        (Virtual, Host),
        (Host, Virtual),
        (Host, Host),
    ] {
        let file =
            Fixture(std::env::temp_dir().join(format!("withdrawal-{}.mat", std::process::id())));
        let e = Engine::create(&file.0, PageSize::new(16384).unwrap())?;
        let mut forest = Forest::build(&e)?;
        e.close()?;
        let mut old = Instance {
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
        let mut other = node();
        other.unredacted.id = 2;
        other.unredacted.signing_key = NodeSigningKey::ed25519(&[2; 32]);
        other.unredacted.reported.tls_key_fingerprint = [2; 32];
        other.unredacted.operator.name = Label("other".into());
        other.unredacted.reported.wg_public_key = [2; 32];
        let mut policy = NetworkPolicy {
            space_id: SpaceNumber(2),
            id: 1,
            action: NetworkPolicyAction::Allow,
            source: NetworkPolicyPeer {
                target: NetworkPolicyPeerTarget::SpacePeer(SpacePeer {
                    space_id: SpaceNumber(3),
                }),
            },
            destination: NetworkPolicyPeer {
                target: NetworkPolicyPeerTarget::DeploymentPeer(DeploymentPeer {
                    deployment_id: 2,
                }),
            },
            ports: vec![],
        };
        let mut viewer = old.clone();
        viewer.id = 4;
        viewer.node_id = 2;
        viewer.deployment.deployment_id = 3;
        let mut client = deployment(3, 3, 2);
        client
            .unredacted
            .spec
            .as_container_mut()
            .networking
            .connects_to = vec![NetworkingConfigConnectsTo::DeploymentTarget(
            DeploymentTarget { deployment_id: 2 },
        )];
        let mut web = deployment(2, 2, 1);
        web.unredacted.spec.as_container_mut().networking.mode = from;
        file.publish(
            &mut forest,
            vec![
                (1, node().into()),
                (1, other.into()),
                (1, policy.clone().into()),
                (1, web.clone().into()),
                (1, client.into()),
                (1, old.clone().into()),
                (1, viewer.into()),
            ],
        )?;
        let mut new = old.clone();
        new.id = 3;
        new.deployment.version = PositiveU32(2);
        new.state = InstanceTarget::RunStandby;
        web.unredacted.spec.as_container_mut().networking.mode = to;
        file.publish(&mut forest, vec![(2, web.into()), (1, new.clone().into())])?;
        let mut nodes = NodeForest::build(&forest);
        let path = vec![4, 2, 2, 3, 0, 1];
        assert_eq!(
            nodes.snapshot(2, 2).unwrap().entries.contains_key(&path),
            from == Virtual
        );
        // Worker 2 loses visibility in the same block as the promotion.
        policy.destination.target = NetworkPolicyPeerTarget::SpacePeer(SpacePeer {
            space_id: SpaceNumber(1),
        });
        old.state = InstanceTarget::RunDraining;
        new.state = InstanceTarget::RunServing;
        let delta = file.publish(
            &mut forest,
            vec![(2, old.into()), (2, new.into()), (2, policy.into())],
        )?;
        let mut published = nodes.publish(&forest, &delta, [1, 2].into_iter(), 3, [2].into_iter());
        assert_eq!(nodes, NodeForest::build(&forest));
        assert_eq!(
            nodes.snapshot(1, 3).unwrap().entries.contains_key(&path),
            to == Virtual
        );
        let frame: datamodel::wire::ProjectionFrame = published.frames.remove(&1).unwrap().into();
        let assignment = frame
            .entries
            .iter()
            .find(|e| e.path.elements == [2, 1, 2, 2])
            .unwrap()
            .node
            .as_ref()
            .unwrap();
        let decoded =
            datamodel::projections::Assignment::decode_leaf(assignment.key, &assignment.leaf)?;
        assert_eq!(decoded.instance_id, 2);
        assert_eq!(decoded.instance.state, InstanceTarget::RunDraining);
        assert_eq!(
            decoded
                .config
                .unredacted
                .spec
                .as_container()
                .networking
                .mode,
            from
        );
        if from == Virtual {
            let lost: datamodel::wire::ProjectionFrame =
                published.frames.remove(&2).unwrap().into();
            let removed = lost
                .entries
                .iter()
                .find(|e| e.path.elements == path)
                .unwrap();
            assert!(removed.removed && removed.node.is_none());
        }
        if from == Virtual && to == Host {
            assert_eq!(published.withdrawals[&2], [1, 2]);
        } else {
            assert!(published.withdrawals.is_empty());
        }
    }
    Ok(())
}

#[test]
fn only_assigned_members_receive_profile_edits() -> Result<()> {
    let file = Fixture(
        std::env::temp_dir().join(format!("projection-profiles-{}.mat", std::process::id())),
    );
    Engine::create(&file.0, PageSize::new(16384).unwrap())?.close()?;
    let mut forest = Forest::default();
    let mut one = node();
    one.set_profile_reference(5, 1);
    let mut other = node();
    other.unredacted.id = 2;
    other.unredacted.operator.name = Label("other".into());
    other.unredacted.signing_key = NodeSigningKey::ed25519(&[3; 32]);
    other.unredacted.reported.tls_key_fingerprint = [3; 32];
    other.unredacted.reported.wg_public_key = [2; 32];
    let mut profile = NodeProfile::from(LogicalNodeProfile {
        id: 5,
        name: Label("operators".into()),
        ssh: None,
        sudo: Some(Sudo {
            passwordless_users: vec![NonEmptyString("deploy".into())],
        }),
    });
    file.publish(
        &mut forest,
        vec![
            (1, one.clone().into()),
            (1, other.into()),
            (1, profile.clone().into()),
        ],
    )?;
    let mut nodes = NodeForest::build(&forest);
    let path = vec![2, 1, 6];
    assert!(nodes.snapshot(1, 1).unwrap().entries.contains_key(&path));
    assert!(!nodes.snapshot(2, 1).unwrap().entries.contains_key(&path));
    profile.redacted.sudo = None;
    one.set_profile_reference(5, 2);
    let delta = file.publish(
        &mut forest,
        vec![(2, profile.clone().into()), (2, one.clone().into())],
    )?;
    let frames = nodes.apply(&forest, &delta, [1, 2].into_iter(), 2);
    let Some(NodeLeaf::Profile(item)) = frames[&1].entries[&path].as_deref() else {
        panic!("missing profile update")
    };
    assert_eq!(item.profile, profile);
    assert_eq!(item.version, 2);
    assert!(frames[&2].entries.is_empty());
    one.set_profile(None);
    let delta = file.publish(&mut forest, vec![(3, one.into())])?;
    apply_and_check(&forest, &mut nodes, &delta, 3);
    assert!(!nodes.snapshot(1, 3).unwrap().entries.contains_key(&path));
    Ok(())
}

fn founding_write() -> ControlWrite {
    use datamodel::control::{
        ControlPrincipal, SignatureScheme, SigningKey, VerificationLevel, VerificationPolicy,
        WrappingKey, WrappingRecipient, WrappingScheme, WriteTrust,
    };
    let key = |seed: u8| SigningKey {
        scheme: SignatureScheme::Ed25519,
        public_key: vec![seed; 32],
    };
    let recipient = |id, scheme, public_key| WrappingRecipient {
        id,
        wrapping_key: WrappingKey { scheme, public_key },
    };
    let founding = control::Founding {
        bundle: RootBundle {
            signers: vec![ControlPrincipal {
                id: 1,
                keys: datamodel::control::ParticipantKeys::signing(key(9)),
            }],
            threshold: 1,
            custody: recipient(1, WrappingScheme::HpkeX25519, vec![7; 32]),
            guard: recipient(2, WrappingScheme::MlKem768X25519, vec![8; 1216]),
        },
        leader: datamodel::control::ParticipantKeys::member(key(1), [1; 32]),
        standbys: vec![datamodel::control::ParticipantKeys::member(key(2), [2; 32])],
        leader_entitlement: None,
        verification: VerificationPolicy {
            write_trust: WriteTrust::VerifiedWrites,
            leader_projections: true,
            worker_minimum: VerificationLevel::Projection,
        },
        nonce: [3; 32],
    };
    ControlWrite {
        changes: founding.changes(),
        signatures: vec![],
    }
}

#[test]
fn viewer_node_access_follows_principals_and_placement_policies() -> Result<()> {
    use datamodel::control::WriteTrust;
    let file = Fixture(
        std::env::temp_dir().join(format!("projection-control-{}.mat", std::process::id())),
    );
    let page = PageSize::new(16384).unwrap();
    Engine::create(&file.0, page)?.close()?;
    let mut forest = Forest::default();
    let write = founding_write();
    let founded = control::genesis(&write.changes, &[])?;
    let member = |id: u64| {
        let mut n = node();
        n.unredacted.id = id;
        n.unredacted.capabilities = NodeCapabilities::of(id != 1);
        n.unredacted.signing_key = NodeSigningKey::ed25519(&[id as u8; 32]);
        n.unredacted.operator.name = Label(format!("node-{id}"));
        n.unredacted.reported.tls_key_fingerprint = [id as u8; 32];
        n.unredacted.reported.wg_public_key = [id as u8 + 100; 32];
        n
    };
    let user = |id| {
        User::from(LogicalUser {
            id,
            web_authn_id: vec![id as u8],
            status: UserStatus::Active,
            invite: None,
        })
    };
    let session = |id| {
        datamodel::entities::reported::UserSession::from(
            datamodel::entities::reported::LogicalUserSession {
                user_key_id: None,
                id,
                session_id: NonEmptyString(format!("session-{id}")),
                user_id: id,
                lifetime: 100,
                status: datamodel::entities::reported::UserSessionStatus::Active,
                requesting_address: String::new(),
                user_agent: String::new(),
                token_hash: None,
            },
        )
    };
    let admin = engine::builtin::cluster_admin();
    let grant = ClusterGrant {
        id: 1,
        name: None,
        disabled: false,
        builtin: ClusterGrantBuiltin::None,
        subjects: ClusterGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![1] }),
        terms: ClusterGrantTerms {
            grant: ClusterGrantTermsGrant::ClusterGrantTemplateId(admin.id),
        },
    };
    let recovery = ClusterGrant {
        id: 2,
        name: None,
        disabled: false,
        builtin: ClusterGrantBuiltin::None,
        subjects: ClusterGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![2] }),
        terms: ClusterGrantTerms {
            grant: ClusterGrantTermsGrant::ClusterRules(ClusterRules {
                rules: vec![ClusterRule {
                    effect: ClusterRuleEffect::AuthzAllow(AuthzAllow {
                        delegation_allowed: false,
                    }),
                    kind: ClusterRuleKind::AuthzSpaceAdministrationRule(
                        AuthzSpaceAdministrationRule {
                            permissions: vec![AuthzSpaceAdministrationPermission::Recover],
                        },
                    ),
                }],
            }),
        },
    };
    let space = Space {
        id: SpaceNumber(1),
        name: Label("default".into()),
    };
    let allow = NodeAccessPolicy {
        id: 1,
        name: Name("allow".into()),
        disabled: false,
        builtin: NodeAccessBuiltin::None,
        nodes: NodeAccessPolicyNodes::AllNodes(AllNodes { excluding: vec![] }),
        rule: NodeAccessRule {
            effect: NodeAccessEffect::Allow,
            selector: NodeAccessSelector {
                permissions: NodeAccessSelectorPermissions::AllNodePermissions(
                    AllNodePermissions { excluding: vec![] },
                ),
                spaces: NodeAccessSelectorSpaces::AuthzAllSpaces(AuthzAllSpaces {}),
            },
        },
    };
    let space_admin = engine::builtin::space_admin();
    let space_grant = SpaceGrant {
        id: 1,
        space_id: SpaceNumber(1),
        name: None,
        disabled: false,
        subjects: SpaceGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![1] }),
        terms: SpaceGrantTerms {
            grant: SpaceGrantTermsGrant::SpaceTemplateBinding(SpaceTemplateBinding {
                template_id: space_admin.id,
                deployments: None,
                service_accounts: None,
                sources: None,
            }),
        },
    };
    let mut deny = allow.clone();
    deny.id = 2;
    deny.name = Name("deny".into());
    deny.nodes = NodeAccessPolicyNodes::ExactNodes(ExactNodes { nodes: vec![2] });
    deny.rule.effect = NodeAccessEffect::Deny;
    file.publish(
        &mut forest,
        vec![
            (1, write.into()),
            (1, user(1).into()),
            (
                1,
                UserProfile::from(LogicalUserProfile {
                    user_id: 1,
                    name: None,
                    email: None,
                })
                .into(),
            ),
            (1, user(2).into()),
            (
                1,
                UserProfile::from(LogicalUserProfile {
                    user_id: 2,
                    name: None,
                    email: None,
                })
                .into(),
            ),
            (1, session(1).into()),
            (1, session(2).into()),
            (1, recovery.into()),
            (1, admin.into()),
            (1, grant.into()),
            (1, space_admin.into()),
            (1, space_grant.into()),
            (1, space.into()),
            (1, allow.into()),
            (1, deny.into()),
            (1, member(1).into()),
            (1, member(2).into()),
            (1, member(3).into()),
        ],
    )?;
    let e = Engine::open(&file.0, page)?;
    let identity = |id| engine::Identity {
        kind: datamodel::protocols::SessionKind::User,
        cluster: founded.cluster_id,
        write_trust: WriteTrust::VerifiedWrites,
        observed_block: 0,
        caller: engine::Caller::UserSession(id),
        principal_id: id,
        expires_at: 100,
    };
    let scope = forest.scope(&e, identity(1), 1)?;
    let recovery = forest.scope(&e, identity(2), 1)?;
    e.close()?;
    let head = datamodel::materialised::BlockMeta {
        block_seq: PositiveU64(1),
        epoch: 1,
        time: 1,
        seal: datamodel::block::BlockSeal {
            write_seq: 1,
            core: datamodel::block::StreamHead {
                hash: [0; 32],
                state_root: [0; 32],
            },
            reported: datamodel::block::StreamHead {
                hash: [0; 32],
                state_root: [0; 32],
            },
            signature: vec![1],
        },
    };
    let message = forest.snapshot(&head, &recovery, 0);
    let rows = message.block.unwrap().core.unwrap().changes;
    let visible = |path: &[u64]| rows.iter().any(|row| row.path == path);
    assert!(visible(&[2, 1, 1]) && visible(&[1, 16, 1]));
    assert!(!visible(&[2, 1, 13, 1]) && !visible(&[1, 6, 1]));
    assert!(message.node_access.unwrap().items.is_empty());
    let access = forest.snapshot(&head, &scope, 0).node_access.unwrap();
    // Node 1 cannot run containers. Node 2 has a matching denial.
    assert!(access.items[0].run_deployment_spaces.is_empty());
    assert!(access.items[1].run_deployment_spaces.is_empty());
    assert_eq!(access.items[2].run_deployment_spaces, [SpaceNumber(1)]);
    let marks: Vec<_> = access
        .items
        .iter()
        .map(|n| (n.node_id, n.leader, n.standby))
        .collect();
    assert_eq!(
        marks,
        [(1, true, false), (2, false, true), (3, false, false)]
    );
    Ok(())
}

#[test]
fn pinned_paths_follow_placement_and_live_policy_without_exposing_other_workloads() -> Result<()> {
    let file =
        Fixture(std::env::temp_dir().join(format!("pinned-paths-{}.mat", std::process::id())));
    Engine::create(&file.0, PageSize::new(16384).unwrap())?.close()?;
    let mut pair = entity_replay::Paired::new(file);
    let mut forest = Forest::default();
    let host = |id| {
        let mut n = node();
        n.unredacted.id = id;
        n.unredacted.operator.name = Label(format!("host-{id}"));
        n.unredacted.signing_key = NodeSigningKey::ed25519(&[id as u8; 32]);
        n.unredacted.reported.tls_key_fingerprint = [id as u8; 32];
        n.unredacted.reported.wg_public_key = [id as u8; 32];
        n
    };
    let instance = |id, node_id, deployment_id, version, state| Instance {
        id,
        node_id,
        instance_ordinal: 0,
        state,
        deployment: DeploymentRef {
            deployment_id,
            version: PositiveU32(version),
        },
        pending_resource: None,
        ending: None,
    };
    let mut client = deployment(3, 2, 1);
    client
        .unredacted
        .spec
        .as_container_mut()
        .networking
        .connects_to
        .extend([4, 5].map(|deployment_id| {
            NetworkingConfigConnectsTo::DeploymentTarget(DeploymentTarget { deployment_id })
        }));
    let mut target = LogicalDeployment::try_from(deployment(4, 3, 2)).unwrap();
    target.name = DeploymentName("database".into());
    target.scheduling.placement = SchedulingPlacement::DynamicScheduling(DynamicScheduling {});
    target
        .spec
        .as_container_mut()
        .container
        .runtime
        .default_volume = ContainerRuntimeDefaultVolume::NoVolume(NoVolume {});
    let peer = |deployment_id| NetworkPolicyPeer {
        target: NetworkPolicyPeerTarget::DeploymentPeer(DeploymentPeer { deployment_id }),
    };
    let policy = NetworkPolicy {
        id: 1,
        space_id: SpaceNumber(3),
        source: peer(3),
        destination: peer(4),
        action: NetworkPolicyAction::Allow,
        ports: vec![NetPortMatch {
            protocol: NetProtocol::Tcp,
            range: PortRange {
                start: Port(5432),
                end: Port(5432),
            },
        }],
    };
    let other_policy = NetworkPolicy {
        id: 2,
        destination: peer(5),
        ..policy.clone()
    };
    use InstanceTarget::*;
    pair.publish(
        &mut forest,
        vec![
            (1, host(1).into()),
            (1, host(2).into()),
            (1, host(3).into()),
            (1, client.clone().into()),
            (1, Deployment::from(target).into()),
            (1, deployment(5, 3, 3).into()),
            (1, instance(6, 1, 3, 1, RunServing).into()),
            (1, instance(7, 2, 4, 1, RunServing).into()),
            (1, instance(8, 3, 5, 1, RunServing).into()),
            (1, policy.clone().into()),
        ],
    )?;
    let mut nodes = NodeForest::build(&forest);
    let visible = |nodes: &NodeForest, host, path: &[u64]| {
        nodes.snapshot(host, 1).unwrap().entries.contains_key(path)
    };
    assert!(visible(&nodes, 1, &[4, 3, 4, 2, 7]));
    assert!(!visible(&nodes, 1, &[4, 3, 5, 2, 8]));
    assert!(!visible(&nodes, 1, &[3, 1, 3, 3]));
    assert!(!visible(&nodes, 1, &[2, 2, 2, 7]));
    client
        .unredacted
        .spec
        .as_container_mut()
        .networking
        .connects_to
        .clear();
    let delta = pair.publish(
        &mut forest,
        vec![
            (2, client.into()),
            (1, other_policy.clone().into()),
            (1, instance(9, 1, 3, 2, RunStandby).into()),
        ],
    )?;
    apply_and_check(&forest, &mut nodes, &delta, 2);
    let receiver = nodes.snapshot(2, 2).unwrap();
    let Some(NodeLeaf::Placement(p)) = receiver.entries[&vec![4, 2, 3, 2, 6]].as_deref() else {
        unreachable!()
    };
    assert_eq!(p.destinations.len(), 1);
    assert_eq!(p.destinations[0].ports, policy.ports);
    assert!(!visible(&nodes, 2, &[4, 2, 3, 2, 9]));
    let incoming = |nodes: &NodeForest| {
        let snapshot = nodes.snapshot(3, 1).unwrap();
        let Some(NodeLeaf::Placement(p)) = snapshot.entries[&vec![4, 2, 3, 2, 6]].as_deref() else {
            unreachable!()
        };
        p.destinations
            .iter()
            .map(|d| d.deployment_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(incoming(&nodes), [5]);
    let delta = pair.publish(
        &mut forest,
        vec![
            (2, instance(7, 2, 4, 1, Terminate).into()),
            (1, instance(10, 3, 4, 1, RunServing).into()),
        ],
    )?;
    apply_and_check(&forest, &mut nodes, &delta, 3);
    assert!(!visible(&nodes, 1, &[3, 1, 3, 2]));
    assert!(visible(&nodes, 1, &[3, 1, 3, 3]));
    assert_eq!(incoming(&nodes), [4, 5]);
    let delta = pair.commit(&mut forest, vec![(2, policy.into())], true)?;
    apply_and_check(&forest, &mut nodes, &delta, 4);
    assert_eq!(incoming(&nodes), [5]);
    let delta = pair.commit(&mut forest, vec![(2, other_policy.into())], true)?;
    apply_and_check(&forest, &mut nodes, &delta, 5);
    assert!(!visible(&nodes, 1, &[3, 1, 3, 3]));
    assert!(!visible(&nodes, 3, &[4, 2, 3, 2, 6]));
    let source = datamodel::entities::core::Source {
        id: 1,
        name: Label("image".into()),
        space_id: None,
        available_to: vec![SpaceNumber(3)],
        origin: SourceOrigin::SourceImage(SourceImage {
            image: NonEmptyString("nginx".into()),
        }),
        verification: SourceVerification::PinnedInput(PinnedInput {}),
        credential: None,
    };
    let delta = pair.publish(&mut forest, vec![(2, source.into())])?;
    apply_and_check(&forest, &mut nodes, &delta, 6);
    for (host, instance, available) in [(1, 6, false), (1, 9, false), (3, 10, true)] {
        let snapshot = nodes.snapshot(host, 6).unwrap();
        let Some(NodeLeaf::Input(source)) =
            snapshot.entries[&vec![2, host, 8, instance]].as_deref()
        else {
            unreachable!()
        };
        assert_eq!(source.version, PositiveU32(1));
        assert_eq!(source.available, available);
    }
    Ok(())
}

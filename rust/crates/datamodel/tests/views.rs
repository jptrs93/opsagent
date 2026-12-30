mod common;
use datamodel::{
    Record,
    codec::Malformed,
    entities::{core::*, reported::*},
    operations::{CoreView, EntityType, EntityView},
    views::{self, ViewRecord, core::DeploymentView, reported::InstanceStatusView},
};
use std::{hint::black_box, time::Instant};

fn status() -> InstanceStatus {
    LogicalInstanceStatus {
        instance_id: 23,
        updated_at: 1700000000000,
        preparer: Some(PreparerStatus {
            artifact: Some(ImageReference("registry.example.org/team/build-7".into())),
            inputs: InputsStatus::Ready,
            image: Some(ImageStatus::Ready),
        }),
        runner: Some(RunnerStatus {
            running_pid: Some(PositiveU32(334)),
            running_artifact: Some(ImageReference("registry.example.org/team/build-7".into())),
            status: RunningStatus::Running,
            number_of_restarts: 4,
            last_restart_at: Some(10),
            exit_code: None,
            crash_reason: None,
            devices: vec![DeviceId("gpu0".into())],
        }),
    }
    .into()
}

#[test]
fn children_iterate_without_materialising_the_document() {
    let d = common::deployment();
    let bytes = d.encoded();
    {
        let v = DeploymentView::validate(&bytes).unwrap();
        assert_eq!(v.as_bytes(), bytes);
        let visible = v.unredacted();
        assert_eq!(visible.name(), "web");
        assert_eq!(
            visible.dependencies().secrets().next().unwrap().secret_id(),
            42
        );
        let hidden = v.redacted();
        let views::redacted::DeploymentSpecView::ContainerSpec(spec) = hidden.spec();
        let container = spec.container();
        let runtime = container.runtime();
        assert_eq!(
            runtime.override_command().collect::<Vec<_>>(),
            ["private-command"]
        );
        let (key, value) = runtime.env_vars().next().unwrap();
        assert_eq!(key, "PASSWORD");
        let views::core::ContainerRuntimeEnvVarsView::SecretEnv(secret) = value else {
            panic!()
        };
        assert_eq!(secret.secret_index(), 0);
    }
    let view = Deployment::trusted(bytes.into()).unwrap();
    assert_eq!(view.to_owned_record().unwrap(), d);
    assert_eq!(view.as_bytes().as_ptr(), view.clone().as_bytes().as_ptr());
}

#[test]
fn splice_preserves_nested_fields_and_explicit_defaults() {
    let mut s = status();
    let original = s.encoded();
    let v = InstanceStatusView::validate(&original).unwrap();
    let edited = v.unredacted().with(|e| e.updated_at(0)).unwrap();
    s.unredacted.updated_at = 0;
    assert_eq!(s.unredacted.encoded(), edited.as_bytes());
    let new = v.with(|e| e.unredacted(s.unredacted.clone())).unwrap();
    assert_eq!(s.encoded(), new.as_bytes());
    assert_eq!(v.as_bytes(), original);
    let runner = v
        .unredacted()
        .runner()
        .unwrap()
        .with(|e| e.last_restart_at(Some(0)))
        .unwrap();
    assert_eq!(runner.last_restart_at(), Some(0));
    assert!(
        runner
            .with(|e| e.last_restart_at(None))
            .unwrap()
            .last_restart_at()
            .is_none()
    );
    assert_eq!(
        v.with(
            |e| e.unredacted(datamodel::partitions::unredacted::InstanceStatus {
                runner: None,
                ..s.unredacted.clone()
            })
        )
        .unwrap_err(),
        Malformed
    );
}

#[test]
fn partition_offsets_follow_edits_and_length_prefixes() {
    let mut plain = PlainValue::from(LogicalPlainValue {
        id: 19,
        value: String::new(),
        space_id: SpaceNumber(7),
    });
    let original = plain.encoded();
    let mut stored = vec![0; 17];
    stored.extend_from_slice(&original);
    let mut view = PlainValue::trusted(views::Buffer::suffix(stored, original.len())).unwrap();
    let first = view.clone();
    for size in [1, 119, 120, 128, 16_384, 0] {
        plain.redacted.value = "x".repeat(size);
        view = view
            .with_redacted(|e| e.value(plain.redacted.value.clone()))
            .unwrap();
        plain.unredacted.id = size as u64;
        view = view.with_unredacted(|e| e.id(plain.unredacted.id)).unwrap();
        assert_eq!(view.as_bytes(), plain.encoded());
        for v in [
            view.as_ref(),
            views::core::PlainValueView::trusted_ref(view.as_bytes()).unwrap(),
            views::core::PlainValueView::validate(view.as_bytes()).unwrap(),
        ] {
            let hidden = v.redacted();
            let visible = v.unredacted();
            assert_eq!(hidden.as_bytes(), plain.redacted.encoded());
            assert_eq!(hidden.value(), plain.redacted.value);
            assert_eq!(visible.as_bytes(), plain.unredacted.encoded());
            assert_eq!(visible.id(), plain.unredacted.id);
            assert_eq!(visible.space_id(), SpaceNumber(7));
        }
    }
    assert_eq!(first.as_bytes(), original);
    let empty = view
        .with(|e| {
            e.redacted(datamodel::partitions::redacted::PlainValue {
                value: String::new(),
            });
            e.unredacted(datamodel::partitions::unredacted::PlainValue {
                id: 0,
                space_id: SpaceNumber(0),
            });
        })
        .unwrap();
    assert_eq!(empty.as_bytes(), [0x12, 0, 0x1a, 0]);
    assert_eq!(empty.redacted().value(), "");
    assert_eq!(empty.unredacted().id(), 0);
}

#[test]
fn full_views_share_the_same_core_bytes_as_subscribers() {
    let full = EntityView::Deployment(views::of(&common::deployment()));
    let core = full.core().unwrap();
    let EntityView::Deployment(d) = &full else {
        unreachable!()
    };
    let bytes = d.unredacted().bytes();
    assert_eq!(core.as_bytes().as_ptr(), bytes.as_ptr());
    assert_eq!(
        core,
        CoreView::validated(full.series(), bytes.to_vec().into()).unwrap()
    );
    let space = EntityView::Space(views::of(&Space {
        id: SpaceNumber(1),
        name: Label("test".into()),
    }));
    assert_eq!(space.core(), Some(CoreView::Whole(space)));
    assert!(
        EntityView::InstanceStatus(views::of(&status()))
            .core()
            .is_none()
    );
}

#[test]
fn core_validation_reads_only_the_unredacted_shape() {
    let deployment = common::deployment();
    let ty = EntityType::Deployment as u32;
    let bytes = deployment.unredacted.encoded();
    views::validate_core_value(ty, &bytes).unwrap();
    assert_eq!(
        views::validate_core_value(ty, &deployment.encoded()),
        Err(Malformed)
    );
    assert_eq!(
        views::validate_core_value(ty, &deployment.redacted.encoded()),
        Err(Malformed)
    );
    views::validate_core_value(EntityType::Space as u32, &[8, 1]).unwrap();
    assert_eq!(
        views::validate_core_value(
            EntityType::InstanceStatus as u32,
            &status().unredacted.encoded()
        ),
        Err(Malformed)
    );
}

#[test]
fn validation_matches_the_owned_decoder() {
    fn check<T: Record>(input: &T, validate: impl Fn(&[u8]) -> bool) {
        let mut bytes = input.encoded();
        let compare = |b: &[u8]| assert_eq!(validate(b), T::decode(b).is_ok(), "{b:?}");
        for i in 0..bytes.len() {
            compare(&bytes[..i]);
            let saved = bytes[i];
            for byte in [0, 1, 2, 3, 4, 6, 7, 127, 128, 255] {
                bytes[i] = byte;
                compare(&bytes);
            }
            bytes[i] = saved;
        }
    }
    check(&common::deployment(), |b| {
        DeploymentView::validate(b).is_ok()
    });
    check(&status(), |b| InstanceStatusView::validate(b).is_ok());
}

#[test]
#[ignore = "run in release mode with --ignored --nocapture"]
fn measure_entity_reads_and_edits() {
    fn measure<T>(label: &str, mut f: impl FnMut() -> T) {
        let n = 100_000;
        let clock = Instant::now();
        for _ in 0..n {
            black_box(f());
        }
        eprintln!("{label} {} ns/op", clock.elapsed().as_nanos() / n);
    }
    let s = status().encoded();
    let mut d = common::deployment();
    let runtime = &mut d.redacted.spec.as_container_mut().container.runtime;
    for i in 0..32 {
        runtime.env_vars.insert(
            EnvKey(format!("OPTION_{i}")),
            ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv {
                value: "A configuration value".into(),
            }),
        );
    }
    let d = d.encoded();
    eprintln!(
        "InstanceStatus {} bytes, Deployment {} bytes",
        s.len(),
        d.len()
    );
    measure("status owned", || {
        InstanceStatus::decode(black_box(&s))
            .unwrap()
            .unredacted
            .updated_at
    });
    measure("status validate", || {
        InstanceStatusView::validate(black_box(&s))
            .unwrap()
            .unredacted()
            .updated_at()
    });
    measure("status indexed", || {
        InstanceStatus::trusted(black_box(s.clone()).into())
            .unwrap()
            .unredacted()
            .updated_at()
    });
    measure("deployment owned", || {
        Deployment::decode(black_box(&d))
            .unwrap()
            .unredacted
            .space_id
    });
    measure("deployment validate", || {
        DeploymentView::validate(black_box(&d))
            .unwrap()
            .unredacted()
            .space_id()
    });
    measure("deployment indexed", || {
        Deployment::trusted(black_box(d.clone()).into())
            .unwrap()
            .unredacted()
            .space_id()
    });
    measure("deployment owned edit", || {
        let mut next = Deployment::decode(black_box(&d)).unwrap();
        next.unredacted.volume_id = Some(17);
        next.encoded()
    });
    measure("deployment view edit", || {
        let before = DeploymentView::validate(black_box(&d)).unwrap();
        before.with_unredacted(|e| e.volume_id(Some(17))).unwrap()
    });
    let mut configured = common::deployment();
    configured
        .unredacted
        .spec
        .as_container_mut()
        .container
        .runtime
        .resources = Some(ContainerResources {
        memory_bytes: Some(PositiveU64(1 << 30)),
        cpu_millis: Some(PositiveU32(200)),
        cpu_limit_millis: None,
        devices: vec![],
    });
    let env = &mut configured
        .redacted
        .spec
        .as_container_mut()
        .container
        .runtime
        .env_vars;
    for i in 1..32 {
        env.insert(
            EnvKey(format!("TEST_{i}")),
            ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv {
                value: "example value for benchmark".into(),
            }),
        );
        configured.unredacted.dependencies.secrets.push(SecretRef {
            secret_id: 42 + i,
            version: PositiveU32(1),
        });
    }
    let bytes = configured.encoded();
    let deployment = DeploymentView::trusted_ref(&bytes).unwrap();
    measure("index and read space ID", || {
        DeploymentView::trusted_ref(black_box(&bytes))
            .unwrap()
            .unredacted()
            .space_id()
    });
    measure("space ID from indexed root", || {
        black_box(&deployment).unredacted().space_id()
    });
    measure("memory request from indexed root", || {
        let public = black_box(&deployment).unredacted();
        let views::unredacted::DeploymentSpecView::ContainerSpec(spec) = public.spec();
        spec.container()
            .runtime()
            .resources()
            .unwrap()
            .memory_bytes()
    });
    let public = deployment.unredacted();
    let views::unredacted::DeploymentSpecView::ContainerSpec(spec) = public.spec();
    let container = spec.container();
    let runtime = container.runtime();
    let resources = runtime.resources().unwrap();
    measure("memory request from retained resources", || {
        black_box(&resources).memory_bytes()
    });
    let status = InstanceStatusView::trusted_ref(&s).unwrap();
    measure("runner fields from indexed root", || {
        let public = black_box(&status).unredacted();
        let runner = public.runner().unwrap();
        (
            runner.status(),
            runner.number_of_restarts(),
            runner.last_restart_at(),
        )
    });
}

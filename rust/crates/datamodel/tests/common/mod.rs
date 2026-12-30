use datamodel::entities::core::*;

pub(crate) fn deployment() -> Deployment {
    let source = ContainerSource::RemoteImage(RemoteImage {
        image: NonEmptyString("nginx".into()),
        version: Some(NonEmptyString("1".into())),
    });
    Deployment::from(LogicalDeployment {
        id: 17,
        name: DeploymentName("web".into()),
        space_id: SpaceNumber(3),
        volume_id: None,
        scheduling: Scheduling {
            running: true,
            placement: SchedulingPlacement::DedicatedNodesScheduling(DedicatedNodesScheduling {
                nodes: vec![7],
            }),
            restart_generation: 2,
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
            service_account: Some(ServiceAccountRef::space(10)),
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
                    env_vars: [(
                        EnvKey("PASSWORD".into()),
                        ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index: 0 }),
                    )]
                    .into(),
                    override_command: vec!["private-command".into()],
                    override_working_dir: None,
                    default_volume: ContainerRuntimeDefaultVolume::AtPath(AtPath {
                        container_path: ContainerPath("/private/path".into()),
                    }),
                    cross_deployment_mounts: vec![],
                    host_mounts: vec![],
                    asset_mounts: vec![],
                    dev_shm_size_bytes: None,
                    file_descriptor_limit: None,
                    resources: None,
                },
            },
        }),
        dependencies: DeploymentDependencies {
            secrets: vec![SecretRef {
                secret_id: 42,
                version: PositiveU32(6),
            }],
            ..Default::default()
        },
    })
}

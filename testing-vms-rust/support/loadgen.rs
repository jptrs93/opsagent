//! The systemd and remote worker tests use the image published in the guest.
use crate::{Result, operator::Operator};
use datamodel::{
    entities::core::*, operation_id::client::ENTITY_WRITES, operations::Mutation,
    wire::CoreStateLeafValue as Leaf,
};

pub async fn deployment(
    client: &Operator,
    node: u64,
    now: i64,
    digest: &str,
) -> Result<Deployment> {
    let image = NonEmptyString("127.0.0.1:5000/loadgen".into());
    let source = Source {
        id: 0,
        name: Label("loadgen".into()),
        space_id: Some(SpaceNumber(1)),
        available_to: vec![],
        origin: SourceOrigin::SourceImage(SourceImage {
            image: image.clone(),
        }),
        verification: SourceVerification::PinnedInput(PinnedInput {}),
        credential: None,
    };
    let input = ContainerSource::RemoteImage(RemoteImage {
        image,
        version: Some(NonEmptyString("1".into())),
    });
    let artifact = hex::decode(digest)?
        .try_into()
        .map_err(|_| "invalid loadgen manifest digest")?;
    let grant = SpaceGrant {
        id: 0,
        name: None,
        disabled: false,
        space_id: SpaceNumber(1),
        subjects: SpaceGrantSubjects::AuthzExactUsers(AuthzExactUsers {
            users: vec![client.session.principal_id],
        }),
        terms: SpaceGrantTerms {
            grant: SpaceGrantTermsGrant::SpaceRules(SpaceRules {
                rules: vec![SpaceRule {
                    effect: SpaceRuleEffect::AuthzAllow(AuthzAllow {
                        delegation_allowed: false,
                    }),
                    kind: SpaceRuleKind::AuthzDeploymentRule(AuthzDeploymentRule {
                        permissions: vec![AuthzDeploymentPermission::UseHostNetwork],
                        targets: None,
                    }),
                }],
            }),
        },
    };
    let placement = NodeAccessPolicy {
        id: 0,
        name: Name("loadgen_host".into()),
        disabled: false,
        builtin: NodeAccessBuiltin::None,
        nodes: NodeAccessPolicyNodes::ExactNodes(ExactNodes { nodes: vec![node] }),
        rule: NodeAccessRule {
            effect: NodeAccessEffect::Allow,
            selector: NodeAccessSelector {
                permissions: NodeAccessSelectorPermissions::ExactNodePermissions(
                    ExactNodePermissions {
                        permissions: vec![NodePermission::UseHostNetwork],
                    },
                ),
                spaces: NodeAccessSelectorSpaces::AuthzSpaceValues(AuthzSpaceValues {
                    values: vec![SpaceNumber(1)],
                }),
            },
        },
    };
    let receipt = client
        .entity_writes(client.session.write(
            ENTITY_WRITES,
            now,
            [
                Mutation::Create(source.into()),
                Mutation::Create(grant.into()),
                Mutation::Create(placement.into()),
            ],
        ))
        .await?;
    let source_ref = receipt
        .core
        .ok_or("missing source receipt")?
        .changes
        .into_iter()
        .find_map(|change| match change.leaf?.value {
            Leaf::SourceWrapper(row) => Some(SourceRef {
                source_id: row.value.id,
                version: row.metadata.authorship.version,
            }),
            _ => None,
        })
        .ok_or("missing source")?;
    Ok(Deployment::from(LogicalDeployment {
        id: 0,
        name: DeploymentName("loadgen".into()),
        space_id: SpaceNumber(1),
        volume_id: None,
        scheduling: Scheduling {
            running: true,
            placement: SchedulingPlacement::DedicatedNodesScheduling(DedicatedNodesScheduling {
                nodes: vec![node],
            }),
            restart_generation: 0,
        },
        spec: DeploymentSpec::ContainerSpec(ContainerSpec {
            source_ref,
            input_digest: datamodel::signing::input_digest(&input),
            artifact_sha256: Some(artifact),
            input_signature: None,
            uses_host_mounts: false,
            service_account: None,
            networking: NetworkingConfig {
                connects_to: vec![],
                mode: NetworkingMode::Host,
                port_forwarding: vec![],
            },
            upgrade_strategy: ContainerSpecUpgradeStrategy::Recreate(Recreate {}),
            container: Container {
                source: input,
                runtime: ContainerRuntime {
                    user: None,
                    env_vars: [("LOADGEN_PORT", "18080"), ("LOADGEN_CPU_PERCENT", "5")]
                        .into_iter()
                        .map(|(key, value)| {
                            (
                                EnvKey(key.into()),
                                ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv {
                                    value: value.into(),
                                }),
                            )
                        })
                        .collect(),
                    override_command: vec![],
                    override_working_dir: None,
                    default_volume: ContainerRuntimeDefaultVolume::AtPath(AtPath {
                        container_path: ContainerPath("/data".into()),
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
        dependencies: Default::default(),
    }))
}

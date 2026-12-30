//! Render one source at the committed head. Strip credentials before a leaf
//! enters the shared forest, including for administrators and write receipts.
use super::*;
use datamodel::{entities::reported::*, wire::ListDescriptor};

pub(super) fn branch(e: &Engine, (s, id): Source) -> Result<Branch> {
    let mut b = Branch::default();
    let index = &e.indexes().entities;
    if s == DEPLOYMENT {
        return deployment(e, id);
    }
    if !index.live(s, id) {
        return Ok(b);
    }
    let (path, leaf) = match s {
        SYSTEM_CONFIG => {
            let row = e.latest_view::<SystemConfig>(id)?.unwrap();
            let config = row.value.unwrap();
            engine::settings_pins(&config, |s, id, v| {
                b.pins.insert((s, id, v));
            });
            let leaf = Wrapper {
                metadata: row.metadata,
                value: config.to_owned_record()?,
            };
            (vec![1, 1], C::SystemConfigWrapper(leaf))
        }
        NODE => (vec![1, 2, id], C::NodeWrapper(current(e, id)?)),
        NETWORK_POLICY => {
            let row = current::<NetworkPolicy>(e, id)?;
            (
                vec![2, row.value.space_id.0, 10, id],
                C::NetworkPolicyWrapper(row),
            )
        }
        DOMAIN_ALLOCATION => (vec![1, 4, id], C::DomainAllocationWrapper(current(e, id)?)),
        NODE_ACCESS_POLICY => (vec![1, 5, id], C::NodeAccessPolicyWrapper(current(e, id)?)),
        CLUSTER_GRANT_TEMPLATE => (
            vec![1, 6, id],
            C::ClusterGrantTemplateWrapper(current(e, id)?),
        ),
        CLUSTER_GRANT => (vec![1, 7, id], C::ClusterGrantWrapper(current(e, id)?)),
        SPACE_GRANT => {
            let row = current::<SpaceGrant>(e, id)?;
            (
                vec![2, row.value.space_id.0, 13, id],
                C::SpaceGrantWrapper(row),
            )
        }
        SPACE_GRANT_TEMPLATE => {
            let row = current::<SpaceGrantTemplate>(e, id)?;
            let path = match row.value.space_id {
                Some(space) => vec![2, space.0, 12, id],
                None => vec![1, 16, id],
            };
            (path, C::SpaceGrantTemplateWrapper(row))
        }
        NIX_STORE_GENERATION => (
            vec![1, 8, id],
            C::NixStoreGenerationWrapper(current(e, id)?),
        ),
        ACME_ISSUANCE => {
            let v = current::<AcmeIssuanceAttempt>(e, id)?;
            let key = hostname_key(&v.value.hostname.0) >> 11;
            (vec![1, 9, key, 2, id], C::AcmeIssuanceAttemptWrapper(v))
        }
        USER_INVITE => {
            let v = current::<UserInvite>(e, id)?;
            (vec![1, 10, id], C::UserInviteWrapper(v))
        }
        USER_RECOVERY => {
            let v = current::<UserRecovery>(e, id)?;
            (vec![1, 11, id], C::UserRecoveryWrapper(v))
        }
        NODE_INVITE => {
            let v = current::<NodeInvite>(e, id)?;
            (vec![1, 12, id], C::NodeInviteWrapper(v))
        }
        NODE_PROFILE => (vec![1, 13, id], C::NodeProfileWrapper(current(e, id)?)),
        CLUSTER_SERVICE_ACCOUNT => (
            vec![1, 18, id],
            C::ClusterServiceAccountWrapper(current(e, id)?),
        ),
        SPACE_SERVICE_ACCOUNT => {
            let row = current::<SpaceServiceAccount>(e, id)?;
            (
                vec![2, row.value.space_id.0, 11, id],
                C::SpaceServiceAccountWrapper(row),
            )
        }
        SPACE => (vec![2, id, 1], C::SpaceWrapper(current(e, id)?)),
        INGRESS => {
            let row = e.latest_view::<Ingress>(id)?.unwrap();
            let ingress = row.value.unwrap();
            let target = ingress.as_ref().deployment_id().unwrap();
            let space = current_view::<Deployment>(e, target)?
                .unredacted()
                .space_id();
            engine::ingress_pins(&ingress.as_ref(), |s, id, v| {
                b.pins.insert((s, id, v));
            });
            let leaf = Wrapper {
                metadata: row.metadata,
                value: ingress.to_owned_record()?,
            };
            (vec![2, space.0, 9, id], C::IngressWrapper(leaf))
        }
        SECRET_PLACEMENT => {
            let row = current::<SecretPlacement>(e, id)?;
            let path = match row.value.unredacted.space_id {
                Some(space) => vec![2, space.0, 3, id, 3],
                None => vec![1, 15, id, 3],
            };
            (path, C::SecretPlacementWrapper(row))
        }
        PLAIN_VALUE_PLACEMENT => {
            let row = current::<PlainValuePlacement>(e, id)?;
            (
                vec![2, row.value.unredacted.space_id.0, 4, id, 3],
                C::PlainValuePlacementWrapper(row),
            )
        }
        ASSET_PLACEMENT => {
            let row = current::<AssetPlacement>(e, id)?;
            (
                vec![2, row.value.unredacted.space_id.0, 6, id, 3],
                C::AssetPlacementWrapper(row),
            )
        }
        VAULT_DIRECTORY => {
            let v = current::<VaultDirectory>(e, id)?;
            (
                vec![2, v.value.unredacted.space_id.0, 5, id],
                C::VaultDirectoryWrapper(v),
            )
        }
        ASSET_DIRECTORY => {
            let v = current::<AssetDirectory>(e, id)?;
            (
                vec![2, v.value.unredacted.space_id.0, 7, id],
                C::AssetDirectoryWrapper(v),
            )
        }
        USER => {
            // Both leaves share one visibility decision at the published head.
            b.core(vec![6, id], C::UserProfileWrapper(current(e, id)?));
            (vec![3, id], C::UserWrapper(current(e, id)?))
        }
        AGENT_SESSION => {
            let v = current::<AgentSession>(e, id)?;
            (
                vec![4, v.value.unredacted.user_id, 2, id],
                C::AgentSessionWrapper(v),
            )
        }
        USER_SESSION => {
            let v = current::<UserSession>(e, id)?;
            (
                vec![4, v.value.unredacted.user_id, 3, id],
                C::UserSessionWrapper(v),
            )
        }
        AGENT_INVITE => {
            let v = current::<AgentSessionInvite>(e, id)?;
            (
                vec![4, v.value.unredacted.user_id, 4, id],
                C::AgentSessionInviteWrapper(v),
            )
        }
        INSTANCE | INSTANCE_STATUS => {
            let instance = e.latest_view::<Instance>(id)?.unwrap();
            let i = instance.value.unwrap();
            if i.state() == InstanceTarget::Finalized {
                return Ok(b);
            }
            let pin = i.deployment();
            let d = pin.deployment_id();
            let space = e
                .version_view::<Deployment>(d, pin.version().0)?
                .unwrap()
                .value
                .unwrap()
                .unredacted()
                .space_id()
                .0;
            if s == INSTANCE_STATUS {
                status(
                    &mut b,
                    vec![1, space, 2, d, 2, id],
                    id,
                    index.versions[&(s, id)],
                    R::InstanceStatus(current::<InstanceStatus>(e, id)?.value),
                );
                return Ok(b);
            }
            (
                vec![2, space, 2, d, 3, id],
                C::InstanceWrapper(Wrapper {
                    metadata: instance.metadata,
                    value: i.to_owned_record()?,
                }),
            )
        }
        NODE_OBSERVED_STATUS | NODE_REPORTED_STATUS => {
            let (tag, leaf) = if s == NODE_OBSERVED_STATUS {
                (
                    2,
                    R::NodeObservedStatus(current::<NodeObservedStatus>(e, id)?.value),
                )
            } else {
                (
                    3,
                    R::NodeReportedStatus(current::<NodeReportedStatus>(e, id)?.value),
                )
            };
            status(&mut b, vec![tag, id], id, index.versions[&(s, id)], leaf);
            return Ok(b);
        }
        // No viewer paths for private key material, instance credentials or chunks.
        CUSTODIAL_KEY
        | CUSTODIAL_KEY_RECOVERY
        | CUSTODIAN_PAIR
        | CUSTODIAN_CONTRIBUTION
        | PRINCIPAL_INVENTORY
        | PARTICIPANT_CONNECTIVITY
        | CONTROL_WRITE
        | GUARD_KEY
        | GUARD_KEY_RECOVERY
        | USER_KEY
        | USER_SIGNING_KEY
        | AGENT_SIGNING_KEY
        | USER_INVITE_KEY
        | NODE_INVITE_KEY
        | AGENT_INVITE_KEY
        | USER_RECOVERY_KEY
        | INSTANCE_SESSION
        | LOG_CHUNK
        | DEPLOYMENT_METRICS
        | NODE_METRICS => return Ok(b),
        _ => unreachable!(),
    };
    b.core(path, leaf);
    Ok(b)
}

fn status(b: &mut Branch, mut path: Path, id: u64, version: u32, leaf: R) {
    path.push(1);
    b.report(path.clone(), R::U64(id));
    *path.last_mut().unwrap() = 2;
    b.report(
        path.clone(),
        R::ListDescriptor(ListDescriptor {
            count: version.into(),
        }),
    );
    path.push(version.into());
    b.report(path, leaf);
}

fn deployment(e: &Engine, id: u64) -> Result<Branch> {
    let mut b = Branch::default();
    let index = &e.indexes().entities;
    let latest = index.versions[&(DEPLOYMENT, id)];
    let mut versions: BTreeSet<_> = e
        .indexes()
        .laws
        .deployments
        .pins
        .range((id, PositiveU32(0), 0)..=(id, PositiveU32(u32::MAX), u64::MAX))
        .map(|(_, v, _)| v.0)
        .collect();
    if versions.is_empty() && !index.live(DEPLOYMENT, id) {
        return Ok(b);
    }
    versions.insert(latest);
    let mut space = None;
    for version in versions {
        let row = e.version_view::<Deployment>(id, version)?.unwrap();
        if let Some(d) = &row.value {
            space = Some(d.unredacted().space_id().0);
            let source = d.unredacted().spec().as_container().source_ref();
            b.pins
                .insert((SOURCE, source.source_id(), source.version()));
            engine::deployment_pins(d.unredacted().dependencies(), |s, id, v| {
                b.pins.insert((s, id, v));
            });
        }
        b.core(
            vec![2, space.unwrap(), 2, id, 2, version.into()],
            C::OptionalDeploymentWrapper(Wrapper {
                metadata: row.metadata,
                value: row.value.map(|d| d.to_owned_record()).transpose()?,
            }),
        );
    }
    let space = space.unwrap();
    b.core(vec![2, space, 2, id, 1], C::U64(id));
    b.core(
        vec![2, space, 2, id, 2],
        C::ListDescriptor(ListDescriptor {
            count: latest.into(),
        }),
    );
    b.core(
        vec![2, space, 2, id, 3],
        C::ListDescriptor(ListDescriptor {
            count: index.instances_of(id).count() as u64,
        }),
    );
    Ok(b)
}

pub(super) fn values(e: &Engine, (s, id): Source, versions: BTreeSet<u32>) -> Result<Branch> {
    let mut b = Branch::default();
    for v in versions {
        let (space, tag, value) = match s {
            SOURCE => {
                let row = e
                    .version_view::<datamodel::entities::core::Source>(id, v)?
                    .unwrap();
                let value = row.value.unwrap().to_owned_record()?;
                let path = match value.space_id {
                    Some(space) => vec![2, space.0, 14, id, 1, v.into()],
                    None => vec![1, 17, id, 1, v.into()],
                };
                b.core(
                    path,
                    C::SourceWrapper(Wrapper {
                        metadata: row.metadata,
                        value,
                    }),
                );
                continue;
            }
            SECRET => {
                // A viewer receives the public fields. Never materialise the
                // ciphertext or the value when constructing this leaf.
                let row = e.version_view::<Secret>(id, v)?.unwrap();
                let secret = Wrapper {
                    metadata: row.metadata,
                    value: Secret {
                        unredacted: row.value.unwrap().unredacted().to_owned_record()?,
                        redacted: datamodel::partitions::redacted::Secret { sealed: None },
                    },
                };
                let Some(space) = secret.value.unredacted.space_id else {
                    b.core(vec![1, 15, id, 1], C::U64(id));
                    b.core(vec![1, 15, id, 2, v.into()], C::SecretWrapper(secret));
                    continue;
                };
                (space.0, 3, C::SecretWrapper(secret))
            }
            PLAIN_VALUE => {
                let plain = version::<PlainValue>(e, id, v)?;
                (
                    plain.value.unredacted.space_id.0,
                    4,
                    C::PlainValueWrapper(plain),
                )
            }
            ASSET => {
                let asset = version::<Asset>(e, id, v)?;
                let info = current_view::<AssetContent>(e, asset.value.content_id)?;
                let public = info.unredacted();
                (
                    asset.value.space_id.0,
                    6,
                    C::AssetViewWrapper(Wrapper {
                        metadata: asset.metadata,
                        value: datamodel::projections::AssetView {
                            asset: asset.value,
                            sha256: public.sha256(),
                            size_bytes: public.size_bytes(),
                        },
                    }),
                )
            }
            _ => unreachable!(),
        };
        b.core(vec![2, space, tag, id, 1], C::U64(id));
        b.core(vec![2, space, tag, id, 2, v.into()], value);
    }
    Ok(b)
}

fn version<T: EntityRecord>(e: &Engine, id: u64, v: u32) -> Result<Wrapper<T>> {
    let version = e.version::<T>(id, v)?.unwrap();
    Ok(Wrapper {
        metadata: version.metadata,
        value: version.value.unwrap(),
    })
}

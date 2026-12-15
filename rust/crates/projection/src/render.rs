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
            let config = current::<SystemConfig>(e, id)?;
            engine::settings_pins(&config.value.settings, |s, id, v| {
                b.pins.insert((s, id, v));
            });
            (vec![1, 1], C::SystemConfigWrapper(config))
        }
        NODE => (vec![1, 2, id], C::NodeWrapper(current(e, id)?)),
        NETWORK_POLICY => (vec![1, 3, id], C::NetworkPolicyWrapper(current(e, id)?)),
        SPACE_DOMAIN_POLICY => (vec![1, 4, id], C::SpaceDomainPolicyWrapper(current(e, id)?)),
        NODE_ACCESS_POLICY => (vec![1, 5, id], C::NodeAccessPolicyWrapper(current(e, id)?)),
        GRANT_TEMPLATE => (
            vec![1, 6, id],
            C::AuthzGrantTemplateWrapper(current(e, id)?),
        ),
        GRANT => (vec![1, 7, id], C::AuthzGrantWrapper(current(e, id)?)),
        NIX_STORE_RESET => (vec![1, 8, id], C::NixStoreResetWrapper(current(e, id)?)),
        ACME_ISSUANCE => {
            let v = current::<AcmeIssuanceAttempt>(e, id)?;
            let key = hostname_key(&v.value.hostname.0) >> 11;
            (vec![1, 11, key, 2, id], C::AcmeIssuanceAttemptWrapper(v))
        }
        USER_INVITE => {
            let mut v = current::<UserInvite>(e, id)?;
            v.value.link_key.clear();
            (vec![1, 12, id], C::UserInviteWrapper(v))
        }
        USER_RECOVERY => {
            let mut v = current::<UserRecovery>(e, id)?;
            v.value.link_key.clear();
            (vec![1, 13, id], C::UserRecoveryWrapper(v))
        }
        NODE_INVITE => {
            let mut v = current::<NodeInvite>(e, id)?;
            v.value.link_key.clear();
            (vec![1, 14, id], C::NodeInviteWrapper(v))
        }
        NODE_PROFILE => (vec![1, 15, id], C::NodeProfileWrapper(current(e, id)?)),
        SERVICE_ACCOUNT => (vec![1, 16, id], C::ServiceAccountWrapper(current(e, id)?)),
        SPACE => (vec![2, id, 1], C::SpaceWrapper(current(e, id)?)),
        VAULT_DIRECTORY => {
            let v = current::<VaultDirectory>(e, id)?;
            (
                vec![2, v.value.space_id.0, 5, id],
                C::VaultDirectoryWrapper(v),
            )
        }
        ASSET_DIRECTORY => {
            let v = current::<AssetDirectory>(e, id)?;
            (
                vec![2, v.value.space_id.0, 7, id],
                C::AssetDirectoryWrapper(v),
            )
        }
        USER => {
            let mut v = current::<User>(e, id)?;
            v.value.password_hash = None;
            v.value.authentication.credentials.clear();
            v.value.authentication.web_authn_id.clear();
            (vec![3, id], C::UserWrapper(v))
        }
        AGENT_SESSION => {
            let mut v = current::<AgentSession>(e, id)?;
            if let Some(token) = &mut v.value.token {
                token.hash = None;
            }
            (vec![4, v.value.user_id, 2, id], C::AgentSessionWrapper(v))
        }
        USER_SESSION => {
            let mut v = current::<UserSession>(e, id)?;
            v.value.token_hash = None;
            (vec![4, v.value.user_id, 3, id], C::UserSessionWrapper(v))
        }
        AGENT_INVITE => {
            let mut v = current::<AgentSessionInvite>(e, id)?;
            v.value.link_key.clear();
            (
                vec![4, v.value.user_id, 4, id],
                C::AgentSessionInviteWrapper(v),
            )
        }
        INSTANCE | INSTANCE_STATUS => {
            let instance = current::<Instance>(e, id)?;
            let i = &instance.value;
            if i.state == InstanceTarget::Finalized {
                return Ok(b);
            }
            let d = i.deployment.deployment_id;
            let space = e
                .version::<Deployment>(d, i.deployment.version.0)?
                .unwrap()
                .value
                .unwrap()
                .space_id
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
            (vec![2, space, 2, d, 4, id], C::InstanceWrapper(instance))
        }
        NODE_OBSERVED_STATUS | NODE_REPORTED_STATUS => {
            let (tag, leaf) = if s == NODE_OBSERVED_STATUS {
                (
                    2,
                    R::NodeObservedStatus(current::<NodeObservedStatus>(e, id)?.value),
                )
            } else {
                (
                    8,
                    R::NodeReportedStatus(current::<NodeReportedStatus>(e, id)?.value),
                )
            };
            status(&mut b, vec![tag, id], id, index.versions[&(s, id)], leaf);
            return Ok(b);
        }
        // No viewer paths for private key material, instance credentials or chunks.
        SECRET_KEYSLOT | ROOT_KEY | INSTANCE_SESSION | LOG_CHUNK | DEPLOYMENT_METRICS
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
    *path.last_mut().unwrap() = 3;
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
        let v = e.version::<Deployment>(id, version)?.unwrap();
        if let Some(d) = &v.value {
            space = Some(d.space_id.0);
            engine::deployment_pins(d, |s, id, v| {
                b.pins.insert((s, id, v));
            });
        }
        b.core(
            vec![2, space.unwrap(), 2, id, 3, version.into()],
            C::OptionalDeploymentWrapper(Wrapper {
                metadata: v.metadata,
                value: v.value,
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
        vec![2, space, 2, id, 5],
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
            SECRET => {
                let mut secret = version::<Secret>(e, id, v)?;
                secret.value.sealed = None;
                secret.value.value = None;
                let Some(space) = secret.value.space_id else {
                    b.core(vec![1, 18, id, 1], C::U64(id));
                    b.core(vec![1, 18, id, 2, v.into()], C::SecretWrapper(secret));
                    continue;
                };
                (space.0, 3, C::SecretWrapper(secret))
            }
            PLAIN_VALUE => {
                let plain = version::<PlainValue>(e, id, v)?;
                (plain.value.space_id.0, 4, C::PlainValueWrapper(plain))
            }
            ASSET => {
                let asset = version::<Asset>(e, id, v)?;
                let info = current::<AssetContent>(e, asset.value.content_id)?.value;
                (
                    asset.value.space_id.0,
                    6,
                    C::AssetViewWrapper(Wrapper {
                        metadata: asset.metadata,
                        value: datamodel::projections::AssetView {
                            asset: asset.value,
                            sha256: info.sha256,
                            size_bytes: info.size_bytes,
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

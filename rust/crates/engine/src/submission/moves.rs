//! A move is one client-authored proposal. Validate each stated change against
//! its predecessor. The ordinary delete check on the staged indexes catches
//! omitted referrers, including ones added earlier in this block.
use super::*;
use crate::{EntityType, references};
use datamodel::entities::reported::{InstanceStatus, RunningStatus};

impl WriteContext<'_> {
    pub(crate) fn move_entity(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
        reseal: impl FnOnce(u64, u64, &SecretSealed) -> Result<SecretSealed>,
    ) -> Result<Vec<MutationHeader>> {
        let series = match op.header.operation_id {
            DEPLOYMENT_MOVE => DEPLOYMENT,
            PLAIN_VALUE_MOVE => PLAIN_VALUE,
            ASSET_MOVE => ASSET,
            SECRET_MOVE => SECRET,
            _ => unreachable!(),
        };
        let pos = clone_position(&op, series)?;
        authorize(self, &op)?;
        let Mutation::Clone { entity, source_id } = &mut op.changes[pos] else {
            unreachable!()
        };
        let source = *source_id;
        let assigned = self.next_id(series);
        entity.assign(assigned)?;
        let mut delta = self.prepare_changes(op.changes)?;
        if delta.items.len() != delta.last.len() {
            return Err(Error::Invalid("entity named twice"));
        }
        let (grants, changes) = delta.items.split_at_mut(pos);
        for grant in grants {
            let mut refers = false;
            references::references(grant.before.as_ref().unwrap(), |target| {
                refers |= target == (DEPLOYMENT, source);
            });
            if !refers {
                return Err(Error::Invalid("unrelated grant in deployment move"));
            }
        }

        let [clone, updates @ .., delete] = changes else {
            unreachable!()
        };
        let original = delete.before.as_ref().unwrap();
        let proposed = clone.value.as_mut().unwrap();
        let space = self.check_clone(original, proposed)?;
        let version = delete.header.version - 1;
        let placeholder = (1 << 52) + pos as u64;
        let mut deployments = BTreeSet::new();
        if series == DEPLOYMENT {
            deployments.extend([source, assigned]);
        }
        for item in updates {
            let old = item.before.as_ref().unwrap();
            let stated = item.value.as_mut().unwrap();
            let mut expected = old.clone();
            rewrite(&mut expected, series, source, version, placeholder, space)?;
            if expected != *stated {
                return Err(Error::Invalid("move changes unrelated fields"));
            }
            rewrite(stated, series, placeholder, 1, assigned, space)?;
            if let Entity::Deployment(d) = stated {
                deployments.insert(d.unredacted.id);
            }
        }
        if let (Entity::Secret(old), Entity::Secret(new)) = (original, proposed) {
            new.redacted.sealed = Some(reseal(
                source,
                assigned,
                old.redacted.sealed.as_ref().unwrap(),
            )?);
        }
        let accepted = self.apply(op.header, op.signature, delta)?;
        if !deployments.is_empty() {
            self.reconcile(deployments, BTreeSet::new())?;
        }
        Ok(accepted)
    }

    fn check_clone(&self, source: &Entity, proposed: &Entity) -> Result<SpaceNumber> {
        let mut expected = source.clone();
        expected.assign(proposed.id())?;
        let (old, new) = match (&mut expected, proposed) {
            (Entity::Deployment(d), Entity::Deployment(next)) => {
                if d.unredacted.scheduling.running {
                    return Err(Error::Invalid("deployment must be stopped"));
                }
                for id in self.view().laws().deployments.active_instances(source.id()) {
                    let runner = self
                        .view()
                        .latest::<InstanceStatus>(id)?
                        .and_then(|s| s.unredacted.runner);
                    if !matches!(
                        runner.map(|r| r.status),
                        Some(RunningStatus::Stopped | RunningStatus::NoDeployment)
                    ) {
                        return Err(Error::Invalid("deployment still has an active instance"));
                    }
                }
                d.unredacted.volume_id = Some(d.unredacted.volume_id.unwrap_or(source.id()));
                (&mut d.unredacted.space_id, next.unredacted.space_id)
            }
            (Entity::PlainValue(v), Entity::PlainValue(next)) => {
                v.unredacted.directory_id = next.unredacted.directory_id;
                (&mut v.unredacted.space_id, next.unredacted.space_id)
            }
            (Entity::Asset(v), Entity::Asset(next)) => {
                v.unredacted.directory_id = next.unredacted.directory_id;
                (&mut v.unredacted.space_id, next.unredacted.space_id)
            }
            (Entity::Secret(v), Entity::Secret(next)) => {
                v.unredacted.directory_id = next.unredacted.directory_id;
                v.redacted.sealed = None;
                let (Some(old), Some(new)) = (&mut v.unredacted.space_id, next.unredacted.space_id)
                else {
                    return Err(Error::Invalid("a system secret does not move"));
                };
                (old, new)
            }
            _ => unreachable!(),
        };
        if *old == new {
            return Err(Error::Invalid("move requires two different spaces"));
        }
        *old = new;
        if expected != *proposed {
            return Err(Error::Invalid("move changes clone content"));
        }
        Ok(new)
    }
}

fn clone_position(op: &Operation, series: u32) -> Result<usize> {
    let pos = op
        .changes
        .iter()
        .take_while(|m| {
            matches!(
                m,
                Mutation::Update {
                    entity: Entity::AuthzGrant(_) | Entity::AuthzGrantTemplate(_),
                    ..
                } | Mutation::Delete {
                    entity_type: EntityType::AuthzGrant | EntityType::AuthzGrantTemplate,
                    ..
                }
            )
        })
        .count();
    let [
        Mutation::Clone { entity, source_id },
        updates @ ..,
        Mutation::Delete {
            entity_type, id, ..
        },
    ] = &op.changes[pos..]
    else {
        return Err(Error::Invalid(
            "expected clone, reference updates and delete",
        ));
    };
    if (pos != 0 && series != DEPLOYMENT)
        || entity.series() != series
        || entity.id() != 0
        || *entity_type as u32 != series
        || *source_id != *id
        || !updates.iter().all(|m| {
            matches!(
                m,
                Mutation::Update {
                    entity: Entity::Deployment(_) | Entity::NetworkPolicy(_) | Entity::Ingress(_),
                    ..
                }
            )
        })
    {
        return Err(Error::Invalid("invalid move mutations"));
    }
    Ok(pos)
}

/// Rewrite every occurrence, first to check the client's placeholder and
/// then to resolve it. A historical pin cannot become the latest value.
fn rewrite(
    entity: &mut Entity,
    series: u32,
    from: u64,
    version: u32,
    to: u64,
    space: SpaceNumber,
) -> Result<()> {
    let target = match entity {
        Entity::Deployment(d) => Target::Deployment(&mut d.unredacted.dependencies),
        Entity::Ingress(i) => Target::Ingress(i),
        Entity::NetworkPolicy(p) => Target::NetworkPolicy(p),
        _ => unreachable!(),
    };
    rewrite_target(target, series, from, version, to, space)
}

pub(crate) enum Target<'a> {
    Deployment(&'a mut DeploymentDependencies),
    Ingress(&'a mut Ingress),
    NetworkPolicy(&'a mut NetworkPolicy),
}

pub(crate) fn rewrite_target(
    entity: Target<'_>,
    series: u32,
    from: u64,
    version: u32,
    to: u64,
    space: SpaceNumber,
) -> Result<()> {
    let mut found = false;
    let mut replace = |kind: u32, id: &mut u64, pin: Option<&mut PositiveU32>| -> Result<bool> {
        if kind != series || *id != from {
            return Ok(false);
        }
        if let Some(pin) = pin {
            if pin.0 != version {
                return Err(Error::Invalid("deployment pins an older version"));
            }
            *pin = PositiveU32(1);
        }
        found = true;
        *id = to;
        Ok(true)
    };
    match entity {
        Target::Deployment(deps) => {
            for a in &mut deps.addresses {
                if replace(DEPLOYMENT, &mut a.deployment_id, None)? {
                    a.space_id = space;
                }
            }
            for m in &mut deps.volumes {
                replace(DEPLOYMENT, &mut m.deployment_id, None)?;
            }
            for v in &mut deps.plain_values {
                replace(PLAIN_VALUE, &mut v.plain_value_id, Some(&mut v.version))?;
            }
            for v in &mut deps.assets {
                replace(ASSET, &mut v.asset_id, Some(&mut v.version))?;
            }
            for v in &mut deps.secrets {
                replace(SECRET, &mut v.secret_id, Some(&mut v.version))?;
            }
        }
        Target::Ingress(i) => {
            if let IngressConfig::HttpsConfig(h) = &mut i.config
                && let Some(HttpsConfigCertSource::SecretCertSource(s)) = &mut h.cert_source
            {
                replace(SECRET, &mut s.secret.secret_id, Some(&mut s.secret.version))?;
            }
        }
        Target::NetworkPolicy(p) => {
            for peer in [&mut p.source, &mut p.destination] {
                if let NetworkPolicyPeerTarget::DeploymentPeer(d) = &mut peer.target {
                    replace(DEPLOYMENT, &mut d.deployment_id, None)?;
                }
            }
        }
    }
    if !found {
        return Err(Error::Invalid("unrelated update in move"));
    }
    Ok(())
}

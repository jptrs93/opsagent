//! A move is one client-authored proposal. Validate each stated change against
//! its predecessor. The ordinary delete check on the staged indexes catches
//! omitted referrers, including ones added earlier in this block.
use super::*;
use crate::Form;
use crate::Rule;
use crate::{Entity, EntityType, references};
use datamodel::entities::reported::{InstanceStatus, RunningStatus};

impl WriteContext<'_> {
    pub(crate) fn move_entity(
        &mut self,
        mut op: Operation,
        authorize: impl FnOnce(&Self, &Operation) -> Result<()>,
        reseal: impl FnOnce(u64, u64, &CustodialSealed) -> Result<CustodialSealed>,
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
        let Change::Clone { entity, source_id } = &mut op.changes[pos] else {
            unreachable!()
        };
        let source = *source_id;
        let assigned = self.next_id(series);
        entity.assign(assigned)?;
        if placement(series).is_some() {
            let Change::Create(p) = &mut op.changes[pos + 1] else {
                unreachable!()
            };
            p.assign(assigned)?;
        }
        let mut delta = self.prepare_changes(op.changes)?;
        if delta.items.len() != delta.last.len() {
            return Err(Error::Form(Form::EntityTwice));
        }
        let (grants, changes) = delta.items.split_at_mut(pos);
        for grant in grants {
            let mut refers = false;
            references::references(grant.before.as_ref().unwrap(), |target| {
                refers |= target == (DEPLOYMENT, source);
            });
            if !refers {
                return Err(Error::Rule(Rule::MoveReferrersDiffer));
            }
        }

        let [clone, updates @ .., delete] = changes else {
            unreachable!()
        };
        let original = delete.before.as_ref().unwrap();
        let (space, mut cloned) = self.check_clone(original, clone.value.as_ref().unwrap())?;
        let version = delete.header.version - 1;
        let placeholder = (1 << 52) + pos as u64;
        let mut deployments = BTreeSet::new();
        if series == DEPLOYMENT {
            deployments.extend([source, assigned]);
        }
        let updates = if placement(series).is_some() {
            let [created, edits @ .., removed] = updates else {
                unreachable!()
            };
            let name = |item: &EntityView| match item {
                EntityView::SecretPlacement(p) => FileName(p.redacted().key().to_owned()),
                EntityView::PlainValuePlacement(p) => FileName(p.redacted().key().to_owned()),
                EntityView::AssetPlacement(p) => FileName(p.redacted().key().to_owned()),
                _ => unreachable!(),
            };
            if name(created.value.as_ref().unwrap()) != name(removed.before.as_ref().unwrap()) {
                return Err(Error::Rule(Rule::MoveMutationsDiffer));
            }
            edits
        } else {
            updates
        };
        for item in updates {
            let mut expected = item.before.as_ref().unwrap().to_entity();
            rewrite(&mut expected, series, source, version, placeholder, space)?;
            if item.value.as_ref().unwrap().as_bytes() != expected.encoded() {
                return Err(Error::Rule(Rule::MoveMutationsDiffer));
            }
            rewrite(&mut expected, series, placeholder, 1, assigned, space)?;
            if let Entity::Deployment(d) = &expected {
                deployments.insert(d.unredacted.id);
            }
            item.value = Some((&expected).into());
        }
        if let (EntityView::Secret(old), Entity::Secret(new)) = (original, &mut cloned) {
            let sealed = old.redacted().sealed().unwrap().to_owned_record()?;
            new.redacted.sealed = Some(reseal(source, assigned, &sealed)?);
        }
        clone.value = Some((&cloned).into());
        let accepted =
            self.apply_submitted(op.header, op.signature, op.signing_context_hint, delta)?;
        if !deployments.is_empty() {
            self.reconcile(deployments, BTreeSet::new())?;
        }
        Ok(accepted)
    }

    /// The clone that the stored source and the stated destination give.
    fn check_clone(
        &self,
        source: &EntityView,
        proposed: &EntityView,
    ) -> Result<(SpaceNumber, Entity)> {
        let mut expected = source.to_entity();
        expected.assign(proposed.id())?;
        let (old, new) = match (&mut expected, proposed) {
            (Entity::Deployment(d), EntityView::Deployment(next)) => {
                if d.unredacted.scheduling.running {
                    return Err(Error::Rule(Rule::MoveNotStopped));
                }
                for id in self.view().laws().deployments.active_instances(source.id()) {
                    let runner = self
                        .view()
                        .latest_view::<InstanceStatus>(id)?
                        .and_then(|s| s.unredacted().runner().map(|r| r.status()));
                    if !matches!(
                        runner,
                        Some(RunningStatus::Stopped | RunningStatus::NoDeployment)
                    ) {
                        return Err(Error::Rule(Rule::MoveNotStopped));
                    }
                }
                d.unredacted.volume_id = Some(d.unredacted.volume_id.unwrap_or(source.id()));
                (&mut d.unredacted.space_id, next.unredacted().space_id())
            }
            (Entity::PlainValue(v), EntityView::PlainValue(next)) => {
                (&mut v.unredacted.space_id, next.unredacted().space_id())
            }
            (Entity::Asset(v), EntityView::Asset(next)) => (&mut v.space_id, next.space_id()),
            (Entity::Secret(v), EntityView::Secret(next)) => {
                v.redacted.sealed = None;
                let old = v
                    .unredacted
                    .space_id
                    .as_mut()
                    .ok_or(Error::Rule(Rule::MoveOfSystemSecret))?;
                let new = next
                    .unredacted()
                    .space_id()
                    .ok_or(Error::Rule(Rule::MoveToSystemSecret))?;
                (old, new)
            }
            _ => unreachable!(),
        };
        if *old == new {
            return Err(Error::Rule(Rule::MoveSameSpace));
        }
        *old = new;
        if proposed.as_bytes() != expected.encoded() {
            return Err(Error::Rule(Rule::MoveMutationsDiffer));
        }
        Ok((new, expected))
    }
}

fn clone_position(op: &Operation, series: u32) -> Result<usize> {
    let pos = op
        .changes
        .iter()
        .take_while(|m| {
            matches!(
                m,
                Change::Update {
                    entity: EntityView::SpaceGrant(_) | EntityView::SpaceGrantTemplate(_),
                    ..
                } | Change::Delete {
                    entity_type: EntityType::SpaceGrant | EntityType::SpaceGrantTemplate,
                    ..
                }
            )
        })
        .count();
    let [
        Change::Clone { entity, source_id },
        updates @ ..,
        Change::Delete {
            entity_type, id, ..
        },
    ] = &op.changes[pos..]
    else {
        return Err(Error::Rule(Rule::MoveShape));
    };
    let updates = if let Some(s) = placement(series) {
        let [
            Change::Create(p),
            edits @ ..,
            Change::Delete {
                entity_type, id, ..
            },
        ] = updates
        else {
            return Err(Error::Rule(Rule::MoveShape));
        };
        if p.series() != s || p.id() != 0 || *entity_type as u32 != s || id != source_id {
            return Err(Error::Rule(Rule::MoveShape));
        }
        edits
    } else {
        updates
    };
    if (pos != 0 && series != DEPLOYMENT)
        || entity.series() != series
        || entity.id() != 0
        || *entity_type as u32 != series
        || *source_id != *id
        || !updates.iter().all(|m| {
            matches!(
                m,
                Change::Update {
                    entity: EntityView::Deployment(_)
                        | EntityView::NetworkPolicy(_)
                        | EntityView::Ingress(_),
                    ..
                }
            )
        })
    {
        return Err(Error::Rule(Rule::MoveShape));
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
        Entity::Deployment(d) => Target::Deployment(&mut d.unredacted),
        Entity::Ingress(i) => Target::Ingress(i),
        Entity::NetworkPolicy(p) => Target::NetworkPolicy(p),
        _ => unreachable!(),
    };
    rewrite_target(target, series, from, version, to, space)
}

pub(crate) enum Target<'a> {
    Deployment(&'a mut datamodel::partitions::unredacted::Deployment),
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
                return Err(Error::Rule(Rule::MoveReferrerPinsOldVersion));
            }
            *pin = PositiveU32(1);
        }
        found = true;
        *id = to;
        Ok(true)
    };
    match entity {
        Target::Deployment(d) => {
            for target in &mut d.spec.as_container_mut().networking.connects_to {
                if let NetworkingConfigConnectsTo::DeploymentTarget(t) = target {
                    replace(DEPLOYMENT, &mut t.deployment_id, None)?;
                }
            }
            let deps = &mut d.dependencies;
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
        return Err(Error::Rule(Rule::MoveReferrersDiffer));
    }
    Ok(())
}

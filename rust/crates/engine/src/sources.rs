//! Source definitions are pinned for input verification. Availability and
//! the credential used for a fetch always come from the live definition.
use crate::{
    Engine, EntityRecord, EntityView, Error, Result, View, hold, law, resources::wants_running,
    series::*,
};
use datamodel::views::unredacted as visible;
use datamodel::{
    entities::core::*,
    protocols::{ReleaseContext, ReleasePurpose, Requester},
};
use ring::signature::{ED25519, UnparsedPublicKey};
use std::collections::{BTreeMap, BTreeSet};

pub fn available(source: &Source, space: SpaceNumber) -> bool {
    match source.space_id {
        Some(owner) => owner == space,
        None => source.available_to.contains(&space),
    }
}

/// Compare the public input commitments for both permission checks and
/// validation. A change needs the current definition, even for a stopped
/// deployment. An unchanged pin keeps its original verification policy.
pub(crate) fn input_changed(
    input: visible::ContainerSpecView<&[u8]>,
    previous: Option<visible::ContainerSpecView<&[u8]>>,
) -> bool {
    previous.is_none_or(|old| {
        input.source_ref() != old.source_ref()
            || input.input_digest() != old.input_digest()
            || input.artifact_sha256() != old.artifact_sha256()
            || input.input_signature() != old.input_signature()
    })
}

pub(crate) fn permits_fetch(source: &Source, space: SpaceNumber, pin: &SecretRef) -> bool {
    available(source, space) && source.credential.as_ref() == Some(pin)
}

pub(crate) fn validate_source(source: &Source, before: Option<&Source>) -> Result<()> {
    crate::validation::label(&source.name.0)?;
    hold(
        before.is_none_or(|old| old.space_id == source.space_id && old.origin == source.origin),
        &law::SOURCE_SCOPE_FIXED,
    )?;
    hold(
        (source.space_id.is_none() || source.available_to.is_empty())
            && source.available_to.iter().collect::<BTreeSet<_>>().len()
                == source.available_to.len(),
        &law::SOURCE_AVAILABILITY,
    )?;
    let origin = match &source.origin {
        SourceOrigin::SourceRepository(r) => &r.repo.0,
        SourceOrigin::SourceImage(i) => &i.image.0,
    };
    hold(!origin.is_empty(), &law::NON_EMPTY_STRING_NOT_EMPTY)?;
    if let SourceVerification::SignedInput(s) = &source.verification {
        hold(!s.signing_keys.is_empty(), &law::SIGNED_INPUT_KEYS_REQUIRED)?;
    }
    Ok(())
}

pub fn matches_origin(origin: &SourceOrigin, input: &ContainerSource) -> bool {
    match (origin, input) {
        (SourceOrigin::SourceRepository(r), ContainerSource::NixImageBuild(b)) => r.repo == b.repo,
        (SourceOrigin::SourceImage(i), ContainerSource::RemoteImage(b)) => i.image == b.image,
        _ => false,
    }
}

pub fn verify_input(cluster: [u8; 32], definition: &Source, deployment: &Deployment) -> Result<()> {
    let spec = deployment.unredacted.spec.as_container();
    let input = &deployment.redacted.spec.as_container().container.source;
    hold(
        spec.input_digest == datamodel::signing::input_digest(input)
            && definition.id == spec.source_ref.source_id
            && matches_origin(&definition.origin, input),
        &law::DEPLOYMENT_AUTHORISED_ORIGIN,
    )?;
    let running = deployment.unredacted.scheduling.running;
    let immutable = match input {
        ContainerSource::NixImageBuild(b) => {
            // A commit identifies the build input, not the resulting image.
            b.version
                .as_ref()
                .is_some_and(|v| v.0.len() == 40 && v.0.bytes().all(|c| c.is_ascii_hexdigit()))
        }
        ContainerSource::RemoteImage(b) => b.version.is_some() && spec.artifact_sha256.is_some(),
    };
    hold(
        immutable || (!running && spec.input_signature.is_none()),
        &law::DEPLOYMENT_SIGNED_INPUT,
    )?;
    verify_evidence(cluster, definition, spec, running)
}

/// The redacted stream proves that a key signed the declared digest.
/// The worker and full verifier additionally check the private input bytes.
pub(crate) fn verify_evidence(
    cluster: [u8; 32],
    definition: &Source,
    spec: &datamodel::partitions::unredacted::ContainerSpec,
    running: bool,
) -> Result<()> {
    hold(
        match definition.origin {
            SourceOrigin::SourceRepository(_) => spec.artifact_sha256.is_none(),
            SourceOrigin::SourceImage(_) => {
                (!running && spec.input_signature.is_none()) || spec.artifact_sha256.is_some()
            }
        },
        &law::DEPLOYMENT_SIGNED_INPUT,
    )?;
    match (&definition.verification, &spec.input_signature) {
        (SourceVerification::PinnedInput(_), None) => Ok(()),
        (SourceVerification::SignedInput(_), None) if !running => Ok(()),
        (SourceVerification::SignedInput(keys), Some(signature)) => {
            let digest = datamodel::signing::source_input(
                cluster,
                &spec.source_ref,
                spec.input_digest,
                spec.artifact_sha256,
            );
            hold(
                keys.signing_keys.iter().any(|key| {
                    UnparsedPublicKey::new(&ED25519, key)
                        .verify(&digest, signature)
                        .is_ok()
                }),
                &law::DEPLOYMENT_SIGNED_INPUT,
            )
        }
        _ => Err(Error::Law(&law::DEPLOYMENT_SIGNED_INPUT)),
    }
}

fn credential_scope(
    source: &Source,
    space: Option<SpaceNumber>,
    purpose: Option<SystemSecretPurpose>,
) -> bool {
    source.space_id == space
        && (space.is_some() || purpose == Some(SystemSecretPurpose::SourceCredential))
}

fn ids(view: &View<'_>, series: u32) -> BTreeSet<u64> {
    view.open
        .live_ids(series)
        .chain(
            view.operation
                .last
                .keys()
                .filter_map(|&(s, id)| (s == series).then_some(id)),
        )
        .collect()
}

fn definitions(view: &View<'_>) -> Result<()> {
    let mut names = BTreeSet::new();
    let mut credentials = BTreeMap::new();
    let mut removed = BTreeSet::new();
    for id in ids(view, SOURCE) {
        let Some(source) = view.latest::<Source>(id)? else {
            removed.insert(id);
            continue;
        };
        if let Some(pin) = &source.credential {
            let secret = view.pinned_view::<Secret>(pin.secret_id, pin.version.0)?;
            let value = secret.unredacted();
            hold(
                credential_scope(&source, value.space_id(), value.purpose()),
                &law::SOURCE_CREDENTIAL_SCOPE,
            )?;
            if source.space_id.is_none() {
                hold(
                    credentials
                        .insert(pin.secret_id, source.origin.clone())
                        .is_none_or(|old| old == source.origin),
                    &law::SOURCE_DEDICATED_CREDENTIAL,
                )?;
            }
        }
        hold(
            names.insert((source.space_id, source.name)),
            &law::SOURCE_SOURCE_NAME,
        )?;
    }
    // An old deployment version can still be draining after the deployment
    // has changed its input or been deleted.
    if !removed.is_empty() {
        for id in ids(view, INSTANCE) {
            if let Some(i) = view.latest_view::<Instance>(id)?
                && wants_running(i.state())
            {
                let d = i.deployment();
                let pin = view.pinned_view::<Deployment>(d.deployment_id(), d.version().0)?;
                hold(
                    !removed.contains(
                        &pin.unredacted()
                            .spec()
                            .as_container()
                            .source_ref()
                            .source_id(),
                    ),
                    &law::SOURCE_DELETION,
                )?;
            }
        }
    }
    Ok(())
}

pub(crate) fn validate(view: &View<'_>) -> Result<()> {
    if view.operation.affects(&[SOURCE]) {
        definitions(view)?;
    }
    for item in &view.operation.items {
        match &item.value {
            Some(EntityView::Deployment(d)) => {
                let deployment = d.to_owned_record()?;
                let spec = deployment.unredacted.spec.as_container();
                let source = &spec.source_ref;
                let changed = input_changed(
                    d.unredacted().spec().as_container(),
                    item.before
                        .as_ref()
                        .map(|old| Deployment::viewed(old).unredacted().spec().as_container()),
                );
                if changed || deployment.unredacted.scheduling.running {
                    let current = view.require::<Source>(source.source_id)?;
                    hold(
                        available(&current, deployment.unredacted.space_id)
                            && (!changed
                                || view.current_version::<Source>(source.source_id)?
                                    == Some(source.version.0)),
                        &law::DEPLOYMENT_AUTHORISED_ORIGIN,
                    )?;
                }
                let pinned = view
                    .pinned_view::<Source>(source.source_id, source.version.0)?
                    .to_owned_record()?;
                verify_input(view.open.verified().cluster_id, &pinned, &deployment)?;
            }
            Some(EntityView::Instance(i))
                if wants_running(i.state())
                    && item
                        .before
                        .as_ref()
                        .is_none_or(|old| !wants_running(Instance::viewed(old).state())) =>
            {
                let d = i.deployment();
                let pin = view.pinned_view::<Deployment>(d.deployment_id(), d.version().0)?;
                let pinned = pin.unredacted();
                let source =
                    view.require::<Source>(pinned.spec().as_container().source_ref().source_id())?;
                hold(
                    pinned.scheduling().running() && available(&source, pinned.space_id()),
                    &law::DEPLOYMENT_AUTHORISED_ORIGIN,
                )?;
            }
            _ => {}
        }
    }
    Ok(())
}

impl Engine {
    pub fn source_credential(
        &self,
        node: u64,
        context: &ReleaseContext,
    ) -> Result<CustodialSealed> {
        self.require_member(node)?;
        if context.requester != Requester::Node
            || context.requester_id != node
            || context.purpose != ReleasePurpose::SourceFetch
            || context.cluster != self.verified().cluster_id
        {
            return Err(Error::Denied);
        }
        let instance = self
            .latest_view::<Instance>(context.instance_id.ok_or(Error::Denied)?)?
            .and_then(|v| v.value)
            .filter(|i| i.node_id() == node && wants_running(i.state()))
            .ok_or(Error::Denied)?;
        let pin = instance.deployment();
        let deployment = self
            .version_view::<Deployment>(pin.deployment_id(), pin.version().0)?
            .and_then(|v| v.value)
            .ok_or(Error::Denied)?;
        let v = deployment.unredacted();
        let source = self
            .latest::<Source>(v.spec().as_container().source_ref().source_id())?
            .and_then(|v| v.value)
            .filter(|s| permits_fetch(s, v.space_id(), &context.reference))
            .ok_or(Error::Denied)?;
        self.source_secret(&source)?
            .map(|(_, sealed)| sealed)
            .ok_or(Error::Denied)
    }

    pub(crate) fn source_secret(&self, source: &Source) -> Result<Option<(u64, CustodialSealed)>> {
        let Some(pin) = &source.credential else {
            return Ok(None);
        };
        let secret = self
            .version_view::<Secret>(pin.secret_id, pin.version.0)?
            .and_then(|v| v.value)
            .filter(|s| {
                credential_scope(source, s.unredacted().space_id(), s.unredacted().purpose())
            })
            .ok_or(Error::Denied)?;
        let sealed = secret
            .redacted()
            .sealed()
            .ok_or(Error::Denied)?
            .to_owned_record()?;
        Ok(Some((pin.secret_id, sealed)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    #[test]
    fn signed_input_binds_the_cluster_definition_input_and_executable() -> Result<()> {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap();
        let cluster = [42; 32];
        let mut source = crate::tests::source(&[1]);
        source.verification = SourceVerification::SignedInput(SignedInput {
            signing_keys: vec![pair.public_key().as_ref().try_into().unwrap()],
        });
        let mut deployment = crate::tests::deployment(2, 1, 1);
        assert!(verify_input(cluster, &source, &deployment).is_err());
        let spec = deployment.unredacted.spec.as_container_mut();
        let digest = datamodel::signing::source_input(
            cluster,
            &spec.source_ref,
            spec.input_digest,
            spec.artifact_sha256,
        );
        spec.input_signature = Some(pair.sign(&digest).as_ref().try_into().unwrap());
        verify_input(cluster, &source, &deployment)?;
        assert!(verify_input([43; 32], &source, &deployment).is_err());
        for change in 0..5 {
            let mut changed = deployment.clone();
            let spec = changed.unredacted.spec.as_container_mut();
            match change {
                0 => spec.source_ref.version = PositiveU32(2),
                1 => spec.artifact_sha256 = None,
                2 => spec.artifact_sha256 = Some([7; 32]),
                3 => spec.input_digest[0] ^= 1,
                _ => {
                    let ContainerSource::RemoteImage(image) =
                        &mut changed.redacted.spec.as_container_mut().container.source
                    else {
                        unreachable!()
                    };
                    image.version = Some(NonEmptyString("2".into()));
                }
            }
            assert!(verify_input(cluster, &source, &changed).is_err());
        }
        deployment.unredacted.scheduling.restart_generation += 1;
        verify_input(cluster, &source, &deployment)?;
        source.verification = SourceVerification::SignedInput(SignedInput {
            signing_keys: vec![[12; 32]],
        });
        assert!(verify_input(cluster, &source, &deployment).is_err());
        Ok(())
    }

    #[test]
    fn local_ownership_never_expands_to_published_spaces() -> Result<()> {
        let mut source = crate::tests::source(&[2]);
        source.space_id = Some(SpaceNumber(1));
        assert!(!available(&source, SpaceNumber(2)));
        assert!(validate_source(&source, None).is_err());
        source.available_to.clear();
        validate_source(&source, None)?;
        assert!(available(&source, SpaceNumber(1)));
        let mut moved = source.clone();
        moved.space_id = Some(SpaceNumber(2));
        assert!(validate_source(&moved, Some(&source)).is_err());
        assert!(!credential_scope(
            &source,
            None,
            Some(SystemSecretPurpose::SourceCredential)
        ));
        assert!(!credential_scope(
            &crate::tests::source(&[1]),
            None,
            Some(SystemSecretPurpose::WorkloadCaKey)
        ));
        Ok(())
    }
}

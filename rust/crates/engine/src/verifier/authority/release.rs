//! Releases are transient. A leader binds the request to the authenticated
//! caller. A custodian checks the signature independently against its replay.
use super::*;
use crate::{Caller, Engine, permissions::State};
use datamodel::{
    Record,
    control::SigningKey,
    protocols::{
        CustodialWriteParts, CustodySource, CustodySourceHolder, KeyRequest, ReleasePurpose,
        ReleaseRequest, Requester,
    },
};
use sha2::{Digest, Sha256};

fn check_request(
    request: &ReleaseRequest,
    cluster: [u8; 32],
    control_head: [u8; 32],
    through: u64,
    now: i64,
) -> Result<()> {
    let c = &request.context;
    require(
        c.cluster == cluster
            && c.control_head == control_head
            && (1..=through).contains(&c.observed_block)
            && (1..=60_000).contains(&c.expires_at.saturating_sub(now))
            && c.requester_id != 0
            && c.reference.secret_id != 0
            && c.reference.version.0 != 0
            && request.recipient.public_key != [0; 32]
            && (c.requester == Requester::Node) == (c.purpose != ReleasePurpose::SessionReveal)
            && match c.purpose {
                ReleasePurpose::SourceFetch => matches!(c.instance_id, Some(1..)),
                _ => c.instance_id.is_none(),
            },
    )
}

impl Engine {
    /// Call before a release and again after any reverse exchange. Resource
    /// access is checked separately for the exact requested version.
    pub fn check_release(&self, caller: Caller, now: i64, request: &ReleaseRequest) -> Result<()> {
        let head = self.head().ok_or(Error::Denied)?;
        check_request(
            request,
            self.verified().cluster_id,
            self.verified().control_head,
            head.block_seq.0,
            now,
        )?;
        let c = &request.context;
        let id = c.requester_id;
        let state = State::Committed(self);
        let user = |key, owner| -> Result<()> {
            let parent = state.require_view::<UserKey>(key)?;
            require(
                parent.user_id() == owner
                    && parent.status() == UserKeyStatus::Active
                    && self.session_identity(caller, now)?.principal_id == owner,
            )
        };
        let key = match (caller, c.requester) {
            (Caller::UserSession(_), Requester::UserSigningKey) => {
                let row = self
                    .latest_view::<UserSigningKey>(id)?
                    .ok_or(Error::Denied)?;
                let k = row.value.ok_or(Error::Denied)?;
                require(admission::user_signer_active(
                    k.status(),
                    k.lifetime(),
                    row.metadata.acceptance.time,
                    now,
                ))?;
                user(k.user_key_id(), k.user_id())?;
                k.public_key()
            }
            (Caller::AgentSession(_), Requester::AgentSigningKey) => {
                let record = self
                    .latest_view::<AgentSigningKey>(id)?
                    .ok_or(Error::Denied)?;
                let k = record.value.ok_or(Error::Denied)?;
                require(agent::active(
                    k.status(),
                    k.lifetime(),
                    record.metadata.acceptance.time,
                    now,
                ))?;
                user(k.user_key_id().ok_or(Error::Denied)?, k.user_id())?;
                k.public_key()
            }
            (Caller::InstanceSession(session), Requester::InstanceSession) if session == id => {
                self.session_identity(caller, now)?;
                state
                    .require_view::<InstanceSession>(id)?
                    .unredacted()
                    .signing_public_key()
                    .ok_or(Error::Denied)?
            }
            (Caller::Node(node), Requester::Node) if node == id => {
                self.require_member(id)?;
                state
                    .require_view::<Node>(id)?
                    .unredacted()
                    .signing_key()
                    .public_key()
                    .try_into()
                    .map_err(|_| Error::Denied)?
            }
            _ => return Err(Error::Denied),
        };
        ed(&key, &request.digest(), &request.signature)
    }
}

impl CoreVerifier {
    /// What a holder checks of a request for key material against its
    /// verified history before it gives a share: the control head, the
    /// node of the principal that asks, its appointment and its signature.
    /// Return the cluster ID and the signing key of that principal.
    pub fn transfer_admission(&self, request: &KeyRequest) -> Result<([u8; 32], SigningKey)> {
        let control = self.control.as_ref().ok_or(Error::Denied)?;
        let key = crate::custody::check_transfer(
            control,
            request,
            |_| true,
            |id| Ok(self.get::<CustodialKey>(id)?.scope().into()),
            |scope| crate::custody::live_scope(scope, |id| self.live((SPACE, id)).is_ok()),
        )?;
        Ok((control.cluster_id, key))
    }

    /// The signing key of a principal that a member node is bound to, as a
    /// node checks the sender of key material against its verified history.
    pub fn principal_key(&self, principal: u32) -> Result<SigningKey> {
        let control = self.control.as_ref().ok_or(Error::Denied)?;
        let principal = ::control::principal(&control.state, principal).ok_or(Error::Denied)?;
        Ok(principal.keys.signing_key.clone())
    }

    fn assigned_input(&self, node: u64, pin: (u64, u32)) -> Result<bool> {
        let member = self.member(node)?;
        for instance in self.all::<Instance>() {
            if instance.node_id() == node && crate::resources::wants_running(instance.state()) {
                let d = instance.deployment();
                if self
                    .deployment_secrets
                    .get(&(d.deployment_id(), d.version().0))
                    .is_some_and(|pins| pins.contains(&pin))
                {
                    return Ok(true);
                }
            }
        }
        for ingress in self.all::<Ingress>() {
            let Some(target) = ingress.deployment_id() else {
                continue;
            };
            let assigned = match deployments::node(&self.get::<Deployment>(target)?) {
                Some(id) => id == node,
                None => self.all::<Instance>().any(|i| {
                    i.state() == InstanceTarget::RunServing
                        && i.deployment().deployment_id() == target
                        && i.node_id() == node
                }),
            };
            if !assigned || !crate::ingress::publishes(&ingress, &member) {
                continue;
            }
            if let Some(secret) = ingress.certificate_secret() {
                if (secret.secret_id(), secret.version().0) == pin {
                    return Ok(true);
                }
            } else if ingress.acme_method().is_some() {
                let latest = self
                    .all::<AcmeIssuanceAttempt>()
                    .filter(|a| {
                        a.hostname() == ingress.hostname() && a.state() == AcmeIssuanceState::Issued
                    })
                    .last();
                if let Some(cert) = latest.as_ref().and_then(|a| a.certificate()) {
                    let secret = cert.secret();
                    if (secret.secret_id(), secret.version().0) == pin {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    /// The custodian checks the signed pin and source before using its share.
    /// A stale custodian refuses until the normal subscription catches up.
    pub fn check_contribution(
        &self,
        node: u64,
        now: i64,
        request: &ReleaseRequest,
        source: CustodySource,
        parts: &CustodialWriteParts,
    ) -> Result<()> {
        let control = self.control.as_ref().ok_or(Error::Denied)?;
        let cluster = control.cluster_id;
        let state = &control.state;
        if state.verification.value.write_trust == WriteTrust::VerifiedWrites {
            require(self.policy.as_ref().is_some_and(|p| p.tenant == cluster))?;
        }
        // Trust controls verification of the history that supplied the keys.
        // Every release itself needs a valid signature in either mode.
        check_request(request, cluster, control.control_head, self.through, now)?;
        let c = &request.context;
        let id = c.requester_id;
        let key = match c.requester {
            Requester::UserSigningKey => self.signer(id, now)?.public_key(),
            Requester::AgentSigningKey => {
                let k = self.get::<AgentSigningKey>(id)?;
                self.credential(k.user_key_id().ok_or(Error::Denied)?, k.user_id())?;
                require(agent::active(
                    k.status(),
                    k.lifetime(),
                    self.rows[&(AGENT_SIGNING_KEY, id)].accepted_at,
                    now,
                ))?;
                k.public_key()
            }
            Requester::InstanceSession => self.instance_key(id, now)?,
            Requester::Node => {
                let key = self.member(id)?.signing_key().public_key();
                key.try_into().map_err(|_| Error::Denied)?
            }
        };
        ed(&key, &request.digest(), &request.signature)?;
        let key = &parts.custody.key;
        let pin = (c.reference.secret_id, c.reference.version.0);
        let commitments = datamodel::signing::part_hashes(
            key.id,
            &parts.encrypted_value.0,
            Sha256::digest(parts.wrap.encoded()).into(),
        );
        let secret = self.secret_parts.get(&pin).ok_or(Error::Denied)?;
        require(secret.parts == commitments)?;
        let subject = match c.requester {
            Requester::UserSigningKey => {
                Some(Subject::User(self.get::<UserSigningKey>(id)?.user_id()))
            }
            Requester::AgentSigningKey => {
                Some(Subject::User(self.get::<AgentSigningKey>(id)?.user_id()))
            }
            Requester::InstanceSession => Some(Subject::from(
                self.get::<InstanceSession>(id)?.service_account(),
            )),
            Requester::Node => None,
        };
        if let Some(subject) = subject {
            require(
                !secret.internal
                    && self
                        .permissions(subject, c.requester == Requester::AgentSigningKey)?
                        .secret(AuthzSecretPermission::Reveal, secret.space.map(|s| s.0)),
            )?;
        } else {
            if let Some(instance) = c.instance_id {
                let i = self.get::<Instance>(instance)?;
                require(i.node_id() == id && crate::resources::wants_running(i.state()))?;
                let d = self.rows[&(INSTANCE, instance)]
                    .assignment
                    .as_ref()
                    .ok_or(Error::Denied)?;
                let source = self
                    .get::<Source>(d.spec().as_container().source_ref().source_id())?
                    .to_owned_record()?;
                require(
                    crate::sources::permits_fetch(&source, d.space_id(), &c.reference)
                        && (secret.space.is_some()
                            || self.system_source_credentials.contains(&pin))
                        && secret.space == source.space_id,
                )?;
            } else {
                require(self.assigned_input(id, pin)?)?;
            }
        }
        require(
            parts.custody.cluster == cluster
                && self.get::<SystemConfig>(1)?.custody_suite() == parts.custody.suite
                && self.get::<CustodialKey>(key.id)? == datamodel::views::of(key),
        )?;
        let holder = match (parts.custody.suite, source.holder) {
            (CustodySuite::Standard, CustodySourceHolder::CustodyEntitlementId(id)) => {
                Holder::Entitlement(id)
            }
            (CustodySuite::Standard, CustodySourceHolder::LeaderAndStandbys(_)) => {
                Holder::LeaderAndStandbys
            }
            (CustodySuite::Tdh2a, CustodySourceHolder::CustodianPairId(id)) => {
                let pair = self.get::<CustodianPair>(id)?;
                require(pair.key_id() == key.id)?;
                pair.holder().into()
            }
            _ => return Err(Error::Denied),
        };
        let principal = if crate::hosting::standalone(node) {
            let id = node as u32;
            require(crate::hosting::principal_route(id) == node && self.bound(id).is_none())?;
            id
        } else {
            crate::validation::node_principal(state, &self.member(node)?).ok_or(Error::Denied)?
        };
        require(crate::custody::may_act(
            state,
            principal,
            holder,
            key.scope(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::protocols::{CustodyKeyContext, DataKeyWrap};
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn sign(request: &mut ReleaseRequest, seed: u8) {
        let key = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        request.signature = key.sign(&request.digest()).as_ref().try_into().unwrap();
    }

    #[test]
    fn a_custodian_checks_the_signer_and_the_exact_pinned_material() -> Result<()> {
        for trust in [WriteTrust::TrustedLeader, WriteTrust::VerifiedWrites] {
            check_release_history(trust)?;
        }
        Ok(())
    }

    fn check_source_fetch(
        history: &mut CoreVerifier,
        mut request: ReleaseRequest,
        holder: CustodySource,
        parts: &CustodialWriteParts,
    ) -> Result<()> {
        let deployment = crate::tests::deployment(2, 1, 1);
        let mut definition = crate::tests::source(&[]);
        definition.space_id = Some(SpaceNumber(1));
        definition.credential = Some(request.context.reference.clone());
        let instance = Instance {
            id: 2,
            node_id: 1,
            instance_ordinal: 2,
            state: InstanceTarget::RunServing,
            deployment: DeploymentRef {
                deployment_id: 2,
                version: PositiveU32(1),
            },
            pending_resource: None,
            ending: None,
        };
        let row = |value: crate::Entity| Row {
            value: Some(CoreView::Whole(EntityView::from(&value))),
            version: 1,
            accepted_at: 23,
            parts: vec![],
            references: BTreeSet::new(),
            claims: vec![],
            account: None,
            assignment: None,
        };
        history
            .rows
            .insert((SOURCE, 1), row(definition.clone().into()));
        let mut assigned = row(instance.into());
        assigned.assignment = Some(datamodel::views::of(&deployment.unredacted));
        history.rows.insert((INSTANCE, 2), assigned);

        request.context.purpose = ReleasePurpose::SourceFetch;
        request.context.instance_id = Some(2);
        sign(&mut request, 2);
        history.check_contribution(1, 30, &request, holder, parts)?;

        let mut substituted = request.clone();
        substituted.context.instance_id = Some(3);
        assert!(
            history
                .check_contribution(1, 30, &substituted, holder, parts)
                .is_err()
        );
        sign(&mut substituted, 2);
        assert!(
            history
                .check_contribution(1, 30, &substituted, holder, parts)
                .is_err()
        );
        substituted.context.instance_id = None;
        sign(&mut substituted, 2);
        assert!(
            history
                .check_contribution(1, 30, &substituted, holder, parts)
                .is_err()
        );

        definition.credential = None;
        history.rows.insert((SOURCE, 1), row(definition.into()));
        assert!(
            history
                .check_contribution(1, 30, &request, holder, parts)
                .is_err()
        );
        Ok(())
    }

    fn check_release_history(trust: WriteTrust) -> Result<()> {
        let (mut history, request) = crate::integration::release_history(trust)?;
        let parts = CustodialWriteParts {
            custody: CustodyKeyContext {
                cluster: request.context.cluster,
                suite: CustodySuite::Standard,
                key: CustodialKey {
                    id: 2,
                    scope: datamodel::custody::Scope::Space(SpaceNumber(1)).into(),
                    epoch: PositiveU64(1),
                    state: CustodialKeyState::Established(Established {
                        public_key: [4; 32],
                    }),
                },
            },
            encrypted_value: NonEmptyBytes(vec![9; 32]),
            wrap: DataKeyWrap {
                point: [1; 32],
                ciphertext: vec![2; 64],
                challenge: [3; 32],
                response: [4; 32],
                second: None,
                origin: [5; 32],
            },
        };
        // The permanent key and user signing key came from replay.
        // Add a delegated agent and the public custody records.
        let agent_key = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
        for (key, value) in [
            (
                (AGENT_SIGNING_KEY, 1),
                AgentSigningKey {
                    id: 1,
                    user_id: 1,
                    user_key_id: Some(1),
                    public_key: agent_key.public_key().as_ref().try_into().unwrap(),
                    lifetime: 100,
                    status: AgentSigningKeyStatus::Active,
                }
                .into(),
            ),
            ((CUSTODIAL_KEY, 2), parts.custody.key.clone().into()),
            (
                (SPACE_GRANT, 1),
                SpaceGrant {
                    id: 1,
                    space_id: SpaceNumber(1),
                    name: None,
                    disabled: false,
                    subjects: SpaceGrantSubjects::AuthzExactUsers(AuthzExactUsers {
                        users: vec![1],
                    }),
                    terms: SpaceGrantTerms {
                        grant: SpaceGrantTermsGrant::SpaceRules(crate::builtin::space_admin().spec),
                    },
                }
                .into(),
            ),
        ] {
            history.rows.insert(
                key,
                Row {
                    value: Some(CoreView::Whole(EntityView::from(&value))),
                    version: 1,
                    accepted_at: 23,
                    parts: vec![],
                    references: BTreeSet::new(),
                    claims: vec![],
                    account: None,
                    assignment: None,
                },
            );
        }
        history.secret_parts.insert(
            (7, 2),
            SecretVersion {
                space: Some(SpaceNumber(1)),
                internal: false,
                parts: datamodel::signing::part_hashes(
                    2,
                    &parts.encrypted_value.0,
                    Sha256::digest(parts.wrap.encoded()).into(),
                ),
            },
        );
        let state = &history.control().expect("a founded cluster").state;
        let held = ::control::entitlement(state, ::control::leader(state).id)
            .expect("the entitlement of the founding leader")
            .value
            .id;
        let entitlement = |id| CustodySource {
            holder: CustodySourceHolder::CustodyEntitlementId(id),
        };
        let source = entitlement(held);
        let check = |r: &ReleaseRequest| history.check_contribution(1, 30, r, source, &parts);
        check(&request)?;
        let mut forged = request.clone();
        forged.signature = [0; 64];
        assert!(check(&forged).is_err());
        forged = request.clone();
        forged.recipient.public_key[0] ^= 1;
        assert!(check(&forged).is_err());
        forged = request.clone();
        forged.context.control_head[0] ^= 1;
        sign(&mut forged, 5);
        assert!(check(&forged).is_err());
        forged = request.clone();
        forged.context.observed_block += 1;
        sign(&mut forged, 5);
        assert!(check(&forged).is_err());
        forged = request.clone();
        forged.context.reference.version = PositiveU32(3);
        sign(&mut forged, 5);
        assert!(check(&forged).is_err());
        forged = request.clone();
        forged.context.expires_at = 60_031;
        sign(&mut forged, 5);
        assert!(check(&forged).is_err());
        assert!(
            history
                .check_contribution(1, 300, &request, source, &parts)
                .is_err()
        );
        assert!(
            history
                .check_contribution(1, 30, &request, entitlement(held + 1), &parts)
                .is_err()
        );
        let mut substituted = parts.clone();
        substituted.wrap.origin[0] ^= 1;
        assert!(
            history
                .check_contribution(1, 30, &request, source, &substituted)
                .is_err()
        );
        let mut node = request.clone();
        node.context.requester = Requester::Node;
        node.context.purpose = ReleasePurpose::RuntimeInput;
        sign(&mut node, 2);
        // A node signature alone cannot authorise an unassigned pin.
        assert!(check(&node).is_err());
        node.signature = [0; 64];
        assert!(check(&node).is_err());
        let mut delegated = request.clone();
        delegated.context.requester = Requester::AgentSigningKey;
        sign(&mut delegated, 5);
        assert!(check(&delegated).is_err());
        sign(&mut delegated, 8);
        assert!(check(&delegated).is_err());

        // A holder ahead of the requester uses its current permissions.
        history.through += 1;
        history.check_contribution(1, 30, &request, source, &parts)?;
        let grant = history.rows.remove(&(SPACE_GRANT, 1)).unwrap();
        assert!(matches!(
            history.check_contribution(1, 30, &request, source, &parts),
            Err(Error::Denied)
        ));
        history.rows.insert((SPACE_GRANT, 1), grant);
        check_source_fetch(&mut history, node, source, &parts)?;
        let grant = SpaceGrant {
            id: 1,
            space_id: SpaceNumber(1),
            name: None,
            disabled: false,
            subjects: SpaceGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![1] }),
            terms: SpaceGrantTerms {
                grant: SpaceGrantTermsGrant::SpaceRules(SpaceRules {
                    rules: vec![SpaceRule {
                        effect: SpaceRuleEffect::AuthzAllow(AuthzAllow {
                            delegation_allowed: true,
                        }),
                        kind: SpaceRuleKind::AuthzSecretRule(AuthzSecretRule {
                            permissions: vec![AuthzSecretPermission::Reveal],
                        }),
                    }],
                }),
            },
        };
        history.rows.get_mut(&(SPACE_GRANT, 1)).unwrap().value = Some(CoreView::Whole(
            EntityView::from(&crate::Entity::from(grant)),
        ));
        history.check_contribution(1, 30, &delegated, source, &parts)?;
        assert!(
            history
                .check_contribution(1, 123, &delegated, source, &parts)
                .is_err()
        );
        // A live signing key loses authority with its parent.
        let key = revoked(&history.get::<UserKey>(1)?)?;
        history.rows.get_mut(&(USER_KEY, 1)).unwrap().value =
            Some(CoreView::Whole(EntityView::UserKey(key)));
        assert!(
            history
                .check_contribution(1, 30, &delegated, source, &parts)
                .is_err()
        );
        assert!(
            history
                .check_contribution(1, 30, &request, source, &parts)
                .is_err()
        );
        Ok(())
    }
}

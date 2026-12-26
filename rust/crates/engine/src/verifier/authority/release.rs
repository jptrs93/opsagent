//! Releases are transient. A leader binds the request to the authenticated
//! caller. A custodian checks the signature independently against its replay.
use super::*;
use crate::{Caller, Engine, permissions::State};
use datamodel::{
    Record,
    control::SigningKey,
    protocols::{
        CustodialWriteParts, CustodySource, CustodySourceHolder, KeyRequest, KeyRequestMaterial,
        ReleasePurpose, ReleaseRequest, Requester,
    },
};
use sha2::{Digest, Sha256};

fn check_request(
    request: &ReleaseRequest,
    cluster: [u8; 32],
    through: u64,
    now: i64,
) -> Result<()> {
    let c = &request.context;
    require(
        c.cluster == cluster
            && (1..=through).contains(&c.observed_block)
            && (1..=60_000).contains(&c.expires_at.saturating_sub(now))
            && c.requester_id != 0
            && c.reference.secret_id != 0
            && c.reference.version.0 != 0
            && request.recipient.public_key != [0; 32]
            && (c.requester == Requester::Node) == (c.purpose == ReleasePurpose::RuntimeInput),
    )
}

impl Engine {
    /// Call before a release and again after any reverse exchange. Resource
    /// access is checked separately for the exact requested version.
    pub fn check_release(&self, caller: Caller, now: i64, request: &ReleaseRequest) -> Result<()> {
        let head = self.head().ok_or(Error::Denied)?;
        check_request(request, self.verified().cluster_id, head.block_seq.0, now)?;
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
        if request.control_head != control.control_head {
            return Err(Error::Stale);
        }
        let state = &control.state;
        let principal = request.principal_id;
        let key = self.principal_key(principal)?;
        match &request.material {
            KeyRequestMaterial::ScopeShare(wanted) => {
                let Value::Whole(Entity::CustodialKey(held)) =
                    self.get((CUSTODIAL_KEY, wanted.key_id))?
                else {
                    unreachable!()
                };
                require(
                    request.standby_assignment_id.is_none()
                        && crate::custody::may_act(
                            state,
                            principal,
                            Holder::Entitlement(wanted.entitlement_id),
                            held.scope(),
                        ),
                )?;
            }
            KeyRequestMaterial::GuardKeyId(_)
            | KeyRequestMaterial::CustodianPairId(_)
            | KeyRequestMaterial::LeaderScopeKey(_) => {
                let standby =
                    ::control::standby_assignment(state, principal).ok_or(Error::Denied)?;
                require(request.standby_assignment_id == Some(standby.value.id))?;
            }
        }
        crate::control::verify_bytes(
            &key.public_key,
            &request.digest(&control.cluster_id),
            &request.signature,
        )?;
        Ok((control.cluster_id, key))
    }

    /// The signing key of a principal that a member node is bound to, as a
    /// node checks the sender of key material against its verified history.
    pub fn principal_key(&self, principal: u32) -> Result<SigningKey> {
        let control = self.control.as_ref().ok_or(Error::Denied)?;
        require(self.bound(principal).is_some())?;
        let principal = ::control::principal(&control.state, principal)
            .expect("a node is bound to a live principal");
        Ok(principal.signing_key.clone())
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
        check_request(request, cluster, self.through, now)?;
        let c = &request.context;
        let id = c.requester_id;
        let key: &[u8] = match c.requester {
            Requester::UserSigningKey => &self.signer(id, now)?.public_key,
            Requester::AgentSigningKey => {
                let Value::Whole(Entity::AgentSigningKey(k)) = self.get((AGENT_SIGNING_KEY, id))?
                else {
                    return Err(Error::Denied);
                };
                self.credential(k.user_key_id.ok_or(Error::Denied)?, k.user_id)?;
                require(agent::active(
                    k.status,
                    k.lifetime,
                    self.rows[&(AGENT_SIGNING_KEY, id)].accepted_at,
                    now,
                ))?;
                &k.public_key
            }
            Requester::InstanceSession => {
                let Value::InstanceSession(s) = self.get((INSTANCE_SESSION, id))? else {
                    return Err(Error::Denied);
                };
                self.instance_key(id, s.service_account_id, now)?
            }
            Requester::Node => &self.member(id)?.signing_key.public_key.0,
        };
        ed(key, &request.digest(), &request.signature)?;
        let key = &parts.custody.key;
        let pin = (c.reference.secret_id, c.reference.version.0);
        let commitments = datamodel::signing::part_hashes(
            key.id,
            &parts.encrypted_value.0,
            Sha256::digest(parts.wrap.encoded()).into(),
        );
        require(self.secret_parts.get(&pin) == Some(&commitments))?;
        let Value::Whole(Entity::CustodialKey(held)) = self.get((CUSTODIAL_KEY, key.id))? else {
            return Err(Error::Denied);
        };
        let Value::SystemConfig(config) = self.get((SYSTEM_CONFIG, 1))? else {
            return Err(Error::Denied);
        };
        require(
            parts.custody.cluster == cluster
                && config.custody_suite == parts.custody.suite
                && held.as_ref() == key,
        )?;
        let holder = match (parts.custody.suite, source.holder) {
            (CustodySuite::Standard, CustodySourceHolder::CustodyEntitlementId(id)) => {
                Holder::Entitlement(id)
            }
            (CustodySuite::Standard, CustodySourceHolder::LeaderAndStandbys(_)) => {
                Holder::LeaderAndStandbys
            }
            (CustodySuite::Tdh2a, CustodySourceHolder::CustodianPairId(id)) => {
                let Value::Whole(Entity::CustodianPair(pair)) = self.get((CUSTODIAN_PAIR, id))?
                else {
                    return Err(Error::Denied);
                };
                require(pair.key_id == key.id)?;
                pair.holder()
            }
            _ => return Err(Error::Denied),
        };
        let principal = self.member(node)?.principal_id.ok_or(Error::Denied)?;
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
        ] {
            history.rows.insert(
                key,
                Row {
                    value: Some(Value::Whole(value)),
                    version: 1,
                    accepted_at: 23,
                    parts: vec![],
                    references: BTreeSet::new(),
                    claims: vec![],
                    account: None,
                },
            );
        }
        history.secret_parts.insert(
            (7, 2),
            datamodel::signing::part_hashes(
                2,
                &parts.encrypted_value.0,
                Sha256::digest(parts.wrap.encoded()).into(),
            ),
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
        check(&node)?;
        node.signature = [0; 64];
        assert!(check(&node).is_err());
        let mut delegated = request.clone();
        delegated.context.requester = Requester::AgentSigningKey;
        sign(&mut delegated, 5);
        assert!(check(&delegated).is_err());
        sign(&mut delegated, 8);
        check(&delegated)?;
        assert!(
            history
                .check_contribution(1, 123, &delegated, source, &parts)
                .is_err()
        );
        // A live signing key loses authority with its parent.
        let Some(Value::Whole(Entity::UserKey(k))) = history
            .rows
            .get_mut(&(USER_KEY, 1))
            .and_then(|row| row.value.as_mut())
        else {
            panic!()
        };
        k.status = UserKeyStatus::Revoked;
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

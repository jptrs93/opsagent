//! Read sessions do not establish authority. Resolve the original credential
//! on every use, so a single revocation also closes delegated branches.
use super::*;

impl CoreVerifier {
    pub(super) fn signer(&self, id: u64, at: i64) -> Result<UserSigningKeyView<&[u8]>> {
        let k = self.get::<UserSigningKey>(id)?;
        self.credential(k.user_key_id(), k.user_id())?;
        require(admission::user_signer_active(
            k.status(),
            k.lifetime(),
            self.rows[&(USER_SIGNING_KEY, id)].accepted_at,
            at,
        ))?;
        Ok(k)
    }

    fn agent(
        &self,
        e: &CoreEvent,
        proof: &WriteProof,
        at: i64,
    ) -> Result<AgentSigningKeyView<&[u8]>> {
        let k = self.get::<AgentSigningKey>(proof.key_id)?;
        require(k.user_id() == e.header.author)?;
        self.credential(k.user_key_id().ok_or(Error::Denied)?, k.user_id())?;
        if e.header.operation_id == client::COLLECT_AGENT_SESSION {
            let new = stated::<AgentSigningKey>(&e.mutations[0])?;
            require(
                k.status() == AgentSigningKeyStatus::AwaitingCollection
                    && new.id() == k.id()
                    && new.status() == AgentSigningKeyStatus::Active,
            )?;
        } else {
            require(agent::active(
                k.status(),
                k.lifetime(),
                self.rows[&(AGENT_SIGNING_KEY, k.id())].accepted_at,
                at,
            ))?;
        }
        Ok(k)
    }

    pub(super) fn instance_key(&self, id: u64, at: i64) -> Result<[u8; 32]> {
        let s = self.get::<InstanceSession>(id)?;
        self.member(s.node_id())?;
        self.live(s.service_account().entity_key())?;
        let i = self.get::<Instance>(s.instance_id())?;
        require(
            i.state() != InstanceTarget::Finalized
                && (0..43_200_000)
                    .contains(&at.saturating_sub(self.rows[&(INSTANCE_SESSION, id)].accepted_at)),
        )?;
        s.signing_public_key().ok_or(Error::Denied)
    }

    pub(super) fn signed_write(
        &self,
        p: &AuthorityPolicy,
        write: &CoreEvent,
        e: &CoreEvent,
        at: i64,
        previous: Option<[u8; 32]>,
    ) -> Result<()> {
        let h = &e.header;
        let op = h.operation_id;
        let first = &e.mutations[0];
        let proof = p.proof(write, at)?;
        let permanent = e.requires_user_key::<Error>(
            |id| Ok(self.get::<Node>(id)?.status()),
            || Ok(self.public_origin().map(str::to_owned)),
        )?;
        let human = h.author_kind == Kind::User && h.session.is_none();
        require(!permanent || human)?;
        let mut signing_key = None;
        let rights = match (h.author_kind, h.session.as_ref()) {
            (Kind::User, None) => {
                let admission = if op == client::USER_APPROVAL {
                    let u = stated::<User>(first)?;
                    require(self.live_keys(u.id()).next().is_some())?;
                    Some(authority::admission(self.live_keys(u.id())))
                } else {
                    None
                };
                let context = datamodel::authorisation::signing_context(previous, admission);
                if permanent {
                    let key = self.credential(proof.key_id, h.author)?;
                    p.user_key(key, &proof, write, context, None)?;
                } else {
                    let k = self.signer(proof.key_id, at)?;
                    require(k.user_id() == h.author)?;
                    signature(p, write, &proof, &k.public_key(), context)?;
                    signing_key = Some(k);
                }
                self.permissions(Subject::User(h.author), false)?
            }
            (Kind::Agent, None) => {
                let k = self.agent(e, &proof, at)?;
                signature(p, write, &proof, &k.public_key(), previous)?;
                if op == client::COLLECT_AGENT_SESSION {
                    return Ok(());
                }
                if op == client::REVOKE_AGENT_SIGNING_KEY {
                    return require(first.header.entity_id == k.id());
                }
                self.permissions(Subject::User(h.author), true)?
            }
            (kind, Some(Session::InstanceSessionId(id))) if kind.is_service_account() => {
                let account = self.get::<InstanceSession>(*id)?.service_account();
                require(
                    proof.key_id == *id
                        && kind == account.author_kind()
                        && h.author == account.id(),
                )?;
                signature(p, write, &proof, &self.instance_key(*id, at)?, previous)?;
                self.permissions(Subject::from(account), false)?
            }
            _ => return Err(Error::Denied),
        };
        match op {
            client::ROTATE_GUARD_KEY => require(rights.custody(
                AuthzCustodyPermission::Rotate,
                datamodel::custody::Scope::Leader,
            )),
            client::ROTATE_CUSTODIAL_KEYS => {
                let key = stated::<CustodialKey>(first)?;
                require(rights.custody(AuthzCustodyPermission::Rotate, key.scope().into()))
            }
            client::ENTITY_WRITES
            | client::SECRET_VALUE
            | client::CREATE_INVITE
            | client::CREATE_RECOVERY => {
                for m in &e.mutations {
                    match m.header.entity_type {
                        USER_PROFILE => {
                            require(
                                op == client::ENTITY_WRITES
                                    && human
                                    && m.header.entity_id == h.author,
                            )?;
                            continue;
                        }
                        AGENT_INVITE => {
                            let a = stated::<AgentSessionInvite>(m)?;
                            require(
                                human
                                    && a.user_id() == h.author
                                    && (1..=366 * 86_400_000i64)
                                        .contains(&a.expires_at().saturating_sub(at)),
                            )?;
                            continue;
                        }
                        USER_RECOVERY => {
                            let r = stated::<UserRecovery>(m)?;
                            require(
                                human
                                    && r.expires_at() > at
                                    && matches!(
                                        self.get::<User>(r.user_id())?.status(),
                                        UserStatus::Active | UserStatus::RecoveringLocked
                                    ),
                            )?;
                        }
                        USER_INVITE => {
                            let v = stated::<UserInvite>(m)?;
                            require(human && v.expires_at() > at)?;
                        }
                        _ => {}
                    }
                    self.authorized_change(&rights, m)?;
                }
                Ok(())
            }
            client::USER_APPROVAL => {
                require(human && rights.is_cluster_admin())?;
                for m in &e.mutations[1..] {
                    self.authorized_change(&rights, m)?;
                }
                Ok(())
            }
            client::SECRET_MOVE
            | client::DEPLOYMENT_MOVE
            | client::PLAIN_VALUE_MOVE
            | client::ASSET_MOVE => {
                let m = e
                    .mutations
                    .iter()
                    .find(|m| m.header.kind == datamodel::block::MutationKind::Clone)
                    .ok_or(Error::Denied)?;
                let cloned = value(m)?.ok_or(Error::Denied)?;
                let key = (m.header.entity_type, m.header.entity_id);
                for item in &e.mutations {
                    self.authorized_move(&rights, item, Some((key, &cloned)))?;
                }
                Ok(())
            }
            client::RESET_NIX_STORE => require(rights.cluster(AuthzClusterPermission::Configure)),
            client::REVOKE_USER_SIGNING_KEY
            | client::REVOKE_AGENT_SIGNING_KEY
            | client::REVOKE_LINK
            | client::APPROVE_AGENT_KEY => {
                self.account_changes(e, signing_key.ok_or(Error::Denied)?, &rights)
            }
            _ => Err(Error::Denied),
        }
    }

    fn account_changes(
        &self,
        e: &CoreEvent,
        signer: UserSigningKeyView<&[u8]>,
        rights: &Permissions,
    ) -> Result<()> {
        let owner = signer.user_id();
        for m in &e.mutations {
            require(match m.header.entity_type {
                USER_SIGNING_KEY => {
                    let k = stated::<UserSigningKey>(m)?;
                    k.user_id() == owner && k.status() == UserSigningKeyStatus::Revoked
                }
                AGENT_INVITE => stated::<AgentSessionInvite>(m)?.user_id() == owner,
                AGENT_SIGNING_KEY => {
                    let k = stated::<AgentSigningKey>(m)?;
                    k.user_id() == owner
                        && if m.header.kind == Create {
                            k.user_key_id() == Some(signer.user_key_id())
                                && valid_public(&k.public_key())
                        } else {
                            k.status() == AgentSigningKeyStatus::Revoked
                        }
                }
                series => rights.can_revoke_link(series),
            })?;
        }
        Ok(())
    }
}

//! Read sessions do not establish authority. Resolve the original credential
//! on every use, so a single revocation also closes delegated branches.
use super::*;

impl CoreVerifier {
    pub(super) fn signer(&self, id: u64, at: i64) -> Result<&UserSigningKey> {
        let Value::Whole(Entity::UserSigningKey(k)) = self.get((USER_SIGNING_KEY, id))? else {
            unreachable!()
        };
        self.credential(k.user_key_id, k.user_id)?;
        require(k.revoked_at.is_none() && k.expires_at > at)?;
        Ok(k)
    }

    fn agent(
        &self,
        e: &CoreEvent,
        proof: &WriteProof,
        session: u64,
        at: i64,
    ) -> Result<&AgentSigningKey> {
        let Value::Whole(Entity::AgentSigningKey(k)) =
            self.get((AGENT_SIGNING_KEY, proof.key_id))?
        else {
            unreachable!()
        };
        require(
            k.agent_session_id == session
                && k.user_id == e.header.author
                && k.expires_at > at
                && k.revoked_at.is_none(),
        )?;
        self.credential(k.user_key_id, k.user_id)?;
        if e.header.operation_id == client::COLLECT_AGENT_SESSION {
            let Value::Whole(Entity::AgentSigningKey(new)) = body(&e.mutations[0])? else {
                return Err(Error::Denied);
            };
            let issued = self.rows[&(AGENT_SIGNING_KEY, k.id)].created_at;
            require(
                k.activated_at.is_none()
                    && new.id == k.id
                    && new.revoked_at.is_none()
                    && new.activated_at.is_some_and(|t| (issued..=at).contains(&t))
                    && (0..900_000).contains(&at.saturating_sub(issued)),
            )?;
        } else {
            require(k.activated_at.is_some())?;
        }
        Ok(k)
    }

    fn instance_key(&self, id: u64, service: u64, at: i64) -> Result<&[u8; 32]> {
        let Value::InstanceSession(s) = self.get((INSTANCE_SESSION, id))? else {
            unreachable!()
        };
        self.member(s.node_id)?;
        self.get((SERVICE_ACCOUNT, service))?;
        let Value::Whole(Entity::Instance(i)) = self.get((INSTANCE, s.instance_id))? else {
            unreachable!()
        };
        require(
            service == s.service_account_id
                && i.state != InstanceTarget::Finalized
                && (0..43_200_000)
                    .contains(&at.saturating_sub(self.rows[&(INSTANCE_SESSION, id)].created_at)),
        )?;
        s.signing_public_key.as_ref().ok_or(Error::Denied)
    }

    pub(super) fn session_write(&self, p: &AuthorityPolicy, e: &CoreEvent, at: i64) -> Result<()> {
        let h = &e.header;
        let op = h.operation_id;
        let first = &e.mutations[0];
        let proof = p.proof(e, at)?;
        let permanent = e.requires_user_key::<Error>(|id| {
            let Value::Node(n) = self.get((NODE, id))? else {
                return Err(Error::Denied);
            };
            Ok(n.status)
        })?;
        let human = matches!(
            (&h.author_kind, &h.session),
            (Kind::User, Some(Session::UserSessionId(_)))
        );
        require(!permanent || human)?;
        let mut session_key = None;
        let rights = match (h.author_kind, h.session.as_ref()) {
            (Kind::User, Some(Session::UserSessionId(id))) => {
                let admission = if op == client::USER_APPROVAL {
                    let Value::User(u) = body(first)? else {
                        return Err(Error::Denied);
                    };
                    require(self.live_keys(u.id).next().is_some())?;
                    Some(authority::admission(self.live_keys(u.id)))
                } else {
                    None
                };
                if permanent {
                    let key = self.credential(proof.key_id, h.author)?;
                    p.user_key(key, &proof, &proof.challenge(&p.tenant, e, admission)?)?;
                } else {
                    let k = self.signer(proof.key_id, at)?;
                    require(k.user_id == h.author && k.session_id == *id)?;
                    signature(p, e, &proof, &k.public_key, admission)?;
                    session_key = Some(k);
                }
                self.permissions(Subject::User(h.author), false)?
            }
            (Kind::User, Some(Session::AgentSessionId(id))) => {
                let k = self.agent(e, &proof, *id, at)?;
                signature(p, e, &proof, &k.public_key, None)?;
                if op == client::COLLECT_AGENT_SESSION {
                    return Ok(());
                }
                if op == client::REVOKE_AGENT_SESSION {
                    return require(first.header.entity_id == k.id);
                }
                self.permissions(Subject::User(h.author), true)?
            }
            (Kind::ServiceAccount, Some(Session::InstanceSessionId(id))) => {
                require(proof.key_id == *id)?;
                signature(p, e, &proof, self.instance_key(*id, h.author, at)?, None)?;
                self.permissions(Subject::ServiceAccount(h.author), false)?
            }
            _ => return Err(Error::Denied),
        };
        match op {
            client::ENTITY_WRITES
            | client::SECRET_VALUE
            | client::SECRET_PLACEMENT
            | client::CREATE_INVITE
            | client::CREATE_RECOVERY => {
                for m in &e.mutations {
                    match m.header.entity_type {
                        AGENT_INVITE => {
                            let Value::AgentSessionInvite(a) = body(m)? else {
                                return Err(Error::Denied);
                            };
                            require(
                                human
                                    && a.user_id == h.author
                                    && (1..=366 * 86_400_000i64)
                                        .contains(&a.expires_at.saturating_sub(at)),
                            )?;
                            continue;
                        }
                        USER_RECOVERY => {
                            let Value::UserRecovery(r) = body(m)? else {
                                return Err(Error::Denied);
                            };
                            require(
                                human
                                    && r.expires_at > at
                                    && matches!(
                                        self.user(r.user_id)?.status,
                                        UserStatus::Active | UserStatus::RecoveringLocked
                                    ),
                            )?;
                        }
                        USER_INVITE => {
                            let Value::UserInvite(v) = body(m)? else {
                                return Err(Error::Denied);
                            };
                            require(human && v.expires_at > at)?;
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
                    let Value::Whole(Entity::AuthzGrant(g)) = body(m)? else {
                        return Err(Error::Denied);
                    };
                    require(
                        !g.disabled
                            && crate::submission::approval_grant(&g, first.header.entity_id),
                    )?;
                }
                Ok(())
            }
            client::SECRET_MOVE
            | client::DEPLOYMENT_MOVE
            | client::PLAIN_VALUE_MOVE
            | client::ASSET_MOVE => require(rights.is_cluster_admin()),
            client::RESET_NIX_STORE => require(rights.cluster(AuthzClusterPermission::Configure)),
            client::REVOKE_SIGNING_SESSION
            | client::REVOKE_SESSION
            | client::LOGOUT
            | client::REVOKE_AGENT_SESSION
            | client::VIEWED_UPDATES
            | client::CREATE_AGENT_SESSION
            | client::RENAME_ACCOUNT
            | client::CHANGE_PASSWORD => {
                self.account_changes(e, session_key.ok_or(Error::Denied)?, &rights, at)
            }
            _ => Err(Error::Denied),
        }
    }

    fn account_changes(
        &self,
        e: &CoreEvent,
        signer: &UserSigningKey,
        rights: &Permissions,
        at: i64,
    ) -> Result<()> {
        let owner = signer.user_id;
        let mut target = None;
        for m in &e.mutations {
            require(match body(m)? {
                Value::User(u) => u.id == owner,
                Value::Whole(Entity::UserSigningKey(k)) => {
                    k.user_id == owner
                        && k.revoked_at.is_some()
                        && *target.get_or_insert(k.session_id) == k.session_id
                }
                Value::UserRecovery(_) | Value::UserInvite(_) => rights.is_cluster_admin(),
                Value::NodeInvite(_) => {
                    rights.node(AuthzNodePermission::View)
                        && rights.node(AuthzNodePermission::Enrol)
                }
                Value::AgentSessionInvite(a) => a.user_id == owner,
                Value::Whole(Entity::AgentSigningKey(k)) => {
                    k.user_id == owner
                        && if m.header.kind == Create {
                            k.user_key_id == signer.user_key_id
                                && k.expires_at > at
                                && k.expires_at <= at.saturating_add(21_600_000)
                                && valid_public(&k.public_key)
                        } else {
                            k.revoked_at.is_some()
                        }
                }
                _ => false,
            })?;
        }
        if let Some(id) = target {
            for key in self
                .referring((USER, owner))
                .filter(|k| k.0 == USER_SIGNING_KEY)
            {
                let Value::Whole(Entity::UserSigningKey(k)) = self.get(key)? else {
                    unreachable!()
                };
                if k.session_id == id
                    && k.revoked_at.is_none()
                    && k.expires_at > at
                    && self.credential(k.user_key_id, owner).is_ok()
                {
                    require(e.mutations.iter().any(|m| {
                        m.header.entity_type == USER_SIGNING_KEY && m.header.entity_id == k.id
                    }))?;
                }
            }
        }
        Ok(())
    }
}

//! Read sessions do not establish authority. Resolve the original credential
//! on every use, so a single revocation also closes delegated branches.
use super::*;
use datamodel::Record;

impl CoreVerifier {
    pub(super) fn signer(&self, id: u64, at: i64) -> Result<&UserSigningKey> {
        let Value::Whole(Entity::UserSigningKey(k)) = self.get((USER_SIGNING_KEY, id))? else {
            unreachable!()
        };
        self.credential(k.user_key_id, k.user_id)?;
        require(admission::user_signer_active(
            k.status,
            k.lifetime,
            self.rows[&(USER_SIGNING_KEY, id)].accepted_at,
            at,
        ))?;
        Ok(k)
    }

    fn agent(&self, e: &CoreEvent, proof: &WriteProof, at: i64) -> Result<&AgentSigningKey> {
        let Value::Whole(Entity::AgentSigningKey(k)) =
            self.get((AGENT_SIGNING_KEY, proof.key_id))?
        else {
            unreachable!()
        };
        require(k.user_id == e.header.author)?;
        self.credential(k.user_key_id.ok_or(Error::Denied)?, k.user_id)?;
        if e.header.operation_id == client::COLLECT_AGENT_SESSION {
            let new = core_views::AgentSigningKeyView::validate(fields(
                &e.mutations[0],
                AGENT_SIGNING_KEY,
            )?)?;
            require(
                k.status == AgentSigningKeyStatus::AwaitingCollection
                    && new.id() == k.id
                    && new.status() == AgentSigningKeyStatus::Active,
            )?;
        } else {
            require(agent::active(
                k.status,
                k.lifetime,
                self.rows[&(AGENT_SIGNING_KEY, k.id)].accepted_at,
                at,
            ))?;
        }
        Ok(k)
    }

    pub(super) fn instance_key(&self, id: u64, service: u64, at: i64) -> Result<&[u8; 32]> {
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
                    .contains(&at.saturating_sub(self.rows[&(INSTANCE_SESSION, id)].accepted_at)),
        )?;
        s.signing_public_key.as_ref().ok_or(Error::Denied)
    }

    // The leader sets the principal of a node. The author signed the one
    // of the version before.
    fn proposed<'a>(&self, write: &'a CoreEvent) -> Result<Cow<'a, CoreEvent>> {
        let mut write = Cow::Borrowed(write);
        for i in 0..write.mutations.len() {
            let m = &write.mutations[i];
            if (m.header.entity_type, m.header.kind) != (NODE, Update) {
                continue;
            }
            let Value::Node(before) = self.get((NODE, m.header.entity_id))? else {
                unreachable!()
            };
            let mut stated = public::Node::decode(fields(m, NODE)?)?;
            if stated.principal_id != before.principal_id {
                stated.principal_id = before.principal_id;
                write.to_mut().mutations[i].unredacted = Some(stated.encoded());
            }
        }
        Ok(write)
    }

    pub(super) fn signed_write(
        &self,
        p: &AuthorityPolicy,
        write: &CoreEvent,
        e: &CoreEvent,
        at: i64,
    ) -> Result<()> {
        let h = &e.header;
        let op = h.operation_id;
        let first = &e.mutations[0];
        let proposed = self.proposed(write)?;
        let write = proposed.as_ref();
        let proof = p.proof(write, at)?;
        let permanent = e.requires_user_key::<Error>(
            |id| {
                let Value::Node(n) = self.get((NODE, id))? else {
                    return Err(Error::Denied);
                };
                Ok(n.status)
            },
            || Ok(self.public_origin()?.map(str::to_owned)),
        )?;
        let human = h.author_kind == Kind::User && h.session.is_none();
        require(!permanent || human)?;
        let mut signing_key = None;
        let rights = match (h.author_kind, h.session.as_ref()) {
            (Kind::User, None) => {
                let admission = if op == client::USER_APPROVAL {
                    let u = visible_views::UserView::validate(fields(first, USER)?)?;
                    require(self.live_keys(u.id()).next().is_some())?;
                    Some(authority::admission(self.live_keys(u.id())))
                } else {
                    None
                };
                if permanent {
                    let key = self.credential(proof.key_id, h.author)?;
                    p.user_key(
                        datamodel::views::of(key).as_ref(),
                        &proof,
                        write,
                        admission,
                        None,
                    )?;
                } else {
                    let k = self.signer(proof.key_id, at)?;
                    require(k.user_id == h.author)?;
                    signature(p, write, &proof, &k.public_key, admission)?;
                    signing_key = Some(k);
                }
                self.permissions(Subject::User(h.author), false)?
            }
            (Kind::Agent, None) => {
                let k = self.agent(e, &proof, at)?;
                signature(p, write, &proof, &k.public_key, None)?;
                if op == client::COLLECT_AGENT_SESSION {
                    return Ok(());
                }
                if op == client::REVOKE_AGENT_SIGNING_KEY {
                    return require(first.header.entity_id == k.id);
                }
                self.permissions(Subject::User(h.author), true)?
            }
            (Kind::ServiceAccount, Some(Session::InstanceSessionId(id))) => {
                require(proof.key_id == *id)?;
                signature(
                    p,
                    write,
                    &proof,
                    self.instance_key(*id, h.author, at)?,
                    None,
                )?;
                self.permissions(Subject::ServiceAccount(h.author), false)?
            }
            _ => return Err(Error::Denied),
        };
        match op {
            client::ROTATE_GUARD_KEY => require(rights.custody(
                AuthzCustodyPermission::Rotate,
                datamodel::custody::Scope::Leader,
            )),
            client::ROTATE_CUSTODIAL_KEYS => {
                let key = core_views::CustodialKeyView::validate(fields(first, CUSTODIAL_KEY)?)?;
                require(rights.custody(AuthzCustodyPermission::Rotate, key.scope().into()))
            }
            client::ENTITY_WRITES
            | client::SECRET_VALUE
            | client::SECRET_PLACEMENT
            | client::CREATE_INVITE
            | client::CREATE_RECOVERY => {
                for m in &e.mutations {
                    match m.header.entity_type {
                        USER => {
                            require(
                                op == client::ENTITY_WRITES
                                    && human
                                    && m.header.entity_id == h.author,
                            )?;
                            continue;
                        }
                        AGENT_INVITE => {
                            let a = visible_views::AgentSessionInviteView::validate(fields(
                                m,
                                AGENT_INVITE,
                            )?)?;
                            require(
                                human
                                    && a.user_id() == h.author
                                    && (1..=366 * 86_400_000i64)
                                        .contains(&a.expires_at().saturating_sub(at)),
                            )?;
                            continue;
                        }
                        USER_RECOVERY => {
                            let r =
                                core_views::UserRecoveryView::validate(fields(m, USER_RECOVERY)?)?;
                            require(
                                human
                                    && r.expires_at() > at
                                    && matches!(
                                        self.user(r.user_id())?.status,
                                        UserStatus::Active | UserStatus::RecoveringLocked
                                    ),
                            )?;
                        }
                        USER_INVITE => {
                            let v =
                                visible_views::UserInviteView::validate(fields(m, USER_INVITE)?)?;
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
                    let grant = core_views::AuthzGrantView::validate(fields(m, GRANT)?)?;
                    require(approval_grant(&grant, first.header.entity_id))?;
                }
                Ok(())
            }
            client::SECRET_MOVE
            | client::DEPLOYMENT_MOVE
            | client::PLAIN_VALUE_MOVE
            | client::ASSET_MOVE => require(rights.is_cluster_admin()),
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
        signer: &UserSigningKey,
        rights: &Permissions,
    ) -> Result<()> {
        let owner = signer.user_id;
        for m in &e.mutations {
            require(match m.header.entity_type {
                USER_SIGNING_KEY => {
                    let k = core_views::UserSigningKeyView::validate(fields(m, USER_SIGNING_KEY)?)?;
                    k.user_id() == owner && k.status() == UserSigningKeyStatus::Revoked
                }
                USER_RECOVERY | USER_INVITE => rights.is_cluster_admin(),
                NODE_INVITE => {
                    rights.node(AuthzNodePermission::View)
                        && rights.node(AuthzNodePermission::Enrol)
                }
                AGENT_INVITE => {
                    visible_views::AgentSessionInviteView::validate(fields(m, AGENT_INVITE)?)?
                        .user_id()
                        == owner
                }
                AGENT_SIGNING_KEY => {
                    let k =
                        core_views::AgentSigningKeyView::validate(fields(m, AGENT_SIGNING_KEY)?)?;
                    k.user_id() == owner
                        && if m.header.kind == Create {
                            k.user_key_id() == Some(signer.user_key_id)
                                && valid_public(&k.public_key())
                        } else {
                            k.status() == AgentSigningKeyStatus::Revoked
                        }
                }
                _ => false,
            })?;
        }
        Ok(())
    }
}

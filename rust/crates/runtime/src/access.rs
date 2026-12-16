//! Link and delegated-session operations. The submitted link identifies a
//! record, whose immutable key proves possession. Its use is checked again
//! inside the write that consumes it.
use crate::{Credential, Identity, Reply, session};
use base64ct::{Base64UrlUnpadded, Encoding};
use datamodel::entities::reported::*;
use datamodel::{
    block::{AuthorKind, EventHeader, EventHeaderSession},
    entities::core::*,
    operation_id::client,
};
use engine::{Caller, Engine, Error, Mutation, Operation, Result};

#[derive(Debug)]
pub struct Invitation {
    pub label: Option<datamodel::entities::core::Label>,
    pub max_uses: u32,
    pub expires_in_days: Option<u32>,
    pub grants: Vec<UserInviteGrants>,
}

#[derive(Debug)]
pub struct NewCredentials {
    pub password: Option<Credential>,
    pub register_passkey: bool,
}

#[derive(Debug)]
pub struct Enrollment {
    pub link: Credential,
    pub name: Option<String>,
    pub handle: Vec<u8>,
    pub hash: Option<Credential>,
    pub key: Option<(Vec<u8>, Vec<u8>)>,
}

#[derive(Debug)]
pub struct AgentCredential {
    pub session_id: u64,
    pub credential: Credential,
    pub expires_at: i64,
}

#[derive(Debug)]
pub enum Access {
    CheckSignedLink(datamodel::protocols::AuthoredWrite),
    CreateSignedLink(Operation),
    RegisterLinkKey(datamodel::protocols::AuthoredWrite),
    SubmitSignedLink(datamodel::protocols::AuthoredWrite),
    CreateInvite(Invitation),
    CreateRecovery(u64),
    Info(Credential),
    Prepare { link: Credential, recovery: bool },
    Enroll(Enrollment),
    RequestAgent(Credential, Option<[u8; 32]>),
    CollectAgent(Credential, Option<Operation>),
    CreateAgent,
    RevokeAgent(u64),
}

impl Access {
    pub fn operation_id(&self) -> u32 {
        match self {
            Self::CheckSignedLink(_) => client::CHECK_SIGNED_LINK,
            Self::CreateSignedLink(_) => client::CREATE_SIGNED_LINK,
            Self::RegisterLinkKey(_) => client::REGISTER_LINK_KEY,
            Self::SubmitSignedLink(_) => client::SUBMIT_SIGNED_LINK,
            Self::CreateInvite(_) => client::CREATE_INVITE,
            Self::CreateRecovery(_) => client::CREATE_RECOVERY,
            Self::Info(_) => client::LINK_INFO,
            Self::Prepare { .. } => datamodel::operation_id::INTERNAL | 12,
            Self::Enroll(e) => {
                if e.name.is_some() {
                    client::ACCEPT_INVITE
                } else {
                    client::REDEEM_RECOVERY
                }
            }
            Self::RequestAgent(..) => client::REQUEST_AGENT_SESSION,
            Self::CollectAgent(..) => client::COLLECT_AGENT_SESSION,
            Self::CreateAgent => client::CREATE_AGENT_SESSION,
            Self::RevokeAgent(_) => client::REVOKE_AGENT_SESSION,
        }
    }
    pub(super) fn writes(&self) -> bool {
        !matches!(
            self,
            Self::CheckSignedLink(_) | Self::Info(_) | Self::Prepare { .. }
        )
    }
}

pub(super) fn parse(link: &Credential) -> Result<(&str, u64, &str)> {
    let (prefix, key) = std::str::from_utf8(&link.0)
        .ok()
        .and_then(|s| s.split_once('.'))
        .filter(|(_, k)| !k.is_empty())
        .ok_or(Error::Denied)?;
    let (kind, id) = prefix.split_once('_').ok_or(Error::Denied)?;
    Ok((kind, id.parse().map_err(|_| Error::Denied)?, key))
}

pub(super) fn verify(actual: &str, expected: &str) -> Result<()> {
    // Signed links deliberately have no stored bearer secret.
    if expected.is_empty() || !auth::credentials::equal(actual.as_bytes(), expected.as_bytes()) {
        return Err(Error::Denied);
    }
    Ok(())
}

fn lookup(engine: &Engine, now: i64, link: &Credential) -> Result<(Option<String>, Vec<u8>)> {
    let (kind, id, key) = parse(link)?;
    match kind {
        "i" => {
            let invite = engine
                .latest::<UserInvite>(id)?
                .and_then(|r| r.value)
                .ok_or(Error::Denied)?;
            verify(key, &invite.redacted.link_key)?;
            if invite.unredacted.revoked_at.is_some()
                || invite.unredacted.expires_at <= now
                || invite
                    .unredacted
                    .max_uses
                    .is_some_and(|n| invite.unredacted.uses >= n.0)
            {
                return Err(Error::Denied);
            }
            Ok((None, vec![]))
        }
        "r" => {
            let recovery = engine
                .latest::<UserRecovery>(id)?
                .and_then(|r| r.value)
                .ok_or(Error::Denied)?;
            verify(key, &recovery.redacted.link_key)?;
            if recovery.unredacted.revoked_at.is_some()
                || recovery.unredacted.redeemed_at.is_some()
                || recovery.unredacted.expires_at <= now
            {
                return Err(Error::Denied);
            }
            let user = engine
                .latest::<User>(recovery.unredacted.user_id)?
                .and_then(|r| r.value)
                .ok_or(Error::Denied)?;
            Ok((
                user.redacted.name.map(|n| n.0),
                user.redacted.authentication.web_authn_id,
            ))
        }
        _ => Err(Error::Denied),
    }
}

fn agent_token(handle: &str, now: i64) -> Result<(Credential, AgentToken)> {
    let credential = session::mint_for("a", handle)?;
    let token = AgentToken {
        prefix: NonEmptyString(format!("a_{}", &handle[..10])),
        hash: Some(NonEmptyBytes(credential.digest().to_vec())),
        expires_at: now.saturating_add(6 * 3_600_000),
    };
    Ok((credential, token))
}

pub(super) fn execute(
    engine: &mut Engine,
    now: i64,
    identity: Option<Identity>,
    origin: Option<(&str, &str)>,
    call: Access,
) -> Result<Reply> {
    let caller = || identity.map(|s| s.caller).ok_or(Error::Denied);
    let operation_id = call.operation_id();
    match call {
        Access::CheckSignedLink(v) => {
            let (rp, _) = origin.ok_or(Error::Denied)?;
            Ok(Reply::RedemptionContext(Box::new(
                engine.check_signed_link(now, rp, &v)?,
            )))
        }
        Access::CreateSignedLink(op) => {
            if op.signature.is_none()
                || !matches!(
                    op.header.operation_id,
                    client::CREATE_INVITE | client::CREATE_RECOVERY
                )
            {
                return Err(Error::Denied);
            }
            Ok(Reply::SignedParent(
                engine.submit(now, caller()?, op)?[0].entity_id,
            ))
        }
        Access::RegisterLinkKey(create) => {
            origin.ok_or(Error::Denied)?;
            Ok(Reply::LinkKey(engine.register_link_key(now, create)?))
        }
        Access::SubmitSignedLink(op) => {
            origin.ok_or(Error::Denied)?;
            Ok(Reply::LockedUser(engine.redeem_signed_link(now, op)?))
        }
        Access::Info(link) => Ok(Reply::LinkInfo(lookup(engine, now, &link)?.0)),
        Access::Prepare { link, recovery } => {
            let (name, mut handle) = lookup(engine, now, &link)?;
            if (parse(&link)?.0 == "r") != recovery {
                return Err(Error::Denied);
            }
            if !recovery {
                handle = Credential::generate().map_err(|_| Error::Unavailable)?.0[..16].to_vec();
            }
            Ok(Reply::Enrollment(Box::new(Enrollment {
                link,
                name,
                handle,
                hash: None,
                key: None,
            })))
        }
        Access::Enroll(data) => {
            let (kind, id, key) = parse(&data.link)?;
            let password_hash = data
                .hash
                .map(|v| NonEmptyString(String::from_utf8(v.0.clone()).unwrap()));
            let credential = data.key.map(|(id, bytes)| WebAuthnCredential {
                id: NonEmptyBytes(id),
                data: NonEmptyBytes(bytes),
                label: String::new(),
                created_at: now,
                last_used_at: None,
            });
            let user = match kind {
                "i" => {
                    let invite = engine
                        .latest::<UserInvite>(id)?
                        .and_then(|r| r.value)
                        .ok_or(Error::Denied)?;
                    verify(key, &invite.redacted.link_key)?;
                    let user = User::from(LogicalUser {
                        id: 0,
                        name: data.name.map(NonEmptyString),
                        email: None,
                        password_hash,
                        status: UserStatus::UnapprovedLocked,
                        invite: Some(id),
                        authentication: UserAuthentication {
                            web_authn_id: data.handle,
                            credentials: credential.into_iter().collect(),
                        },
                    });
                    engine.accept_credentials(now, id, user)?
                }
                "r" => {
                    engine.replace_link_credentials(now, id, password_hash, credential, |r| {
                        verify(key, &r.redacted.link_key)
                    })?
                }
                _ => return Err(Error::Denied),
            };
            Ok(Reply::PendingApproval(user))
        }
        Access::CreateInvite(_) | Access::CreateRecovery(_) => {
            let s = identity.ok_or(Error::Denied)?;
            let Caller::UserSession(session) = s.caller else {
                return Err(Error::Denied);
            };
            let link_key = session::random_id()?;
            let (kind, entity, expires_at) = match call {
                Access::CreateInvite(invite) => {
                    let expires_at = now.saturating_add(
                        i64::from(invite.expires_in_days.unwrap_or(7)) * 86_400_000,
                    );
                    (
                        "i",
                        UserInvite::from(LogicalUserInvite {
                            id: 0,
                            label: invite.label,
                            max_uses: Some(PositiveU32(invite.max_uses)),
                            uses: 0,
                            expires_at,
                            revoked_at: None,
                            grants: invite.grants,
                            link_key: link_key.clone(),
                        })
                        .into(),
                        expires_at,
                    )
                }
                Access::CreateRecovery(user_id) => {
                    let expires_at = now.saturating_add(86_400_000);
                    (
                        "r",
                        UserRecovery::from(LogicalUserRecovery {
                            id: 0,
                            user_id,
                            expires_at,
                            revoked_at: None,
                            redeemed_at: None,
                            link_key: link_key.clone(),
                        })
                        .into(),
                        expires_at,
                    )
                }
                _ => unreachable!(),
            };
            let op = Operation {
                header: EventHeader {
                    author_kind: AuthorKind::User,
                    author: s.principal_id,
                    session: Some(EventHeaderSession::UserSessionId(session)),
                    author_time: now,
                    operation_id,
                },
                signature: None,
                changes: vec![Mutation::Create(entity)],
            };
            let id = engine.submit(now, s.caller, op)?[0].entity_id;
            Ok(Reply::CreatedLink {
                id,
                expires_at,
                token: Credential(format!("{kind}_{id}.{link_key}").into_bytes()),
            })
        }
        Access::RequestAgent(link, requested_signing_key) => {
            let (kind, id, key) = parse(&link)?;
            if kind != "ai" {
                return Err(Error::Denied);
            }
            let invite = engine
                .latest::<AgentSessionInvite>(id)?
                .and_then(|r| r.value)
                .ok_or(Error::Denied)?;
            verify(key, &invite.redacted.link_key)?;
            let pickup_secret = Credential::generate().map_err(|_| Error::Unavailable)?;
            let handle = Base64UrlUnpadded::encode_string(&pickup_secret.digest());
            let approval_code = session::random_id()?[..8].to_owned();
            let row = AgentSession::from(LogicalAgentSession {
                requested_signing_key,
                id: 0,
                session_id: NonEmptyString(handle),
                user_id: invite.unredacted.user_id,
                status: AgentSessionStatus::Pending,
                approved_at: None,
                requesting_address: String::new(),
                approval_code: Some(NonEmptyString(approval_code.clone())),
                token: None,
                invite: Some(id),
            });
            let op = Operation {
                header: EventHeader {
                    author_kind: AuthorKind::AgentSessionInvite,
                    author: id,
                    session: None,
                    author_time: now,
                    operation_id,
                },
                signature: None,
                changes: vec![Mutation::Create(row.into())],
            };
            engine.submit(now, Caller::AgentSessionInvite(id), op)?;
            Ok(Reply::AgentRequest {
                status: AgentSessionStatus::Pending,
                pickup_secret,
                approval_code,
                expires_at: now.saturating_add(600_000),
            })
        }
        Access::CollectAgent(pickup, activation) => {
            let handle = Base64UrlUnpadded::encode_string(&pickup.digest());
            let id = *engine
                .indexes()
                .laws
                .access
                .agent_sessions
                .get(&NonEmptyString(handle.clone()))
                .ok_or(Error::Denied)?;
            let (credential, token) = agent_token(&handle, now)?;
            let expires_at = token.expires_at;
            if activation.is_none()
                && let Some(&key) = engine.indexes().laws.access.agent_delegations.get(&id)
            {
                let k = engine
                    .latest::<AgentSigningKey>(key)?
                    .and_then(|r| r.value)
                    .ok_or(Error::Denied)?;
                let row = engine
                    .latest::<AgentSession>(id)?
                    .and_then(|r| r.value)
                    .ok_or(Error::Denied)?
                    .unredacted;
                if row.status != AgentSessionStatus::Approved
                    || row.token.is_some()
                    || k.revoked_at.is_some()
                    || now >= k.expires_at
                    || !row
                        .approved_at
                        .is_some_and(|at| (0..900_000).contains(&now.saturating_sub(at)))
                {
                    return Err(Error::Denied);
                }
                return Ok(Reply::AgentPickup {
                    status: row.status,
                    issued: None,
                    pending_key: Some(k),
                    issued_at: now,
                });
            }
            let status = engine.collect_agent(now, id, token, activation)?;
            let issued = (status == AgentSessionStatus::Approved).then_some(AgentCredential {
                session_id: id,
                credential,
                expires_at,
            });
            Ok(Reply::AgentPickup {
                status,
                issued,
                pending_key: None,
                issued_at: now,
            })
        }
        Access::CreateAgent => {
            let handle = session::random_id()?;
            let (credential, token) = agent_token(&handle, now)?;
            let expires_at = token.expires_at;
            let session_id = engine.create_agent(now, caller()?, handle, token)?;
            Ok(Reply::Agent(AgentCredential {
                session_id,
                credential,
                expires_at,
            }))
        }
        Access::RevokeAgent(id) => engine.revoke_agent(now, caller()?, id).map(|_| Reply::Done),
    }
}

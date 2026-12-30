//! Link and delegated-session operations. The submitted link identifies a
//! record, whose immutable key proves possession. Its use is checked again
//! inside the write that consumes it.
use crate::{Credential, Identity, Reply, session};
use base64ct::{Base64UrlUnpadded, Encoding};
use datamodel::entities::reported::*;
use datamodel::{
    block::{AuthorKind, EventHeader},
    entities::core::*,
    operation_id::client,
};
use engine::{Caller, Engine, Error, Mutation, Operation, Result};

#[derive(Debug)]
pub enum Access {
    CheckSignedLink(datamodel::protocols::SignedLinkCheck),
    CreateSignedLink(Operation),
    RegisterLinkKey(engine::Operation),
    SubmitSignedLink(engine::Operation),
    RequestAgent(datamodel::protocols::AgentAccessRequest),
    CollectAgent(Credential, Option<Operation>),
}

impl Access {
    pub fn operation_id(&self) -> u32 {
        match self {
            Self::CheckSignedLink(_) => client::CHECK_SIGNED_LINK,
            Self::CreateSignedLink(_) => client::CREATE_SIGNED_LINK,
            Self::RegisterLinkKey(_) => client::REGISTER_LINK_KEY,
            Self::SubmitSignedLink(_) => client::SUBMIT_SIGNED_LINK,
            Self::RequestAgent(..) => client::REQUEST_AGENT_SESSION,
            Self::CollectAgent(..) => client::COLLECT_AGENT_SESSION,
        }
    }
    pub(super) fn writes(&self) -> bool {
        !matches!(self, Self::CheckSignedLink(_))
    }
}

fn agent_token(handle: &str) -> Result<(Credential, AgentToken)> {
    let credential = session::mint_for("a", handle)?;
    let token = AgentToken {
        prefix: NonEmptyString(format!("a_{}", &handle[..10])),
        hash: Some(NonEmptyBytes(credential.digest().to_vec())),
        lifetime: datamodel::authority::MAX_AGENT_LIFETIME,
    };
    Ok((credential, token))
}

pub(super) fn execute(
    engine: &mut Engine,
    cluster: [u8; 32],
    now: i64,
    identity: Option<Identity>,
    origin: Option<(&str, &str)>,
    call: Access,
) -> Result<Reply> {
    let caller = || identity.map(|s| s.caller).ok_or(Error::Denied);
    let operation_id = call.operation_id();
    match call {
        Access::CheckSignedLink(v) => {
            let rp = origin.map_or("", |(rp, _)| rp);
            Ok(Reply::RedemptionContext(Box::new(
                engine.check_link_holder(now, rp, &v)?,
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
            let user = identity.ok_or(Error::Denied)?;
            if !matches!(user.caller, Caller::UserSession(_))
                || create.header.author_kind != AuthorKind::User
                || create.header.author != user.principal_id
                || create.header.session.is_some()
            {
                return Err(Error::Denied);
            }
            Ok(Reply::LinkKey(engine.register_link_key(now, create)?))
        }
        Access::SubmitSignedLink(op) => Ok(Reply::LockedUser(engine.redeem_signed_link(now, op)?)),
        Access::RequestAgent(request) => {
            let id = request.intent.invite;
            let invite = engine
                .latest::<AgentSessionInvite>(id)?
                .and_then(|r| r.value)
                .ok_or(Error::Denied)?;
            let key_id = request.intent.key_id;
            let key = engine
                .latest::<AgentSessionInviteKey>(key_id)?
                .and_then(|r| r.value)
                .ok_or(Error::Denied)?;
            if key.invite_id != id
                || !auth::authority::verify_agent_request(&cluster, &key.public_key, &request)
            {
                return Err(Error::Denied);
            }
            let pickup_secret = Credential::generate().map_err(|_| Error::Unavailable)?;
            let handle = Base64UrlUnpadded::encode_string(&pickup_secret.digest());
            let approval_code = session::random_id()?[..8].to_owned();
            let (credential, token) = agent_token(&handle)?;
            let row = AgentSession::from(LogicalAgentSession {
                requested_signing_key: Some(request.intent.signing_key),
                signing_key_id: None,
                id: 0,
                session_id: NonEmptyString(handle),
                user_id: invite.unredacted.user_id,
                status: AgentSessionStatus::Pending,
                requesting_address: String::new(),
                approval_code: Some(NonEmptyString(approval_code.clone())),
                token: Some(token),
                invite: Some(id),
            });
            let op = Operation {
                signing_context_hint: None,
                header: EventHeader {
                    author_kind: AuthorKind::AgentSessionInvite,
                    author: id,
                    session: None,
                    author_time: request.intent.author_time,
                    nonce: Some(request.intent.nonce),
                    operation_id,
                },
                signature: None,
                changes: vec![Mutation::Create(row.into()).into()],
            };
            engine.submit(now, Caller::AgentSessionInvite(key_id), op)?;
            Ok(Reply::AgentRequest {
                status: AgentSessionStatus::Pending,
                pickup_secret,
                credential,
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
            let current = engine.latest::<AgentSession>(id)?.ok_or(Error::Denied)?;
            let row = current.value.as_ref().ok_or(Error::Denied)?;
            if activation.is_none()
                && let Some(key) = row.unredacted.signing_key_id
            {
                let k = engine
                    .latest::<AgentSigningKey>(key)?
                    .and_then(|r| r.value)
                    .ok_or(Error::Denied)?;
                let row = &row.unredacted;
                if row.status != AgentSessionStatus::Approved
                    || row.token.is_none()
                    || k.status != AgentSigningKeyStatus::AwaitingCollection
                    || !datamodel::authority::agent_collection_open(
                        current.metadata.acceptance.time,
                        now,
                    )
                {
                    return Err(Error::Denied);
                }
                return Ok(Reply::AgentPickup {
                    status: row.status,
                    cluster,
                    pending_key: Some(k),
                    issued_at: now,
                });
            }
            let status = engine.collect_agent(now, id, activation)?;
            Ok(Reply::AgentPickup {
                status,
                cluster,
                pending_key: None,
                issued_at: now,
            })
        }
    }
}

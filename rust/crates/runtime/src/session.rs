use auth::credentials::Credential;
use base64ct::{Base64UrlUnpadded, Encoding};
use datamodel::entities::core::*;
use datamodel::entities::reported::*;
use engine::{Caller, Engine, Error, Result};

/// The host may replace bearer resolution. The runtime always verifies the
/// selected session against current state before binding the tunnel.
pub fn authenticate(engine: &Engine, token: &[u8]) -> Result<Caller> {
    let (prefix, secret) = std::str::from_utf8(token)
        .ok()
        .and_then(|s| s.split_once('.'))
        .filter(|(_, s)| !s.is_empty())
        .ok_or(Error::Denied)?;
    let index = &engine.indexes().laws.access;
    let (kind, id) = prefix.split_once('_').ok_or(Error::Denied)?;
    let (caller, stored) = match kind {
        "u" => {
            let id = *index
                .user_sessions
                .get(&NonEmptyString(id.into()))
                .ok_or(Error::Denied)?;
            let hash = engine
                .latest::<UserSession>(id)?
                .and_then(|r| r.value?.redacted.token_hash);
            (Caller::UserSession(id), hash)
        }
        "a" => {
            let id = *index
                .agent_sessions
                .get(&NonEmptyString(id.into()))
                .ok_or(Error::Denied)?;
            let hash = engine
                .latest::<AgentSession>(id)?
                .and_then(|r| r.value)
                .filter(|s| s.unredacted.status == AgentSessionStatus::Active)
                .and_then(|s| s.redacted.token?.hash);
            (Caller::AgentSession(id), hash)
        }
        "s" => {
            let id = id.parse().map_err(|_| Error::Denied)?;
            let row = engine
                .latest::<InstanceSession>(id)?
                .and_then(|v| v.value)
                .ok_or(Error::Denied)?;
            return Credential(secret.as_bytes().to_vec())
                .matches(&row.redacted.secret_hash)
                .then_some(Caller::InstanceSession(id))
                .ok_or(Error::Denied);
        }
        _ => return Err(Error::Denied),
    };
    Credential(token.to_vec())
        .matches(&stored.ok_or(Error::Denied)?.0)
        .then_some(caller)
        .ok_or(Error::Denied)
}

pub(super) fn random_id() -> Result<String> {
    Ok(Base64UrlUnpadded::encode_string(
        &Credential::generate().map_err(|_| Error::Unavailable)?.0,
    ))
}

pub(super) fn mint() -> Result<(String, Credential)> {
    let handle = random_id()?;
    let token = mint_for("u", &handle)?;
    Ok((handle, token))
}

pub(super) fn mint_for(kind: &str, handle: &str) -> Result<Credential> {
    let random = || Credential::generate().map_err(|_| Error::Unavailable);
    let mut bytes = format!("{kind}_{handle}.").into_bytes();
    let start = bytes.len();
    bytes.resize(start + 43, 0);
    Base64UrlUnpadded::encode(&random()?.0, &mut bytes[start..]).unwrap();
    Ok(Credential(bytes))
}

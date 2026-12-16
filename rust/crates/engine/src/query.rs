//! Read operations never become authored events. The high 16 bits identify
//! the operation partition in datamodel/wire/operation_ids.dm.
use crate::{Caller, Engine, Error, Result};
use datamodel::entities::core::{Secret, SecretSealed, SystemConfig};
use datamodel::operation_id::{INTERNAL, client};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Query {
    Head = client::HEAD,
    GithubCheckTokenUsage = INTERNAL | 1,
}

#[derive(Debug)]
pub enum QueryReply {
    Head(Option<u64>),
    /// Only the host with tenant key custody can open this credential.
    GithubToken(Option<(u64, SecretSealed)>),
}

impl Engine {
    /// Read the committed head, including when the writer has staged changes.
    pub fn query(&self, now: i64, caller: Caller, query: Query) -> Result<QueryReply> {
        match query {
            Query::Head => {
                self.session_expiry(caller, now)?;
                Ok(QueryReply::Head(self.head().map(|h| h.block_seq.0)))
            }
            Query::GithubCheckTokenUsage => {
                self.authorize_repository(caller, now)?;
                self.github_token().map(QueryReply::GithubToken)
            }
        }
    }

    pub fn github_token(&self) -> Result<Option<(u64, SecretSealed)>> {
        let Some(reference) = self
            .latest::<SystemConfig>(1)?
            .and_then(|row| row.value)
            .and_then(|config| config.unredacted.settings.repo.github_token)
        else {
            return Ok(None);
        };
        let id = reference.secret_id;
        let sealed = self
            .version::<Secret>(id, reference.version.0)?
            .and_then(|v| v.value)
            .filter(|s| !crate::permissions::internal_secret(s))
            .and_then(|s| s.redacted.sealed)
            .ok_or(Error::Missing {
                series: crate::series::SECRET,
                id,
            })?;
        Ok(Some((id, sealed)))
    }
}

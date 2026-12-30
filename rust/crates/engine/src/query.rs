//! Read operations never become authored events.
use crate::{Caller, Engine, Result};
use datamodel::operation_id::client;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Query {
    Head = client::HEAD,
}

#[derive(Debug)]
pub enum QueryReply {
    Head(Option<u64>),
}

impl Engine {
    /// Read the committed head, including when the writer has staged changes.
    pub fn query(&self, now: i64, caller: Caller, query: Query) -> Result<QueryReply> {
        match query {
            Query::Head => {
                self.session_expiry(caller, now)?;
                Ok(QueryReply::Head(self.head().map(|h| h.block_seq.0)))
            }
        }
    }
}

use datamodel::{
    laws::{AccessLaw, Law},
    operations::EntityType,
    wire::{MalformedReason, OperationRule},
};
use std::{fmt, io};

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn hold(holds: bool, law: &'static Law) -> Result<()> {
    if holds { Ok(()) } else { Err(Error::Law(law)) }
}

pub(crate) fn permit(holds: bool, law: &'static AccessLaw) -> Result<()> {
    if holds {
        Ok(())
    } else {
        Err(Error::Access(law))
    }
}

pub(crate) fn body<T>(decoded: std::result::Result<T, datamodel::codec::Malformed>) -> Result<T> {
    decoded.map_err(|_| Error::Form(MalformedReason::Body))
}

#[derive(Debug)]
pub enum Error {
    Storage(matstate::Error),
    Log(io::Error),
    Malformed,
    Chain(&'static str),
    RecoveryRequired,
    Operator(Box<Error>),
    Invalid(&'static str),
    /// A state law of the data model that the write breaks.
    Law(&'static Law),
    /// An access law of the data model that refuses the author of the write.
    Access(&'static AccessLaw),
    /// A rule of the operation of the write.
    Rule(OperationRule),
    /// The write is not in the form of a write.
    Form(MalformedReason),
    /// A request that is not a write of entities is out of form or out of
    /// place. The text is for the log.
    Request(&'static str),
    /// A counter of ids or of versions is spent. The text is for the log.
    Exhausted(&'static str),
    /// What the request read has changed since.
    Stale,
    /// What the host configured or restored for a tenant does not fit the
    /// state of the tenant. It ends the start or the turn and is never a
    /// reply.
    Host(&'static str),
    Denied,
    Busy,
    Unavailable,
    Version {
        series: u32,
        id: u64,
        current: Option<u32>,
        proposed: u32,
    },
    Missing {
        series: u32,
        id: u64,
    },
    /// `by` is the first entity found that holds the reference.
    Referenced {
        series: u32,
        id: u64,
        by: (u32, u64),
    },
}

struct Named(u32, u64);

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match EntityType::from_tag(self.0) {
            Some(entity) => write!(f, "{entity:?} {}", self.1),
            None => write!(f, "entity {} of unknown type {}", self.1, self.0),
        }
    }
}

impl From<matstate::Error> for Error {
    fn from(e: matstate::Error) -> Self {
        Self::Storage(e)
    }
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Log(e)
    }
}
impl From<datamodel::codec::Malformed> for Error {
    fn from(_: datamodel::codec::Malformed) -> Self {
        Self::Malformed
    }
}
impl From<::control::Error> for Error {
    fn from(e: ::control::Error) -> Self {
        match e {
            ::control::Error::Law(law) => Self::Law(law),
            ::control::Error::Access(law) => Self::Access(law),
            ::control::Error::Stale => Self::Stale,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(e) => e.fmt(f),
            Self::Log(e) => e.fmt(f),
            Self::Malformed => f.write_str("malformed record or block"),
            Self::Chain(reason)
            | Self::Invalid(reason)
            | Self::Request(reason)
            | Self::Exhausted(reason)
            | Self::Host(reason) => f.write_str(reason),
            Self::Stale => f.write_str("changed since the request read it"),
            Self::Operator(cause) => write!(f, "operator aborted the block because {cause}"),
            Self::RecoveryRequired => f.write_str("reopen and recover from the tenant log"),
            Self::Law(law) => write!(f, "{} ({})", law.name, law.written),
            Self::Access(law) => write!(f, "{} ({})", law.name, law.written),
            Self::Rule(rule) => write!(f, "operation rule {rule:?}"),
            Self::Form(reason) => write!(f, "malformed write: {reason:?}"),
            Self::Denied => f.write_str("access denied"),
            Self::Busy => f.write_str("service busy"),
            Self::Unavailable => f.write_str("service unavailable"),
            Self::Version {
                series,
                id,
                current,
                proposed,
            } => {
                write!(f, "version {proposed} of {} ", Named(*series, *id))?;
                match current {
                    Some(current) => write!(f, "does not follow version {current}"),
                    None => f.write_str("has no version before it"),
                }
            }
            Self::Missing { series, id } => write!(f, "{} is missing", Named(*series, *id)),
            Self::Referenced { series, id, by } => write!(
                f,
                "{} is still referenced by {}",
                Named(*series, *id),
                Named(by.0, by.1)
            ),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Operator(cause) => Some(cause.as_ref()),
            Self::Storage(cause) => Some(cause),
            Self::Log(cause) => Some(cause),
            _ => None,
        }
    }
}

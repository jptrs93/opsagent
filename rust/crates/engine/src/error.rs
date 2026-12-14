use std::{fmt, io};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Storage(matstate::Error),
    Log(io::Error),
    Malformed,
    Chain(&'static str),
    RecoveryRequired,
    Operator(Box<Error>),
    Invalid(&'static str),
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
    Referenced {
        series: u32,
        id: u64,
    },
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

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(e) => e.fmt(f),
            Self::Log(e) => e.fmt(f),
            Self::Malformed => f.write_str("malformed record or block"),
            Self::Chain(reason) | Self::Invalid(reason) => f.write_str(reason),
            Self::Operator(cause) => write!(f, "operator aborted the block because {cause}"),
            Self::RecoveryRequired => f.write_str("reopen and recover from the tenant log"),
            Self::Denied => f.write_str("access denied"),
            Self::Busy => f.write_str("service busy"),
            Self::Unavailable => f.write_str("service unavailable"),
            Self::Version {
                series,
                id,
                current,
                proposed,
            } => write!(
                f,
                "invalid version {proposed} for {series}/{id} at {current:?}"
            ),
            Self::Missing { series, id } => write!(f, "missing entity {series}/{id}"),
            Self::Referenced { series, id } => {
                write!(f, "entity {series}/{id} is still referenced")
            }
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

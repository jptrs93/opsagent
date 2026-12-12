use std::fmt;
use std::io;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Capacity(&'static str),
    Corrupt(Corrupt),
    NoValidRoot {
        slot_a: CorruptReason,
        slot_b: CorruptReason,
    },
    PageSize {
        opened_with: u32,
        root_states: u32,
    },
    SeriesTable {
        series: u32,
        opened_with: Option<u32>,
        file_states: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Corrupt {
    pub page: u32,
    pub reason: CorruptReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorruptReason {
    Checksum,
    Malformed,
    WrittenPages,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Capacity(limit) => write!(f, "state file exceeds {limit}"),
            Error::Io(err) => write!(f, "state file: {err}"),
            Error::Corrupt(corrupt) => write!(f, "state file: {corrupt}"),
            Error::NoValidRoot { slot_a, slot_b } => {
                write!(
                    f,
                    "state file: no valid root (slot A {slot_a}; slot B {slot_b})"
                )
            }
            Error::PageSize {
                opened_with,
                root_states,
            } => write!(
                f,
                "state file: opened with pages of {opened_with} bytes, and the root states {root_states}"
            ),
            Error::SeriesTable {
                series,
                opened_with: Some(opened_with),
                file_states,
            } => write!(
                f,
                "state file: opened with a key of {opened_with} bytes for series {series}, and the file states {file_states}"
            ),
            Error::SeriesTable {
                series,
                opened_with: None,
                ..
            } => write!(
                f,
                "state file: opened with no series {series}, and the file holds it"
            ),
        }
    }
}

impl fmt::Display for Corrupt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "page {} {}", self.page, self.reason)
    }
}

impl fmt::Display for CorruptReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CorruptReason::Checksum => "does not match its checksum",
            CorruptReason::Malformed => "does not decode",
            CorruptReason::WrittenPages => "states pages that do not match their checksum",
        })
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Error::Io(err)
    }
}

impl From<Corrupt> for Error {
    fn from(corrupt: Corrupt) -> Self {
        Error::Corrupt(corrupt)
    }
}

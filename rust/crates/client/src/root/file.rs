//! The files that the signers of the root pass around. Each line is a word
//! that says what it holds and the canonical encoding in hexadecimal.
use super::*;
use datamodel::{
    Record,
    protocols::{ControlSubmission, ProposedWrite},
};

const DECISION: &str = "decision";
const WRITE: &str = "write";

/// What a file of the signers holds.
#[derive(Debug, Clone, PartialEq)]
pub enum SignerFile {
    Decision(ControlSubmission),
    /// The writes of one operation, in the order in which they are sent.
    Writes(Vec<ProposedWrite>),
}

fn line(kind: &str, encoded: &[u8]) -> String {
    format!("{kind} {}\n", hex(encoded))
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| char::from(byte).to_digit(16).map(|digit| digit as u8);
    let (pairs, []) = text.as_bytes().as_chunks::<2>() else {
        return None;
    };
    pairs
        .iter()
        .map(|[high, low]| Some(digit(*high)? << 4 | digit(*low)?))
        .collect()
}

/// The line `decision <hex of enc(ControlSubmission)>`.
pub fn decision_file(submission: &ControlSubmission) -> String {
    line(DECISION, &submission.encoded())
}

/// The line `write <hex of enc(ProposedWrite)>` for each write.
pub fn write_file(writes: &[ProposedWrite]) -> String {
    let lines = writes.iter().map(|write| line(WRITE, &write.encoded()));
    lines.collect()
}

/// Reads a decision file or a root write file and says which it is.
pub fn read_file(text: &str) -> Result<SignerFile> {
    let expected = "expected `decision <hex>` or lines of `write <hex>`";
    let lines = text.trim().lines().map(|line| {
        let (kind, hex) = line.split_once(' ').context(expected)?;
        let bytes = unhex(hex).context("the file holds no hexadecimal encoding")?;
        Ok((kind, bytes))
    });
    let lines = lines.collect::<Result<Vec<_>>>()?;
    match lines.as_slice() {
        [(DECISION, bytes)] => {
            let submission = ControlSubmission::decode(bytes).ok();
            Ok(SignerFile::Decision(
                submission.context("malformed decision file")?,
            ))
        }
        [(WRITE, _), ..] if lines.iter().all(|(kind, _)| *kind == WRITE) => {
            let writes = lines.iter().map(|(_, bytes)| {
                let write = ProposedWrite::decode(bytes).ok();
                write.context("malformed root write file")
            });
            Ok(SignerFile::Writes(writes.collect::<Result<_>>()?))
        }
        _ => bail!(expected),
    }
}

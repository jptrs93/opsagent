//! The walk of the raw fields of a payload. A step reads its old form here,
//! so no old type enters the data model.
use crate::steps::Leaf;
use datamodel::codec::{Reader, put_len_field, put_varint_field};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    /// No record on the path holds the field.
    Absent,
    /// The bytes on the path are not a record of fields.
    Malformed,
    /// The field is not in the old form of the step.
    Form(&'static str),
}

/// The record with the field at `path` replaced by the answer of `leaf` to
/// its bytes. No answer leaves the field out.
pub(crate) fn replace(
    record: &[u8],
    path: &[u32],
    leaf: &dyn Fn(&[u8]) -> Leaf,
) -> Result<Vec<u8>, Miss> {
    let (&at, rest) = path.split_first().expect("a path names a field");
    let malformed = |_| Miss::Malformed;
    let mut out = Vec::with_capacity(record.len());
    let mut found = false;
    let mut reader = Reader::new(record);
    while let Some(tag) = reader.next_tag().map_err(malformed)? {
        match reader.varint().map_err(malformed)? & 7 {
            0 => put_varint_field(&mut out, tag, reader.varint().map_err(malformed)?),
            2 => {
                let body = reader.len_prefixed().map_err(malformed)?;
                if tag != at {
                    put_len_field(&mut out, tag, body);
                    continue;
                }
                if found {
                    return Err(Miss::Malformed);
                }
                found = true;
                let new = if rest.is_empty() {
                    leaf(body).map_err(Miss::Form)?
                } else {
                    Some(replace(body, rest, leaf)?)
                };
                if let Some(new) = new {
                    put_len_field(&mut out, tag, &new);
                }
            }
            _ => return Err(Miss::Malformed),
        }
    }
    if found { Ok(out) } else { Err(Miss::Absent) }
}

/// The record without the field at `path`.
pub(crate) fn without(record: &[u8], path: &[u32]) -> Result<Vec<u8>, Miss> {
    match replace(record, path, &|_| Ok(None)) {
        Err(Miss::Absent) => Ok(record.to_vec()),
        other => other,
    }
}

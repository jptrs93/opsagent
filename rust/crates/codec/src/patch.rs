//! Canonical deltas between two tag-ordered records. The caller validates
//! complete values against their declared types. Only record and union
//! boundaries require metadata here, never inferred from a byte payload.

use crate::{Malformed, Reader, put_len_field, put_len_prefixed, put_varint, u32_of};

const CLEAR: u64 = 4;
const MERGE: u64 = 6;

/// Only branches that can be merged are listed. Collections and leaves
/// are replaced as a unit, even when their wire type is length-delimited.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    Record(&'static [(u32, Shape)]),
    Union(&'static [(u32, Shape)]),
}

impl Shape {
    fn child(self, tag: u32) -> Option<Self> {
        let (Self::Record(fields) | Self::Union(fields)) = self;
        fields.iter().find(|(t, _)| *t == tag).map(|(_, s)| *s)
    }

    fn mergeable(self, old: &[u8], new: &[u8]) -> Result<bool, Malformed> {
        if let Self::Union(_) = self {
            let old = Fields::new(old, false).next()?.ok_or(Malformed)?;
            let new = Fields::new(new, false).next()?.ok_or(Malformed)?;
            return Ok(old.tag == new.tag
                && old.wire == 2
                && new.wire == 2
                && self.child(old.tag).is_some());
        }
        Ok(true)
    }
}

#[derive(Clone, Copy, Debug)]
struct Field<'a> {
    tag: u32,
    wire: u64,
    raw: &'a [u8],
    payload: &'a [u8],
}

struct Fields<'a> {
    reader: Reader<'a>,
    last: u32,
    patch: bool,
}

impl<'a> Fields<'a> {
    fn new(bytes: &'a [u8], patch: bool) -> Self {
        Self {
            reader: Reader::new(bytes),
            last: 0,
            patch,
        }
    }

    fn next(&mut self) -> Result<Option<Field<'a>>, Malformed> {
        let input = self.reader.bytes;
        if input.is_empty() {
            return Ok(None);
        }
        let key = self.reader.varint()?;
        let tag = u32_of(key >> 3)?;
        if tag <= self.last {
            return Err(Malformed);
        }
        self.last = tag;
        let wire = key & 7;
        let payload: &[u8] = match wire {
            0 => {
                self.reader.varint()?;
                &[]
            }
            1 => self.reader.take(8)?,
            2 => self.reader.len_prefixed()?,
            3 => &[],
            CLEAR if self.patch => &[],
            MERGE if self.patch => self.reader.len_prefixed()?,
            _ => return Err(Malformed),
        };
        Ok(Some(Field {
            tag,
            wire,
            raw: &input[..input.len() - self.reader.len()],
            payload,
        }))
    }
}

// Zip the two ordered streams without indexing or copying their values.
fn walk(
    old: &[u8],
    other: &[u8],
    patch: bool,
    mut visit: impl FnMut(Option<Field<'_>>, Option<Field<'_>>) -> Result<(), Malformed>,
) -> Result<(), Malformed> {
    let mut left = Fields::new(old, false);
    let mut right = Fields::new(other, patch);
    let (mut a, mut b) = (left.next()?, right.next()?);
    while a.is_some() || b.is_some() {
        let before = a.is_some_and(|a| b.is_none_or(|b| a.tag <= b.tag));
        let after = b.is_some_and(|b| a.is_none_or(|a| b.tag <= a.tag));
        visit(a.filter(|_| before), b.filter(|_| after))?;
        if before {
            a = left.next()?;
        }
        if after {
            b = right.next()?;
        }
    }
    Ok(())
}

/// Compute the only legal patch for two canonical records.
pub fn diff(schema: Shape, previous: &[u8], result: &[u8]) -> Result<Vec<u8>, Malformed> {
    let mut out = Vec::new();
    walk(previous, result, false, |old, new| {
        match (old, new) {
            (Some(a), None) => put_varint(&mut out, u64::from(a.tag) << 3 | CLEAR),
            (Some(a), Some(b)) if a.raw == b.raw => {}
            (Some(a), Some(b))
                if a.wire == 2
                    && b.wire == 2
                    && let Some(child) = schema.child(a.tag)
                    && child.mergeable(a.payload, b.payload)? =>
            {
                let patch = diff(child, a.payload, b.payload)?;
                put_varint(&mut out, u64::from(a.tag) << 3 | MERGE);
                put_len_prefixed(&mut out, &patch);
            }
            (_, Some(b)) => out.extend_from_slice(b.raw),
            (None, None) => unreachable!(),
        }
        Ok(())
    })?;
    Ok(out)
}

fn merge(schema: Shape, previous: &[u8], patch: &[u8]) -> Result<Vec<u8>, Malformed> {
    let mut out = Vec::new();
    walk(previous, patch, true, |old, change| {
        match change {
            None => out.extend_from_slice(old.unwrap().raw),
            Some(c) if c.wire == CLEAR => {
                old.ok_or(Malformed)?;
            }
            Some(c) if c.wire == MERGE => {
                let before = old.filter(|f| f.wire == 2).ok_or(Malformed)?;
                let child = schema.child(c.tag).ok_or(Malformed)?;
                let nested = merge(child, before.payload, c.payload)?;
                put_len_field(&mut out, c.tag, &nested);
            }
            Some(c) => out.extend_from_slice(c.raw),
        }
        Ok(())
    })?;
    Ok(out)
}

/// The schema bounds recursion. Each old field and patch field contributes
/// at most once. Re-diffing rejects redundant edits, noncanonical replacement
/// of an existing record, and a merge that switches union alternatives.
pub fn apply(schema: Shape, previous: &[u8], patch: &[u8]) -> Result<Vec<u8>, Malformed> {
    let result = merge(schema, previous, patch)?;
    if diff(schema, previous, &result)? != patch {
        return Err(Malformed);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_values_and_nullable_union_arms_replace_atomically() {
        let mut before = vec![9];
        before.extend(1.5f64.to_le_bytes());
        let mut after = vec![9];
        after.extend((-2.5f64).to_le_bytes());
        let schema = Shape::Record(&[(2, Shape::Union(&[]))]);
        before.extend([0x12, 2, 0x08, 0x00]);
        after.extend([0x12, 1, 0x0b]);
        assert_eq!(diff(schema, &before, &after).unwrap(), after);
        assert_eq!(apply(schema, &before, &after).unwrap(), after);
        assert_eq!(apply(schema, &before, &[0x0c, 0x14]).unwrap(), []);
    }

    #[test]
    fn malformed_keys_lengths_and_structure_fail_closed() {
        let schema = Shape::Record(&[(1, Shape::Record(&[]))]);
        let old = [10, 2, 8, 1];
        for bad in [
            &[0][..],
            &[1],
            &[5],
            &[7],
            &[0x14],
            &[13],
            &[15],
            &[0x8c, 0],
            &[0x0e, 2, 8],
            &[0x0e, 2, 8, 1],
            &[0x0e, 2, 0x0e, 0],
            &[
                0x0e, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1,
            ],
            &[0x10, 3, 0x0c],
            &[0x0c, 0x0c],
        ] {
            assert_eq!(apply(schema, &old, bad), Err(Malformed));
        }
    }
}

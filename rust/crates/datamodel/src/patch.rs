//! Canonical record patches, reserved for future physical storage. Both
//! inputs and reconstructed entities use the ordinary complete encoding.
//! Entity laws and update authority belong to the write verifier.
use crate::views::validate_entity;
use codec::{Malformed, Reader, patch, patch::Shape, put_len_field};

mod schema;
#[cfg(test)]
mod tests;

enum EntitySchema {
    Whole(Shape),
    Split(Shape, Shape),
}

// Both wrappers are present even for an unchanged or empty partition.
fn parts(bytes: &[u8]) -> Result<(&[u8], &[u8]), Malformed> {
    let mut r = Reader::new(bytes);
    let hidden = r.len_field(2)?.ok_or(Malformed)?;
    let visible = r.len_field(3)?.ok_or(Malformed)?;
    r.finish()?;
    Ok((hidden, visible))
}

fn transform(
    ty: u32,
    previous: &[u8],
    other: &[u8],
    operation: impl Fn(Shape, &[u8], &[u8]) -> Result<Vec<u8>, Malformed>,
) -> Result<Vec<u8>, Malformed> {
    match schema::schema(ty)? {
        EntitySchema::Whole(record) => operation(record, previous, other),
        EntitySchema::Split(hidden, visible) => {
            let (a, b) = parts(previous)?;
            let (c, d) = parts(other)?;
            let mut out = Vec::new();
            put_len_field(&mut out, 2, &operation(hidden, a, c)?);
            put_len_field(&mut out, 3, &operation(visible, b, d)?);
            Ok(out)
        }
    }
}

/// The unique patch between canonical complete encodings of an entity.
pub fn diff(ty: u32, previous: &[u8], result: &[u8]) -> Result<Vec<u8>, Malformed> {
    validate_entity(ty, previous)?;
    validate_entity(ty, result)?;
    transform(ty, previous, result, patch::diff)
}

/// Reconstruct a complete canonical value. The ordinary decoder also
/// checks that both sides of a split optional or union agree.
pub fn apply(ty: u32, previous: &[u8], patch: &[u8]) -> Result<Vec<u8>, Malformed> {
    validate_entity(ty, previous)?;
    let result = transform(ty, previous, patch, patch::apply)?;
    validate_entity(ty, &result)?;
    Ok(result)
}

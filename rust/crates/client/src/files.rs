//! A file creation proposes two adjacent mutations. Both IDs are zero.
//! The leader assigns the same ID to the content and its placement.
use datamodel::{entities::core::*, operations::Mutation};

/// Supply these mutations to SecretValue before encrypting the value.
/// A secret outside a space is an administrator-managed system secret.
pub fn create_secret(
    space_id: Option<SpaceNumber>,
    key: FileName,
    directory_id: Option<u64>,
) -> [Mutation; 2] {
    let purpose = space_id
        .is_none()
        .then_some(SystemSecretPurpose::Administrator);
    secret(space_id, purpose, key, directory_id)
}

/// A cluster source may pin only a dedicated source credential.
pub fn create_source_credential(key: FileName) -> [Mutation; 2] {
    secret(None, Some(SystemSecretPurpose::SourceCredential), key, None)
}

fn secret(
    space_id: Option<SpaceNumber>,
    purpose: Option<SystemSecretPurpose>,
    key: FileName,
    directory_id: Option<u64>,
) -> [Mutation; 2] {
    let secret = Secret::from(LogicalSecret {
        id: 0,
        space_id,
        purpose,
        ingress_hostname: None,
        sealed: None,
    });
    let placement = SecretPlacement::from(LogicalSecretPlacement {
        secret_id: 0,
        space_id,
        key,
        directory_id,
    });
    [
        Mutation::Create(secret.into()),
        Mutation::Create(placement.into()),
    ]
}

/// Create a plain value and its vault entry in EntityWrites.
pub fn create_plain_value(
    space_id: SpaceNumber,
    key: FileName,
    directory_id: Option<u64>,
    value: String,
) -> [Mutation; 2] {
    let plain = PlainValue::from(LogicalPlainValue {
        id: 0,
        space_id,
        value,
    });
    let placement = PlainValuePlacement::from(LogicalPlainValuePlacement {
        plain_value_id: 0,
        space_id,
        key,
        directory_id,
    });
    [
        Mutation::Create(plain.into()),
        Mutation::Create(placement.into()),
    ]
}

/// Claim an uploaded asset and create its directory entry in EntityWrites.
pub fn create_asset(
    space_id: SpaceNumber,
    key: FileName,
    directory_id: Option<u64>,
    content_id: u64,
) -> [Mutation; 2] {
    let asset = Asset {
        id: 0,
        space_id,
        content_id,
    };
    let placement = AssetPlacement::from(LogicalAssetPlacement {
        asset_id: 0,
        space_id,
        key,
        directory_id,
    });
    [
        Mutation::Create(asset.into()),
        Mutation::Create(placement.into()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::operations::Entity;

    #[test]
    fn the_name_is_independent_of_the_secret_purpose() {
        let name = FileName("source.token".into());
        let space = Some(SpaceNumber(1));
        for (mutations, owner, purpose) in [
            (create_secret(space, name.clone(), None), space, None),
            (
                create_secret(None, name.clone(), None),
                None,
                Some(SystemSecretPurpose::Administrator),
            ),
            (
                create_source_credential(name.clone()),
                None,
                Some(SystemSecretPurpose::SourceCredential),
            ),
        ] {
            let [
                Mutation::Create(Entity::Secret(value)),
                Mutation::Create(Entity::SecretPlacement(entry)),
            ] = mutations
            else {
                panic!("a new secret and placement")
            };
            assert_eq!(value.unredacted.id, 0);
            assert_eq!(entry.unredacted.secret_id, 0);
            assert_eq!(entry.redacted.key, name);
            assert_eq!(entry.unredacted.space_id, owner);
            assert_eq!(value.unredacted.space_id, owner);
            assert_eq!(value.unredacted.purpose, purpose);
        }
    }
}

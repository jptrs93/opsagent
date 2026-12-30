//! Split file placements and user profiles out of the Go records. A
//! rename advances only the version of the record holding the name.
use crate::{
    Result,
    convert::create,
    history::Key,
    legacy::NOT_WRITTEN,
    schema::{self as old, core_entity::Value},
};
use datamodel::{
    block::{Mutation, MutationKind},
    entities::core::*,
    operations::Entity,
};
use std::collections::HashMap;

pub(crate) struct SecretOwner {
    pub(crate) space_id: Option<SpaceNumber>,
    pub(crate) purpose: Option<SystemSecretPurpose>,
    pub(crate) ingress_hostname: Option<Hostname>,
}

pub(crate) fn owner(secret: &old::Secret, system: bool) -> Result<SecretOwner> {
    use SystemSecretPurpose::*;
    let name = &secret.fs.as_ref().ok_or("a secret of no name")?.key;
    let space_id = (secret.space_id != 0 && !system).then_some(SpaceNumber(secret.space_id));
    let (purpose, ingress_hostname) = if space_id.is_some() {
        (None, None)
    } else if let Some(host) = name.strip_prefix("internal.acme.cert.") {
        (Some(IngressCertificate), Some(Hostname(host.into())))
    } else {
        let purpose = match name.as_str() {
            "internal.workload.ca.cert" => WorkloadCaCertificate,
            "internal.workload.ca.key" => WorkloadCaKey,
            _ if name.starts_with("internal.") => return Err(NOT_WRITTEN.into()),
            _ => Administrator,
        };
        (Some(purpose), None)
    };
    Ok(SecretOwner {
        space_id,
        purpose,
        ingress_hostname,
    })
}

fn companion(id: u64, value: &Value, system: bool) -> Result<Option<Entity>> {
    let entity = match value {
        Value::User(v) => UserProfile::from(LogicalUserProfile {
            user_id: id,
            name: crate::users::text(v.name.clone()),
            email: crate::users::text(v.email.clone()),
        })
        .into(),
        Value::PlainValue(v) => {
            let fs = v.fs.as_ref().ok_or("a plain value of no name")?;
            PlainValuePlacement::from(LogicalPlainValuePlacement {
                plain_value_id: id,
                space_id: SpaceNumber(v.space_id),
                key: FileName(fs.key.clone()),
                directory_id: fs.directory_id,
            })
            .into()
        }
        Value::Asset(v) => {
            let fs = v.fs.as_ref().ok_or("an asset of no name")?;
            AssetPlacement::from(LogicalAssetPlacement {
                asset_id: id,
                space_id: SpaceNumber(v.space_id),
                key: FileName(fs.key.clone()),
                directory_id: fs.directory_id,
            })
            .into()
        }
        Value::Secret(v) => {
            let owner = owner(v, system)?;
            if owner.space_id.is_none() && owner.purpose != Some(SystemSecretPurpose::Administrator)
            {
                return Ok(None);
            }
            let fs = v.fs.as_ref().ok_or("a secret of no name")?;
            SecretPlacement::from(LogicalSecretPlacement {
                secret_id: id,
                space_id: owner.space_id,
                key: FileName(fs.key.clone()),
                directory_id: fs.directory_id.filter(|_| owner.space_id.is_some()),
            })
            .into()
        }
        _ => return Ok(None),
    };
    Ok(Some(entity))
}

#[derive(Default)]
pub(crate) struct Companions(HashMap<Key, Mutation>);

impl Companions {
    pub(crate) fn change(
        &mut self,
        key: Key,
        value: Option<&Value>,
        system: bool,
    ) -> Result<Option<Mutation>> {
        let Some(value) = value else {
            let Some(mut previous) = self.0.remove(&key) else {
                return Ok(None);
            };
            previous.header.kind = MutationKind::Delete;
            previous.header.version += 1;
            previous.body.payload = None;
            return Ok(Some(previous));
        };
        let Some(entity) = companion(key.1, value, system)? else {
            return Ok(None);
        };
        let mut change = create(entity);
        if let Some(previous) = self.0.get(&key) {
            if previous.body.payload == change.body.payload {
                return Ok(None);
            }
            change.header.kind = MutationKind::Update;
            change.header.version = previous.header.version + 1;
        }
        self.0.insert(key, change.clone());
        Ok(Some(change))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deployment::{PLAIN_VALUE, SECRET};
    use datamodel::operations::EntityType;

    #[test]
    fn a_change_of_content_alone_keeps_the_placement_version() -> Result<()> {
        let mut placements = Companions::default();
        let key = (PLAIN_VALUE, 9);
        let file = |name: &str, value: &str| {
            Value::PlainValue(old::PlainValue {
                fs: Some(old::PlainValueFs {
                    key: name.into(),
                    directory_id: None,
                }),
                space_id: 2,
                value: value.into(),
                ..Default::default()
            })
        };
        let first = placements
            .change(key, Some(&file("a", "value")), false)?
            .unwrap();
        assert_eq!(
            first.header.entity_type,
            EntityType::PlainValuePlacement as u32
        );
        assert_eq!(first.header.entity_id, 9);
        assert_eq!(first.header.kind, MutationKind::Create);
        assert!(
            placements
                .change(key, Some(&file("a", "new")), false)?
                .is_none()
        );
        let rename = placements
            .change(key, Some(&file("b", "new")), false)?
            .unwrap();
        assert_eq!(rename.header.kind, MutationKind::Update);
        assert_eq!(rename.header.version, 2);
        let deleted = placements.change(key, None, false)?.unwrap();
        assert_eq!(deleted.header.kind, MutationKind::Delete);
        assert_eq!(deleted.header.version, 3);
        assert!(deleted.body.payload.is_none());
        Ok(())
    }

    #[test]
    fn only_system_secrets_managed_by_users_have_placements() -> Result<()> {
        let mut placements = Companions::default();
        let secret = |name: &str| {
            Value::Secret(old::Secret {
                fs: Some(old::SecretFs {
                    key: name.into(),
                    directory_id: None,
                }),
                ..Default::default()
            })
        };
        for name in [
            "internal.workload.ca.cert",
            "internal.workload.ca.key",
            "internal.acme.cert.web.example",
        ] {
            assert!(
                placements
                    .change((SECRET, 1), Some(&secret(name)), false)?
                    .is_none()
            );
        }
        assert!(
            placements
                .change((SECRET, 1), Some(&secret("internal.cluster.ca.key")), false)
                .is_err()
        );
        let kept = placements
            .change((SECRET, 1), Some(&secret("backup")), false)?
            .unwrap();
        assert_eq!(kept.header.entity_type, EntityType::SecretPlacement as u32);
        Ok(())
    }
}

//! Format 4 combined identity, profile and password hash. Keep independent
//! versions of the first two and omit password-only changes.
use crate::{Result, legacy};
use datamodel::{
    Record,
    block::{AuthorKind, Mutation, MutationKind, WriteEvent},
    codec::{self, Malformed, Reader},
    entities::core::{User, UserKeyStatus, UserProfile, UserStatus},
    operation_id::client,
    operations::{Entity, EntityType},
    partitions::{redacted, unredacted},
};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default)]
pub(crate) struct Passwords {
    accounts: HashMap<u64, Account>,
}

#[derive(Default)]
struct Account {
    source_version: u32,
    user_version: u32,
    user: Option<User>,
    profile_version: u32,
    profile: Option<UserProfile>,
}

/// The last field of the old redacted partition was password_hash@5.
/// Count its presence without copying the hash into the conversion state.
fn split(bytes: &[u8]) -> std::result::Result<(User, UserProfile, bool), Malformed> {
    let (hidden, visible) = legacy::split(bytes)?;
    let mut input = Reader::new(hidden);
    let mut profile = vec![];
    let mut identity = vec![];
    if let Some(name) = input.len_field(2)? {
        codec::put_len_field(&mut profile, 2, name);
    }
    if let Some(handle) = input.len_field(3)? {
        codec::put_len_field(&mut identity, 3, handle);
    }
    if let Some(email) = input.len_field(4)? {
        codec::put_len_field(&mut profile, 4, email);
    }
    let password = input.len_field(5)?;
    if password.is_some_and(|v| v.is_empty() || std::str::from_utf8(v).is_err()) {
        return Err(Malformed);
    }
    input.finish()?;
    let mut body = vec![];
    codec::put_len_field(&mut body, 2, &identity);
    codec::put_len_field(&mut body, 3, visible);
    let user = User::decode(&body)?;
    let fields = redacted::UserProfile::decode(&profile)?;
    if user.encoded() != body || fields.encoded() != profile {
        return Err(Malformed);
    }
    let profile = UserProfile {
        unredacted: unredacted::UserProfile {
            user_id: user.unredacted.id,
        },
        redacted: fields,
    };
    Ok((user, profile, password.is_some()))
}

impl Passwords {
    pub(crate) fn rewrite(&mut self, writes: &mut Vec<WriteEvent>) -> Result<u64> {
        let mut hashes = 0;
        for write in &mut *writes {
            let op = write.header.operation_id;
            if op == client::CHANGE_PASSWORD {
                let [m] = write.mutations.as_slice() else {
                    return Err("unexpected legacy password change shape".into());
                };
                if write.header.author_kind != AuthorKind::User
                    || m.header.entity_type != EntityType::User as u32
                    || m.header.entity_id != write.header.author
                {
                    return Err("unexpected legacy password change".into());
                }
            }
            if !write
                .mutations
                .iter()
                .any(|m| m.header.entity_type == EntityType::User as u32)
            {
                continue;
            }
            let mut kept = Vec::with_capacity(write.mutations.len());
            for change in std::mem::take(&mut write.mutations) {
                if change.header.entity_type != EntityType::User as u32 {
                    kept.push(change);
                    continue;
                }
                let id = change.header.entity_id;
                let account = self.accounts.entry(id).or_default();
                let had_hash = account
                    .rewrite(change, op, &mut kept)
                    .map_err(|error| format!("user {id}: {error}"))?;
                hashes += u64::from(had_hash);
            }
            if kept.is_empty() && write.signature.is_some() {
                return Err("cannot omit a signed password write".into());
            }
            write.mutations = kept;
        }
        writes.retain(|w| !w.mutations.is_empty());
        Ok(hashes)
    }
}

impl Account {
    fn rewrite(&mut self, mut change: Mutation, op: u32, kept: &mut Vec<Mutation>) -> Result<bool> {
        let header = &mut change.header;
        let expected = if self.user.is_none() {
            MutationKind::Create
        } else {
            MutationKind::Update
        };
        if header.kind != expected
            || header.source_id != 0
            || self.source_version.checked_add(1) != Some(header.version)
        {
            return Err("unexpected format 4 user version".into());
        }
        self.source_version = header.version;
        let payload = change.body.payload.as_mut().ok_or("missing user payload")?;
        let (user, profile, has_hash) =
            split(payload).map_err(|_| "invalid format 4 user fields")?;
        if user.unredacted.id != header.entity_id {
            return Err("user and mutation IDs differ".into());
        }
        let update_user = self.user.as_ref() != Some(&user);
        let update_profile = self.profile.as_ref() != Some(&profile);
        if op == client::CHANGE_PASSWORD && (update_user || update_profile) {
            return Err("password change updated account fields".into());
        }
        if !update_user
            && !update_profile
            && !matches!(
                op,
                client::CHANGE_PASSWORD | client::REDEEM_RECOVERY | client::RECOVER_ROOT_ADMIN
            )
        {
            return Err("unexpected unchanged account".into());
        }
        if update_user {
            self.user_version += 1;
            header.version = self.user_version;
            *payload = user.encoded();
            kept.push(change.clone());
            self.user = Some(user);
        }
        if update_profile {
            self.profile_version += 1;
            change.header.entity_type = EntityType::UserProfile as u32;
            change.header.version = self.profile_version;
            change.body.payload = Some(profile.encoded());
            kept.push(change);
            self.profile = Some(profile);
        }
        Ok(has_hash)
    }
}

/// Active permanent keys at the end of the history. A session alone
/// cannot help a user sign in after migration.
#[derive(Default)]
pub(crate) struct Logins {
    users: BTreeMap<u64, UserStatus>,
    keys: HashMap<u64, u64>,
}

impl Logins {
    pub(crate) fn record(&mut self, entity: &Entity) {
        match entity {
            Entity::User(user) => {
                self.users
                    .insert(user.unredacted.id, user.unredacted.status);
            }
            Entity::UserKey(key) => {
                if key.status == UserKeyStatus::Active {
                    self.keys.insert(key.id, key.user_id);
                } else {
                    self.keys.remove(&key.id);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn without_key(self) -> Vec<u64> {
        let owners: HashSet<_> = self.keys.into_values().collect();
        self.users
            .into_iter()
            .filter_map(|(id, status)| {
                (status != UserStatus::Rejected && !owners.contains(&id)).then_some(id)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::block::{MutationBody, MutationHeader};

    fn legacy_user(version: u32, status: UserStatus, name: &str) -> Mutation {
        let mut hidden = vec![];
        codec::put_len_field(&mut hidden, 2, name.as_bytes());
        codec::put_len_field(&mut hidden, 3, &[1, 2]);
        codec::put_len_field(&mut hidden, 4, b"alice@example.org");
        codec::put_len_field(&mut hidden, 5, b"legacy");
        let mut bytes = vec![];
        codec::put_len_field(&mut bytes, 2, &hidden);
        let visible = unredacted::User {
            id: 7,
            status,
            invite: Some(1),
        };
        codec::put_len_field(&mut bytes, 3, &visible.encoded());
        Mutation {
            header: MutationHeader {
                entity_id: 7,
                entity_type: EntityType::User as u32,
                version,
                kind: if version == 1 {
                    MutationKind::Create
                } else {
                    MutationKind::Update
                },
                source_id: 0,
            },
            body: MutationBody {
                payload: Some(bytes),
            },
        }
    }

    #[test]
    fn status_and_name_changes_advance_independent_versions() -> Result<()> {
        use UserStatus::{Active, UnapprovedLocked};
        let mut account = Account::default();
        let mut kept = vec![];
        assert!(account.rewrite(
            legacy_user(1, UnapprovedLocked, "Alice"),
            client::ACCEPT_INVITE,
            &mut kept
        )?);
        account.rewrite(
            legacy_user(2, Active, "Alice"),
            client::USER_APPROVAL,
            &mut kept,
        )?;
        account.rewrite(
            legacy_user(3, Active, "Lee"),
            client::ENTITY_WRITES,
            &mut kept,
        )?;
        account.rewrite(
            legacy_user(4, Active, "Lee"),
            client::CHANGE_PASSWORD,
            &mut kept,
        )?;
        let versions: Vec<_> = kept
            .iter()
            .map(|m| (m.header.entity_type, m.header.version))
            .collect();
        let user = EntityType::User as u32;
        let profile = EntityType::UserProfile as u32;
        assert_eq!(versions, [(user, 1), (profile, 1), (user, 2), (profile, 2)]);
        assert_eq!(account.user.unwrap().redacted.web_authn_id, [1, 2]);
        let p = account.profile.unwrap();
        assert_eq!(p.unredacted.user_id, 7);
        assert_eq!(p.redacted.name.unwrap().0, "Lee");
        assert_eq!(p.redacted.email.unwrap().0, "alice@example.org");
        Ok(())
    }
}

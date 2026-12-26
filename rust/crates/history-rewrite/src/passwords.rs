//! Format 4 repeated the password hash on every User version. Remove
//! the field before decoding a User and omit password-only changes.
use crate::{Result, legacy};
use datamodel::{
    Record,
    block::{AuthorKind, Mutation, MutationKind, WriteEvent},
    codec::{self, Malformed, Reader},
    entities::core::{User, UserKeyStatus, UserStatus},
    operation_id::client,
    operations::{Entity, EntityType},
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
}

/// The last field of the old redacted partition was password_hash@5.
/// Count its presence without copying the hash into the conversion state.
fn split(bytes: &[u8]) -> std::result::Result<(User, bool), Malformed> {
    let (hidden, visible) = legacy::split(bytes)?;
    let mut input = Reader::new(hidden);
    input.len_field(2)?;
    input.len_field(3)?;
    input.len_field(4)?;
    let profile = &hidden[..hidden.len() - input.len()];
    let password = input.len_field(5)?;
    if password.is_some_and(|v| v.is_empty() || std::str::from_utf8(v).is_err()) {
        return Err(Malformed);
    }
    input.finish()?;
    let mut body = vec![];
    codec::put_len_field(&mut body, 2, profile);
    codec::put_len_field(&mut body, 3, visible);
    let user = User::decode(&body)?;
    if user.encoded() != body {
        return Err(Malformed);
    }
    Ok((user, password.is_some()))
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
            for mut change in std::mem::take(&mut write.mutations) {
                if change.header.entity_type == EntityType::User as u32 {
                    let id = change.header.entity_id;
                    let account = self.accounts.entry(id).or_default();
                    let (same, had_hash) = account
                        .rewrite(&mut change)
                        .map_err(|error| format!("user {id}: {error}"))?;
                    hashes += u64::from(had_hash);
                    if op == client::CHANGE_PASSWORD && !same {
                        return Err("password change updated profile fields".into());
                    }
                    if same {
                        if !matches!(
                            op,
                            client::CHANGE_PASSWORD
                                | client::REDEEM_RECOVERY
                                | client::RECOVER_ROOT_ADMIN
                        ) {
                            return Err("unexpected unchanged profile".into());
                        }
                        continue;
                    }
                }
                kept.push(change);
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
    fn rewrite(&mut self, change: &mut Mutation) -> Result<(bool, bool)> {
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
        let (user, has_hash) = split(payload).map_err(|_| "invalid format 4 user fields")?;
        if user.unredacted.id != header.entity_id {
            return Err("user and mutation IDs differ".into());
        }
        let same = self.user.as_ref() == Some(&user);
        if !same {
            self.user_version += 1;
            header.version = self.user_version;
            *payload = user.encoded();
            self.user = Some(user);
        }
        Ok((same, has_hash))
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

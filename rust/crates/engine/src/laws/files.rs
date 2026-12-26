use super::{EntityView, Result, Staged, Staging};
use crate::{Error, law};
use datamodel::entities::core::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VaultEntry {
    Secret(u64),
    PlainValue(u64),
    Directory(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssetEntry {
    Asset(u64),
    Directory(u64),
}

type Sibling = (SpaceNumber, Option<u64>, FileName);
/// A system secret has no space.
type VaultSibling = (Option<SpaceNumber>, Option<u64>, FileName);
type Parent = (SpaceNumber, Option<u64>);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Files {
    pub vault: HashMap<VaultSibling, VaultEntry>,
    pub assets: HashMap<Sibling, AssetEntry>,
    pub vault_parents: HashMap<u64, Parent>,
    pub asset_parents: HashMap<u64, Parent>,
    content_keys: HashMap<NonEmptyString, u64>,
    content_changes: Staged<(NonEmptyString, Option<u64>)>,
    vault_changes: Staged<(VaultSibling, Option<VaultEntry>)>,
    asset_changes: Staged<(Sibling, Option<AssetEntry>)>,
    vault_moves: Staged<(u64, Option<Parent>)>,
    asset_moves: Staged<(u64, Option<Parent>)>,
}

impl Files {
    pub(super) fn stages(&mut self) -> [&mut dyn Staging; 5] {
        [
            &mut self.content_changes,
            &mut self.vault_changes,
            &mut self.asset_changes,
            &mut self.vault_moves,
            &mut self.asset_moves,
        ]
    }
    pub(super) fn stage_mutation(&mut self, v: &EntityView, add: bool) {
        match v {
            EntityView::AssetContent(v) => self.content_changes.entries.push((
                NonEmptyString(v.redacted().storage_key().to_owned()),
                add.then_some(v.unredacted().id()),
            )),
            EntityView::Secret(v) => self.vault_changes.entries.push((
                (
                    v.unredacted().space_id(),
                    v.unredacted().directory_id(),
                    FileName(v.unredacted().key().to_owned()),
                ),
                add.then_some(VaultEntry::Secret(v.unredacted().id())),
            )),
            EntityView::PlainValue(v) => self.vault_changes.entries.push((
                (
                    Some(v.unredacted().space_id()),
                    v.unredacted().directory_id(),
                    FileName(v.redacted().key().to_owned()),
                ),
                add.then_some(VaultEntry::PlainValue(v.unredacted().id())),
            )),
            EntityView::Asset(v) => self.asset_changes.entries.push((
                (
                    v.unredacted().space_id(),
                    v.unredacted().directory_id(),
                    FileName(v.redacted().key().to_owned()),
                ),
                add.then_some(AssetEntry::Asset(v.unredacted().id())),
            )),
            EntityView::VaultDirectory(v) => {
                self.vault_changes.entries.push((
                    (
                        Some(v.unredacted().space_id()),
                        v.unredacted().parent_id(),
                        FileName(v.redacted().key().to_owned()),
                    ),
                    add.then_some(VaultEntry::Directory(v.unredacted().id())),
                ));
                self.vault_moves.entries.push((
                    v.unredacted().id(),
                    add.then_some((v.unredacted().space_id(), v.unredacted().parent_id())),
                ));
            }
            EntityView::AssetDirectory(v) => {
                self.asset_changes.entries.push((
                    (
                        v.unredacted().space_id(),
                        v.unredacted().parent_id(),
                        FileName(v.redacted().key().to_owned()),
                    ),
                    add.then_some(AssetEntry::Directory(v.unredacted().id())),
                ));
                self.asset_moves.entries.push((
                    v.unredacted().id(),
                    add.then_some((v.unredacted().space_id(), v.unredacted().parent_id())),
                ));
            }
            _ => {}
        }
    }

    pub fn vault_entry(&self, key: &VaultSibling) -> Option<VaultEntry> {
        self.vault_changes.get(key, || self.vault.get(key).copied())
    }
    pub fn asset_entry(&self, key: &Sibling) -> Option<AssetEntry> {
        self.asset_changes
            .get(key, || self.assets.get(key).copied())
    }
    pub fn vault_parent(&self, id: u64) -> Option<Parent> {
        self.vault_moves
            .get(&id, || self.vault_parents.get(&id).copied())
    }
    pub fn asset_parent(&self, id: u64) -> Option<Parent> {
        self.asset_moves
            .get(&id, || self.asset_parents.get(&id).copied())
    }

    pub(crate) fn check_vault_names(&self) -> Result<()> {
        use VaultEntry::*;
        self.vault_changes.check_unique(
            |k| self.vault.get(k).copied(),
            |_, claim, holder| {
                Error::Law(match (claim, holder) {
                    (Secret(_), Secret(_)) => &law::SECRET_SECRET_SIBLING_KEY,
                    (PlainValue(_), PlainValue(_)) => &law::PLAIN_VALUE_PLAIN_VALUE_SIBLING_KEY,
                    (Directory(_), Directory(_)) => {
                        &law::VAULT_DIRECTORY_VAULT_DIRECTORY_SIBLING_KEY
                    }
                    (Secret(_), PlainValue(_)) | (PlainValue(_), Secret(_)) => {
                        &law::FILESYSTEM_KEYS_SECRET_PLAIN_VALUE_KEYS
                    }
                    (Secret(_), Directory(_)) | (Directory(_), Secret(_)) => {
                        &law::FILESYSTEM_KEYS_SECRET_DIRECTORY_KEYS
                    }
                    (PlainValue(_), Directory(_)) | (Directory(_), PlainValue(_)) => {
                        &law::FILESYSTEM_KEYS_PLAIN_VALUE_DIRECTORY_KEYS
                    }
                })
            },
        )
    }
    pub(crate) fn check_asset_names(&self) -> Result<()> {
        use AssetEntry::*;
        self.asset_changes.check_unique(
            |k| self.assets.get(k).copied(),
            |_, claim, holder| {
                Error::Law(match (claim, holder) {
                    (Asset(_), Asset(_)) => &law::ASSET_ASSET_SIBLING_KEY,
                    (Directory(_), Directory(_)) => {
                        &law::ASSET_DIRECTORY_ASSET_DIRECTORY_SIBLING_KEY
                    }
                    _ => &law::ASSET_NAMES_ASSET_DIRECTORY_KEYS,
                })
            },
        )
    }

    pub(crate) fn check_content_keys(&self) -> Result<()> {
        self.content_changes.check_unique(
            |k| self.content_keys.get(k).copied(),
            |_, _, _| Error::Law(&law::ASSET_CONTENT_DISTINCT_OBJECTS),
        )
    }
    pub(super) fn apply(&mut self) {
        self.content_changes.apply_map(&mut self.content_keys);
        self.vault_changes.apply_map(&mut self.vault);
        self.asset_changes.apply_map(&mut self.assets);
        self.vault_moves.apply_map(&mut self.vault_parents);
        self.asset_moves.apply_map(&mut self.asset_parents);
    }
}

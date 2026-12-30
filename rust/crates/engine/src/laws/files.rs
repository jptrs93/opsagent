use super::{EntityView, Result, Staged, Staging};
use crate::{Error, law, series::*};
use datamodel::entities::core::*;
use datamodel::laws::Law;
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

impl VaultEntry {
    fn series(self) -> u32 {
        match self {
            Self::Secret(_) => SECRET_PLACEMENT,
            Self::PlainValue(_) => PLAIN_VALUE_PLACEMENT,
            Self::Directory(_) => VAULT_DIRECTORY,
        }
    }
}

impl AssetEntry {
    fn series(self) -> u32 {
        match self {
            Self::Asset(_) => ASSET_PLACEMENT,
            Self::Directory(_) => ASSET_DIRECTORY,
        }
    }
}

type Sibling = (SpaceNumber, Option<u64>, FileName);
/// A system secret has no space.
type VaultSibling = (Option<SpaceNumber>, Option<u64>, FileName);
type InternalSecret = (SystemSecretPurpose, Option<Hostname>);
type Parent = (SpaceNumber, Option<u64>);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Files {
    pub vault: HashMap<VaultSibling, VaultEntry>,
    pub assets: HashMap<Sibling, AssetEntry>,
    pub vault_parents: HashMap<u64, Parent>,
    pub asset_parents: HashMap<u64, Parent>,
    internal: HashMap<InternalSecret, u64>,
    internal_changes: Staged<(InternalSecret, Option<u64>)>,
    content_keys: HashMap<NonEmptyString, u64>,
    content_changes: Staged<(NonEmptyString, Option<u64>)>,
    vault_changes: Staged<(VaultSibling, Option<VaultEntry>)>,
    asset_changes: Staged<(Sibling, Option<AssetEntry>)>,
    vault_moves: Staged<(u64, Option<Parent>)>,
    asset_moves: Staged<(u64, Option<Parent>)>,
}

impl Files {
    pub(super) fn stages(&mut self) -> [&mut dyn Staging; 6] {
        [
            &mut self.internal_changes,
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
            EntityView::Secret(v) => {
                let s = v.unredacted();
                if let Some(purpose) = s.purpose().filter(|p| p.is_internal()) {
                    let slot = (
                        purpose,
                        s.ingress_hostname().map(|n| Hostname(n.to_owned())),
                    );
                    self.internal_changes
                        .entries
                        .push((slot, add.then_some(s.id())));
                }
            }
            EntityView::SecretPlacement(v) => self.vault_changes.entries.push((
                (
                    v.unredacted().space_id(),
                    v.unredacted().directory_id(),
                    FileName(v.redacted().key().to_owned()),
                ),
                add.then_some(VaultEntry::Secret(v.unredacted().secret_id())),
            )),
            EntityView::PlainValuePlacement(v) => self.vault_changes.entries.push((
                (
                    Some(v.unredacted().space_id()),
                    v.unredacted().directory_id(),
                    FileName(v.redacted().key().to_owned()),
                ),
                add.then_some(VaultEntry::PlainValue(v.unredacted().plain_value_id())),
            )),
            EntityView::AssetPlacement(v) => self.asset_changes.entries.push((
                (
                    v.unredacted().space_id(),
                    v.unredacted().directory_id(),
                    FileName(v.redacted().key().to_owned()),
                ),
                add.then_some(AssetEntry::Asset(v.unredacted().asset_id())),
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

    pub(crate) fn internal_secret(
        &self,
        purpose: SystemSecretPurpose,
        hostname: Option<Hostname>,
    ) -> Option<u64> {
        let key = (purpose, hostname);
        self.internal_changes
            .get(&key, || self.internal.get(&key).copied())
    }
    pub(crate) fn check_internal(&self) -> Result<()> {
        self.internal_changes.check_unique(
            |key| self.internal.get(key).copied(),
            |_, _, _| Error::Law(&law::SECRET_OWNER),
        )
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

    pub(crate) fn sibling_conflict(a: u32, b: u32) -> &'static Law {
        match (a, b) {
            (SECRET_PLACEMENT, SECRET_PLACEMENT) => &law::SECRET_PLACEMENT_SECRET_SIBLING_KEY,
            (PLAIN_VALUE_PLACEMENT, PLAIN_VALUE_PLACEMENT) => {
                &law::PLAIN_VALUE_PLACEMENT_PLAIN_VALUE_SIBLING_KEY
            }
            (VAULT_DIRECTORY, VAULT_DIRECTORY) => &law::VAULT_DIRECTORY_VAULT_DIRECTORY_SIBLING_KEY,
            (SECRET_PLACEMENT, PLAIN_VALUE_PLACEMENT)
            | (PLAIN_VALUE_PLACEMENT, SECRET_PLACEMENT) => {
                &law::FILESYSTEM_KEYS_SECRET_PLAIN_VALUE_KEYS
            }
            (SECRET_PLACEMENT, VAULT_DIRECTORY) | (VAULT_DIRECTORY, SECRET_PLACEMENT) => {
                &law::FILESYSTEM_KEYS_SECRET_DIRECTORY_KEYS
            }
            (PLAIN_VALUE_PLACEMENT, VAULT_DIRECTORY) | (VAULT_DIRECTORY, PLAIN_VALUE_PLACEMENT) => {
                &law::FILESYSTEM_KEYS_PLAIN_VALUE_DIRECTORY_KEYS
            }
            (ASSET_PLACEMENT, ASSET_PLACEMENT) => &law::ASSET_PLACEMENT_ASSET_SIBLING_KEY,
            (ASSET_DIRECTORY, ASSET_DIRECTORY) => &law::ASSET_DIRECTORY_ASSET_DIRECTORY_SIBLING_KEY,
            (ASSET_PLACEMENT, ASSET_DIRECTORY) | (ASSET_DIRECTORY, ASSET_PLACEMENT) => {
                &law::ASSET_NAMES_ASSET_DIRECTORY_KEYS
            }
            _ => unreachable!(),
        }
    }

    pub(crate) fn check_vault_names(&self) -> Result<()> {
        self.vault_changes.check_unique(
            |k| self.vault.get(k).copied(),
            |_, claim, holder| Error::Law(Self::sibling_conflict(claim.series(), holder.series())),
        )
    }

    pub(crate) fn check_asset_names(&self) -> Result<()> {
        self.asset_changes.check_unique(
            |k| self.assets.get(k).copied(),
            |_, claim, holder| Error::Law(Self::sibling_conflict(claim.series(), holder.series())),
        )
    }

    pub(crate) fn check_content_keys(&self) -> Result<()> {
        self.content_changes.check_unique(
            |k| self.content_keys.get(k).copied(),
            |_, _, _| Error::Law(&law::ASSET_CONTENT_DISTINCT_OBJECTS),
        )
    }
    pub(super) fn apply(&mut self) {
        self.internal_changes.apply_map(&mut self.internal);
        self.content_changes.apply_map(&mut self.content_keys);
        self.vault_changes.apply_map(&mut self.vault);
        self.asset_changes.apply_map(&mut self.assets);
        self.vault_moves.apply_map(&mut self.vault_parents);
        self.asset_moves.apply_map(&mut self.asset_parents);
    }
}

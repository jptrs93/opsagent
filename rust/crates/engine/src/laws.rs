use crate::{
    Deployments, EntityView, Result,
    delta::Delta,
    references::References,
    staging::{Staged, Staging, update},
};
use crate::{Error, law};
use datamodel::entities::core::*;
use datamodel::views::core::NodeReportedUnderlayAddressView;
use std::collections::{BTreeSet, HashMap};

mod access;
mod files;
mod reports;
pub use access::Access;
pub use files::{AssetEntry, Files, VaultEntry};
pub use reports::Reports;

// Sort epochs within a scope, with the record ID as the lookup result.
type KeyEpoch = (datamodel::custody::Scope, u64, u64);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct LawIndexes {
    pub deployments: Deployments,
    pub files: Files,
    pub access: Access,
    pub reports: Reports,
    pub names: Names,
    pub(crate) permissions: crate::permissions::GrantIndex,
    pub references: References,
    // Underlay family and node ID for current members.
    members: BTreeSet<(bool, u64)>,
    membership: Staged<((bool, u64), bool)>,
    pub(crate) custody_keys: BTreeSet<KeyEpoch>,
    key_changes: Staged<(KeyEpoch, bool)>,
    // For a fixed key one point determines the other. Retirements never
    // release this claim, even when a holder rejoins under the same head.
    pub(crate) pair_points: BTreeSet<(u64, [u8; 32])>,
}

impl LawIndexes {
    pub fn referring_to(&self, series: u32, id: u64) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.references.referring_to(series, id)
    }

    // Both live validation and MatDB use the same key extraction. Only the
    // MatDB callback installs entries. It starts with empty staging buffers.
    pub(crate) fn stage_mutation(&mut self, v: &EntityView, add: bool) {
        if let EntityView::Node(node) = v
            && matches!(
                node.unredacted().status(),
                NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
            )
        {
            let v6 = matches!(
                node.unredacted().reported().underlay_address(),
                NodeReportedUnderlayAddressView::IPv6Address(_)
            );
            self.membership
                .entries
                .push(((v6, node.unredacted().id()), add));
        }
        if let EntityView::CustodialKey(k) = v {
            self.key_changes
                .entries
                .push(((k.as_ref().scope().into(), k.epoch().0, k.id()), add));
        }
        self.permissions.stage(v, add);
        self.names.stage_mutation(v, add);
        self.deployments.stage_mutation(v, add);
        self.files.stage_mutation(v, add);
        self.access.stage_mutation(v, add);
        self.reports.stage_mutation(v, add);
        self.references.stage_mutation(v, add);
    }

    pub(crate) fn underlay_fits(&self, address: &NodeReportedUnderlayAddressView<'_>) -> bool {
        let other = matches!(address, NodeReportedUnderlayAddressView::IPv4Address(_));
        self.membership
            .range(&self.members, (other, 0)..=(other, u64::MAX))
            .next()
            .is_none()
    }

    pub(crate) fn stage_operation(&mut self, delta: &Delta) {
        for item in &delta.items {
            if let Some(old) = &item.before {
                self.stage_mutation(old, false);
            }
        }
        // An ordered status batch can contain several versions of one subject.
        for &pos in delta.last.values() {
            if let Some(value) = &delta.items[pos].value {
                self.stage_mutation(value, true);
            }
        }
    }

    fn stages(&mut self) -> impl Iterator<Item = &mut dyn Staging> {
        std::iter::once(&mut self.names.staged as &mut dyn Staging)
            .chain(std::iter::once(&mut self.membership as &mut dyn Staging))
            .chain(std::iter::once(&mut self.key_changes as &mut dyn Staging))
            .chain(std::iter::once(
                &mut self.permissions.staged as &mut dyn Staging,
            ))
            .chain(self.references.stages())
            .chain(self.reports.stages())
            .chain(self.files.stages())
            .chain(self.access.stages())
            .chain(self.deployments.stages())
    }

    pub(crate) fn accept_operation(&mut self) {
        for stage in self.stages() {
            stage.accept_operation();
        }
    }
    pub(crate) fn discard_operation(&mut self) {
        for stage in self.stages() {
            stage.discard_operation();
        }
    }
    pub(crate) fn discard_block(&mut self) {
        for stage in self.stages() {
            stage.discard_block();
        }
    }

    /// Install only entries freshly derived from MatDB during open or apply.
    pub(crate) fn apply_committed(&mut self) {
        self.membership.apply_set(&mut self.members);
        self.key_changes.apply_set(&mut self.custody_keys);
        self.permissions.apply();
        self.names.apply();
        self.files.apply();
        self.access.apply();
        self.reports.apply();
        self.references.apply();
        self.deployments.apply();
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub spaces: HashMap<Label, u64>,
    pub nodes: HashMap<Label, u64>,
    routes: HashMap<u32, u64>,
    inventories: HashMap<u32, u64>,
    pub tls_keys: HashMap<[u8; 32], u64>,
    pub member_wg_keys: HashMap<[u8; 32], u64>,
    pub member_keys: HashMap<Vec<u8>, u64>,
    pub profiles: HashMap<Label, u64>,
    pub resets: HashMap<String, u64>,
    pub ingresses: HashMap<Hostname, u64>,
    pub issuances: HashMap<Hostname, u64>,
    staged: Staged<(NameKey, Option<u64>)>,
}

#[derive(Debug, Hash, PartialEq, Eq)]
enum NameKey {
    Space(Label),
    Node(Label),
    Connectivity(u32),
    Inventory(u32),
    TlsKey([u8; 32]),
    WgKey([u8; 32]),
    MemberKey(Vec<u8>),
    Profile(Label),
    Reset(String),
    Ingress(Hostname),
    Issuance(Hostname),
}

impl Names {
    fn stage_mutation(&mut self, v: &EntityView, add: bool) {
        let owner = add.then(|| v.id());
        let mut stage = |key| self.staged.entries.push((key, owner));
        match v {
            EntityView::Space(s) => stage(NameKey::Space(Label(s.name().to_owned()))),
            EntityView::ParticipantConnectivity(v) => {
                stage(NameKey::Connectivity(v.principal_id()))
            }
            EntityView::PrincipalInventory(v) => {
                stage(NameKey::Inventory(v.unredacted().principal_id()));
            }
            EntityView::Node(n) => {
                let n = n.unredacted();
                stage(NameKey::Node(Label(n.operator().name().to_owned())));
                stage(NameKey::TlsKey(n.reported().tls_key_fingerprint()));
                if matches!(
                    n.status(),
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
                ) {
                    stage(NameKey::WgKey(n.reported().wg_public_key()));
                    stage(NameKey::MemberKey(n.signing_key().public_key().to_vec()));
                }
            }
            EntityView::NodeProfile(p) => {
                stage(NameKey::Profile(Label(p.redacted().name().to_owned())))
            }
            EntityView::NixStoreGeneration(r) => stage(NameKey::Reset(r.repo().to_owned())),
            EntityView::Ingress(i) => stage(NameKey::Ingress(Hostname(i.hostname().to_owned()))),
            EntityView::AcmeIssuanceAttempt(a)
                if matches!(
                    a.state(),
                    AcmeIssuanceState::Requested
                        | AcmeIssuanceState::ChallengePosted
                        | AcmeIssuanceState::ChallengeReady
                ) =>
            {
                stage(NameKey::Issuance(Hostname(a.hostname().to_owned())))
            }
            _ => {}
        }
    }

    pub(crate) fn ingress(&self, name: &Hostname) -> Option<u64> {
        self.staged.get(&NameKey::Ingress(name.clone()), || {
            self.ingresses.get(name).copied()
        })
    }

    pub(crate) fn ingress_ids(&self) -> impl Iterator<Item = u64> + '_ {
        let mut changed = HashMap::new();
        for (key, id) in &self.staged.entries {
            if let NameKey::Ingress(name) = key {
                changed.insert(name, *id);
            }
        }
        let additions = changed.values().copied().flatten().collect::<Vec<_>>();
        self.ingresses
            .iter()
            .filter_map(move |(name, id)| (!changed.contains_key(name)).then_some(*id))
            .chain(additions)
    }

    pub(crate) fn reset(&self, repo: &str) -> Option<u64> {
        self.staged.get(&NameKey::Reset(repo.to_owned()), || {
            self.resets.get(repo).copied()
        })
    }

    pub fn space(&self, name: &Label) -> Option<u64> {
        self.staged.get(&NameKey::Space(name.clone()), || {
            self.spaces.get(name).copied()
        })
    }

    pub(crate) fn connectivity(&self, principal: u32) -> Option<u64> {
        self.staged.get(&NameKey::Connectivity(principal), || {
            self.routes.get(&principal).copied()
        })
    }

    pub(crate) fn inventory(&self, principal: u32) -> Option<u64> {
        self.staged.get(&NameKey::Inventory(principal), || {
            self.inventories.get(&principal).copied()
        })
    }

    pub fn principal(
        &self,
        state: &datamodel::control::ControlState,
        principal: u32,
    ) -> Option<u64> {
        let key = &::control::principal(state, principal)?
            .keys
            .signing_key
            .public_key;
        self.staged.get(&NameKey::MemberKey(key.clone()), || {
            self.member_keys.get(key).copied()
        })
    }

    pub(crate) fn check_unique(&self) -> Result<()> {
        self.staged.check_unique(
            |key| match key {
                NameKey::Space(k) => self.spaces.get(k).copied(),
                NameKey::Node(k) => self.nodes.get(k).copied(),
                NameKey::Connectivity(k) => self.routes.get(k).copied(),
                NameKey::Inventory(k) => self.inventories.get(k).copied(),
                NameKey::TlsKey(k) => self.tls_keys.get(k).copied(),
                NameKey::WgKey(k) => self.member_wg_keys.get(k).copied(),
                NameKey::MemberKey(k) => self.member_keys.get(k).copied(),
                NameKey::Profile(k) => self.profiles.get(k).copied(),
                NameKey::Reset(k) => self.resets.get(k).copied(),
                NameKey::Ingress(k) => self.ingresses.get(k).copied(),
                NameKey::Issuance(k) => self.issuances.get(k).copied(),
            },
            |key, _, _| {
                Error::Law(match key {
                    NameKey::Space(_) => &law::SPACE_SPACE_NAME,
                    NameKey::Node(_) => &law::NODE_NODE_NAME,
                    NameKey::Connectivity(_) => &law::PARTICIPANT_CONNECTIVITY_ONE_PER_PRINCIPAL,
                    NameKey::Inventory(_) => &law::PRINCIPAL_INVENTORY_ONE_PER_PRINCIPAL,
                    NameKey::TlsKey(_) => &law::NODE_TLS_KEY,
                    NameKey::WgKey(_) => &law::NODE_MEMBER_WG_PUBLIC_KEY,
                    NameKey::MemberKey(_) => &law::NODE_ONE_NODE_PER_PRINCIPAL,
                    NameKey::Profile(_) => &law::NODE_PROFILE_NODE_PROFILE_NAME,
                    NameKey::Reset(_) => &law::NIX_STORE_GENERATION_NIX_STORE_GENERATION_REPO,
                    NameKey::Ingress(_) => &law::INGRESS_HOSTNAME_UNIQUE,
                    NameKey::Issuance(_) => &law::ACME_ISSUANCE_ATTEMPT_ONE_OPEN_ATTEMPT,
                })
            },
        )
    }

    fn apply(&mut self) {
        for (k, v) in self.staged.entries.drain(..) {
            match k {
                NameKey::Space(k) => update(&mut self.spaces, k, v),
                NameKey::Node(k) => update(&mut self.nodes, k, v),
                NameKey::Connectivity(k) => update(&mut self.routes, k, v),
                NameKey::Inventory(k) => update(&mut self.inventories, k, v),
                NameKey::TlsKey(k) => update(&mut self.tls_keys, k, v),
                NameKey::WgKey(k) => update(&mut self.member_wg_keys, k, v),
                NameKey::MemberKey(k) => update(&mut self.member_keys, k, v),
                NameKey::Profile(k) => update(&mut self.profiles, k, v),
                NameKey::Reset(k) => update(&mut self.resets, k, v),
                NameKey::Ingress(k) => update(&mut self.ingresses, k, v),
                NameKey::Issuance(k) => update(&mut self.issuances, k, v),
            }
        }
    }
}

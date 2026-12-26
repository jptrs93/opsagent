//! The key reconciler joins the control state to the retained keys and
//! compares the result with the reported holdings and the stored recovery
//! copies. Its work is derived at each call and held nowhere.
use super::*;
use datamodel::{
    control::EntityVersion,
    protocols::{
        ControlStatusReport, GuardCoverage, KeyCoverage, KeyWork, KeyWorkKind, KeyWorkMaterial,
        RecoveryCoverage,
    },
};
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct KeyInventory {
    pub suite: CustodySuite,
    pub spaces: BTreeSet<u32>,
    pub keys: Vec<CustodialKey>,
    pub guard_keys: Vec<GuardKey>,
    pub pairs: Vec<CustodianPair>,
    /// The key and the recipient of each CustodialKeyRecovery.
    pub copies: Vec<(u64, WrappingKeyRef)>,
    /// The guard version and the recipient of each GuardKeyRecovery.
    pub guard_copies: Vec<(u64, WrappingKeyRef)>,
    /// What the node of each bound principal reports. None before its
    /// first report.
    pub holdings: BTreeMap<u32, Option<KeyMaterialStatus>>,
}

impl KeyInventory {
    fn held(&self, report: &KeyMaterialStatus, key: u64, holder: Holder) -> bool {
        match self.suite {
            CustodySuite::Standard => report.private_keys.contains(&key),
            CustodySuite::Tdh2a => self.pairs.iter().any(|p| {
                p.key_id == key && p.holder() == holder && report.custodian_shares.contains(&p.id)
            }),
        }
    }

    fn scope_exists(&self, key: &CustodialKey) -> bool {
        match &key.scope.kind {
            datamodel::control::CustodyScopeIdKind::SpaceScope(space) => {
                self.spaces.contains(&space.id)
            }
            _ => true,
        }
    }
}

fn recipients(copies: &[(u64, WrappingKeyRef)], material: u64) -> Vec<WrappingKeyRef> {
    let mut of: Vec<_> = copies
        .iter()
        .filter(|(id, _)| *id == material)
        .map(|(_, recipient)| recipient.clone())
        .collect();
    of.sort_by_key(|r| (r.recipient_id, r.version));
    of
}

/// A principal that has not reported yet neither lacks nor holds a key, and
/// no key of a deleted space calls for work.
pub fn reconcile(
    control: &ControlState,
    inventory: &KeyInventory,
) -> (Vec<KeyWork>, RecoveryCoverage) {
    use KeyWorkKind::*;
    use KeyWorkMaterial::*;
    let custody = WrappingKeyRef::from(::control::custody_recipient(control));
    let guard = WrappingKeyRef::from(::control::guard_recipient(control));
    let mut keys: Vec<_> = inventory
        .keys
        .iter()
        .filter(|k| k.public_key().is_some())
        .map(|k| {
            let copies = recipients(&inventory.copies, k.id);
            KeyCoverage {
                key_id: k.id,
                current: copies.contains(&custody),
                copies,
            }
        })
        .collect();
    keys.sort_by_key(|k| k.key_id);
    let mut guard_keys: Vec<_> = inventory
        .guard_keys
        .iter()
        .filter(|k| k.commitment.is_some())
        .map(|k| {
            let copies = recipients(&inventory.guard_copies, k.id);
            GuardCoverage {
                guard_key_id: k.id,
                current: copies.contains(&guard),
                copies,
            }
        })
        .collect();
    guard_keys.sort_by_key(|k| k.guard_key_id);

    let leader = ::control::leader(control).id;
    let mut work = vec![];
    let mut item = |kind, principal_id, material| {
        work.push(KeyWork {
            kind,
            principal_id,
            material,
        })
    };
    for key in inventory.keys.iter().filter(|k| inventory.scope_exists(k)) {
        let mut holders: Vec<_> = match key.scope() {
            Scope::Leader => vec![(leader, Holder::LeaderAndStandbys)],
            _ => control
                .custody_entitlements
                .iter()
                .filter(|e| ::control::covers(&e.value.selectors, &key.scope.kind))
                .map(|e| (e.value.principal_id, Holder::Entitlement(e.value.id)))
                .collect(),
        };
        holders.retain(|(principal, _)| inventory.holdings.contains_key(principal));
        holders.sort_unstable();
        if key.public_key().is_none() {
            match holders.first() {
                Some(&(principal, _)) => item(Acquire, Some(principal), CustodialKeyId(key.id)),
                None => item(NeedsOperator, None, CustodialKeyId(key.id)),
            }
            continue;
        }
        let mut source = None;
        let mut lacking = vec![];
        let mut unknown = false;
        for &(principal, holder) in &holders {
            match &inventory.holdings[&principal] {
                Some(report) if inventory.held(report, key.id, holder) => {
                    source = source.or(Some(principal))
                }
                Some(_) => lacking.push(principal),
                None => unknown = true,
            }
        }
        match source {
            Some(holder) => {
                for principal in lacking {
                    item(Acquire, Some(principal), CustodialKeyId(key.id));
                }
                if !inventory.copies.contains(&(key.id, custody.clone())) {
                    item(RewrapCustody, Some(holder), CustodialKeyId(key.id));
                }
            }
            None if !unknown => item(NeedsOperator, None, CustodialKeyId(key.id)),
            None => {}
        }
    }
    for standby in ::control::standbys(control) {
        let Some(Some(report)) = inventory.holdings.get(&standby.id) else {
            continue;
        };
        for version in inventory
            .guard_keys
            .iter()
            .filter(|k| k.commitment.is_some())
        {
            if !report.guard_keys.contains(&version.id) {
                item(ProvisionStandby, Some(standby.id), GuardKeyId(version.id));
            }
        }
        for key in &inventory.keys {
            if key.scope() == Scope::Leader
                && key.public_key().is_some()
                && !inventory.held(report, key.id, Holder::LeaderAndStandbys)
            {
                item(ProvisionStandby, Some(standby.id), CustodialKeyId(key.id));
            }
        }
        for pair in &inventory.pairs {
            if !report.leader_shares.contains(&pair.id) {
                item(ProvisionStandby, Some(standby.id), CustodianPairId(pair.id));
            }
        }
    }
    for version in inventory
        .guard_keys
        .iter()
        .filter(|k| k.commitment.is_some())
    {
        if inventory
            .guard_copies
            .contains(&(version.id, guard.clone()))
        {
            continue;
        }
        match inventory.holdings.get(&leader) {
            Some(Some(report)) if report.guard_keys.contains(&version.id) => {
                item(RewrapGuard, Some(leader), GuardKeyId(version.id))
            }
            Some(None) => {}
            _ => item(NeedsOperator, None, GuardKeyId(version.id)),
        }
    }
    work.sort_by_key(|w| {
        let (of, id) = match w.material {
            CustodialKeyId(id) => (1, id),
            GuardKeyId(id) => (2, id),
            CustodianPairId(id) => (3, id),
        };
        (w.kind as u32, id, of, w.principal_id)
    });
    let coverage = RecoveryCoverage {
        custody,
        guard,
        keys,
        guard_keys,
    };
    (work, coverage)
}

impl Engine {
    pub fn key_inventory(&self) -> Result<KeyInventory> {
        let mut holdings = BTreeMap::new();
        for node in self.record_views::<Node>() {
            let node = node?;
            if let Some(principal) = node.unredacted().principal_id() {
                let report = node.redacted().reported().key_material();
                holdings.insert(principal, report.map(|r| r.to_owned_record()).transpose()?);
            }
        }
        let mut copies = vec![];
        for copy in self.record_views::<CustodialKeyRecovery>() {
            let copy = copy?;
            let copy = copy.unredacted();
            copies.push((copy.key_id(), copy.recipient().owned()));
        }
        let mut guard_copies = vec![];
        for copy in self.record_views::<GuardKeyRecovery>() {
            let copy = copy?;
            let copy = copy.unredacted();
            guard_copies.push((copy.guard_key_id(), copy.recipient().owned()));
        }
        Ok(KeyInventory {
            suite: self.custody_suite()?,
            spaces: self
                .live(SPACE)
                .map(|id| u32::try_from(id).expect("a space number fits a scope"))
                .collect(),
            keys: self.records()?,
            guard_keys: self.records()?,
            pairs: self.records()?,
            copies,
            guard_copies,
            holdings,
        })
    }

    pub fn key_work(&self) -> Result<(Vec<KeyWork>, RecoveryCoverage)> {
        Ok(reconcile(&self.verified().state, &self.key_inventory()?))
    }

    pub fn control_status(&self) -> Result<ControlStatusReport> {
        let control = self.verified();
        let (work, coverage) = self.key_work()?;
        Ok(ControlStatusReport {
            control_seq: EntityVersion(control.control_seq),
            control_head: control.control_head,
            state: control.state.clone(),
            coverage,
            work,
        })
    }
}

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
    /// Holdings by principal. None until the current signing key reports.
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

/// Status names the first reported source. The driver can choose among all
/// the eligible sources for the same copy when it dispatches the request.
#[derive(Debug)]
pub struct Reconciliation {
    pub work: Vec<KeyWork>,
    pub coverage: RecoveryCoverage,
    pub sources: BTreeMap<u64, Vec<u32>>,
}

pub fn reconcile(
    control: &ControlState,
    inventory: &KeyInventory,
) -> (Vec<KeyWork>, RecoveryCoverage) {
    let plan = plan(control, inventory);
    (plan.work, plan.coverage)
}

pub(crate) fn plan(control: &ControlState, inventory: &KeyInventory) -> Reconciliation {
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
    let mut sources = BTreeMap::new();
    for key in &inventory.keys {
        let live = inventory.scope_exists(key);
        let missing_copy = !inventory.copies.contains(&(key.id, custody.clone()));
        // Deletion ends distribution. An established key still needs recovery.
        if !live && (key.public_key().is_none() || !missing_copy) {
            continue;
        }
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
        let mut reported = vec![];
        let mut lacking = vec![];
        let mut unknown = false;
        for &(principal, holder) in &holders {
            match &inventory.holdings[&principal] {
                Some(report) if inventory.held(report, key.id, holder) => reported.push(principal),
                Some(_) if live => lacking.push(principal),
                Some(_) => {}
                None => unknown = true,
            }
        }
        match reported.first() {
            Some(&holder) => {
                for principal in lacking {
                    item(Acquire, Some(principal), CustodialKeyId(key.id));
                }
                if missing_copy {
                    sources.insert(key.id, reported);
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
        let covered = inventory
            .guard_copies
            .contains(&(version.id, guard.clone()));
        match inventory.holdings.get(&leader) {
            Some(Some(report)) if !report.guard_keys.contains(&version.id) => {
                item(NeedsOperator, None, GuardKeyId(version.id))
            }
            Some(Some(_)) if !covered => item(RewrapGuard, Some(leader), GuardKeyId(version.id)),
            None if !covered => item(NeedsOperator, None, GuardKeyId(version.id)),
            _ => {}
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
    Reconciliation {
        work,
        coverage,
        sources,
    }
}

impl Engine {
    pub fn principal_inventory(&self, id: u32) -> Result<Option<(PrincipalInventory, u32)>> {
        let Some(row) = self.indexes().laws.names.inventory(id) else {
            return Ok(None);
        };
        let record = self
            .latest::<PrincipalInventory>(row)?
            .ok_or(crate::Error::Denied)?;
        Ok(record
            .value
            .map(|v| (v, record.metadata.authorship.version.0)))
    }

    pub fn reported_material(&self, route: u64) -> Result<Option<KeyMaterialStatus>> {
        let Some(id) = self.member_principal(route) else {
            return Ok(None);
        };
        let p = ::control::principal(&self.verified().state, id).ok_or(crate::Error::Denied)?;
        Ok(self
            .principal_inventory(id)?
            .filter(|(r, _)| r.unredacted.signing_key == p.keys.signing_key)
            .map(|(r, _)| r.redacted.material))
    }

    pub fn key_inventory(&self) -> Result<KeyInventory> {
        let mut holdings = BTreeMap::new();
        for p in &self.verified().state.principals {
            holdings.insert(p.value.id, None);
        }
        for row in self.records::<PrincipalInventory>()? {
            let visible = row.unredacted;
            if ::control::principal(&self.verified().state, visible.principal_id)
                .is_some_and(|p| p.keys.signing_key == visible.signing_key)
            {
                holdings.insert(visible.principal_id, Some(row.redacted.material));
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

    pub fn reconciliation(&self) -> Result<Reconciliation> {
        Ok(plan(&self.verified().state, &self.key_inventory()?))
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

//! A changed source replaces its contribution to one series total.
//! Reclassifying a final instance also reclassifies its status history.
use super::*;
use datamodel::projections::*;

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Counts {
    entries: BTreeMap<Source, Contribution>,
    totals: BTreeMap<u32, Contribution>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Contribution {
    total: u64,
    pruned: u64,
    deleted: u64,
    finalised: u64,
    active: u64,
    versions: u64,
    selected: u64,
    removed: u64,
}

impl Counts {
    pub(super) fn update(
        &mut self,
        e: &Engine,
        keys: BTreeSet<Source>,
        pins: &BTreeMap<Pin, usize>,
    ) -> Result<Vec<(u32, Branch)>> {
        let mut changed = BTreeSet::new();
        if self.totals.is_empty() {
            changed.extend(engine::EntityType::ALL.map(|t| t as u32));
        }
        for key in keys {
            // A grant can switch template or become disabled without changing its total.
            if key.0 == GRANT {
                changed.extend([GRANT, GRANT_TEMPLATE]);
            }
            let next = contribution(e, key, pins)?;
            let old = self.entries.entry(key).or_default();
            if *old == next {
                continue;
            }
            let s = key.0;
            changed.insert(s);

            let sum = self.totals.entry(s).or_default();
            macro_rules! replace {
                ($($field:ident),*) => {
                    $(sum.$field = sum.$field - old.$field + next.$field;)*
                };
            }
            replace!(
                total, pruned, deleted, finalised, active, versions, selected, removed
            );
            *old = next;
        }
        changed
            .into_iter()
            .map(|s| {
                let sum = self.totals.entry(s).or_default();
                Ok((s, sum.branch(e, s)?))
            })
            .collect()
    }
}

fn contribution(e: &Engine, (s, id): Source, pins: &BTreeMap<Pin, usize>) -> Result<Contribution> {
    let index = &e.indexes().entities;
    let n = u64::from(index.versions[&(s, id)]);
    let gone = !index.live(s, id);
    let mut c = Contribution {
        total: 1,
        pruned: gone.into(),
        active: (!gone).into(),
        ..Default::default()
    };
    match s {
        DEPLOYMENT => {
            c.deleted = gone.into();
            c.pruned = 0;
            c.versions = n;
            let mut active: BTreeSet<_> = e
                .indexes()
                .laws
                .deployments
                .pins
                .range((id, PositiveU32(0), 0)..=(id, PositiveU32(u32::MAX), u64::MAX))
                .map(|(_, v, _)| v.0)
                .collect();
            if !gone {
                active.insert(n as u32);
            }
            c.selected = active.len() as u64;
            if gone {
                c.removed = n - c.selected;
            }
        }
        INSTANCE | INSTANCE_STATUS => {
            if s == INSTANCE_STATUS {
                c.total = n - u64::from(gone);
            }
            if gone {
                c.pruned = c.total;
            } else {
                let i = current::<Instance>(e, id)?.value;
                if i.state == InstanceTarget::Finalized {
                    c.active = 0;
                    if index.live(DEPLOYMENT, i.deployment.deployment_id) {
                        c.finalised = c.total;
                    } else {
                        c.deleted = c.total;
                    }
                }
            }
        }
        NODE_OBSERVED_STATUS | NODE_REPORTED_STATUS => {
            c.total = n - u64::from(gone);
            if gone {
                c.pruned = c.total;
            }
        }
        NODE if !gone => {
            c.removed = u64::from(
                current::<Node>(e, id)?.value.status == NodeLifecycleStatus::MemberEvicted,
            );
            c.active -= c.removed;
        }
        SECRET | PLAIN_VALUE | ASSET => {
            c.versions = n - u64::from(gone);
            if gone {
                c.removed = c.versions;
            } else {
                c.selected = pins
                    .range((s, id, PositiveU32(0))..=(s, id, PositiveU32(u32::MAX)))
                    .count() as u64;
                c.active = u64::from(c.selected != 0);
            }
        }
        _ => {}
    }
    Ok(c)
}

impl Contribution {
    fn branch(&self, e: &Engine, s: u32) -> Result<Branch> {
        let mut b = Branch::default();
        let Self {
            total,
            pruned,
            deleted,
            finalised,
            active,
            versions,
            selected,
            removed,
        } = *self;
        if reported(s) {
            let value = match s {
                INSTANCE_STATUS => R::InstanceStatusCounts(InstanceStatusCounts {
                    total,
                    latest: active,
                    finalised,
                    deleted,
                    pruned,
                }),
                NODE_OBSERVED_STATUS | NODE_REPORTED_STATUS => {
                    R::NodeStatusCounts(NodeStatusCounts {
                        total,
                        latest: active,
                        pruned,
                    })
                }
                _ => R::ReportedEntityCounts(ReportedEntityCounts { total, pruned }),
            };
            b.report(vec![7, s.into()], value);
        } else {
            let leaf = match s {
                DEPLOYMENT => C::DeploymentCounts(DeploymentCounts {
                    total,
                    reconciling: active,
                    deleted,
                    pruned,
                    versions_total: versions,
                    versions_reconciling: selected,
                    versions_deleted: removed,
                    versions_pruned: 0,
                }),
                INSTANCE => C::InstanceCounts(InstanceCounts {
                    total,
                    reconciling: active,
                    finalised,
                    deleted,
                    pruned,
                }),
                NODE => C::NodeCounts(NodeCounts {
                    total,
                    reconciling: active,
                    evicted: removed,
                    pruned,
                }),
                SECRET | PLAIN_VALUE | ASSET => C::ValueCounts(ValueCounts {
                    total,
                    reconciling: active,
                    pruned,
                    versions_total: versions,
                    versions_reconciling: selected,
                    versions_pruned: removed,
                }),
                NETWORK_POLICY | SPACE | GRANT | GRANT_TEMPLATE | SYSTEM_CONFIG
                | NIX_STORE_RESET | SPACE_DOMAIN_POLICY | NODE_ACCESS_POLICY => {
                    let grants = &e.indexes().laws.access.enabled_grants;
                    let reconciling = match s {
                        GRANT => grants.len() as u64,
                        GRANT_TEMPLATE => {
                            let mut ids = BTreeSet::new();
                            for &id in grants {
                                if let AuthzGrantGrant::AuthzTemplateGrant(t) =
                                    current::<AuthzGrant>(e, id)?.value.grant
                                {
                                    ids.insert(t.template_id);
                                }
                            }
                            ids.len() as u64
                        }
                        _ => active,
                    };
                    C::ReconcilingEntityCounts(ReconcilingEntityCounts {
                        total,
                        reconciling,
                        pruned,
                    })
                }
                _ => C::CoreEntityCounts(CoreEntityCounts { total, pruned }),
            };
            b.core(vec![6, s.into()], leaf);
        }
        Ok(b)
    }
}

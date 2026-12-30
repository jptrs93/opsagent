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
            changed.extend(
                engine::EntityType::ALL
                    .map(|t| t as u32)
                    .into_iter()
                    .filter(|&s| s != ASSET_CONTENT),
            );
        }
        for key in keys {
            // A grant can switch template or become disabled without changing its total.
            if key.0 == SPACE_GRANT {
                changed.extend([SPACE_GRANT, SPACE_GRANT_TEMPLATE]);
            }
            if key.0 == CLUSTER_GRANT {
                changed.extend([CLUSTER_GRANT, CLUSTER_GRANT_TEMPLATE]);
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
                let i = current_view::<Instance>(e, id)?;
                if i.state() == InstanceTarget::Finalized {
                    c.active = 0;
                    if index.live(DEPLOYMENT, i.deployment().deployment_id()) {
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
                current_view::<Node>(e, id)?.unredacted().status()
                    == NodeLifecycleStatus::MemberEvicted,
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
        // The account viewer groups both read sessions under their owner,
        // independently of which stream stores the session.
        if reported(s) && !matches!(s, USER_SESSION | AGENT_SESSION) {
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
            let tag = match s {
                INSTANCE_STATUS => 1,
                NODE_OBSERVED_STATUS => 2,
                NODE_REPORTED_STATUS => 3,
                LOG_CHUNK => 4,
                DEPLOYMENT_METRICS => 5,
                NODE_METRICS => 6,
                _ => unreachable!(),
            };
            b.report(vec![4, tag], value);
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
                NETWORK_POLICY
                | INGRESS
                | SPACE
                | SOURCE
                | SPACE_GRANT
                | SPACE_GRANT_TEMPLATE
                | CLUSTER_GRANT
                | CLUSTER_GRANT_TEMPLATE
                | SYSTEM_CONFIG
                | NIX_STORE_GENERATION
                | DOMAIN_ALLOCATION
                | NODE_ACCESS_POLICY => {
                    let reconciling = match s {
                        CLUSTER_GRANT | CLUSTER_GRANT_TEMPLATE => {
                            let mut count = 0;
                            let mut templates = BTreeSet::new();
                            for id in e.live(CLUSTER_GRANT) {
                                let g = current::<ClusterGrant>(e, id)?.value;
                                if g.disabled {
                                    continue;
                                }
                                count += 1;
                                if let ClusterGrantTermsGrant::ClusterGrantTemplateId(id) =
                                    g.terms.grant
                                {
                                    templates.insert(id);
                                }
                            }
                            if s == CLUSTER_GRANT {
                                count
                            } else {
                                templates.len() as u64
                            }
                        }
                        SPACE_GRANT | SPACE_GRANT_TEMPLATE => {
                            let mut count = 0;
                            let mut templates = BTreeSet::new();
                            for id in e.live(SPACE_GRANT) {
                                let g = current::<SpaceGrant>(e, id)?.value;
                                if g.disabled {
                                    continue;
                                }
                                count += 1;
                                if let SpaceGrantTermsGrant::SpaceTemplateBinding(b) = g.terms.grant
                                {
                                    templates.insert(b.template_id);
                                }
                            }
                            if s == SPACE_GRANT {
                                count
                            } else {
                                templates.len() as u64
                            }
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
            let tag = match s {
                DEPLOYMENT => 1,
                INSTANCE => 2,
                NODE => 3,
                SECRET => 4,
                PLAIN_VALUE => 5,
                ASSET => 6,
                NETWORK_POLICY => 7,
                SPACE => 8,
                USER => 9,
                VAULT_DIRECTORY => 10,
                ASSET_DIRECTORY => 11,
                CLUSTER_GRANT_TEMPLATE => 12,
                CLUSTER_GRANT => 13,
                SYSTEM_CONFIG => 14,
                AGENT_SESSION => 15,
                USER_SESSION => 16,
                NIX_STORE_GENERATION => 17,
                GUARD_KEY => 18,
                DOMAIN_ALLOCATION => 19,
                NODE_ACCESS_POLICY => 20,
                ACME_ISSUANCE => 21,
                USER_INVITE => 22,
                USER_RECOVERY => 23,
                NODE_INVITE => 24,
                NODE_PROFILE => 25,
                SPACE_SERVICE_ACCOUNT => 26,
                CLUSTER_SERVICE_ACCOUNT => 50,
                SECRET_PLACEMENT => 51,
                PLAIN_VALUE_PLACEMENT => 52,
                ASSET_PLACEMENT => 53,
                USER_PROFILE => 54,
                INSTANCE_SESSION => 27,
                GUARD_KEY_RECOVERY => 28,
                AGENT_INVITE => 29,
                CUSTODIAL_KEY => 30,
                CUSTODIAL_KEY_RECOVERY => 31,
                CUSTODIAN_PAIR => 33,
                CUSTODIAN_CONTRIBUTION => 34,
                INGRESS => 36,
                USER_KEY => 37,
                USER_SIGNING_KEY => 38,
                AGENT_SIGNING_KEY => 39,
                USER_INVITE_KEY => 40,
                NODE_INVITE_KEY => 42,
                AGENT_INVITE_KEY => 43,
                USER_RECOVERY_KEY => 41,
                CONTROL_WRITE => 44,
                PRINCIPAL_INVENTORY => 45,
                PARTICIPANT_CONNECTIVITY => 46,
                SPACE_GRANT_TEMPLATE => 47,
                SPACE_GRANT => 48,
                SOURCE => 49,
                _ => unreachable!(),
            };
            b.core(vec![5, tag], leaf);
        }
        Ok(b)
    }
}

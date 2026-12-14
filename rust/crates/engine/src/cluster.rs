//! The primary owns the cluster keys. Enrollment stores only the node and
//! its immutable public-key identifier. Certificate issuance is a read.
use crate::{Engine, Error, Mutation, Result, VaultEntry, operations::system, series::*};
use datamodel::entities::core::*;

#[derive(Debug, Clone, Copy)]
pub enum Slot {
    CaCert,
    CaKey,
    PrimaryCert,
    PrimaryKey,
    WorkloadCaCert,
    WorkloadCaKey,
}

impl Slot {
    fn name(self) -> FileName {
        FileName(
            match self {
                Self::CaCert => "internal.cluster.ca.cert",
                Self::CaKey => "internal.cluster.ca.key",
                Self::PrimaryCert => "internal.cluster.primary.cert",
                Self::WorkloadCaCert => "internal.workload.ca.cert",
                Self::WorkloadCaKey => "internal.workload.ca.key",
                Self::PrimaryKey => "internal.cluster.primary.key",
            }
            .into(),
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum EnrollmentState {
    Unknown,
    Pending,
    Rejected,
    Member { id: u64, name: String },
}

impl Engine {
    /// Trusted provisioning. The host seals each value against the allocated
    /// secret ID. A partial or pre-existing identity must never be replaced.
    pub fn bootstrap_cluster(
        &mut self,
        now: i64,
        primary: Node,
        mut seal: impl FnMut(Slot, u64) -> Result<SealedSecret>,
    ) -> Result<()> {
        self.write(now, |w| {
            let header = w.primary_header(system::BOOTSTRAP_CLUSTER);
            if primary.id != header.author
                || primary.status != NodeLifecycleStatus::MemberNormal
                || !primary.operator.roles.contains(&NodeRole::Primary)
            {
                return Err(Error::Invalid("expected the configured primary member"));
            }
            let mut changes = Vec::new();
            if !w.exists(SPACE, 0) {
                changes.push(Mutation::Create(
                    Space {
                        id: SpaceNumber(0),
                        name: Label("system".into()),
                    }
                    .into(),
                ));
            }
            if let Some(saved) = w.view().latest::<Node>(primary.id)? {
                if saved.reported.identifier != primary.reported.identifier
                    || !saved.operator.roles.contains(&NodeRole::Primary)
                {
                    return Err(Error::Invalid("primary identity mismatch"));
                }
            } else {
                changes.push(Mutation::Create(primary.into()));
            }
            let first = w.next_id(SECRET);
            for (i, slot) in [
                Slot::CaCert,
                Slot::CaKey,
                Slot::PrimaryCert,
                Slot::PrimaryKey,
                Slot::WorkloadCaCert,
                Slot::WorkloadCaKey,
            ]
            .into_iter()
            .enumerate()
            {
                if w.view()
                    .vault_entry(&(SpaceNumber(0), None, slot.name()))
                    .is_some()
                {
                    return Err(Error::Invalid("cluster material already exists"));
                }
                let id = first
                    .checked_add(i as u64)
                    .ok_or(Error::Invalid("ID space exhausted"))?;
                changes.push(Mutation::Create(
                    Secret {
                        id,
                        space_id: SpaceNumber(0),
                        fs: SecretFs {
                            key: slot.name(),
                            directory_id: None,
                        },
                        sealed: Some(seal(slot, id)?),
                        value: None,
                    }
                    .into(),
                ));
            }
            let delta = w.prepare_changes(changes)?;
            w.apply(header, None, delta)?;
            Ok(())
        })
    }

    /// Give a new installation a workspace separate from the internal secrets.
    pub fn provision_defaults(
        &mut self,
        now: i64,
        templates: [AuthzGrantTemplate; 2],
        roster: AuthzGrant,
    ) -> Result<()> {
        self.write(now, |w| {
            let header = w.primary_header(system::BOOTSTRAP_CLUSTER);
            let space = Space {
                id: SpaceNumber(1),
                name: Label("global".into()),
            };
            let all_spaces = AuthzSpaceSelector {
                exact_spaces: None,
                all_spaces_excluding: Some(vec![]),
            };
            let placement = NodeAccessPolicy {
                id: 1,
                name: Name("all_spaces_everywhere".into()),
                disabled: false,
                builtin: NodeAccessBuiltin::Default,
                nodes: NodeSelector {
                    exact_nodes: None,
                    all_nodes_excluding: Some(vec![]),
                },
                rule: NodeAccessRule {
                    effect: NodeAccessRuleEffect::NodeAccessAllow(NodeAccessAllow {}),
                    selector: NodeAccessSelector {
                        permissions: NodePermissionSelector {
                            exact_permissions: Some(vec![NodePermission::RunDeployments]),
                            all_permissions_excluding: None,
                        },
                        spaces: all_spaces.clone(),
                    },
                },
            };
            let ingress = SpaceDomainPolicy {
                id: 1,
                name: Name("default_ingress_domains".into()),
                disabled: false,
                rule: SpaceDomainRule {
                    effect: SpaceDomainRuleEffect::SpaceDomainAllow(SpaceDomainAllow {}),
                    selector: SpaceDomainSelector {
                        spaces: all_spaces,
                        domains: DomainSelector {
                            exact_domains: None,
                            all_domains_excluding: Some(vec![]),
                        },
                    },
                },
            };
            let [cluster, space_admin] = templates;
            let delta = w.prepare_changes([
                Mutation::Create(cluster.into()),
                Mutation::Create(space_admin.into()),
                Mutation::Create(roster.into()),
                Mutation::Create(space.into()),
                Mutation::Create(placement.into()),
                Mutation::Create(ingress.into()),
            ])?;
            w.apply(header, None, delta)?;
            Ok(())
        })
    }

    /// Trusted maintenance. Leave both keys and the CA unchanged.
    pub fn renew_primary_certificate(
        &mut self,
        now: i64,
        issue: impl FnOnce(u64, &str) -> Result<SealedSecret>,
    ) -> Result<()> {
        self.write(now, |w| {
            let header = w.primary_header(system::RENEW_PRIMARY_CERTIFICATE);
            let view = w.view();
            let primary = view.require::<Node>(header.author)?;
            let Some(VaultEntry::Secret(id)) =
                view.vault_entry(&(SpaceNumber(0), None, Slot::PrimaryCert.name()))
            else {
                return Err(Error::Unavailable);
            };
            let mut cert = view.require::<Secret>(id)?;
            cert.sealed = Some(issue(id, &primary.reported.identifier)?);
            let delta = w.prepare_changes([w.put(cert)?])?;
            w.apply(header, None, delta)?;
            Ok(())
        })
    }

    pub fn cluster_secret(&self, slot: Slot) -> Result<(u64, SealedSecret)> {
        let Some(&VaultEntry::Secret(id)) =
            self.indexes()
                .laws
                .files
                .vault
                .get(&(SpaceNumber(0), None, slot.name()))
        else {
            return Err(Error::Unavailable);
        };
        let secret = self.latest::<Secret>(id)?.unwrap().value.unwrap();
        Ok((id, secret.sealed.unwrap()))
    }

    pub fn enrollment_state(&self, identifier: &str) -> Result<EnrollmentState> {
        use NodeLifecycleStatus::*;
        let Some(&id) = self.indexes().laws.names.node_identifiers.get(identifier) else {
            return Ok(EnrollmentState::Unknown);
        };
        let node = self.latest::<Node>(id)?.unwrap().value.unwrap();
        if node.operator.roles != [NodeRole::Secondary] {
            return Ok(EnrollmentState::Rejected);
        }
        Ok(match node.status {
            EnrollmentRequested => EnrollmentState::Pending,
            EnrollmentCancelled | MemberEvicted => EnrollmentState::Rejected,
            MemberNormal | MemberUnhealthy | MemberMissing | MemberDraining => {
                EnrollmentState::Member {
                    id,
                    name: node.operator.name.0,
                }
            }
        })
    }
}

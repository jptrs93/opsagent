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
        local_custodian: bool,
        mut seal: impl FnMut(Slot, u64) -> Result<SecretSealed>,
    ) -> Result<()> {
        self.write(now, |w| {
            let header = w.primary_header(system::BOOTSTRAP_CLUSTER);
            assert!(
                primary.unredacted.id == header.author
                    && primary.unredacted.status == NodeLifecycleStatus::MemberActive,
                "bootstrap the cluster with the configured primary member"
            );
            let mut changes = Vec::new();
            if let Some(saved) = w.view().latest::<Node>(primary.unredacted.id)? {
                assert!(
                    saved.unredacted.reported.identifier == primary.unredacted.reported.identifier
                        && saved.unredacted.signing_public_key
                            == primary.unredacted.signing_public_key,
                    "bootstrap the cluster with the primary of its control genesis"
                );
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
                assert!(
                    w.view().vault_entry(&(None, None, slot.name())).is_none(),
                    "bootstrap the cluster of a tenant once"
                );
                let id = first
                    .checked_add(i as u64)
                    .ok_or(Error::Exhausted("ID space exhausted"))?;
                changes.push(Mutation::Create(
                    Secret::from(LogicalSecret {
                        id,
                        space_id: None,
                        key: slot.name(),
                        directory_id: None,
                        sealed: Some(seal(slot, id)?),
                        value: None,
                    })
                    .into(),
                ));
            }
            let delta = w.prepare_changes(changes)?;
            let leader = header.author;
            w.apply(header, None, delta)?;
            w.prepare_custody(crate::custody::Changes {
                system: true,
                admitted: if local_custodian {
                    vec![leader]
                } else {
                    vec![]
                },
                ..Default::default()
            })
        })
    }

    /// Give a new installation a workspace separate from the internal secrets.
    pub fn provision_defaults(&mut self, now: i64) -> Result<()> {
        self.write(now, |w| {
            let header = w.primary_header(system::BOOTSTRAP_CLUSTER);
            let space = Space {
                id: SpaceNumber(1),
                name: Label("global".into()),
            };
            let placement = NodeAccessPolicy {
                id: 1,
                name: Name("all_spaces_everywhere".into()),
                disabled: false,
                builtin: NodeAccessBuiltin::Default,
                nodes: NodeAccessPolicyNodes::AllNodes(AllNodes { excluding: vec![] }),
                rule: NodeAccessRule {
                    effect: NodeAccessEffect::Allow,
                    selector: NodeAccessSelector {
                        permissions: NodeAccessSelectorPermissions::ExactNodePermissions(
                            ExactNodePermissions {
                                permissions: vec![NodePermission::RunDeployments],
                            },
                        ),
                        spaces: NodeAccessSelectorSpaces::AuthzAllSpaces(AuthzAllSpaces {}),
                    },
                },
            };
            let ingress = SpaceDomainPolicy {
                id: 1,
                name: Name("default_ingress_domains".into()),
                disabled: false,
                rule: SpaceDomainRule {
                    effect: SpaceDomainEffect::Allow,
                    selector: SpaceDomainSelector {
                        spaces: SpaceDomainSelectorSpaces::AuthzAllSpaces(AuthzAllSpaces {}),
                        domains: SpaceDomainSelectorDomains::AllDomains(AllDomains {
                            excluding: vec![],
                        }),
                    },
                },
            };
            let [cluster, space_admin] = crate::builtin::templates();
            let delta = w.prepare_changes([
                Mutation::Create(cluster.into()),
                Mutation::Create(space_admin.into()),
                Mutation::Create(crate::builtin::user_visibility().into()),
                Mutation::Create(space.into()),
                Mutation::Create(placement.into()),
                Mutation::Create(ingress.into()),
            ])?;
            w.apply(header, None, delta)?;
            w.prepare_custody(crate::custody::Changes {
                created: vec![SpaceNumber(1)],
                ..Default::default()
            })
        })
    }

    /// Trusted maintenance. Leave both keys and the CA unchanged.
    pub fn renew_primary_certificate(
        &mut self,
        now: i64,
        issue: impl FnOnce(u64, &str) -> Result<SecretSealed>,
    ) -> Result<()> {
        self.write(now, |w| {
            let header = w.primary_header(system::RENEW_PRIMARY_CERTIFICATE);
            let view = w.view();
            let primary = view.require::<Node>(header.author)?;
            let Some(VaultEntry::Secret(id)) =
                view.vault_entry(&(None, None, Slot::PrimaryCert.name()))
            else {
                return Err(Error::Unavailable);
            };
            let mut cert = view.require::<Secret>(id)?;
            cert.redacted.sealed = Some(issue(id, &primary.unredacted.reported.identifier)?);
            let delta = w.prepare_changes([w.put(cert)?])?;
            w.apply(header, None, delta)?;
            Ok(())
        })
    }

    pub fn adopt_node_key(&mut self, now: i64, name: &str, identifier: &str) -> Result<()> {
        use NodeLifecycleStatus::*;
        self.write(now, |w| {
            let header = w.primary_header(system::ADOPT_NODE_KEY);
            let view = w.view();
            let id = view
                .laws()
                .names
                .node_identifier(name)
                .ok_or(Error::Denied)?;
            let mut node = view.require::<Node>(id)?;
            if crate::validation::key_identifier(name)
                || !node.unredacted.worker()
                || !matches!(node.unredacted.status, MemberActive | MemberDraining)
            {
                return Err(Error::Denied);
            }
            node.unredacted.reported.identifier = identifier.into();
            let delta = w.prepare_changes([w.put(node)?])?;
            w.apply(header, None, delta)?;
            Ok(())
        })
    }

    pub fn cluster_secret(&self, slot: Slot) -> Result<(u64, SecretSealed)> {
        let Some(&VaultEntry::Secret(id)) =
            self.indexes()
                .laws
                .files
                .vault
                .get(&(None, None, slot.name()))
        else {
            return Err(Error::Unavailable);
        };
        let secret = self.latest::<Secret>(id)?.unwrap().value.unwrap();
        Ok((id, secret.redacted.sealed.unwrap()))
    }

    pub fn enrollment_state(&self, identifier: &str) -> Result<EnrollmentState> {
        use NodeLifecycleStatus::*;
        let Some(&id) = self.indexes().laws.names.node_identifiers.get(identifier) else {
            return Ok(EnrollmentState::Unknown);
        };
        let node = self.latest::<Node>(id)?.unwrap().value.unwrap();
        if !node.unredacted.worker() {
            return Ok(EnrollmentState::Rejected);
        }
        Ok(match node.unredacted.status {
            EnrollmentRequested => EnrollmentState::Pending,
            EnrollmentCancelled | MemberEvicted => EnrollmentState::Rejected,
            MemberActive | MemberDraining => EnrollmentState::Member {
                id,
                name: node.unredacted.operator.name.0,
            },
        })
    }
}

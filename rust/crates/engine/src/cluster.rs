//! The leader owns the cluster keys. Enrollment stores only the node and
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

pub(crate) const CLUSTER_CA_SLOTS: [Slot; 4] = [
    Slot::CaCert,
    Slot::CaKey,
    Slot::PrimaryCert,
    Slot::PrimaryKey,
];

impl Slot {
    fn path(self) -> &'static str {
        match self {
            Self::CaCert => "internal.cluster.ca.cert",
            Self::CaKey => "internal.cluster.ca.key",
            Self::PrimaryCert => "internal.cluster.primary.cert",
            Self::PrimaryKey => "internal.cluster.primary.key",
            Self::WorkloadCaCert => "internal.workload.ca.cert",
            Self::WorkloadCaKey => "internal.workload.ca.key",
        }
    }

    pub(crate) fn name(self) -> FileName {
        FileName(self.path().into())
    }
}

/// These secrets keep their identities for the lifetime of the cluster.
/// Routine certificate renewal cannot replace a CA or a signing key.
pub(crate) fn check_ca_slot(
    op: u32,
    before: &datamodel::views::unredacted::SecretView<&[u8]>,
    after: Option<&datamodel::views::unredacted::SecretView<&[u8]>>,
) -> Result<()> {
    if before.space_id().is_some() {
        return Ok(());
    }
    for slot in CLUSTER_CA_SLOTS {
        if before.key() == slot.path() {
            let renewal =
                op == system::RENEW_PRIMARY_CERTIFICATE && matches!(slot, Slot::PrimaryCert);
            if after != Some(before) || !(op == crate::control::APPLY_CONTROL || renewal) {
                return Err(Error::Denied);
            }
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum EnrollmentState {
    Unknown,
    Pending,
    Rejected,
    Member { id: u64, name: String },
}

impl Engine {
    /// Trusted provisioning. The first epochs of the ingress scope and of
    /// the leader scope are reserved here. The host mints the returned key
    /// of the leader scope next, and seals the cluster secrets to it after
    /// that.
    pub fn bootstrap_cluster(&mut self, now: i64) -> Result<CustodialKey> {
        self.write(now, |w| {
            w.prepare_custody(crate::custody::Changes {
                founding: true,
                ..Default::default()
            })?;
            w.current_custodial_key(datamodel::custody::Scope::Leader)?
                .expect("the founding reserves the leader scope")
                .to_owned_record()
                .map_err(Into::into)
        })
    }

    /// The host seals each value against the allocated secret ID, to the
    /// key of the leader scope. A partial or pre-existing identity must
    /// never be replaced.
    pub fn seal_cluster(
        &mut self,
        now: i64,
        mut seal: impl FnMut(Slot, u64) -> Result<CustodialSealed>,
    ) -> Result<()> {
        self.write(now, |w| {
            let header = w.leader_header(system::BOOTSTRAP_CLUSTER);
            let mut changes = Vec::new();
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
                    })
                    .into(),
                ));
            }
            let delta = w.prepare_changes(changes)?;
            w.apply(header, None, delta)?;
            Ok(())
        })
    }

    /// Give a new installation a workspace separate from the internal secrets.
    pub fn provision_defaults(&mut self, now: i64) -> Result<()> {
        self.write(now, |w| {
            let header = w.leader_header(system::BOOTSTRAP_CLUSTER);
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
        issue: impl FnOnce(u64, &[u8; 32]) -> Result<CustodialSealed>,
    ) -> Result<()> {
        self.write(now, |w| {
            let header = w.leader_header(system::RENEW_PRIMARY_CERTIFICATE);
            let view = w.view();
            let primary = view.require_view::<Node>(header.author)?;
            let Some(VaultEntry::Secret(id)) =
                view.vault_entry(&(None, None, Slot::PrimaryCert.name()))
            else {
                return Err(Error::Unavailable);
            };
            let mut cert = view.require::<Secret>(id)?;
            cert.redacted.sealed = Some(issue(
                id,
                &primary.unredacted().reported().tls_key_fingerprint(),
            )?);
            let delta = w.prepare_changes([w.put(cert)?])?;
            w.apply(header, None, delta)?;
            Ok(())
        })
    }

    pub fn cluster_secret(&self, slot: Slot) -> Result<(u64, CustodialSealed)> {
        let secret = self.cluster_slot(slot)?;
        Ok((
            secret.unredacted.id,
            secret.redacted.sealed.ok_or(Error::Unavailable)?,
        ))
    }

    pub(crate) fn cluster_slot(&self, slot: Slot) -> Result<Secret> {
        let Some(&VaultEntry::Secret(id)) =
            self.indexes()
                .laws
                .files
                .vault
                .get(&(None, None, slot.name()))
        else {
            return Err(Error::Unavailable);
        };
        self.latest::<Secret>(id)?
            .and_then(|v| v.value)
            .ok_or(Error::Unavailable)
    }

    pub fn enrollment_state(&self, tls_key_fingerprint: &[u8; 32]) -> Result<EnrollmentState> {
        use NodeLifecycleStatus::*;
        let Some(&id) = self.indexes().laws.names.tls_keys.get(tls_key_fingerprint) else {
            return Ok(EnrollmentState::Unknown);
        };
        let member = self.latest_view::<Node>(id)?.unwrap().value.unwrap();
        let node = member.unredacted();
        let principal = node.principal_id().zip(self.control());
        // The leader provisions its own certificate locally.
        if principal.is_some_and(|(p, c)| ::control::leader(&c.state).id == p) {
            return Ok(EnrollmentState::Rejected);
        }
        // A control-only standby has an enrolled TLS key but no containers.
        if node.capabilities().containers().is_none()
            && !principal.is_some_and(|(p, c)| ::control::standby_assignment(&c.state, p).is_some())
        {
            return Ok(EnrollmentState::Rejected);
        }
        Ok(match node.status() {
            EnrollmentRequested => EnrollmentState::Pending,
            EnrollmentCancelled | MemberEvicted => EnrollmentState::Rejected,
            MemberActive | MemberDraining => EnrollmentState::Member {
                id,
                name: node.operator().name().to_owned(),
            },
        })
    }
}

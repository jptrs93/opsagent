//! The workload CA is sealed under the leader scope. Member transport
//! keys belong to individual participants and stay on their machines.
use crate::{Engine, Error, Mutation, Result, operations::system, series::*};
use datamodel::entities::core::*;

#[derive(Debug, Clone, Copy)]
pub enum Slot {
    WorkloadCaCert,
    WorkloadCaKey,
}

impl Slot {
    pub fn purpose(self) -> SystemSecretPurpose {
        match self {
            Self::WorkloadCaCert => SystemSecretPurpose::WorkloadCaCertificate,
            Self::WorkloadCaKey => SystemSecretPurpose::WorkloadCaKey,
        }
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
            for (i, slot) in [Slot::WorkloadCaCert, Slot::WorkloadCaKey]
                .into_iter()
                .enumerate()
            {
                assert!(
                    w.view()
                        .laws()
                        .files
                        .internal_secret(slot.purpose(), None)
                        .is_none(),
                    "bootstrap the cluster of a tenant once"
                );
                let id = first
                    .checked_add(i as u64)
                    .ok_or(Error::Exhausted("ID space exhausted"))?;
                changes.push(Mutation::Create(
                    Secret::from(LogicalSecret {
                        id,
                        space_id: None,
                        purpose: Some(slot.purpose()),
                        ingress_hostname: None,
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
            let cluster = crate::builtin::cluster_admin();
            let space_admin = crate::builtin::space_admin();
            let delta = w.prepare_changes([
                Mutation::Create(cluster.into()),
                Mutation::Create(space_admin.into()),
                Mutation::Create(crate::builtin::user_visibility().into()),
                Mutation::Create(space.into()),
                Mutation::Create(placement.into()),
            ])?;
            w.apply(header, None, delta)?;
            w.prepare_custody(crate::custody::Changes {
                created: vec![SpaceNumber(1)],
                ..Default::default()
            })
        })
    }

    pub fn cluster_secret(&self, slot: Slot) -> Result<(u64, CustodialSealed)> {
        let id = self.cluster_slot_id(slot).ok_or(Error::Unavailable)?;
        let secret = self
            .latest_view::<Secret>(id)?
            .and_then(|v| v.value)
            .ok_or(Error::Unavailable)?;
        let sealed = secret
            .redacted()
            .sealed()
            .ok_or(Error::Unavailable)?
            .to_owned_record()?;
        Ok((id, sealed))
    }

    pub(crate) fn cluster_slot_id(&self, slot: Slot) -> Option<u64> {
        self.indexes()
            .laws
            .files
            .internal_secret(slot.purpose(), None)
    }

    pub fn enrollment_state(&self, tls_key_fingerprint: &[u8; 32]) -> Result<EnrollmentState> {
        use NodeLifecycleStatus::*;
        let Some(&id) = self.indexes().laws.names.tls_keys.get(tls_key_fingerprint) else {
            return Ok(EnrollmentState::Unknown);
        };
        let member = self.latest_view::<Node>(id)?.unwrap().value.unwrap();
        let node = member.unredacted();
        let principal = self
            .control()
            .and_then(|c| crate::validation::node_principal(&c.state, &node).map(|p| (p, c)));
        // A local worker on the leader does not collect a remote enrolment.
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

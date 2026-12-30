//! Preparing the changes of a decision: the proposer states the final ID of
//! each create and the version that each mutation results in.
use crate::query::{entitlement, standby_assignment};
use datamodel::control::{
    AllocationCounters, BlockReference, ClusterIdentity, ControlChanges, ControlEntityType as Type,
    ControlGrant, ControlMutation, ControlMutationBody as Body, ControlMutationHeader,
    ControlMutationKind as Kind, ControlPermission, ControlPrincipal, ControlState,
    CustodyEntitlement, CustodyEntitlementSelectors as Selector, DistributorAssignment,
    EntityVersion, LeaderAssignment, ParticipantKeys, RecoveryPolicy, RootSigning, SigningKey,
    StandbyAssignment, VerificationPolicy, WrappingKey, WrappingRecipient,
};
use datamodel::entities::core::RootBundle;
use datamodel::operation_id::control::ENTITY_WRITES;

fn mutation(
    ty: Type,
    kind: Kind,
    entity_id: u32,
    version: u32,
    body: Option<Body>,
) -> ControlMutation {
    ControlMutation {
        header: ControlMutationHeader {
            entity_type: ty,
            kind,
            entity_id,
            version: EntityVersion(version),
        },
        body,
    }
}

fn create(ty: Type, last: &mut u32, body: impl FnOnce(u32) -> Body) -> ControlMutation {
    *last = last.wrapping_add(1);
    mutation(ty, Kind::Create, *last, 1, Some(body(*last)))
}

/// The changes of a successor, built against the state that precedes it.
/// Each method names an entity that is live in that state, except a create.
#[derive(Debug)]
pub struct Decision<'a> {
    state: &'a ControlState,
    last: AllocationCounters,
    changes: ControlChanges,
}

macro_rules! version {
    ($list:expr, $id:expr) => {
        $list
            .iter()
            .find(|entry| entry.value.id == $id)
            .expect("the entity is live in the preceding state")
            .version
            .0
    };
}

impl<'a> Decision<'a> {
    pub fn new(state: &'a ControlState) -> Self {
        Self {
            state,
            last: state.last_allocated.clone(),
            changes: ControlChanges {
                mutations: Vec::new(),
                effects: None,
                operation_id: ENTITY_WRITES,
            },
        }
    }

    pub fn finish(self) -> ControlChanges {
        self.changes
    }

    fn push(&mut self, mutation: ControlMutation) {
        self.changes.mutations.push(mutation);
    }

    fn update(&mut self, ty: Type, entity_id: u32, version: u32, body: Body) {
        let version = version.wrapping_add(1);
        self.push(mutation(ty, Kind::Update, entity_id, version, Some(body)));
    }

    fn delete(&mut self, ty: Type, entity_id: u32, version: u32) {
        let version = version.wrapping_add(1);
        self.push(mutation(ty, Kind::Delete, entity_id, version, None));
    }

    /// Returns the ID of the principal, for the mutations that follow.
    pub fn create_principal(&mut self, signing_key: SigningKey) -> u32 {
        self.create_participant(ParticipantKeys::signing(signing_key))
    }

    pub fn create_participant(&mut self, keys: ParticipantKeys) -> u32 {
        let body = |id| Body::ControlPrincipal(ControlPrincipal { id, keys });
        let mutation = create(Type::Principal, &mut self.last.principal, body);
        self.push(mutation);
        self.last.principal
    }

    pub fn replace_principal_key(&mut self, id: u32, signing_key: SigningKey) {
        let mut keys = crate::principal(self.state, id)
            .expect("live principal")
            .keys
            .clone();
        keys.signing_key = signing_key;
        self.replace_keys(id, keys);
    }

    /// Complete a principal created in this decision from a supplied member.
    /// Never overwrite an explicit pin or a key in the preceding state.
    pub fn bind_transport(&mut self, key: &[u8], pin: [u8; 32]) {
        for mutation in &mut self.changes.mutations {
            if mutation.header.kind == Kind::Create
                && let Some(Body::ControlPrincipal(principal)) = &mut mutation.body
                && principal.keys.signing_key.public_key == key
            {
                principal.keys.tls_key_fingerprint.get_or_insert(pin);
            }
        }
    }

    pub fn replace_keys(&mut self, id: u32, keys: ParticipantKeys) {
        let version = version!(self.state.principals, id);
        let body = Body::ControlPrincipal(ControlPrincipal { id, keys });
        self.update(Type::Principal, id, version, body);
    }

    pub fn delete_principal(&mut self, id: u32) {
        let version = version!(self.state.principals, id);
        self.delete(Type::Principal, id, version);
    }

    pub fn create_recipient(&mut self, wrapping_key: WrappingKey) -> u32 {
        let body = |id| Body::WrappingRecipient(WrappingRecipient { id, wrapping_key });
        let mutation = create(Type::Recipient, &mut self.last.wrapping_recipient, body);
        self.push(mutation);
        self.last.wrapping_recipient
    }

    pub fn replace_recipient_key(&mut self, id: u32, wrapping_key: WrappingKey) {
        let version = version!(self.state.wrapping_recipients, id);
        let body = Body::WrappingRecipient(WrappingRecipient { id, wrapping_key });
        self.update(Type::Recipient, id, version, body);
    }

    pub fn delete_recipient(&mut self, id: u32) {
        let version = version!(self.state.wrapping_recipients, id);
        self.delete(Type::Recipient, id, version);
    }

    pub fn create_grant(&mut self, principal_id: u32, permissions: Vec<ControlPermission>) -> u32 {
        let body = |id| {
            Body::ControlGrant(ControlGrant {
                id,
                principal_id,
                permissions,
            })
        };
        let mutation = create(Type::Grant, &mut self.last.grant, body);
        self.push(mutation);
        self.last.grant
    }

    fn grant(&self, principal_id: u32) -> (u32, u32) {
        let entry = self
            .state
            .grants
            .iter()
            .find(|e| e.value.principal_id == principal_id)
            .expect("the principal has a grant in the preceding state");
        (entry.value.id, entry.version.0)
    }

    pub fn update_grant(&mut self, principal_id: u32, permissions: Vec<ControlPermission>) {
        let (id, version) = self.grant(principal_id);
        let body = Body::ControlGrant(ControlGrant {
            id,
            principal_id,
            permissions,
        });
        self.update(Type::Grant, id, version, body);
    }

    pub fn delete_grant(&mut self, principal_id: u32) {
        let (id, version) = self.grant(principal_id);
        self.delete(Type::Grant, id, version);
    }

    /// Names the leader and advances the leadership epoch. With the same
    /// principal and a replacement of its key this is a leader replacement,
    /// which also takes `set_effects`.
    pub fn set_leader(&mut self, principal_id: u32, resume_from: BlockReference) {
        let version = self.state.leader_assignment.version.0;
        let body = Body::LeaderAssignment(LeaderAssignment {
            principal_id,
            resume_from: Some(resume_from),
        });
        self.update(Type::Leader, 1, version, body);
    }

    /// The exchange of the leader with a standby: the standby leads, its
    /// standby assignment goes and the outgoing leader becomes a standby.
    pub fn promote(&mut self, principal_id: u32, resume_from: BlockReference) {
        let outgoing = self.state.leader_assignment.value.principal_id;
        self.set_leader(principal_id, resume_from);
        self.delete_standby(principal_id);
        self.create_standby(outgoing);
    }

    pub fn create_standby(&mut self, principal_id: u32) -> u32 {
        let body = |id| Body::StandbyAssignment(StandbyAssignment { id, principal_id });
        let mutation = create(Type::Standby, &mut self.last.standby_assignment, body);
        self.push(mutation);
        self.last.standby_assignment
    }

    pub fn delete_standby(&mut self, principal_id: u32) {
        let entry = standby_assignment(self.state, principal_id)
            .expect("the principal is a standby in the preceding state");
        self.delete(Type::Standby, entry.value.id, entry.version.0);
    }

    pub fn create_distributor(&mut self, principal_id: u32) -> u32 {
        let body = |id| Body::DistributorAssignment(DistributorAssignment { id, principal_id });
        let mutation = create(
            Type::Distributor,
            &mut self.last.distributor_assignment,
            body,
        );
        self.push(mutation);
        self.last.distributor_assignment
    }

    pub fn delete_distributor(&mut self, principal_id: u32) {
        let entry = self
            .state
            .distributor_assignments
            .iter()
            .find(|e| e.value.principal_id == principal_id)
            .expect("the principal is a distributor in the preceding state");
        self.delete(Type::Distributor, entry.value.id, entry.version.0);
    }

    pub fn create_entitlement(&mut self, principal_id: u32, selectors: Vec<Selector>) -> u32 {
        let body = |id| {
            Body::CustodyEntitlement(CustodyEntitlement {
                id,
                principal_id,
                selectors,
            })
        };
        let mutation = create(Type::Entitlement, &mut self.last.custody_entitlement, body);
        self.push(mutation);
        self.last.custody_entitlement
    }

    fn entitlement(&self, principal_id: u32) -> (u32, u32) {
        let entry = entitlement(self.state, principal_id)
            .expect("the principal has an entitlement in the preceding state");
        (entry.value.id, entry.version.0)
    }

    pub fn update_entitlement(&mut self, principal_id: u32, selectors: Vec<Selector>) {
        let (id, version) = self.entitlement(principal_id);
        let body = Body::CustodyEntitlement(CustodyEntitlement {
            id,
            principal_id,
            selectors,
        });
        self.update(Type::Entitlement, id, version, body);
    }

    pub fn delete_entitlement(&mut self, principal_id: u32) {
        let (id, version) = self.entitlement(principal_id);
        self.delete(Type::Entitlement, id, version);
    }

    pub fn set_root_signing(&mut self, root: RootSigning) {
        let version = self.state.root_signing.version.0;
        self.update(Type::Signing, 1, version, Body::RootSigning(root));
    }

    pub fn set_recovery_policy(&mut self, policy: RecoveryPolicy) {
        let version = self.state.recovery_policy.version.0;
        self.update(Type::Recovery, 1, version, Body::RecoveryPolicy(policy));
    }

    pub fn set_verification_policy(&mut self, policy: VerificationPolicy) {
        let version = self.state.verification.version.0;
        let body = Body::VerificationPolicy(policy);
        self.update(Type::Verification, 1, version, body);
    }

    pub fn set_leader_transport(&mut self, pin: [u8; 32]) {
        let leader = crate::leader(self.state);
        let mut keys = leader.keys.clone();
        keys.tls_key_fingerprint = Some(pin);
        self.replace_keys(leader.id, keys);
    }

    /// The commitment of a leader replacement to the operational mutations
    /// of its outer write. See `effects_commitment`.
    pub fn set_effects(&mut self, effects: [u8; 32]) {
        self.changes.effects = Some(effects);
    }
}

/// What a cluster is founded with. The signers, the threshold and the two
/// recipients are those of the root bundle, with the IDs it states: the
/// signers 1 to n in order, the recipients 1 and 2.
#[derive(Debug, Clone)]
pub struct Founding {
    pub bundle: RootBundle,
    /// The leader and each standby is the signer with the same key, or a
    /// principal of its own.
    pub leader: ParticipantKeys,
    pub standbys: Vec<ParticipantKeys>,
    /// The selectors of an entitlement for the leader, where it founds as a
    /// custodian.
    pub leader_entitlement: Option<Vec<Selector>>,
    pub verification: VerificationPolicy,
    pub nonce: [u8; 32],
}

impl Founding {
    /// The founding decision. `genesis` gives its state and the cluster ID.
    pub fn changes(&self) -> ControlChanges {
        let bundle = &self.bundle;
        let mut mutations = Vec::new();
        let mut principals = bundle.signers.clone();
        for principal in &mut principals {
            if let Some(keys) = std::iter::once(&self.leader)
                .chain(&self.standbys)
                .find(|keys| keys.signing_key == principal.keys.signing_key)
            {
                principal.keys = keys.clone();
            }
            let body = Body::ControlPrincipal(principal.clone());
            mutations.push(mutation(
                Type::Principal,
                Kind::Create,
                principal.id,
                1,
                Some(body),
            ));
        }
        let mut last = principals.len() as u32;
        let mut member = |key: &ParticipantKeys, mutations: &mut Vec<ControlMutation>| {
            if let Some(principal) = principals
                .iter()
                .find(|p| p.keys.signing_key == key.signing_key)
            {
                return principal.id;
            }
            let keys = key.clone();
            let body = |id| Body::ControlPrincipal(ControlPrincipal { id, keys });
            mutations.push(create(Type::Principal, &mut last, body));
            principals.push(ControlPrincipal {
                id: last,
                keys: key.clone(),
            });
            last
        };
        let leader = member(&self.leader, &mut mutations);
        let standbys: Vec<u32> = self
            .standbys
            .iter()
            .map(|key| member(key, &mut mutations))
            .collect();
        let mut recipients = [&bundle.custody, &bundle.guard];
        recipients.sort_by_key(|recipient| recipient.id);
        for recipient in recipients {
            let body = Body::WrappingRecipient(recipient.clone());
            mutations.push(mutation(
                Type::Recipient,
                Kind::Create,
                recipient.id,
                1,
                Some(body),
            ));
        }
        let single = |ty, body| mutation(ty, Kind::Create, 1, 1, Some(body));
        mutations.push(single(
            Type::Signing,
            Body::RootSigning(RootSigning {
                signers: bundle.signers.iter().map(|p| p.id).collect(),
                threshold: bundle.threshold,
            }),
        ));
        mutations.push(single(
            Type::Recovery,
            Body::RecoveryPolicy(RecoveryPolicy {
                custody: bundle.custody.id,
                guard: bundle.guard.id,
            }),
        ));
        mutations.push(single(
            Type::Leader,
            Body::LeaderAssignment(LeaderAssignment {
                principal_id: leader,
                resume_from: None,
            }),
        ));
        let mut last = 0;
        for principal_id in standbys {
            let body = |id| Body::StandbyAssignment(StandbyAssignment { id, principal_id });
            mutations.push(create(Type::Standby, &mut last, body));
        }
        if let Some(selectors) = &self.leader_entitlement {
            let body = Body::CustodyEntitlement(CustodyEntitlement {
                id: 1,
                principal_id: leader,
                selectors: selectors.clone(),
            });
            mutations.push(mutation(Type::Entitlement, Kind::Create, 1, 1, Some(body)));
        }
        mutations.push(single(
            Type::Verification,
            Body::VerificationPolicy(self.verification.clone()),
        ));
        mutations.push(single(
            Type::Identity,
            Body::ClusterIdentity(ClusterIdentity { nonce: self.nonce }),
        ));
        ControlChanges {
            mutations,
            effects: None,
            operation_id: ENTITY_WRITES,
        }
    }
}

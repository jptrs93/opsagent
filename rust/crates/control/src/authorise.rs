//! The laws of `ControlWrite` over its signatures, and the authority of a
//! successor: the root, or one grantee.
use crate::law;
use crate::query::{grant, principal, standby_assignment};
use crate::{Error, hold, permit};
use datamodel::control::{
    ControlChanges, ControlEntityType as Type, ControlMutationBody as Body,
    ControlMutationKind as Kind, ControlPermission as Permission, ControlSignature, ControlState,
    SignatureRole as Role, SigningKey,
};

/// The value laws and the instance laws of a successor that read its
/// signatures.
pub(crate) fn write_laws(
    changes: &ControlChanges,
    signatures: &[ControlSignature],
) -> Result<(), Error> {
    hold(!signatures.is_empty(), &law::CONTROL_WRITE_SIGNED_SUCCESSOR)?;
    let signers: Vec<_> = signatures
        .iter()
        .map(|s| (s.role, s.principal_id))
        .collect();
    hold(
        crate::apply::distinct(&signers),
        &law::CONTROL_WRITE_DISTINCT_SIGNERS,
    )?;
    if signatures.iter().any(|s| s.role == Role::Grantee) {
        hold(signatures.len() == 1, &law::CONTROL_WRITE_ONE_GRANTEE)?;
        let single_update = matches!(changes.mutations.as_slice(), [m] if m.header.entity_type == Type::Principal && m.header.kind == Kind::Update);
        hold(
            delegable(changes) || single_update,
            &law::CONTROL_WRITE_DELEGATED_CHANGES,
        )?;
    }
    hold(
        signatures.iter().any(|s| s.role != Role::IncomingRoot),
        &law::CONTROL_WRITE_AUTHORISING_SIGNATURE,
    )
}

/// True when every mutation is of a type that a grantee may change.
fn delegable(changes: &ControlChanges) -> bool {
    changes
        .mutations
        .iter()
        .all(|m| match m.header.entity_type {
            Type::Leader | Type::Standby | Type::Distributor | Type::Entitlement => true,
            Type::Principal => m.header.kind == Kind::Create,
            _ => false,
        })
}

/// True when the decision changes root signing: it updates `RootSigning` or
/// the principal of a signer of the resulting `RootSigning`.
pub fn changes_root(before: &ControlState, after: &ControlState) -> bool {
    before.root_signing != after.root_signing
        || after.root_signing.value.signers.iter().any(|id| {
            principal(before, *id).is_some_and(|was| {
                principal(after, *id).is_none_or(|p| was.keys.signing_key != p.keys.signing_key)
            })
        })
}

fn transport_rotation(before: &ControlState, changes: &ControlChanges) -> Option<u32> {
    let [change] = changes.mutations.as_slice() else {
        return None;
    };
    let Some(Body::ControlPrincipal(next)) = &change.body else {
        return None;
    };
    let old = principal(before, next.id)?;
    (change.header.kind == Kind::Update
        && old.keys.signing_key == next.keys.signing_key
        && next.keys.tls_key_fingerprint.is_some()
        && next.keys.tls_key_fingerprint != old.keys.tls_key_fingerprint)
        .then_some(next.id)
}

fn signer(state: &ControlState, id: u32) -> &SigningKey {
    &principal(state, id)
        .expect("a control state names live principals")
        .keys
        .signing_key
}

/// Checks the signatures of a successor whose laws hold against the state
/// before it.
pub(crate) fn authorise(
    before: &ControlState,
    after: &ControlState,
    changes: &ControlChanges,
    head: &[u8; 32],
    signatures: &[ControlSignature],
    verify: impl Fn(&SigningKey, &[u8; 32], &[u8]) -> bool,
) -> Result<(), Error> {
    let valid = |state: &ControlState, signature: &ControlSignature| {
        permit(
            verify(
                signer(state, signature.principal_id),
                head,
                &signature.signature,
            ),
            &law::CONTROL_WRITE_VALID_SIGNATURES,
        )
    };
    if let [signature] = signatures
        && signature.role == Role::Grantee
    {
        if transport_rotation(before, changes) == Some(signature.principal_id) {
            return valid(before, signature);
        }
        hold(delegable(changes), &law::CONTROL_WRITE_DELEGATED_CHANGES)?;
        let grant = grant(before, signature.principal_id);
        let Some(grant) = grant else {
            return Err(Error::Access(&law::CONTROL_WRITE_GRANTEE_NEEDS_GRANT));
        };
        valid(before, signature)?;
        return delegated(before, changes, &grant.permissions);
    }
    let changes_root = changes_root(before, after);
    let (mut root, mut incoming) = (0, 0);
    for signature in signatures {
        let id = signature.principal_id;
        match signature.role {
            Role::Root => {
                permit(
                    before.root_signing.value.signers.contains(&id),
                    &law::CONTROL_WRITE_ROOT_SIGNATURE_NEEDS_SIGNER,
                )?;
                valid(before, signature)?;
                root += 1;
            }
            Role::IncomingRoot => {
                permit(changes_root, &law::CONTROL_WRITE_INCOMING_NEEDS_ROOT_CHANGE)?;
                permit(
                    after.root_signing.value.signers.contains(&id),
                    &law::CONTROL_WRITE_INCOMING_NEEDS_SIGNER,
                )?;
                valid(after, signature)?;
                incoming += 1;
            }
            Role::Grantee => unreachable!("a grantee signs alone"),
        }
    }
    permit(
        root >= before.root_signing.value.threshold,
        &law::CONTROL_WRITE_ROOT,
    )?;
    permit(
        !changes_root || incoming >= after.root_signing.value.threshold,
        &law::CONTROL_WRITE_INCOMING_ROOT,
    )
}

/// The signatures that a decision lacks before its authority holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outstanding {
    /// The signatures that the threshold of the preceding root still takes.
    pub root: u64,
    /// The signers of the preceding root with no `Root` signature.
    pub root_signers: Vec<u32>,
    /// The signatures that the threshold of the resulting root still
    /// takes. Zero where the decision leaves root signing as it is.
    pub incoming: u64,
    /// The signers of the resulting root with no `IncomingRoot` signature.
    /// Empty where the decision leaves root signing as it is.
    pub incoming_signers: Vec<u32>,
    /// The grantees whose permissions cover the whole decision. One of
    /// them signs alone in place of the root, so the list is empty once
    /// the decision has a signature.
    pub grantees: Vec<u32>,
}

/// What a decision whose laws hold still lacks, by role. `after` is the
/// state of its candidate. The signatures are counted by role and signer
/// and not verified. A decision with the signature of a grantee lacks
/// nothing.
pub fn outstanding(
    before: &ControlState,
    after: &ControlState,
    changes: &ControlChanges,
    signatures: &[ControlSignature],
) -> Outstanding {
    if signatures.iter().any(|s| s.role == Role::Grantee) {
        return Outstanding::default();
    }
    let lacking = |state: &ControlState, role| {
        let signing = &state.root_signing.value;
        let unsigned: Vec<u32> = signing
            .signers
            .iter()
            .copied()
            .filter(|id| {
                !signatures
                    .iter()
                    .any(|s| s.role == role && s.principal_id == *id)
            })
            .collect();
        let given = (signing.signers.len() - unsigned.len()) as u64;
        (signing.threshold.saturating_sub(given), unsigned)
    };
    let (root, root_signers) = lacking(before, Role::Root);
    let (incoming, incoming_signers) = if changes_root(before, after) {
        lacking(after, Role::IncomingRoot)
    } else {
        (0, Vec::new())
    };
    let grantees = if signatures.is_empty()
        && let Some(owner) = transport_rotation(before, changes)
    {
        vec![owner]
    } else if signatures.is_empty() && delegable(changes) {
        before
            .grants
            .iter()
            .map(|entry| &entry.value)
            .filter(|grant| delegated(before, changes, &grant.permissions).is_ok())
            .map(|grant| grant.principal_id)
            .collect()
    } else {
        Vec::new()
    };
    Outstanding {
        root,
        root_signers,
        incoming,
        incoming_signers,
        grantees,
    }
}

/// Checks that the permissions of one grantee cover the whole decision.
fn delegated(
    before: &ControlState,
    changes: &ControlChanges,
    permissions: &[Permission],
) -> Result<(), Error> {
    let may = |permission| permissions.contains(&permission);
    let outgoing = before.leader_assignment.value.principal_id;
    let appoints = |principal_id: u32| {
        changes.mutations.iter().any(|m| match &m.body {
            Some(Body::StandbyAssignment(v)) => v.principal_id == principal_id,
            Some(Body::DistributorAssignment(v)) => v.principal_id == principal_id,
            Some(Body::CustodyEntitlement(v)) => {
                m.header.kind == Kind::Create && v.principal_id == principal_id
            }
            _ => false,
        })
    };
    let mut vacated = None;
    if let Some(incoming) = crate::apply::leader_update(changes) {
        let standby = standby_assignment(before, incoming.principal_id);
        permit(
            may(Permission::Promote) && standby.is_some(),
            &law::CONTROL_WRITE_PROMOTION,
        )?;
        vacated = standby.map(|entry| entry.value.id);
        let exchange = changes.mutations.iter().any(
            |m| matches!(&m.body, Some(Body::StandbyAssignment(v)) if v.principal_id == outgoing),
        );
        permit(
            exchange || may(Permission::ManageStandbys),
            &law::CONTROL_WRITE_STANDBY_NEEDS_PERMISSION,
        )?;
    }
    for mutation in &changes.mutations {
        let header = &mutation.header;
        match header.entity_type {
            Type::Standby => {
                let promotion = vacated.is_some()
                    && match &mutation.body {
                        Some(Body::StandbyAssignment(v)) => v.principal_id == outgoing,
                        _ => vacated == Some(header.entity_id),
                    };
                permit(
                    promotion || may(Permission::ManageStandbys),
                    &law::CONTROL_WRITE_STANDBY_NEEDS_PERMISSION,
                )?;
            }
            Type::Distributor => permit(
                may(Permission::ManageDistributors),
                &law::CONTROL_WRITE_DISTRIBUTOR_NEEDS_PERMISSION,
            )?,
            Type::Entitlement => permit(
                may(Permission::ManageCustodyEntitlements),
                &law::CONTROL_WRITE_ENTITLEMENT_NEEDS_PERMISSION,
            )?,
            Type::Principal => permit(
                appoints(header.entity_id),
                &law::CONTROL_WRITE_NEW_PRINCIPAL,
            )?,
            _ => {}
        }
    }
    Ok(())
}

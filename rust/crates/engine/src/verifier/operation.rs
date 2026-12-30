//! Accepted mutation shapes. Operations that write only to the reported
//! stream never appear here. Actor permissions are a separate question.
use super::proof::{require, valid_public};
use super::*;
use crate::Form;
use MutationKind::*;
use datamodel::{
    block::AuthorKind,
    views::core::{AgentSigningKeyView, UserSigningKeyView},
};

pub(super) fn copy_create(event: &CoreEvent) -> bool {
    event.header.operation_id == client::REGISTER_LINK_KEY
        && matches!(event.mutations.as_slice(), [m] if m.header.kind == Create &&
            matches!(m.header.entity_type, USER_INVITE_KEY | NODE_INVITE_KEY | USER_RECOVERY_KEY | AGENT_INVITE_KEY))
}

/// Check the whole write before projecting to core. A single-record
/// operation cannot hide additional mutations in the reported stream.
pub(super) fn proposal_shape(event: &CoreEvent) -> Result<()> {
    let h = &event.header;
    let op = h.operation_id;
    if op == client::REGISTER_LINK_KEY {
        return require(copy_create(event));
    }
    if event.signature.is_some()
        && matches!(
            op,
            client::ADMIT_ADMIN
                | client::RECOVER_ROOT_ADMIN
                | client::REWRAP_RECOVERY
                | client::RETIRE_RECOVERY_COPIES
                | client::REDEEM_RECOVERY
                | client::ACCEPT_INVITE
                | client::REGISTER_USER_KEY
                | cluster::REPORT_INVENTORY
                | cluster::NODE_REPORT
                | cluster::INSTANCE_SESSION
                | cluster::REWRAP_CUSTODY
                | cluster::ACME_ATTEMPT_FAILURE
                | cluster::ACME_ATTEMPT_REPORT
                | cluster::ACME_ATTEMPT_CERTIFICATE
        )
    {
        require(
            event
                .mutations
                .iter()
                .all(|m| !reported(m.header.entity_type)),
        )?;
    }
    if matches!(
        op,
        cluster::PUBLISH_CONNECTIVITY | client::ROTATE_CUSTODIAL_KEYS | client::ROTATE_GUARD_KEY
    ) {
        return require(event.mutations.len() == 1 && event.signature.is_some());
    }
    if matches!(op, client::REVOKE_LINK | client::REVOKE_USER_KEY) {
        return require(
            event.mutations.len() == 1 && h.author_kind == AuthorKind::User && h.session.is_none(),
        );
    }
    if !matches!(
        op,
        client::ENABLE_WRITES
            | client::APPROVE_AGENT_KEY
            | client::COLLECT_AGENT_SESSION
            | client::REVOKE_AGENT_SIGNING_KEY
            | client::REVOKE_USER_SIGNING_KEY
    ) {
        return Ok(());
    }
    let [m] = event.mutations.as_slice() else {
        return Err(Error::Denied);
    };
    require(h.session.is_none())?;
    let bytes = m.unredacted.as_deref().ok_or(Error::Malformed)?;
    if op == client::ENABLE_WRITES {
        return require(
            h.author_kind == AuthorKind::User
                && m.header.entity_type == USER_SIGNING_KEY
                && m.header.kind == Create,
        );
    }
    if op == client::REVOKE_USER_SIGNING_KEY {
        require(
            m.header.entity_type == USER_SIGNING_KEY
                && m.header.kind == Update
                && h.author_kind == AuthorKind::User,
        )?;
        let k = UserSigningKeyView::validate(bytes)?;
        return require(k.user_id() == h.author && k.status() == UserSigningKeyStatus::Revoked);
    }
    require(m.header.entity_type == AGENT_SIGNING_KEY)?;
    let k = AgentSigningKeyView::validate(bytes)?;
    require(k.user_id() == h.author && m.header.entity_id == k.id())?;
    require(match (op, m.header.kind, k.status()) {
        (client::APPROVE_AGENT_KEY, Create, AgentSigningKeyStatus::AwaitingCollection) => {
            h.author_kind == AuthorKind::User
                && valid_public(&k.public_key())
                && (event.signature.is_none() || k.user_key_id().is_some())
        }
        (client::COLLECT_AGENT_SESSION, Update, AgentSigningKeyStatus::Active) => {
            h.author_kind == AuthorKind::Agent
        }
        (client::REVOKE_AGENT_SIGNING_KEY, Update, AgentSigningKeyStatus::Revoked) => {
            matches!(h.author_kind, AuthorKind::Agent | AuthorKind::User)
        }
        _ => false,
    })
}

pub(super) fn shape(event: &CoreEvent) -> Result<()> {
    let op = event.header.operation_id;
    let changes = &event.mutations;
    let Some((first, rest)) = changes.split_first() else {
        return Err(Error::Form(Form::NoMutations));
    };
    let kind = |m: &CoreMutation| (m.header.entity_type, m.header.kind);
    let one = |s, k| rest.is_empty() && kind(first) == (s, k);
    let credentials = |records: &[CoreMutation], recovery: bool| {
        records
            .iter()
            .all(|m| kind(m) == (USER_KEY, Create) || recovery && kind(m) == (USER_KEY, Update))
    };
    let valid = match op {
        client::REGISTER_LINK_KEY => copy_create(event),
        client::ROTATE_CUSTODIAL_KEYS => one(CUSTODIAL_KEY, Create),
        client::ROTATE_GUARD_KEY => one(GUARD_KEY, Create),
        client::REWRAP_RECOVERY => changes.iter().all(|m| {
            matches!(
                kind(m),
                (GUARD_KEY_RECOVERY | CUSTODIAL_KEY_RECOVERY, Create)
            )
        }),
        client::RETIRE_RECOVERY_COPIES => changes.iter().all(|m| {
            matches!(
                kind(m),
                (GUARD_KEY_RECOVERY | CUSTODIAL_KEY_RECOVERY, Delete)
            )
        }),
        client::ENTITY_WRITES => changes
            .iter()
            .all(|m| crate::submission::writable(m.header.entity_type, m.header.kind)),
        client::DEPLOYMENT_MOVE
        | client::ASSET_MOVE
        | client::PLAIN_VALUE_MOVE
        | client::SECRET_MOVE => move_shape(op, changes),
        client::SECRET_VALUE => {
            kind(first) == (SECRET, Create)
                && rest.len() == 1
                && kind(&rest[0]) == (SECRET_PLACEMENT, Create)
                || kind(first) == (SECRET, Update)
                    && rest
                        .iter()
                        .all(|m| matches!(kind(m), (DEPLOYMENT | INGRESS, Update)))
        }
        client::REVOKE_LINK => {
            rest.is_empty()
                && matches!(
                    kind(first),
                    (
                        USER_INVITE | USER_RECOVERY | AGENT_INVITE | NODE_INVITE,
                        Update
                    )
                )
        }
        // Older trusted histories used ViewedUpdates for link revocations.
        client::VIEWED_UPDATES => changes.iter().all(|m| {
            matches!(
                kind(m),
                (
                    USER | USER_INVITE | NODE_INVITE | AGENT_INVITE | USER_RECOVERY,
                    Update
                )
            )
        }),
        client::USER_APPROVAL => {
            kind(first) == (USER, Update)
                && rest
                    .iter()
                    .all(|m| matches!(kind(m), (CLUSTER_GRANT | SPACE_GRANT, Create)))
        }
        client::RESET_NIX_STORE => {
            one(NIX_STORE_GENERATION, Create) || one(NIX_STORE_GENERATION, Update)
        }
        client::ENROLLMENT_REQUEST => one(NODE, Create),
        client::CREATE_INVITE => one(USER_INVITE, Create),
        client::CREATE_RECOVERY => one(USER_RECOVERY, Create),
        client::ACCEPT_INVITE => {
            matches!(rest, [profile, keys @ ..]
                if kind(first) == (USER, Create)
                    && kind(profile) == (USER_PROFILE, Create)
                    && credentials(keys, false))
        }
        client::APPROVE_AGENT_KEY => one(AGENT_SIGNING_KEY, Create),
        client::COLLECT_AGENT_SESSION | client::REVOKE_AGENT_SIGNING_KEY => {
            one(AGENT_SIGNING_KEY, Update)
        }
        client::ENABLE_WRITES => one(USER_SIGNING_KEY, Create),
        client::REGISTER_USER_KEY => one(USER_KEY, Create),
        client::REVOKE_USER_KEY => one(USER_KEY, Update),
        client::REVOKE_USER_SIGNING_KEY => one(USER_SIGNING_KEY, Update),
        // Earlier trusted histories recorded these operations in core.
        client::PASSKEY_LOGIN | client::PASSWORD_LOGIN => one(USER, Update),
        client::PASSKEY_REGISTER if one(USER_KEY, Create) => true,
        client::DELETE_PASSKEY if one(USER_KEY, Update) => true,
        client::RENAME_ACCOUNT | client::PASSKEY_REGISTER | client::DELETE_PASSKEY => {
            one(USER, Update)
        }
        client::REDEEM_RECOVERY => match kind(first) {
            (USER, Update) => {
                !rest.is_empty()
                    && kind(&rest[0]) == (USER_RECOVERY, Update)
                    && credentials(&rest[1..], true)
            }
            (USER_RECOVERY, Update) if event.signature.is_none() => credentials(rest, true),
            _ => false,
        },
        client::ADMIT_ADMIN | client::CREATE_ROOT_ADMIN => {
            matches!(rest, [profile, grant, keys @ ..]
                if kind(first) == (USER, Create)
                    && kind(profile) == (USER_PROFILE, Create)
                    && kind(grant) == (CLUSTER_GRANT, Create)
                    && credentials(keys, false))
        }
        client::RECOVER_ROOT_ADMIN => {
            if event.signature.is_some() {
                let keys = if kind(first) == (USER, Update) {
                    rest
                } else {
                    changes.as_slice()
                };
                matches!(keys.split_last(), Some((new, old)) if kind(new)==(USER_KEY, Create) && old.iter().all(|m|kind(m)==(USER_KEY, Update)))
            } else {
                matches!(kind(first), (USER | USER_KEY, Update)) && credentials(rest, true)
            }
        }
        cluster::PUBLISH_CONNECTIVITY => {
            one(PARTICIPANT_CONNECTIVITY, Create) || one(PARTICIPANT_CONNECTIVITY, Update)
        }
        cluster::REPORT_INVENTORY => {
            one(PRINCIPAL_INVENTORY, Create) || one(PRINCIPAL_INVENTORY, Update)
        }
        cluster::NODE_REPORT => one(NODE, Update) && first.header.entity_id == event.header.author,
        cluster::INSTANCE_SESSION => one(INSTANCE_SESSION, Create),
        cluster::ACME_ATTEMPT_FAILURE | cluster::ACME_ATTEMPT_REPORT => one(ACME_ISSUANCE, Update),
        cluster::ACME_ATTEMPT_CERTIFICATE => {
            matches!(kind(first), (SECRET, Create | Update))
                && rest.len() == 1
                && kind(&rest[0]) == (ACME_ISSUANCE, Update)
        }
        cluster::ACQUIRE_CUSTODY => one(CUSTODIAN_CONTRIBUTION, Create),
        cluster::REWRAP_CUSTODY => one(CUSTODIAL_KEY_RECOVERY, Create),
        crate::control::APPLY_CONTROL => matches!(kind(first), (CONTROL_WRITE, Create | Update)),
        system::BOOTSTRAP_ACCESS => changes.iter().all(|m| {
            matches!(
                kind(m),
                (
                    USER | USER_PROFILE
                        | CLUSTER_GRANT
                        | SPACE_GRANT
                        | CLUSTER_GRANT_TEMPLATE
                        | SPACE_GRANT_TEMPLATE
                        | GUARD_KEY
                        | GUARD_KEY_RECOVERY,
                    Create
                )
            )
        }),
        system::BOOTSTRAP_CLUSTER => changes.iter().all(|m| {
            matches!(
                kind(m),
                (
                    NODE | SECRET
                        | SPACE
                        | CLUSTER_GRANT_TEMPLATE
                        | SPACE_GRANT_TEMPLATE
                        | CLUSTER_GRANT
                        | NODE_ACCESS_POLICY,
                    Create
                )
            )
        }),
        system::PROVISION_SETTINGS => one(SYSTEM_CONFIG, Create),
        system::REVOKE_PASSKEYS => changes.iter().all(|m| kind(m) == (USER_KEY, Update)),
        system::SCHEDULE_INSTANCES => changes
            .iter()
            .all(|m| matches!(kind(m), (INSTANCE, Create | Update))),
        system::RECONCILE_CERTIFICATES => {
            one(ACME_ISSUANCE, Create)
                || one(ACME_ISSUANCE, Update)
                || changes.iter().all(|m| kind(m) == (ACME_ISSUANCE, Delete))
        }
        system::CONSUME_NODE_INVITE => one(NODE_INVITE, Update),
        system::CONSUME_USER_INVITE => one(USER_INVITE, Update),
        system::CONSUME_AGENT_INVITE => one(AGENT_INVITE, Update),
        system::END_SESSIONS => changes
            .iter()
            .all(|m| matches!(kind(m), (AGENT_INVITE, Update))),
        system::ESTABLISH_GUARD_KEY => {
            kind(first) == (GUARD_KEY, Update)
                && matches!(rest, [copy] if kind(copy) == (GUARD_KEY_RECOVERY, Create))
        }
        system::REWRAP_GUARD_KEY => one(GUARD_KEY_RECOVERY, Create),
        system::REGISTER_ASSET_CONTENT => one(ASSET_CONTENT, Create),
        system::ATTACH_ASSET_CONTENT => changes.iter().all(|m| kind(m) == (ASSET_CONTENT, Update)),
        system::PREPARE_CUSTODY => changes.iter().all(|m| match kind(m) {
            (CUSTODIAL_KEY, Create | Delete) | (CUSTODIAN_PAIR, Delete) => true,
            _ => false,
        }),
        system::ACQUIRE_CUSTODY => changes.iter().all(|m| match kind(m) {
            (PRINCIPAL_INVENTORY, Create | Update) => true,
            (CUSTODIAL_KEY, Update)
            | (CUSTODIAL_KEY_RECOVERY, Create)
            | (CUSTODIAN_PAIR, Create | Delete) => true,
            _ => false,
        }),
        _ => return Err(Error::Form(Form::OperationUnknown)),
    };
    if valid {
        return Ok(());
    }
    use crate::Rule::*;
    Err(Error::Rule(match op {
        client::ENTITY_WRITES => NotWritable,
        client::DEPLOYMENT_MOVE
        | client::ASSET_MOVE
        | client::PLAIN_VALUE_MOVE
        | client::SECRET_MOVE => MoveShape,
        client::SECRET_VALUE => SecretValueShape,
        client::VIEWED_UPDATES => ViewedUpdatesShape,
        client::USER_APPROVAL => UserApprovalShape,
        client::ENROLLMENT_REQUEST => NodeEnrollmentShape,
        cluster::NODE_REPORT => NodeReportShape,
        cluster::INSTANCE_SESSION => InstanceSessionShape,
        cluster::ACME_ATTEMPT_FAILURE => AcmeFailureShape,
        cluster::ACME_ATTEMPT_REPORT => AcmeReportShape,
        cluster::ACME_ATTEMPT_CERTIFICATE => AcmeCertificateShape,
        _ if op >> 16 == 3 || op == crate::control::APPLY_CONTROL => {
            return Err(Error::Chain("mutations do not match core operation"));
        }
        _ => return Err(Error::Invalid("mutations do not match core operation")),
    }))
}

fn move_shape(op: u32, changes: &[CoreMutation]) -> bool {
    let series = match op {
        client::DEPLOYMENT_MOVE => DEPLOYMENT,
        client::PLAIN_VALUE_MOVE => PLAIN_VALUE,
        client::ASSET_MOVE => ASSET,
        client::SECRET_MOVE => SECRET,
        _ => unreachable!(),
    };
    let grants = changes
        .iter()
        .take_while(|m| {
            series == DEPLOYMENT
                && matches!(
                    (m.header.entity_type, m.header.kind),
                    (SPACE_GRANT | SPACE_GRANT_TEMPLATE, Update | Delete)
                )
        })
        .count();
    let [new, updates @ .., delete] = &changes[grants..] else {
        return false;
    };
    let updates = if let Some(s) = placement(series) {
        let [create, edits @ .., remove] = updates else {
            return false;
        };
        if (create.header.entity_type, create.header.kind) != (s, Create)
            || (remove.header.entity_type, remove.header.kind) != (s, Delete)
        {
            return false;
        }
        edits
    } else {
        updates
    };
    new.header.kind == Clone
        && new.header.entity_type == series
        && new.header.source_id == delete.header.entity_id
        && delete.header.entity_type == series
        && delete.header.kind == Delete
        && updates.iter().all(|m| {
            matches!(
                (m.header.entity_type, m.header.kind),
                (DEPLOYMENT | INGRESS | NETWORK_POLICY, Update)
            )
        })
}

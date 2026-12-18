//! Accepted mutation shapes. Operations that write only to the reported
//! stream never appear here. Actor permissions are a separate question.
use super::*;
use crate::Form;
use MutationKind::*;

pub(super) fn copy_create(event: &CoreEvent) -> bool {
    event.header.operation_id == client::ENTITY_WRITES
        && matches!(event.mutations.as_slice(), [m] if m.header.kind == Create &&
            matches!(m.header.entity_type, USER_INVITE_KEY | NODE_INVITE_KEY | USER_RECOVERY_KEY))
}

pub(super) fn shape(event: &CoreEvent) -> Result<()> {
    let op = event.header.operation_id;
    let changes = &event.mutations;
    let Some((first, rest)) = changes.split_first() else {
        return Err(Error::Form(Form::NoMutations));
    };
    let kind = |m: &CoreMutation| (m.header.entity_type, m.header.kind);
    let one = |s, k| rest.is_empty() && kind(first) == (s, k);
    let user_keys = |m: &CoreMutation| matches!(kind(m), (USER_KEY, Create | Update));
    let valid = match op {
        client::ENTITY_WRITES => {
            copy_create(event)
                || changes
                    .iter()
                    .all(|m| crate::submission::writable(m.header.entity_type, m.header.kind))
        }
        client::DEPLOYMENT_MOVE
        | client::ASSET_MOVE
        | client::PLAIN_VALUE_MOVE
        | client::SECRET_MOVE => move_shape(op, changes),
        client::SECRET_PLACEMENT => changes.iter().all(|m| kind(m) == (SECRET, Update)),
        client::SECRET_VALUE => {
            one(SECRET, Create)
                || kind(first) == (SECRET, Update)
                    && rest
                        .iter()
                        .all(|m| matches!(kind(m), (DEPLOYMENT | INGRESS, Update)))
        }
        client::VIEWED_UPDATES
            if one(AGENT_SIGNING_KEY, Create) || one(AGENT_SIGNING_KEY, Update) =>
        {
            true
        }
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
            kind(first) == (USER, Update) && rest.iter().all(|m| kind(m) == (GRANT, Create))
        }
        client::RESET_NIX_STORE => {
            one(NIX_STORE_GENERATION, Create) || one(NIX_STORE_GENERATION, Update)
        }
        client::ENROLLMENT_REQUEST => one(NODE, Create),
        client::CREATE_INVITE => one(USER_INVITE, Create),
        client::CREATE_RECOVERY => one(USER_RECOVERY, Create),
        client::ACCEPT_INVITE => {
            kind(first) == (USER, Create) && rest.iter().all(|m| kind(m) == (USER_KEY, Create))
        }
        client::CREATE_AGENT_SESSION => one(AGENT_SIGNING_KEY, Create),
        client::COLLECT_AGENT_SESSION | client::REVOKE_AGENT_SESSION => {
            one(AGENT_SIGNING_KEY, Update)
        }
        client::ENABLE_WRITES => one(USER_SIGNING_KEY, Create),
        client::REGISTER_USER_KEY => one(USER_KEY, Create),
        client::REVOKE_USER_KEY => one(USER_KEY, Update),
        client::PASSKEY_LOGIN if one(USER_SIGNING_KEY, Create) => true,
        client::PASSKEY_LOGIN | client::PASSWORD_LOGIN => one(USER, Update),
        client::REVOKE_SESSION | client::REVOKE_SIGNING_SESSION => changes
            .iter()
            .all(|m| kind(m) == (USER_SIGNING_KEY, Update)),
        client::PASSKEY_REGISTER if one(USER_KEY, Create) => true,
        client::DELETE_PASSKEY if one(USER_KEY, Update) => true,
        client::RENAME_ACCOUNT
        | client::CHANGE_PASSWORD
        | client::PASSKEY_REGISTER
        | client::DELETE_PASSKEY => one(USER, Update),
        client::REDEEM_RECOVERY => {
            kind(first) == (USER, Update)
                && !rest.is_empty()
                && kind(&rest[0]) == (USER_RECOVERY, Update)
                && rest[1..].iter().all(user_keys)
        }
        client::ADMIT_ADMIN | client::CREATE_ROOT_ADMIN => {
            kind(first) == (USER, Create)
                && !rest.is_empty()
                && kind(&rest[0]) == (GRANT, Create)
                && rest[1..].iter().all(|m| kind(m) == (USER_KEY, Create))
        }
        client::RECOVER_ROOT_ADMIN => {
            (kind(first) == (USER, Update) || kind(first) == (USER_KEY, Update))
                && rest.iter().all(user_keys)
        }
        client::ROTATE_ROOT_KEY => {
            changes
                .iter()
                .filter(|m| kind(m) == (ROOT_KEY, Create))
                .count()
                == 1
                && changes.iter().all(|m| {
                    matches!(
                        kind(m),
                        (ROOT_KEY, Create | Update)
                            | (SECRET_KEYSLOT | CUSTODIAL_KEY_RECOVERY, Create | Delete)
                    )
                })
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
        cluster::ACQUIRE_PRIMARY_MATERIAL => {
            changes
                .last()
                .is_some_and(|m| kind(m) == (SECRET_KEYSLOT, Create))
                && changes[..changes.len() - 1]
                    .iter()
                    .all(|m| kind(m) == (SECRET_KEYSLOT, Delete))
        }
        crate::control::APPLY_CONTROL => {
            kind(first) == (CONTROL_RECORD, Create)
                && rest.iter().all(|m| {
                    matches!(
                        kind(m),
                        (NODE, Create | Update)
                            | (SECRET_KEYSLOT | INSTANCE_SESSION, Delete)
                            | (USER_SIGNING_KEY | AGENT_SIGNING_KEY, Update)
                    )
                })
        }
        system::BOOTSTRAP_ACCESS => changes.iter().all(|m| {
            matches!(
                kind(m),
                (
                    USER | GRANT | GRANT_TEMPLATE | ROOT_KEY | SECRET_KEYSLOT,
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
                        | GRANT_TEMPLATE
                        | GRANT
                        | NODE_ACCESS_POLICY
                        | SPACE_DOMAIN_POLICY,
                    Create
                )
            )
        }),
        system::PROVISION_SETTINGS => one(SYSTEM_CONFIG, Create),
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
        system::RENEW_PRIMARY_CERTIFICATE => one(SECRET, Update),
        system::ADOPT_NODE_KEY => one(NODE, Update),
        system::REGISTER_ASSET_CONTENT => one(ASSET_CONTENT, Create),
        system::ATTACH_ASSET_CONTENT => changes.iter().all(|m| kind(m) == (ASSET_CONTENT, Update)),
        system::PREPARE_CUSTODY => changes.iter().all(|m| {
            matches!(
                kind(m),
                (NODE, Update)
                    | (
                        CUSTODY_ASSIGNMENT | CUSTODIAN_PAIR | SECRET_KEYSLOT | CUSTODIAL_KEY,
                        Create | Delete
                    )
            )
        }),
        system::ACQUIRE_CUSTODY => changes.iter().all(|m| {
            matches!(
                kind(m),
                (NODE | CUSTODIAL_KEY, Update)
                    | (CUSTODIAL_KEY_RECOVERY, Create)
                    | (CUSTODIAN_PAIR, Create | Delete)
            )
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
        client::SECRET_PLACEMENT => SecretPlacementShape,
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
                    (GRANT | GRANT_TEMPLATE, Update | Delete)
                )
        })
        .count();
    let [new, updates @ .., delete] = &changes[grants..] else {
        return false;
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

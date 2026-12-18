//! The first pass uses only the mutation and its predecessor. The second
//! runs after every index has staged the complete proposed operation.
use crate::{
    Entity, EntityRecord, Error, Result, Rule, View, delta::Item, deployments, hold, law, policies,
    references, series::*,
};
use datamodel::entities::core::*;
use datamodel::laws::Law;
use datamodel::partitions::{redacted as private, unredacted as public};
use std::collections::HashSet;
use std::net::IpAddr;

use crate::permissions::grants;
pub(crate) mod deployment;
mod enrollment;
pub(crate) mod ingress;
pub(crate) use enrollment::{validate_enrollment, visible_enrollment};

pub(crate) fn validate_change(item: &Item) -> Result<()> {
    let before = item.before.as_ref();
    let Some(value) = &item.value else {
        return validate_delete(item.header.entity_type, item.header.entity_id, before);
    };
    validate_value(value, before)
}

pub(crate) fn validate_value(value: &Entity, before: Option<&Entity>) -> Result<()> {
    value.validate_partitions().map_err(|_| Error::Malformed)?;
    // Repeating a report or a reset advances its version even for identical data.
    if before == Some(value)
        && !matches!(
            value,
            Entity::InstanceStatus(_) | Entity::NixStoreGeneration(_)
        )
    {
        return Err(Error::Rule(Rule::Unchanged));
    }
    match value {
        Entity::Ingress(i) => ingress::change(i, before.map(Ingress::borrow))?,
        Entity::Deployment(d) => {
            deployment::validate_deployment_change(d, before.map(Deployment::borrow))?
        }
        Entity::Instance(i) => validate_instance_change(i, before.map(Instance::borrow))?,
        Entity::Node(n) => validate_node(n)?,
        Entity::AcmeIssuanceAttempt(a) => {
            validate_attempt(a, before.map(AcmeIssuanceAttempt::borrow))?
        }
        Entity::NodeAccessPolicy(p) => policies::node(p, before.map(NodeAccessPolicy::borrow))?,
        Entity::SpaceDomainPolicy(p) => policies::domain(p)?,
        Entity::Space(s) => validate_space(s, before.is_some())?,
        Entity::NodeProfile(p) => validate_profile(p)?,
        Entity::NixStoreGeneration(r) => {
            hold(!r.repo.0.is_empty(), &law::NON_EMPTY_STRING_NOT_EMPTY)?;
            hold(
                r.repo.0.len() <= 512,
                &law::NIX_STORE_GENERATION_REPO_MAX_LENGTH,
            )?;
            hold(
                before.is_none_or(|v| NixStoreGeneration::borrow(v).repo == r.repo),
                &law::NIX_STORE_GENERATION_FIXED_AFTER_CREATION,
            )?;
        }
        Entity::ServiceAccount(a) => label(&a.name)?,
        Entity::SystemConfig(c) => validate_config_change(
            &c.unredacted,
            before.map(|b| &SystemConfig::borrow(b).unredacted),
        )?,
        Entity::Secret(v) => {
            validate_sealed_secret(v)?;
            hold(
                v.unredacted.space_id.is_some() || v.unredacted.directory_id.is_none(),
                &law::SECRET_SYSTEM_SECRET_HAS_NO_DIRECTORY,
            )?;
            validate_file_change(
                &v.unredacted.key,
                v.unredacted.space_id,
                before.map(|v| Secret::borrow(v).unredacted.space_id),
                &law::SECRET_FIXED_AFTER_CREATION,
            )?;
        }
        Entity::PlainValue(v) => validate_file_change(
            &v.redacted.key,
            v.unredacted.space_id,
            before.map(|v| PlainValue::borrow(v).unredacted.space_id),
            &law::PLAIN_VALUE_FIXED_AFTER_CREATION,
        )?,
        Entity::AssetContent(v) => crate::assets::validate(v, before.map(AssetContent::borrow))?,
        Entity::Asset(v) => validate_file_change(
            &v.redacted.key,
            v.unredacted.space_id,
            before.map(|v| Asset::borrow(v).unredacted.space_id),
            &law::ASSET_FIXED_AFTER_CREATION,
        )?,
        Entity::VaultDirectory(v) => validate_file_change(
            &v.redacted.key,
            v.unredacted.space_id,
            before.map(|v| VaultDirectory::borrow(v).unredacted.space_id),
            &law::VAULT_DIRECTORY_FIXED_AFTER_CREATION,
        )?,
        Entity::AssetDirectory(v) => validate_file_change(
            &v.redacted.key,
            v.unredacted.space_id,
            before.map(|v| AssetDirectory::borrow(v).unredacted.space_id),
            &law::ASSET_DIRECTORY_FIXED_AFTER_CREATION,
        )?,
        Entity::AuthzGrant(g) => grants::grant(g)?,
        Entity::AuthzGrantTemplate(t) => grants::template(t)?,
        Entity::NetworkPolicy(p) => {
            for m in &p.ports {
                port(m.range.start)?;
                port(m.range.end)?;
                hold(m.range.start <= m.range.end, &law::PORT_RANGE_ORDERED)?;
            }
        }
        Entity::InstanceStatus(s) => {
            if let Some(pid) = s.redacted.runner.as_ref().and_then(|r| r.running_pid) {
                positive(pid)?;
            }
        }
        Entity::User(u) => validate_user(u, before.map(User::borrow))?,
        Entity::UserKey(k) => {
            match &k.material {
                UserKeyMaterial::WebAuthnKey(w) => {
                    hold(
                        !w.credential_id.0.is_empty() && !w.public_key.0.is_empty(),
                        &law::NON_EMPTY_BYTES_NOT_EMPTY,
                    )?;
                    if w.public_key.0.len() != 65 || w.public_key.0[0] != 4 {
                        return Err(Error::Invalid("passkey public key is not a point"));
                    }
                }
                UserKeyMaterial::ExternalSigningKey(w) if w.public_key == [0; 32] => {
                    return Err(Error::Invalid("zero public key"));
                }
                UserKeyMaterial::ExternalSigningKey(_) => {}
            }
            match before.map(UserKey::borrow) {
                None if k.revoked_at.is_some() => {
                    return Err(Error::Invalid("new key is revoked"));
                }
                None => {}
                Some(old) => {
                    hold(
                        old.user_id == k.user_id && old.material == k.material && old.label == k.label,
                        &law::USER_KEY_BINDING,
                    )?;
                    hold(
                        old.revoked_at.is_none() && k.revoked_at.is_some(),
                        &law::USER_KEY_REVOKE_ONCE,
                    )?;
                }
            }
        }
        Entity::UserSigningKey(k) => {
            if k.public_key == [0; 32] {
                return Err(Error::Invalid("zero public key"));
            }
            if k.session_id == 0 {
                return Err(Error::Invalid("signing key names no session"));
            }
            match before.map(UserSigningKey::borrow) {
                None if k.revoked_at.is_some() => {
                    return Err(Error::Invalid("new key is revoked"));
                }
                None => {}
                Some(old) => {
                    hold(
                        old.user_id == k.user_id
                            && old.user_key_id == k.user_key_id
                            && old.session_id == k.session_id
                            && old.expires_at == k.expires_at
                            && old.public_key == k.public_key,
                        &law::USER_SIGNING_KEY_BINDING,
                    )?;
                    hold(
                        old.revoked_at.is_none() && k.revoked_at.is_some(),
                        &law::USER_SIGNING_KEY_REVOKE_ONCE,
                    )?;
                }
            }
        }
        Entity::NodeInviteKey(k) => {
            hold(before.is_none(), &law::NODE_INVITE_KEY_IMMUTABLE_KEY)?;
            link_key(&k.public_key)?;
        }
        Entity::UserInviteKey(k) => {
            hold(before.is_none(), &law::USER_INVITE_KEY_IMMUTABLE_KEY)?;
            link_key(&k.public_key)?;
        }
        Entity::UserRecoveryKey(k) => {
            hold(before.is_none(), &law::USER_RECOVERY_KEY_IMMUTABLE_KEY)?;
            link_key(&k.public_key)?;
        }
        Entity::AgentSigningKey(k) => {
            if k.public_key == [0; 32] {
                return Err(Error::Invalid("zero public key"));
            }
            if k.agent_session_id == 0 || k.user_id == 0 {
                return Err(Error::Invalid("signing key names no session or user"));
            }
            match before.map(AgentSigningKey::borrow) {
                None => hold(
                    k.activated_at.is_none() && k.revoked_at.is_none(),
                    &law::AGENT_SIGNING_KEY_PENDING,
                )?,
                Some(old) => {
                    hold(
                        old.agent_session_id == k.agent_session_id
                            && old.user_key_id == k.user_key_id
                            && old.public_key == k.public_key
                            && old.expires_at == k.expires_at
                            && old.user_id == k.user_id,
                        &law::AGENT_SIGNING_KEY_BINDING,
                    )?;
                    let mut expected = old.clone();
                    if k.revoked_at.is_some() {
                        expected.revoked_at = k.revoked_at;
                    } else if old.activated_at.is_none() {
                        expected.activated_at = k.activated_at;
                    }
                    hold(
                        old.revoked_at.is_none() && &expected == k.as_ref(),
                        &law::AGENT_SIGNING_KEY_TRANSITION,
                    )?;
                }
            }
        }
        Entity::RootKey(k) => {
            if k.signing_public_key == [0; 32] {
                return Err(Error::Invalid("zero public key"));
            }
            hold(
                before
                    .is_none_or(|v| RootKey::borrow(v).signing_public_key == k.signing_public_key),
                &law::ROOT_KEY_FIXED_AFTER_CREATION,
            )?;
            hold(
                !k.kdf_salt.0.is_empty() && !k.recovery_public_key.public_key.0.is_empty(),
                &law::NON_EMPTY_BYTES_NOT_EMPTY,
            )?;
            hold(
                k.smk_recovery != SmkRecovery::Asymmetric
                    || k.recovery_public_key.scheme == RecoveryScheme::MlKem768,
                &law::ROOT_KEY_POST_QUANTUM_SMK_RECOVERY,
            )?;
        }
        Entity::SecretKeyslot(k) => positive(k.unredacted.key_version)?,
        Entity::CustodialKey(k) => {
            if let Some(old) = before.map(CustodialKey::borrow) {
                hold(
                    old.space_id == k.space_id && old.epoch == k.epoch,
                    &law::CUSTODIAL_KEY_FIXED_SCOPE,
                )?;
                hold(
                    old.public_key().is_none() && k.public_key().is_some(),
                    &law::CUSTODIAL_KEY_ESTABLISH_ONCE,
                )?;
            } else {
                hold(
                    k.public_key().is_none(),
                    &law::CUSTODIAL_KEY_PENDING_ON_CREATE,
                )?;
            }
            positive_u64(k.epoch)?;
        }
        Entity::CustodyAssignment(a) => {
            if let CustodyAssignmentSpaces::ExactSpaces(s) = &a.spaces {
                hold(
                    (a.system || !s.ids.is_empty())
                        && s.ids.iter().collect::<HashSet<_>>().len() == s.ids.len(),
                    &law::CUSTODY_ASSIGNMENT_SCOPE,
                )?;
            }
        }
        Entity::CustodianPair(p) => {
            hold(
                p.primary_proof.second_response.is_some()
                    && p.custodian_proof.second_response.is_some(),
                &law::CUSTODIAN_PAIR_TWO_COORDINATES,
            )?;
        }
        Entity::ControlRecord(_)
        | Entity::CustodianContribution(_)
        | Entity::CustodialKeyRecovery(_) => {}
        Entity::UserSession(v) => {
            hold(
                !v.unredacted.session_id.0.is_empty(),
                &law::NON_EMPTY_STRING_NOT_EMPTY,
            )?;
            hold(
                v.redacted
                    .token_hash
                    .as_ref()
                    .is_none_or(|h| !h.0.is_empty()),
                &law::NON_EMPTY_BYTES_NOT_EMPTY,
            )?;
        }
        Entity::AgentSession(v) => {
            let (stated, hidden) = (&v.unredacted, &v.redacted);
            hold(
                !stated.session_id.0.is_empty()
                    && hidden
                        .approval_code
                        .as_ref()
                        .is_none_or(|c| !c.0.is_empty())
                    && stated.token.as_ref().is_none_or(|t| !t.prefix.0.is_empty()),
                &law::NON_EMPTY_STRING_NOT_EMPTY,
            )?;
            hold(
                hidden
                    .token
                    .as_ref()
                    .and_then(|t| t.hash.as_ref())
                    .is_none_or(|h| !h.0.is_empty()),
                &law::NON_EMPTY_BYTES_NOT_EMPTY,
            )?;
        }
        // No additional value or transition checks implemented for these series.
        Entity::NodeObservedStatus(_)
        | Entity::LogChunk(_)
        | Entity::DeploymentMetricsChunk(_)
        | Entity::NodeMetricsChunk(_)
        | Entity::UserInvite(_)
        | Entity::UserRecovery(_)
        | Entity::NodeInvite(_)
        | Entity::NodeReportedStatus(_)
        | Entity::InstanceSession(_)
        | Entity::AgentSessionInvite(_) => {}
    }
    Ok(())
}

fn validate_attempt(a: &AcmeIssuanceAttempt, previous: Option<&AcmeIssuanceAttempt>) -> Result<()> {
    use AcmeIssuanceState::*;
    positive(a.attempt)?;
    hold(
        a.challenge
            .as_ref()
            .is_none_or(|c| !c.token.0.is_empty() && !c.key_authorization.0.is_empty()),
        &law::NON_EMPTY_STRING_NOT_EMPTY,
    )?;
    hold(
        a.answering_nodes.contains(&a.initiator),
        &law::ACME_ISSUANCE_ATTEMPT_INITIATOR_ANSWERS,
    )?;
    hold(
        !matches!(a.state, ChallengePosted | ChallengeReady) || a.challenge.is_some(),
        &law::ACME_ISSUANCE_ATTEMPT_CHALLENGE_WHEN_POSTED,
    )?;
    hold(
        (a.state == Issued) == a.certificate.is_some(),
        &law::ACME_ISSUANCE_ATTEMPT_CERTIFICATE_WHEN_ISSUED,
    )?;
    hold(
        (a.state == Failed) == a.failure.is_some(),
        &law::ACME_ISSUANCE_ATTEMPT_FAILURE_WHEN_FAILED,
    )?;
    let Some(old) = previous else {
        return hold(a.state == Requested, &law::ACME_ISSUANCE_STATE_TRANSITIONS);
    };
    hold(
        old.hostname == a.hostname
            && old.initiator == a.initiator
            && old.method == a.method
            && old.attempt == a.attempt
            && old.answering_nodes == a.answering_nodes,
        &law::ACME_ISSUANCE_ATTEMPT_FIXED_AFTER_CREATION,
    )?;
    hold(
        matches!(
            (old.state, a.state),
            (Requested, ChallengePosted | Issued | Failed)
                | (ChallengePosted, ChallengePosted | ChallengeReady | Failed)
                | (ChallengeReady, Issued | Failed)
        ),
        &law::ACME_ISSUANCE_STATE_TRANSITIONS,
    )
}

pub(crate) fn validate_delete(series: u32, id: u64, before: Option<&Entity>) -> Result<()> {
    Err(Error::Law(match series {
        USER_KEY => &law::USER_KEY_PERMANENT,
        USER_SIGNING_KEY => &law::USER_SIGNING_KEY_PERMANENT,
        AGENT_SIGNING_KEY => &law::AGENT_SIGNING_KEY_PERMANENT,
        USER_INVITE_KEY => &law::USER_INVITE_KEY_PERMANENT,
        NODE_INVITE_KEY => &law::NODE_INVITE_KEY_PERMANENT,
        USER_RECOVERY_KEY => &law::USER_RECOVERY_KEY_PERMANENT,
        SPACE if id == 1 => &law::SPACE_BUILTIN_SPACE_UNDELETABLE,
        SYSTEM_CONFIG => &law::SYSTEM_CONFIG_NEVER_DELETED,
        NIX_STORE_GENERATION => &law::NIX_STORE_GENERATION_NEVER_DELETED,
        INSTANCE | NODE => {
            return Err(Error::Invalid(
                "instances are finalised and nodes are evicted",
            ));
        }
        _ => match before {
            Some(Entity::Deployment(d)) if d.unredacted.scheduling.running => {
                &law::DEPLOYMENT_DELETE_NEEDS_STOPPED
            }
            Some(Entity::NodeAccessPolicy(p)) if p.builtin != NodeAccessBuiltin::None => {
                &law::NODE_ACCESS_POLICY_BUILTIN_UNDELETABLE
            }
            _ => return Ok(()),
        },
    }))
}

fn label(name: &Label) -> Result<()> {
    hold(!name.0.is_empty(), &law::LABEL_NOT_EMPTY)?;
    hold(name.0.trim() == name.0, &law::LABEL_TRIMMED)
}

fn port(p: Port) -> Result<()> {
    hold((1..=65535).contains(&p.0), &law::PORT_IN_RANGE)
}

fn positive(v: PositiveU32) -> Result<()> {
    hold(v.0 != 0, &law::POSITIVE_U32_POSITIVE)
}

fn positive_u64(v: PositiveU64) -> Result<()> {
    hold(v.0 != 0, &law::POSITIVE_U64_POSITIVE)
}

fn link_key(key: &[u8; 32]) -> Result<()> {
    if !crate::verifier::proof::valid_public(key) {
        return Err(Error::Invalid("public key is not a valid point"));
    }
    Ok(())
}

fn distinct<T: PartialEq>(items: &[T]) -> bool {
    items
        .iter()
        .enumerate()
        .all(|(i, item)| !items[..i].contains(item))
}

fn account_names(
    users: &[NonEmptyString],
    account: &'static Law,
    unique: &'static Law,
) -> Result<()> {
    let named = users.iter().all(|user| {
        let name = user.0.as_bytes();
        !name.is_empty()
            && name.len() <= 32
            && matches!(name[0], b'a'..=b'z' | b'_')
            && name
                .iter()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
    });
    hold(named, account)?;
    hold(distinct(users), unique)
}

fn validate_profile(p: &NodeProfile) -> Result<()> {
    label(&p.redacted.name)?;
    if let Some(ssh) = &p.redacted.ssh {
        hold(
            ssh.mode != SshKeysMode::Exact || ssh.password_authentication || !ssh.access.is_empty(),
            &law::SSH_SERVER_EXACT_NEEDS_A_WAY_IN,
        )?;
        for access in &ssh.access {
            hold(!access.users.is_empty(), &law::SSH_ACCESS_HAS_A_USER)?;
            hold(
                !access.authorized_keys.is_empty(),
                &law::SSH_ACCESS_HAS_A_KEY,
            )?;
            account_names(
                &access.users,
                &law::SSH_ACCESS_USER_IS_AN_ACCOUNT_NAME,
                &law::SSH_ACCESS_USERS_UNIQUE,
            )?;
            let mut keys = vec![];
            for k in &access.authorized_keys {
                hold(!k.key.0.is_empty(), &law::NON_EMPTY_STRING_NOT_EMPTY)?;
                hold(
                    !k.key
                        .0
                        .chars()
                        .chain(k.comment.chars())
                        .any(char::is_control),
                    &law::SSH_ACCESS_KEYS_ONE_LINE,
                )?;
                let mut fields = k.key.0.split([' ', '\t']).filter(|f| !f.is_empty());
                keys.push((fields.next(), fields.next()));
            }
            hold(distinct(&keys), &law::SSH_ACCESS_KEYS_UNIQUE)?;
        }
    }
    if let Some(sudo) = &p.redacted.sudo {
        account_names(
            &sudo.passwordless_users,
            &law::SUDO_USER_IS_AN_ACCOUNT_NAME,
            &law::SUDO_USERS_UNIQUE,
        )?;
    }
    Ok(())
}

fn validate_user(u: &User, before: Option<&User>) -> Result<()> {
    hold(
        [
            &u.redacted.name,
            &u.redacted.email,
            &u.redacted.password_hash,
        ]
        .into_iter()
        .flatten()
        .all(|v| !v.0.is_empty()),
        &law::NON_EMPTY_STRING_NOT_EMPTY,
    )?;
    let Some(old) = before else { return Ok(()) };
    hold(
        old.redacted.web_authn_id == u.redacted.web_authn_id,
        &law::USER_FIXED_AFTER_CREATION,
    )
}

fn validate_space(space: &Space, update: bool) -> Result<()> {
    hold(
        !update || space.id.0 >= 2,
        &law::SPACE_BUILTIN_SPACE_NOT_UPDATED,
    )?;
    hold(space.id.0 <= 65535, &law::SPACE_NUMBER_FITS_16_BITS)?;
    label(&space.name)
}

fn validate_node(n: &Node) -> Result<()> {
    if let Some(m) = &n.redacted.reported.key_material {
        if n.unredacted.status == NodeLifecycleStatus::EnrollmentRequested {
            return Err(Error::Invalid("key inventory before membership"));
        }
        hold(
            [
                &m.machine_slots,
                &m.private_keys,
                &m.primary_shares,
                &m.custodian_shares,
            ]
            .iter()
            .all(|ids| ids.windows(2).all(|w| w[0] < w[1])),
            &law::KEY_MATERIAL_STATUS_SORTED_UNIQUE,
        )?;
    }
    visible_node(&n.unredacted)
}

pub(crate) fn visible_node(n: &public::Node) -> Result<()> {
    hold(
        n.worker() || n.status != NodeLifecycleStatus::EnrollmentRequested,
        &law::NODE_ENROLLMENT_IS_WORKER,
    )?;
    hold(
        n.worker()
            || (n.invite.is_none()
                && matches!(
                    n.status,
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberEvicted
                )),
        &law::NODE_CONTROL_ONLY,
    )?;
    label(&n.operator.name)?;
    hold(
        n.reported
            .release
            .as_ref()
            .is_none_or(|a| !a.version.0.is_empty()),
        &law::NON_EMPTY_STRING_NOT_EMPTY,
    )?;
    if let Some(r) = n.profile_reference() {
        positive(r.version)?;
    }
    if let Some(capacity) = &n.reported.capacity {
        positive(capacity.cpu_count)?;
        positive_u64(capacity.memory_bytes)?;
        positive_u64(capacity.disk_bytes)?;
        for device in &capacity.devices {
            if let Some(memory) = device.memory_bytes {
                positive_u64(memory)?;
            }
        }
        hold(
            capacity
                .devices
                .iter()
                .all(|d| !d.id.0.is_empty() && !d.model.0.is_empty()),
            &law::NON_EMPTY_STRING_NOT_EMPTY,
        )?;
        hold(
            capacity
                .devices
                .windows(2)
                .all(|pair| (pair[0].kind, &pair[0].id) < (pair[1].kind, &pair[1].id)),
            &law::NODE_CAPACITY_DEVICES_SORTED_UNIQUE,
        )?;
    }
    Ok(())
}

pub(crate) fn key_identifier(identifier: &str) -> bool {
    identifier.len() == 64
        && identifier
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Machine reports can change the reported fields except the identifier.
pub(crate) fn report_update(old: &public::Node, new: &public::Node) -> bool {
    old.signing_public_key == new.signing_public_key
        && old.reported.identifier == new.reported.identifier
        && old.operator == new.operator
        && old.status == new.status
        && old.invite == new.invite
        && old.release == new.release
        && old.profile == new.profile
        && old.capabilities == new.capabilities
}

pub(crate) fn validate_operator_update(held: &Node, n: &Node, block_time: i64) -> Result<()> {
    if n.redacted.reported != held.redacted.reported {
        return Err(Error::Rule(Rule::NodeFieldsFixed));
    }
    operator_update(&held.unredacted, &n.unredacted, block_time)
}

fn same_profile(held: &public::Node, n: &public::Node) -> bool {
    match (held.profile_reference(), n.profile_reference()) {
        (Some(a), Some(b)) => a.profile_id == b.profile_id,
        _ => false,
    }
}

fn release_version(version: &str) -> bool {
    version.starts_with(|c: char| c.is_ascii_alphanumeric())
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.' | b'_'))
}

pub(crate) fn operator_update(
    held: &public::Node,
    n: &public::Node,
    block_time: i64,
) -> Result<()> {
    use NodeLifecycleStatus::*;
    let accepting = held.status == EnrollmentRequested && n.status == MemberActive;
    if held.status != n.status {
        match (held.status, n.status) {
            (EnrollmentRequested, MemberActive) if n.operator.enrolled_time.is_some() => {}
            (EnrollmentRequested, EnrollmentCancelled) => {}
            (MemberActive | MemberDraining, MemberActive | MemberDraining | MemberEvicted) => {}
            _ => return Err(Error::Rule(Rule::NodeStatusChange)),
        }
    }
    hold(n.worker() == held.worker(), &law::NODE_CAPABILITIES_FIXED)?;
    if n.release != held.release || n.proxy() != held.proxy() {
        if !matches!(held.status, MemberActive | MemberDraining)
            || !matches!(n.status, MemberActive | MemberDraining)
        {
            return Err(Error::Rule(Rule::NodeRelease));
        }
        if let Some(release) = &n.release {
            hold(
                release_version(&release.version.0),
                &law::NODE_RELEASE_RELEASE_VERSION,
            )?;
            hold(
                n.release == held.release || (release.time - block_time).abs() <= 300_000,
                &law::NODE_RELEASE_NEEDS_CURRENT_TIME,
            )?;
        }
        if let Some(proxy) = n.proxy() {
            hold(
                release_version(&proxy.version.0),
                &law::PROXY_RELEASE_RELEASE_VERSION,
            )?;
            hold(
                n.release.as_ref().is_none_or(|r| {
                    proxy.version != r.version || proxy.sha256 == r.reconciler_sha256
                }),
                &law::NODE_ONE_RECONCILER_OF_A_RELEASE,
            )?;
        }
    }
    hold(
        n.signing_public_key == held.signing_public_key,
        &law::NODE_SIGNING_IDENTITY,
    )?;
    if n.reported != held.reported
        || n.invite != held.invite
        || (!accepting && n.operator.enrolled_time != held.operator.enrolled_time)
        || (!accepting
            && matches!(
                held.status,
                EnrollmentRequested | EnrollmentCancelled | MemberEvicted
            )
            && n.profile != held.profile
            && !same_profile(held, n))
    {
        return Err(Error::Rule(Rule::NodeFieldsFixed));
    }
    Ok(())
}

pub(crate) fn validate_config_change(
    c: &public::SystemConfig,
    before: Option<&public::SystemConfig>,
) -> Result<()> {
    hold(c.id.0 == 1, &law::SINGLETON_ID_ONE)?;
    hold(
        c.network_ula_prefix[0] == 253,
        &law::SYSTEM_CONFIG_LOCALLY_ASSIGNED_ULA,
    )?;
    let Some(old) = before else { return Ok(()) };
    hold(
        std::mem::discriminant(&old.settings.host) == std::mem::discriminant(&c.settings.host),
        &law::SYSTEM_CONFIG_HOST_KIND_FIXED,
    )?;
    hold(
        old.custody_suite == c.custody_suite && old.network_ula_prefix == c.network_ula_prefix,
        &law::SYSTEM_CONFIG_FIXED_AFTER_CREATION,
    )
}

pub(crate) fn custodial_secret(s: &public::Secret) -> bool {
    s.space_id.is_some() || s.key.0.starts_with("internal.acme.cert.")
}

fn validate_sealed_secret(v: &Secret) -> Result<()> {
    let custodial = custodial_secret(&v.unredacted);
    if v.redacted.value.is_some() {
        return Err(Error::Invalid("plaintext in stored secret"));
    }
    match &v.redacted.sealed {
        Some(SecretSealed::PrimarySealed(s)) if !custodial => {
            positive(s.master_key_version)?;
            hold(
                !s.ciphertext.0.is_empty() && !s.nonce.0.is_empty(),
                &law::NON_EMPTY_BYTES_NOT_EMPTY,
            )
        }
        Some(SecretSealed::CustodialSealed(s)) if custodial => {
            if s.key_id == 0 {
                return Err(Error::Invalid("sealed secret names no custodial key"));
            }
            positive(s.sealed_dek_wrap.keeper_key_version)?;
            hold(
                !s.encrypted_value.0.is_empty()
                    && !s.sealed_dek_wrap.ciphertext.0.is_empty()
                    && !s.sealed_dek_wrap.nonce.0.is_empty(),
                &law::NON_EMPTY_BYTES_NOT_EMPTY,
            )
        }
        _ => Err(Error::Law(&law::SECRET_PROTECTION)),
    }
}

pub(crate) fn validate_file_change<S: PartialEq>(
    name: &FileName,
    space: S,
    previous: Option<S>,
    fixed: &'static Law,
) -> Result<()> {
    let name = &name.0;
    hold(!name.is_empty(), &law::FILE_NAME_NOT_EMPTY)?;
    hold(name.len() <= 255, &law::FILE_NAME_MAX_LENGTH)?;
    hold(name.trim() == name, &law::FILE_NAME_TRIMMED)?;
    hold(name != "." && name != "..", &law::FILE_NAME_NOT_A_DOT_NAME)?;
    hold(
        !name.contains(['/', '\\', '\0']),
        &law::FILE_NAME_NO_SEPARATOR,
    )?;
    hold(previous.is_none_or(|old| old == space), fixed)
}

fn validate_instance_change(i: &Instance, before: Option<&Instance>) -> Result<()> {
    use InstanceTarget::*;
    hold(
        (i.state == Pending) == i.pending_resource.is_some(),
        &law::INSTANCE_PENDING_STATES_ITS_RESOURCE,
    )?;
    hold(
        (i.state == Finalized) == i.ending.is_some(),
        &law::INSTANCE_FINAL_STATES_ITS_ENDING,
    )?;
    let valid = if let Some(old) = before {
        hold(
            (old.node_id, old.instance_ordinal, &old.deployment)
                == (i.node_id, i.instance_ordinal, &i.deployment),
            &law::INSTANCE_FIXED_AFTER_CREATION,
        )?;
        matches!(
            (old.state, i.state),
            // A pending instance can start waiting on a different resource.
            (Pending, Pending | RunServing | RunStandby | Finalized)
                | (RunStandby, RunServing | Terminate | Finalized)
                | (RunServing, RunDraining | Terminate | Finalized)
                | (RunDraining, Terminate | Finalized)
                | (Terminate, Finalized)
        )
    } else {
        matches!(i.state, RunServing | RunStandby | Pending)
    };
    hold(valid, &law::INSTANCE_TARGET_TRANSITIONS)
}

// An instance can finish after its deployment has been deleted.
// Suggested grants on invites do not keep their targets alive.
pub(crate) fn holds_reference(source: u32, target: u32) -> bool {
    source != USER_INVITE && !(target == DEPLOYMENT && source == INSTANCE)
}

/// Run each shared index or cross-series check once for its entire batch.
pub(crate) fn validate_proposal(view: &View<'_>, protect_admin: bool) -> Result<()> {
    let changes = view.operation;
    let indexes = view.laws();
    if changes.affects(&[DEPLOYMENT]) {
        deployment::validate_deployment_claims(view)?;
    }
    if changes.affects(&[INSTANCE]) {
        indexes.deployments.check_serving_ordinals()?;
    }
    if changes.affects(&[
        SPACE,
        NODE,
        NODE_PROFILE,
        NIX_STORE_GENERATION,
        ACME_ISSUANCE,
        INGRESS,
    ]) {
        indexes.names.check_unique()?;
    }
    if changes.affects(&[
        USER,
        USER_KEY,
        AGENT_SIGNING_KEY,
        USER_INVITE_KEY,
        NODE_INVITE_KEY,
        USER_RECOVERY_KEY,
        AGENT_SESSION,
        USER_SESSION,
        SERVICE_ACCOUNT,
        GRANT_TEMPLATE,
        GRANT,
        SPACE_DOMAIN_POLICY,
        NODE_ACCESS_POLICY,
    ]) {
        indexes.access.check_names_and_credentials()?;
    }
    if changes.affects(&[LOG_CHUNK, DEPLOYMENT_METRICS, NODE_METRICS]) {
        indexes.reports.check_sequences()?;
    }
    if changes.affects(&[SECRET, PLAIN_VALUE, VAULT_DIRECTORY]) {
        indexes.files.check_vault_names()?;
    }
    if changes.affects(&[ASSET_CONTENT]) {
        indexes.files.check_content_keys()?;
    }
    if changes.affects(&[ASSET, ASSET_DIRECTORY]) {
        indexes.files.check_asset_names()?;
    }

    for item in &changes.items {
        let (series, id) = (item.header.entity_type, item.header.entity_id);
        let Some(value) = &item.value else {
            if let Some(by) = view
                .referring_to(series, id)
                .find(|(source, _)| holds_reference(*source, series))
            {
                return Err(Error::Referenced { series, id, by });
            }
            continue;
        };
        match value {
            Entity::Ingress(i) => {
                ingress::validate(view, i, item.before.as_ref().map(Ingress::borrow))?
            }
            Entity::Deployment(d) => deployment::validate_deployment(
                view,
                d,
                item.before.as_ref().map(Deployment::borrow),
            )?,
            Entity::Instance(i) => validate_instance(view, i, item.before.is_none())?,
            Entity::Node(n) => validate_node_references(view, n)?,
            Entity::SystemConfig(c) => validate_settings(view, c)?,
            Entity::Secret(v) => {
                if let Some(space) = v.unredacted.space_id {
                    validate_directory(
                        view,
                        VAULT_DIRECTORY,
                        space,
                        v.unredacted.directory_id,
                        &law::SECRET_DIRECTORY_IN_SPACE,
                    )?
                }
            }
            Entity::PlainValue(v) => validate_directory(
                view,
                VAULT_DIRECTORY,
                v.unredacted.space_id,
                v.unredacted.directory_id,
                &law::PLAIN_VALUE_DIRECTORY_IN_SPACE,
            )?,
            Entity::VaultDirectory(v) => validate_directory(
                view,
                VAULT_DIRECTORY,
                v.unredacted.space_id,
                v.unredacted.parent_id,
                &law::VAULT_DIRECTORY_PARENT_IN_SPACE,
            )?,
            Entity::Asset(v) => {
                validate_directory(
                    view,
                    ASSET_DIRECTORY,
                    v.unredacted.space_id,
                    v.unredacted.directory_id,
                    &law::ASSET_DIRECTORY_IN_SPACE,
                )?;
                if matches!(
                    view.require::<AssetContent>(v.unredacted.content_id)?
                        .unredacted
                        .state,
                    AssetContentState::Deleting(_)
                ) {
                    return Err(Error::Denied);
                }
            }
            Entity::AssetDirectory(v) => validate_directory(
                view,
                ASSET_DIRECTORY,
                v.unredacted.space_id,
                v.unredacted.parent_id,
                &law::ASSET_DIRECTORY_PARENT_IN_SPACE,
            )?,
            Entity::AuthzGrantTemplate(t) => {
                validate_references(view, value)?;
                grants::check_dependants(view, t.id)?;
            }
            Entity::UserInvite(i) => {
                let suggested = matches!(&item.before, Some(Entity::UserInvite(old)) if old.unredacted.grants == i.unredacted.grants);
                if !suggested {
                    validate_references(view, value)?;
                    grants::check_invite(view, i)?;
                }
            }
            Entity::AuthzGrant(grant) => {
                grants::check_binding(view, grant)?;
                validate_references(view, value)?;
                if let AuthzGrantUsers::AuthzExactUsers(exact) = &grant.users {
                    hold(
                        exact
                            .users
                            .iter()
                            .all(|&user| indexes.access.approved(user)),
                        &law::AUTHZ_EXACT_USERS_APPROVED,
                    )?;
                }
            }
            Entity::NetworkPolicy(policy) => {
                validate_references(view, value)?;
                let space = |peer: &NetworkPolicyPeer| -> Result<SpaceNumber> {
                    match &peer.target {
                        NetworkPolicyPeerTarget::SpacePeer(s) => Ok(s.space_id),
                        NetworkPolicyPeerTarget::DeploymentPeer(d) => Ok(view
                            .require::<Deployment>(d.deployment_id)?
                            .unredacted
                            .space_id),
                    }
                };
                hold(
                    space(&policy.source)? != space(&policy.destination)?,
                    &law::NETWORK_POLICY_PEERS_IN_DIFFERENT_SPACES,
                )?;
            }
            Entity::NodeAccessPolicy(_)
            | Entity::SpaceDomainPolicy(_)
            | Entity::User(_)
            | Entity::AgentSession(_)
            | Entity::UserSession(_)
            | Entity::UserKey(_)
            | Entity::UserSigningKey(_)
            | Entity::AgentSigningKey(_)
            | Entity::UserInviteKey(_)
            | Entity::NodeInviteKey(_)
            | Entity::UserRecoveryKey(_)
            | Entity::UserRecovery(_)
            | Entity::AgentSessionInvite(_)
            | Entity::InstanceStatus(_)
            | Entity::NodeObservedStatus(_)
            | Entity::NodeReportedStatus(_)
            | Entity::CustodialKey(_)
            | Entity::ControlRecord(_)
            | Entity::CustodianContribution(_)
            | Entity::CustodialKeyRecovery(_)
            | Entity::CustodyAssignment(_)
            | Entity::CustodianPair(_)
            | Entity::SecretKeyslot(_)
            | Entity::LogChunk(_)
            | Entity::DeploymentMetricsChunk(_)
            | Entity::NodeMetricsChunk(_)
            | Entity::AcmeIssuanceAttempt(_) => validate_references(view, value)?,
            Entity::NodeProfile(p) => {
                for (_, node) in view
                    .referring_to(NODE_PROFILE, p.unredacted.id)
                    .filter(|(s, _)| *s == NODE)
                {
                    let n = view.require::<Node>(node)?;
                    hold(
                        n.unredacted.profile_reference().is_none_or(|r| {
                            r.profile_id != p.unredacted.id || r.version.0 == item.header.version
                        }),
                        &law::NODE_PROFILE_REFERENCE_CURRENT,
                    )?;
                }
            }
            Entity::Space(_)
            | Entity::NixStoreGeneration(_)
            | Entity::ServiceAccount(_)
            | Entity::RootKey(_)
            | Entity::NodeInvite(_)
            | Entity::AssetContent(_)
            | Entity::InstanceSession(_) => {}
        }
    }
    if protect_admin {
        hold(grants::has_admin(view)?, &law::ACCESS_ADMIN_REMAINS)?;
    }
    if changes.affects(&[NODE_ACCESS_POLICY]) {
        view.check_placements()?;
    }
    if changes.affects(&[SPACE_DOMAIN_POLICY]) {
        view.check_domains()?;
    }
    if changes.items.iter().any(|item| {
        item.value.is_none() && matches!(item.header.entity_type, SECRET | PLAIN_VALUE | ASSET)
    }) {
        validate_pinned_files(view)?;
    }
    Ok(())
}

fn require_live(view: &View<'_>, series: u32, id: u64) -> Result<()> {
    if !view.exists(series, id) {
        return Err(Error::Missing { series, id });
    }
    Ok(())
}

/// The proposal checks see new versions, so a guessed ID would otherwise
/// satisfy them too. Only EntityWrites forbids references to its own creates.
pub(crate) fn validate_entity_write_references(delta: &crate::delta::Delta) -> Result<()> {
    if delta.next.is_empty() {
        return Ok(());
    }
    for value in delta.items.iter().filter_map(|item| item.value.as_ref()) {
        let mut missing = None;
        references::references(value, |(series, id)| {
            if let Some(&pos) = delta.last.get(&(series, id))
                && delta.items[pos].header.kind == datamodel::block::MutationKind::Create
            {
                missing = Some(Error::Missing { series, id });
            }
        });
        if let Some(error) = missing {
            return Err(error);
        }
    }
    Ok(())
}

fn validate_references(view: &View<'_>, value: &Entity) -> Result<()> {
    let mut missing = None;
    references::references(value, |(series, id)| {
        if !view.exists(series, id) {
            missing = Some(Error::Missing { series, id });
        }
    });
    match missing {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn validate_node_references(view: &View<'_>, n: &Node) -> Result<()> {
    hold(
        !matches!(
            n.unredacted.status,
            NodeLifecycleStatus::MemberDraining | NodeLifecycleStatus::MemberEvicted
        ) || !primary(view, n.unredacted.id)?,
        &law::NODE_PRIMARY_NOT_DRAINED,
    )?;
    if matches!(
        n.unredacted.status,
        NodeLifecycleStatus::EnrollmentRequested
            | NodeLifecycleStatus::MemberActive
            | NodeLifecycleStatus::MemberDraining
    ) && !view
        .laws()
        .underlay_fits(&n.unredacted.reported.underlay_address)
    {
        return Err(Error::Invalid(
            "node underlay address family differs from members",
        ));
    }
    if let Some(r) = n.unredacted.profile_reference() {
        require_live(view, NODE_PROFILE, r.profile_id)?;
        hold(
            view.current_version::<NodeProfile>(r.profile_id)? == Some(r.version.0),
            &law::NODE_PROFILE_REFERENCE_CURRENT,
        )?;
    }
    if let Some(id) = n.unredacted.invite {
        require_live(view, NODE_INVITE, id)?;
    }
    use NodeLifecycleStatus::*;
    if !matches!(n.unredacted.status, MemberActive | MemberDraining)
        && let Some(by) = view
            .referring_to(NODE, n.unredacted.id)
            .find(|(s, _)| *s == DEPLOYMENT)
    {
        return Err(Error::Referenced {
            series: NODE,
            id: n.unredacted.id,
            by,
        });
    }
    Ok(())
}

fn validate_instance(view: &View<'_>, i: &Instance, creating: bool) -> Result<()> {
    let r = &i.deployment;
    require_live(view, NODE, i.node_id)?;
    // Existing instances can finish after their deployment was deleted.
    if creating {
        require_live(view, DEPLOYMENT, r.deployment_id)?;
    }
    let d = view.pinned::<Deployment>(r.deployment_id, r.version.0)?;
    if deployments::node(&d) != i.node_id {
        return Err(Error::Invalid("instance on wrong node"));
    }
    Ok(())
}

fn validate_settings(view: &View<'_>, c: &SystemConfig) -> Result<()> {
    let s = &c.unredacted.settings;
    if s.retention != RetentionPolicy::forever() {
        return Err(Error::Invalid("history retention must be forever"));
    }
    let mut refs = vec![];
    references::settings(c, |s, id, v| refs.push((s, id, v)));
    for (s, id, v) in refs {
        require_live(view, s, id)?;
        let space = pinned_space(view, s, id, v)?;
        hold(
            s != SECRET || space.is_none(),
            &law::SYSTEM_CONFIG_PRIMARY_CREDENTIALS,
        )?;
    }
    flag(view, &s.auth.require_passkey)?;
    let public::ClusterSettingsHost::SelfHosted(host) = &s.host else {
        return Ok(());
    };
    let private::ClusterSettingsHost::SelfHosted(hidden) = &c.redacted.settings.host else {
        return Err(Error::Malformed);
    };
    flag(view, &hidden.keep_local_copy)?;
    let held = listeners(s);
    for address in &held {
        port(address.port)?;
        if let Some(IpAddr::V6(ip)) = address.ip() {
            hold(
                ip.to_ipv4_mapped().is_none(),
                &law::LISTEN_ADDRESS_NOT_IPV4_MAPPED,
            )?;
            hold(
                !ip.is_unicast_link_local(),
                &law::LISTEN_ADDRESS_NOT_LINK_LOCAL,
            )?;
        }
    }
    hold(
        !host.public.listen.overlaps(&host.cluster.listen),
        &law::SYSTEM_CONFIG_LISTENERS_DISJOINT,
    )?;
    for (node, _, id) in view.laws().deployments.placements() {
        if primary(view, node)? {
            deployment::validate_listeners(&view.require::<Deployment>(id)?, &held)?;
            for ingress in view.laws().ingresses_for(id) {
                ingress::validate_listeners(&view.require::<Ingress>(ingress)?, &held)?;
            }
        }
    }
    Ok(())
}

fn flag(view: &View<'_>, setting: &BoolSetting) -> Result<bool> {
    match &setting.value {
        BoolSettingValue::Bool(v) => Ok(*v),
        BoolSettingValue::PlainValueRef(r) => view
            .pinned::<PlainValue>(r.plain_value_id, r.version.0)?
            .redacted
            .value
            .parse()
            .map_err(|_| Error::Law(&law::BOOL_SETTING_REFERENCED_VALUE_IS_BOOL)),
    }
}

fn primary(view: &View<'_>, node: u64) -> Result<bool> {
    if let Some(record) = view.latest::<ControlRecord>(view.open.epoch)? {
        return Ok(crate::control::members(&record.statement).any(|m| m.node_id == node));
    }
    Ok(view
        .open
        .engine
        .scheduler
        .as_ref()
        .is_some_and(|s| s.primary == node))
}

fn listeners(s: &public::ClusterSettings) -> Vec<&ListenAddress> {
    match &s.host {
        public::ClusterSettingsHost::ManagedHost(_) => vec![],
        public::ClusterSettingsHost::SelfHosted(h) => {
            vec![&h.public.listen, &h.cluster.listen]
        }
    }
}

fn validate_directory(
    view: &View<'_>,
    directory: u32,
    space: SpaceNumber,
    mut parent: Option<u64>,
    mut in_space: &'static Law,
) -> Result<()> {
    require_live(view, SPACE, space.0)?;
    let (cycle, above) = match directory {
        VAULT_DIRECTORY => (
            &law::VAULT_DIRECTORY_NO_PARENT_CYCLE,
            &law::VAULT_DIRECTORY_PARENT_IN_SPACE,
        ),
        _ => (
            &law::ASSET_DIRECTORY_NO_PARENT_CYCLE,
            &law::ASSET_DIRECTORY_PARENT_IN_SPACE,
        ),
    };
    let mut seen = HashSet::new();
    while let Some(p) = parent {
        hold(seen.insert(p), cycle)?;
        let (owner, next) = view.directory(directory, p).ok_or(Error::Missing {
            series: directory,
            id: p,
        })?;
        hold(owner == space, in_space)?;
        in_space = above;
        parent = next;
    }
    Ok(())
}

/// None for a system secret.
fn pinned_space(view: &View<'_>, s: u32, id: u64, v: PositiveU32) -> Result<Option<SpaceNumber>> {
    Ok(match s {
        SECRET => {
            let secret = view.pinned::<Secret>(id, v.0)?;
            if crate::permissions::internal_secret(&secret) {
                return Err(Error::Denied);
            }
            secret.unredacted.space_id
        }
        PLAIN_VALUE => Some(view.pinned::<PlainValue>(id, v.0)?.unredacted.space_id),
        ASSET => Some(view.pinned::<Asset>(id, v.0)?.unredacted.space_id),
        _ => unreachable!(),
    })
}

// Running instances can still need files released by the current deployment.
fn validate_pinned_files(view: &View<'_>) -> Result<()> {
    let changes = view.operation;
    for (id, version) in view.pins() {
        let d = view.pinned::<Deployment>(id, version.0)?;
        let mut held = None;
        deployments::pins(&d.unredacted.dependencies, |s, i, _| {
            if let Some(&pos) = changes.last.get(&(s, i))
                && changes.items[pos].value.is_none()
            {
                held = Some((s, i));
            }
        });
        if let Some((series, held)) = held {
            return Err(Error::Referenced {
                series,
                id: held,
                by: (DEPLOYMENT, id),
            });
        }
    }
    Ok(())
}

//! The first pass uses only the mutation and its predecessor. The second
//! runs after every index has staged the complete proposed operation.
use crate::{
    EntityRecord, EntityView, Error, Result, Rule, View, delta::Item, deployments, hold, law,
    policies, references, series::*,
};
use datamodel::entities::core::*;
use datamodel::entities::reported::{
    AgentSession, AgentSessionStatus, UserSession, UserSessionStatus,
};
use datamodel::laws::Law;
use datamodel::partitions::unredacted as public;
use datamodel::views::{Items, core::*, redacted as hidden, reported::*, unredacted as visible};
use std::collections::HashSet;
use std::net::IpAddr;

use crate::permissions::grants;
pub(crate) mod deployment;
mod enrollment;
pub(crate) mod ingress;
pub(crate) use enrollment::{
    reported_form, reported_form_view, validate_enrollment, validate_enrollment_view,
    visible_enrollment,
};

pub(crate) fn validate_change(item: &Item) -> Result<()> {
    let before = item.before.as_ref();
    let Some(value) = &item.value else {
        return validate_delete(item.header.entity_type, item.header.entity_id, before);
    };
    if item.header.kind == datamodel::block::MutationKind::Create
        && let EntityView::Deployment(d) = value
    {
        hold(
            d.unredacted().volume_id().is_none(),
            &law::DEPLOYMENT_VOLUME_FROM_MOVE,
        )?;
    }
    validate_value(value, before)
}

pub(crate) fn validate_value(value: &EntityView, before: Option<&EntityView>) -> Result<()> {
    value.check_structure().map_err(|_| Error::Malformed)?;
    // Repeating a reset advances its version even for identical data.
    if before.is_some_and(|b| b.series() == value.series() && b.as_bytes() == value.as_bytes())
        && !matches!(value, EntityView::NixStoreGeneration(_))
    {
        return Err(Error::Rule(Rule::Unchanged));
    }
    match value {
        EntityView::Ingress(i) => ingress::change(i, before.map(Ingress::viewed))?,
        EntityView::Deployment(d) => {
            deployment::validate_deployment_change(d, before.map(Deployment::viewed))?
        }
        EntityView::Instance(i) => validate_instance_change(i, before.map(Instance::viewed))?,
        EntityView::Node(n) => validate_node(n)?,
        EntityView::AcmeIssuanceAttempt(a) => {
            validate_attempt(a, before.map(AcmeIssuanceAttempt::viewed))?
        }
        EntityView::NodeAccessPolicy(p) => policies::node(p, before.map(NodeAccessPolicy::viewed))?,
        EntityView::SpaceDomainPolicy(p) => policies::domain(p)?,
        EntityView::Space(s) => validate_space(s, before.is_some())?,
        EntityView::NodeProfile(p) => validate_profile(p)?,
        EntityView::NixStoreGeneration(r) => {
            hold(!r.repo().is_empty(), &law::NON_EMPTY_STRING_NOT_EMPTY)?;
            hold(
                r.repo().len() <= 512,
                &law::NIX_STORE_GENERATION_REPO_MAX_LENGTH,
            )?;
            hold(
                before.is_none_or(|v| NixStoreGeneration::viewed(v).repo() == r.repo()),
                &law::NIX_STORE_GENERATION_FIXED_AFTER_CREATION,
            )?;
        }
        EntityView::ServiceAccount(a) => label(a.name())?,
        EntityView::SystemConfig(c) => validate_config_change_view(
            &c.unredacted(),
            before
                .map(|b| SystemConfig::viewed(b).unredacted())
                .as_ref(),
        )?,
        EntityView::Secret(v) => {
            validate_sealed_secret(v)?;
            hold(
                v.unredacted().space_id().is_some() || v.unredacted().directory_id().is_none(),
                &law::SECRET_SYSTEM_SECRET_HAS_NO_DIRECTORY,
            )?;
            validate_file_change(
                v.unredacted().key(),
                v.unredacted().space_id(),
                before.map(|v| Secret::viewed(v).unredacted().space_id()),
                &law::SECRET_FIXED_AFTER_CREATION,
            )?;
        }
        EntityView::PlainValue(v) => validate_file_change(
            v.redacted().key(),
            v.unredacted().space_id(),
            before.map(|v| PlainValue::viewed(v).unredacted().space_id()),
            &law::PLAIN_VALUE_FIXED_AFTER_CREATION,
        )?,
        EntityView::AssetContent(v) => {
            crate::assets::validate(v, before.map(AssetContent::viewed))?
        }
        EntityView::Asset(v) => validate_file_change(
            v.redacted().key(),
            v.unredacted().space_id(),
            before.map(|v| Asset::viewed(v).unredacted().space_id()),
            &law::ASSET_FIXED_AFTER_CREATION,
        )?,
        EntityView::VaultDirectory(v) => validate_file_change(
            v.redacted().key(),
            v.unredacted().space_id(),
            before.map(|v| VaultDirectory::viewed(v).unredacted().space_id()),
            &law::VAULT_DIRECTORY_FIXED_AFTER_CREATION,
        )?,
        EntityView::AssetDirectory(v) => validate_file_change(
            v.redacted().key(),
            v.unredacted().space_id(),
            before.map(|v| AssetDirectory::viewed(v).unredacted().space_id()),
            &law::ASSET_DIRECTORY_FIXED_AFTER_CREATION,
        )?,
        EntityView::AuthzGrant(g) => grants::grant(g)?,
        EntityView::AuthzGrantTemplate(t) => grants::template(t)?,
        EntityView::NetworkPolicy(p) => {
            for m in p.ports() {
                port(m.range().start())?;
                port(m.range().end())?;
                hold(
                    m.range().start() <= m.range().end(),
                    &law::PORT_RANGE_ORDERED,
                )?;
            }
        }
        EntityView::InstanceStatus(s) => {
            preparer(s.redacted().preparer().as_ref())?;
            if let Some(r) = s.redacted().runner() {
                run(r.running_pid(), r.running_artifact(), r.devices())?;
            }
        }
        EntityView::NodeReportedStatus(s) => validate_node_status(&s.redacted())?,
        EntityView::User(u) => validate_user(u, before.map(User::viewed))?,
        EntityView::UserKey(k) => {
            match k.material() {
                UserKeyMaterialView::WebAuthnKey(w) => {
                    hold(
                        !w.credential_id().is_empty() && !w.public_key().is_empty(),
                        &law::NON_EMPTY_BYTES_NOT_EMPTY,
                    )?;
                    if w.public_key().len() != 65 || w.public_key()[0] != 4 {
                        return Err(Error::Invalid("passkey public key is not a point"));
                    }
                }
                UserKeyMaterialView::ExternalSigningKey(w) if w.public_key() == [0; 32] => {
                    return Err(Error::Invalid("zero public key"));
                }
                UserKeyMaterialView::P256SigningKey(w) if w.public_key()[0] != 4 => {
                    return Err(Error::Invalid("expected an uncompressed P-256 point"));
                }
                UserKeyMaterialView::P256SigningKey(_)
                | UserKeyMaterialView::ExternalSigningKey(_) => {}
            }
            match before.map(UserKey::viewed) {
                None if k.status() == UserKeyStatus::Revoked => {
                    return Err(Error::Invalid("new key is revoked"));
                }
                None => {}
                Some(old) => {
                    hold(
                        old.user_id() == k.user_id()
                            && old.material() == k.material()
                            && old.label() == k.label(),
                        &law::USER_KEY_BINDING,
                    )?;
                    hold(
                        old.status() == UserKeyStatus::Active
                            && k.status() == UserKeyStatus::Revoked,
                        &law::USER_KEY_REVOKE_ONCE,
                    )?;
                }
            }
        }
        EntityView::UserSigningKey(k) => {
            if k.public_key() == [0; 32] {
                return Err(Error::Invalid("zero public key"));
            }
            hold(
                (1..=datamodel::authority::MAX_USER_KEY_LIFETIME).contains(&k.lifetime()),
                &law::USER_SIGNING_KEY_LIFETIME_BOUND,
            )?;
            match before.map(UserSigningKey::viewed) {
                None if k.status() == UserSigningKeyStatus::Revoked => {
                    return Err(Error::Invalid("new key is revoked"));
                }
                None => {}
                Some(old) => {
                    hold(
                        old.user_id() == k.user_id()
                            && old.user_key_id() == k.user_key_id()
                            && old.lifetime() == k.lifetime()
                            && old.public_key() == k.public_key(),
                        &law::USER_SIGNING_KEY_BINDING,
                    )?;
                    hold(
                        old.status() == UserSigningKeyStatus::Active
                            && k.status() == UserSigningKeyStatus::Revoked,
                        &law::USER_SIGNING_KEY_REVOKE_ONCE,
                    )?;
                }
            }
        }
        EntityView::AgentSessionInviteKey(k) => {
            hold(
                before.is_none(),
                &law::AGENT_SESSION_INVITE_KEY_IMMUTABLE_KEY,
            )?;
            link_key(&k.public_key())?;
        }
        EntityView::NodeInviteKey(k) => {
            hold(before.is_none(), &law::NODE_INVITE_KEY_IMMUTABLE_KEY)?;
            link_key(&k.public_key())?;
        }
        EntityView::UserInviteKey(k) => {
            hold(before.is_none(), &law::USER_INVITE_KEY_IMMUTABLE_KEY)?;
            link_key(&k.public_key())?;
        }
        EntityView::UserRecoveryKey(k) => {
            hold(before.is_none(), &law::USER_RECOVERY_KEY_IMMUTABLE_KEY)?;
            link_key(&k.public_key())?;
        }
        EntityView::AgentSigningKey(k) => {
            if k.public_key() == [0; 32] {
                return Err(Error::Invalid("zero public key"));
            }
            hold(
                (1..=datamodel::authority::MAX_AGENT_LIFETIME).contains(&k.lifetime()),
                &law::AGENT_SIGNING_KEY_LIFETIME_BOUND,
            )?;
            if k.user_id() == 0 {
                return Err(Error::Invalid("signing key names no user"));
            }
            match before.map(AgentSigningKey::viewed) {
                None => hold(
                    k.status() == AgentSigningKeyStatus::AwaitingCollection,
                    &law::AGENT_SIGNING_KEY_PENDING,
                )?,
                Some(old) => {
                    hold(
                        old.user_key_id() == k.user_key_id()
                            && old.public_key() == k.public_key()
                            && old.lifetime() == k.lifetime()
                            && old.user_id() == k.user_id(),
                        &law::AGENT_SIGNING_KEY_BINDING,
                    )?;
                    use AgentSigningKeyStatus::*;
                    hold(
                        matches!(
                            (old.status(), k.status()),
                            (AwaitingCollection, Active | Revoked) | (Active, Revoked)
                        ),
                        &law::AGENT_SIGNING_KEY_TRANSITION,
                    )?;
                }
            }
        }
        EntityView::GuardKey(k) => {
            positive(k.version())?;
            match before.map(GuardKey::viewed) {
                // No version is deleted, so the versions follow the IDs.
                None => hold(
                    u64::from(k.version().0) == k.id() && k.commitment().is_some() == (k.id() == 1),
                    &law::GUARD_KEY_NEXT_VERSION,
                )?,
                Some(old) => {
                    hold(old.version() == k.version(), &law::GUARD_KEY_FIXED_VERSION)?;
                    hold(
                        old.commitment().is_none() && k.commitment().is_some(),
                        &law::GUARD_KEY_ESTABLISHED_ONCE,
                    )?;
                }
            }
        }
        EntityView::GuardKeyRecovery(_) => {
            hold(before.is_none(), &law::GUARD_KEY_RECOVERY_NEVER_UPDATED)?;
        }
        EntityView::CustodialKeyRecovery(_) => {
            hold(before.is_none(), &law::CUSTODIAL_KEY_RECOVERY_NEVER_UPDATED)?;
        }
        EntityView::CustodialKey(k) => {
            if let Some(old) = before.map(CustodialKey::viewed) {
                hold(
                    old.scope() == k.scope() && old.epoch() == k.epoch(),
                    &law::CUSTODIAL_KEY_FIXED_SCOPE,
                )?;
                hold(
                    old.as_ref().public_key().is_none() && k.as_ref().public_key().is_some(),
                    &law::CUSTODIAL_KEY_ESTABLISH_ONCE,
                )?;
            } else {
                hold(
                    k.as_ref().public_key().is_none(),
                    &law::CUSTODIAL_KEY_PENDING_ON_CREATE,
                )?;
            }
            positive_u64(k.epoch())?;
        }
        EntityView::CustodianPair(p) => {
            hold(before.is_none(), &law::CUSTODIAN_PAIR_NEVER_UPDATED)?;
            hold(
                p.leader_proof().second_response().is_some()
                    && p.custodian_proof().second_response().is_some(),
                &law::CUSTODIAN_PAIR_TWO_COORDINATES,
            )?;
        }
        EntityView::ControlWrite(_) | EntityView::CustodianContribution(_) => {}
        EntityView::UserSession(v) => {
            hold(
                (1..=datamodel::authority::MAX_USER_SESSION_LIFETIME)
                    .contains(&v.unredacted().lifetime()),
                &law::REPORTED_USER_SESSION_LIFETIME_BOUND,
            )?;
            let previous = before.map(UserSession::viewed);
            hold(
                matches!(
                    (
                        previous.map(|s| s.unredacted().status()),
                        v.unredacted().status()
                    ),
                    (None, UserSessionStatus::Active)
                        | (Some(UserSessionStatus::Active), UserSessionStatus::Revoked)
                ),
                &law::REPORTED_USER_SESSION_STATUS_TRANSITIONS,
            )?;
            if let Some(old) = previous {
                hold(
                    old.with_unredacted(|e| e.status(UserSessionStatus::Revoked))? == *v,
                    &law::REPORTED_USER_SESSION_FIXED_AFTER_CREATION,
                )?;
            }
            hold(
                !v.unredacted().session_id().is_empty(),
                &law::NON_EMPTY_STRING_NOT_EMPTY,
            )?;
            hold(
                v.redacted().token_hash().is_none_or(|h| !h.is_empty()),
                &law::NON_EMPTY_BYTES_NOT_EMPTY,
            )?;
        }
        EntityView::AgentSession(v) => {
            use AgentSessionStatus::*;
            let (stated, hidden) = (v.unredacted(), v.redacted());
            let previous = before.map(AgentSession::viewed);
            hold(
                matches!(
                    (previous.map(|s| s.unredacted().status()), stated.status()),
                    (None, Pending | Active)
                        | (Some(Pending), Approved | Rejected)
                        | (Some(Approved), Active | Revoked)
                        | (Some(Active), Revoked)
                ),
                &law::REPORTED_AGENT_SESSION_STATUS_TRANSITIONS,
            )?;
            if let Some(t) = stated.token() {
                hold(
                    (1..=datamodel::authority::MAX_AGENT_LIFETIME).contains(&t.lifetime()),
                    &law::REPORTED_AGENT_SESSION_TOKEN_LIFETIME,
                )?;
                if previous.is_none()
                    && !hidden
                        .token()
                        .and_then(|token| token.hash())
                        .is_some_and(|hash| hash.len() == 32)
                {
                    return Err(Error::Invalid("invalid agent token hash"));
                }
            }
            hold(
                stated.status() != Active || stated.token().is_some(),
                &law::REPORTED_AGENT_SESSION_ACTIVE_HAS_TOKEN,
            )?;
            if let Some(old) = previous {
                hold(
                    old.unredacted().token() == stated.token()
                        && old.redacted().token() == hidden.token(),
                    &law::REPORTED_AGENT_SESSION_TOKEN_MINTED_ONCE,
                )?;
                hold(
                    (old.unredacted().signing_key_id() == stated.signing_key_id()
                        || (old.unredacted().status() == Pending
                            && stated.status() == Approved
                            && old.unredacted().signing_key_id().is_none()
                            && stated.requested_signing_key().is_some()))
                        && old.unredacted().session_id() == stated.session_id()
                        && old.unredacted().user_id() == stated.user_id()
                        && old.unredacted().invite() == stated.invite()
                        && old.unredacted().requested_signing_key()
                            == stated.requested_signing_key()
                        && old.redacted().requesting_address() == hidden.requesting_address()
                        && old.redacted().approval_code() == hidden.approval_code(),
                    &law::REPORTED_AGENT_SESSION_FIXED_AFTER_CREATION,
                )?;
            }
            hold(
                !stated.session_id().is_empty()
                    && hidden.approval_code().is_none_or(|c| !c.is_empty())
                    && stated.token().is_none_or(|t| !t.prefix().is_empty()),
                &law::NON_EMPTY_STRING_NOT_EMPTY,
            )?;
            hold(
                hidden
                    .token()
                    .and_then(|t| t.hash())
                    .is_none_or(|h| !h.is_empty()),
                &law::NON_EMPTY_BYTES_NOT_EMPTY,
            )?;
        }
        // No additional value or transition checks implemented for these series.
        EntityView::NodeObservedStatus(_)
        | EntityView::LogChunk(_)
        | EntityView::DeploymentMetricsChunk(_)
        | EntityView::NodeMetricsChunk(_)
        | EntityView::UserInvite(_)
        | EntityView::UserRecovery(_)
        | EntityView::NodeInvite(_)
        | EntityView::InstanceSession(_)
        | EntityView::AgentSessionInvite(_) => {}
    }
    Ok(())
}

fn validate_attempt(
    a: &AcmeIssuanceAttemptView,
    previous: Option<&AcmeIssuanceAttemptView>,
) -> Result<()> {
    use AcmeIssuanceState::*;
    positive(a.attempt())?;
    if let Some(c) = a.challenge() {
        hold(
            (1..=256).contains(&c.token().len()) && base64url(c.token()),
            &law::ACME_TOKEN_FORM,
        )?;
        hold(
            c.key_authorization().split_once('.').is_some_and(|(t, k)| {
                (1..=256).contains(&t.len()) && base64url(t) && k.len() == 43 && base64url(k)
            }),
            &law::ACME_KEY_AUTHORIZATION_FORM,
        )?;
    }
    hold(
        a.certificate()
            .is_none_or(|c| c.certificate_chain().len() <= 65536),
        &law::ACME_ISSUED_CERTIFICATE_CERTIFICATE_CHAIN_MAX,
    )?;
    hold(
        a.answering_nodes().contains(&a.initiator()),
        &law::ACME_ISSUANCE_ATTEMPT_INITIATOR_ANSWERS,
    )?;
    hold(
        !matches!(a.state(), ChallengePosted | ChallengeReady) || a.challenge().is_some(),
        &law::ACME_ISSUANCE_ATTEMPT_CHALLENGE_WHEN_POSTED,
    )?;
    hold(
        (a.state() == Issued) == a.certificate().is_some(),
        &law::ACME_ISSUANCE_ATTEMPT_CERTIFICATE_WHEN_ISSUED,
    )?;
    hold(
        (a.state() == Failed) == a.failure().is_some(),
        &law::ACME_ISSUANCE_ATTEMPT_FAILURE_WHEN_FAILED,
    )?;
    let Some(old) = previous else {
        return hold(
            a.state() == Requested,
            &law::ACME_ISSUANCE_STATE_TRANSITIONS,
        );
    };
    hold(
        old.hostname() == a.hostname()
            && old.initiator() == a.initiator()
            && old.method() == a.method()
            && old.attempt() == a.attempt()
            && old.answering_nodes() == a.answering_nodes(),
        &law::ACME_ISSUANCE_ATTEMPT_FIXED_AFTER_CREATION,
    )?;
    hold(
        matches!(
            (old.state(), a.state()),
            (Requested, ChallengePosted | Issued | Failed)
                | (ChallengePosted, ChallengePosted | ChallengeReady | Failed)
                | (ChallengeReady, Issued | Failed)
        ),
        &law::ACME_ISSUANCE_STATE_TRANSITIONS,
    )
}

pub(crate) fn validate_delete(series: u32, id: u64, before: Option<&EntityView>) -> Result<()> {
    Err(Error::Law(match series {
        GUARD_KEY => &law::GUARD_KEY_RETAINED,
        CONTROL_WRITE => &law::CONTROL_WRITE_RETAINED,
        USER_SESSION => &law::REPORTED_USER_SESSION_NEVER_DELETED,
        AGENT_SESSION => &law::REPORTED_AGENT_SESSION_NEVER_DELETED,
        USER_INVITE => &law::USER_INVITE_NEVER_DELETED,
        USER_RECOVERY => &law::USER_RECOVERY_NEVER_DELETED,
        NODE_INVITE => &law::NODE_INVITE_NEVER_DELETED,
        AGENT_INVITE => &law::AGENT_SESSION_INVITE_NEVER_DELETED,
        USER_KEY => &law::USER_KEY_PERMANENT,
        USER_SIGNING_KEY => &law::USER_SIGNING_KEY_PERMANENT,
        AGENT_SIGNING_KEY => &law::AGENT_SIGNING_KEY_PERMANENT,
        USER_INVITE_KEY => &law::USER_INVITE_KEY_PERMANENT,
        NODE_INVITE_KEY => &law::NODE_INVITE_KEY_PERMANENT,
        AGENT_INVITE_KEY => &law::AGENT_SESSION_INVITE_KEY_PERMANENT,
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
            Some(EntityView::Deployment(d)) if d.unredacted().scheduling().running() => {
                &law::DEPLOYMENT_DELETE_NEEDS_STOPPED
            }
            Some(EntityView::NodeAccessPolicy(p)) if p.builtin() != NodeAccessBuiltin::None => {
                &law::NODE_ACCESS_POLICY_BUILTIN_UNDELETABLE
            }
            _ => return Ok(()),
        },
    }))
}

fn label(name: &str) -> Result<()> {
    hold(!name.is_empty(), &law::LABEL_NOT_EMPTY)?;
    hold(name.trim() == name, &law::LABEL_TRIMMED)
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

fn account_name(name: &str) -> bool {
    let name = name.as_bytes();
    !name.is_empty()
        && name.len() <= 32
        && matches!(name[0], b'a'..=b'z' | b'_')
        && name
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

fn account_names(
    users: Items<'_, NonEmptyString>,
    account: &'static Law,
    unique: &'static Law,
) -> Result<()> {
    hold(users.iter().all(account_name), account)?;
    hold(distinct(&users.collect::<Vec<_>>()), unique)
}

fn word(text: &str, max: usize, marks: &[u8]) -> bool {
    let text = text.as_bytes();
    !text.is_empty()
        && text.len() <= max
        && text[0].is_ascii_alphanumeric()
        && text
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || marks.contains(b))
}

fn base64url(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn software_version(version: &str) -> Result<()> {
    hold(word(version, 64, b"+._:~-"), &law::SOFTWARE_VERSION_FORM)
}

fn image_reference(reference: Option<&str>) -> Result<()> {
    let Some(reference) = reference else {
        return Ok(());
    };
    hold(reference.len() <= 512, &law::IMAGE_REFERENCE_MAX_LENGTH)?;
    hold(
        word(reference, 512, b"_./:@+-"),
        &law::IMAGE_REFERENCE_CHARACTERS,
    )
}

fn device_id(id: &str) -> Result<()> {
    hold(word(id, 64, b"_.:-"), &law::DEVICE_ID_FORM)
}

fn device_model(model: &str) -> Result<()> {
    let text = model.as_bytes();
    hold(
        (1..=64).contains(&text.len())
            && text.iter().all(|b| matches!(b, b' '..=b'~'))
            && text[0] != b' '
            && text[text.len() - 1] != b' ',
        &law::DEVICE_MODEL_FORM,
    )
}

fn preparer(status: Option<&PreparerStatusView<&[u8]>>) -> Result<()> {
    image_reference(status.and_then(|p| p.artifact()))
}

fn run(
    pid: Option<PositiveU32>,
    artifact: Option<&str>,
    devices: Items<'_, DeviceId>,
) -> Result<()> {
    if let Some(pid) = pid {
        positive(pid)?;
    }
    image_reference(artifact)?;
    devices.iter().try_for_each(device_id)?;
    hold(
        devices.len() <= 64,
        &law::REPORTED_RUNNER_STATUS_DEVICES_MAX,
    )
}

fn validate_node_status(s: &hidden::NodeReportedStatusView<&[u8]>) -> Result<()> {
    hold(
        s.missing_accounts().all(account_name),
        &law::ACCOUNT_NAME_POSIX_NAME,
    )?;
    hold(
        s.missing_accounts()
            .zip(s.missing_accounts().skip(1))
            .all(|(a, b)| a < b),
        &law::REPORTED_NODE_REPORTED_STATUS_MISSING_ACCOUNTS_SORTED_UNIQUE,
    )?;
    hold(
        s.missing_accounts().len() <= 256,
        &law::REPORTED_NODE_REPORTED_STATUS_MISSING_ACCOUNTS_MAX,
    )?;
    if let Some(proxy) = s.proxy() {
        software_version(proxy.version())?;
        preparer(proxy.preparer().as_ref())?;
        if let Some(r) = proxy.runner() {
            run(r.running_pid(), r.running_artifact(), r.devices())?;
        }
    }
    [
        s.runtime_versions().containerd(),
        s.runtime_versions().runc(),
        s.nvidia_driver_version(),
        s.nvidia_container_toolkit_version(),
    ]
    .into_iter()
    .flatten()
    .try_for_each(software_version)
}

fn validate_profile(p: &NodeProfileView) -> Result<()> {
    label(p.redacted().name())?;
    profile_sections(p.redacted().ssh().as_ref(), p.redacted().sudo().as_ref())
}

fn profile_sections(
    ssh: Option<&SshServerView<&[u8]>>,
    sudo: Option<&SudoView<&[u8]>>,
) -> Result<()> {
    if let Some(ssh) = ssh {
        hold(
            ssh.mode() != SshKeysMode::Exact
                || ssh.password_authentication()
                || !ssh.access().is_empty(),
            &law::SSH_SERVER_EXACT_NEEDS_A_WAY_IN,
        )?;
        for access in ssh.access() {
            hold(!access.users().is_empty(), &law::SSH_ACCESS_HAS_A_USER)?;
            hold(
                !access.authorized_keys().is_empty(),
                &law::SSH_ACCESS_HAS_A_KEY,
            )?;
            account_names(
                access.users(),
                &law::SSH_ACCESS_USER_IS_AN_ACCOUNT_NAME,
                &law::SSH_ACCESS_USERS_UNIQUE,
            )?;
            let mut keys = vec![];
            for k in access.authorized_keys() {
                hold(!k.key().is_empty(), &law::NON_EMPTY_STRING_NOT_EMPTY)?;
                hold(
                    !k.key()
                        .chars()
                        .chain(k.comment().chars())
                        .any(char::is_control),
                    &law::SSH_ACCESS_KEYS_ONE_LINE,
                )?;
                let mut fields = k.key().split([' ', '\t']).filter(|f| !f.is_empty());
                keys.push((fields.next(), fields.next()));
            }
            hold(distinct(&keys), &law::SSH_ACCESS_KEYS_UNIQUE)?;
        }
    }
    if let Some(sudo) = sudo {
        account_names(
            sudo.passwordless_users(),
            &law::SUDO_USER_IS_AN_ACCOUNT_NAME,
            &law::SUDO_USERS_UNIQUE,
        )?;
    }
    Ok(())
}

fn validate_user(u: &UserView, before: Option<&UserView>) -> Result<()> {
    hold(
        [u.redacted().name(), u.redacted().email()]
            .into_iter()
            .flatten()
            .all(|v| !v.is_empty()),
        &law::NON_EMPTY_STRING_NOT_EMPTY,
    )?;
    let Some(old) = before else { return Ok(()) };
    hold(
        old.redacted().web_authn_id() == u.redacted().web_authn_id(),
        &law::USER_FIXED_AFTER_CREATION,
    )
}

fn validate_space(space: &SpaceView, update: bool) -> Result<()> {
    hold(
        !update || space.id().0 >= 2,
        &law::SPACE_BUILTIN_SPACE_NOT_UPDATED,
    )?;
    hold(space.id().0 <= 65535, &law::SPACE_NUMBER_FITS_16_BITS)?;
    label(space.name())
}

fn validate_node(n: &NodeView) -> Result<()> {
    if let Some(m) = n.redacted().reported().key_material() {
        if n.unredacted().status() == NodeLifecycleStatus::EnrollmentRequested {
            return Err(Error::Invalid("key inventory before membership"));
        }
        hold(
            [
                m.guard_keys(),
                m.private_keys(),
                m.leader_shares(),
                m.custodian_shares(),
            ]
            .iter()
            .all(|ids| ids.iter().zip(ids.iter().skip(1)).all(|(a, b)| a < b)),
            &law::KEY_MATERIAL_STATUS_SORTED_UNIQUE,
        )?;
    }
    if let Some(hidden::NodeProfileChoiceView::InlineNodeProfile(p)) = n.redacted().profile() {
        profile_sections(p.ssh().as_ref(), p.sudo().as_ref())?;
    }
    visible_node_view(&n.unredacted())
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
    label(&n.operator.name.0)?;
    if let Some(release) = &n.reported.release {
        software_version(&release.version.0)?;
    }
    hold(
        n.reported.host_addresses.len() <= 256,
        &law::NODE_HOST_ADDRESSES_MAX,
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
        for device in &capacity.devices {
            device_id(&device.id.0)?;
            device_model(&device.model.0)?;
        }
        hold(
            capacity.devices.len() <= 64,
            &law::NODE_CAPACITY_DEVICES_MAX,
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

fn visible_node_view(n: &visible::NodeView<&[u8]>) -> Result<()> {
    hold(
        n.worker() || n.status() != NodeLifecycleStatus::EnrollmentRequested,
        &law::NODE_ENROLLMENT_IS_WORKER,
    )?;
    hold(
        n.worker()
            || (n.invite().is_none()
                && matches!(
                    n.status(),
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberEvicted
                )),
        &law::NODE_CONTROL_ONLY,
    )?;
    label(n.operator().name())?;
    if let Some(release) = n.reported().release() {
        software_version(release.version())?;
    }
    hold(
        n.reported().host_addresses().len() <= 256,
        &law::NODE_HOST_ADDRESSES_MAX,
    )?;
    if let Some(r) = n.profile_reference() {
        positive(r.version())?;
    }
    if let Some(capacity) = n.reported().capacity() {
        positive(capacity.cpu_count())?;
        positive_u64(capacity.memory_bytes())?;
        positive_u64(capacity.disk_bytes())?;
        for device in capacity.devices() {
            if let Some(memory) = device.memory_bytes() {
                positive_u64(memory)?;
            }
        }
        for device in capacity.devices() {
            device_id(device.id())?;
            device_model(device.model())?;
        }
        hold(
            capacity.devices().len() <= 64,
            &law::NODE_CAPACITY_DEVICES_MAX,
        )?;
        hold(
            capacity
                .devices()
                .zip(capacity.devices().skip(1))
                .all(|(a, b)| (a.kind(), a.id()) < (b.kind(), b.id())),
            &law::NODE_CAPACITY_DEVICES_SORTED_UNIQUE,
        )?;
    }
    Ok(())
}

/// Machine reports can change the reported fields except the keys.
pub(crate) fn report_update(old: &public::Node, new: &public::Node) -> bool {
    old.signing_key == new.signing_key
        && old.reported.tls_key_fingerprint == new.reported.tls_key_fingerprint
        && old.reported.wg_public_key == new.reported.wg_public_key
        && old.enrollment_signature == new.enrollment_signature
        && old.operator == new.operator
        && old.status == new.status
        && old.invite == new.invite
        && old.release == new.release
        && old.profile == new.profile
        && old.capabilities == new.capabilities
        && old.principal_id == new.principal_id
}

pub(crate) fn report_update_view(
    old: &visible::NodeView<&[u8]>,
    new: &visible::NodeView<&[u8]>,
) -> bool {
    old.signing_key() == new.signing_key()
        && old.reported().tls_key_fingerprint() == new.reported().tls_key_fingerprint()
        && old.reported().wg_public_key() == new.reported().wg_public_key()
        && old.enrollment_signature() == new.enrollment_signature()
        && old.operator() == new.operator()
        && old.status() == new.status()
        && old.invite() == new.invite()
        && old.release() == new.release()
        && old.profile() == new.profile()
        && old.capabilities() == new.capabilities()
        && old.principal_id() == new.principal_id()
}

pub(crate) fn validate_operator_update(
    held: &NodeView,
    n: &NodeView,
    block_time: i64,
) -> Result<()> {
    if n.redacted().reported() != held.redacted().reported()
        || n.unredacted().principal_id() != held.unredacted().principal_id()
    {
        return Err(Error::Rule(Rule::NodeFieldsFixed));
    }
    operator_update_view(&held.unredacted(), &n.unredacted(), block_time)
}

fn same_profile(held: &public::Node, n: &public::Node) -> bool {
    match (held.profile_reference(), n.profile_reference()) {
        (Some(a), Some(b)) => a.profile_id == b.profile_id,
        _ => false,
    }
}

fn same_profile_view(held: &visible::NodeView<&[u8]>, n: &visible::NodeView<&[u8]>) -> bool {
    match (held.profile_reference(), n.profile_reference()) {
        (Some(a), Some(b)) => a.profile_id() == b.profile_id(),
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
        n.signing_key == held.signing_key && n.enrollment_signature == held.enrollment_signature,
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

fn operator_update_view(
    held: &visible::NodeView<&[u8]>,
    n: &visible::NodeView<&[u8]>,
    block_time: i64,
) -> Result<()> {
    use NodeLifecycleStatus::*;
    let accepting = held.status() == EnrollmentRequested && n.status() == MemberActive;
    if held.status() != n.status() {
        match (held.status(), n.status()) {
            (EnrollmentRequested, MemberActive) if n.operator().enrolled_time().is_some() => {}
            (EnrollmentRequested, EnrollmentCancelled) => {}
            (MemberActive | MemberDraining, MemberActive | MemberDraining | MemberEvicted) => {}
            _ => return Err(Error::Rule(Rule::NodeStatusChange)),
        }
    }
    hold(n.worker() == held.worker(), &law::NODE_CAPABILITIES_FIXED)?;
    if n.release() != held.release() || n.proxy() != held.proxy() {
        if !matches!(held.status(), MemberActive | MemberDraining)
            || !matches!(n.status(), MemberActive | MemberDraining)
        {
            return Err(Error::Rule(Rule::NodeRelease));
        }
        if let Some(release) = n.release() {
            hold(
                release_version(release.version()),
                &law::NODE_RELEASE_RELEASE_VERSION,
            )?;
            hold(
                n.release() == held.release() || (release.time() - block_time).abs() <= 300_000,
                &law::NODE_RELEASE_NEEDS_CURRENT_TIME,
            )?;
        }
        if let Some(proxy) = n.proxy() {
            hold(
                release_version(proxy.version()),
                &law::PROXY_RELEASE_RELEASE_VERSION,
            )?;
            hold(
                n.release().is_none_or(|r| {
                    proxy.version() != r.version() || proxy.sha256() == r.reconciler_sha256()
                }),
                &law::NODE_ONE_RECONCILER_OF_A_RELEASE,
            )?;
        }
    }
    hold(
        n.signing_key() == held.signing_key()
            && n.enrollment_signature() == held.enrollment_signature(),
        &law::NODE_SIGNING_IDENTITY,
    )?;
    if n.reported() != held.reported()
        || n.invite() != held.invite()
        || (!accepting && n.operator().enrolled_time() != held.operator().enrolled_time())
        || (!accepting
            && matches!(
                held.status(),
                EnrollmentRequested | EnrollmentCancelled | MemberEvicted
            )
            && n.profile() != held.profile()
            && !same_profile_view(held, n))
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
    if let Some(origin) = &c.settings.auth.public_origin {
        crate::public_origin(origin)?;
    }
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

fn validate_config_change_view(
    c: &visible::SystemConfigView<&[u8]>,
    before: Option<&visible::SystemConfigView<&[u8]>>,
) -> Result<()> {
    hold(c.id().0 == 1, &law::SINGLETON_ID_ONE)?;
    if let Some(origin) = c.settings().auth().public_origin() {
        crate::public_origin(origin)?;
    }
    hold(
        c.network_ula_prefix()[0] == 253,
        &law::SYSTEM_CONFIG_LOCALLY_ASSIGNED_ULA,
    )?;
    let Some(old) = before else { return Ok(()) };
    hold(
        std::mem::discriminant(&old.settings().host())
            == std::mem::discriminant(&c.settings().host()),
        &law::SYSTEM_CONFIG_HOST_KIND_FIXED,
    )?;
    hold(
        old.custody_suite() == c.custody_suite()
            && old.network_ula_prefix() == c.network_ula_prefix(),
        &law::SYSTEM_CONFIG_FIXED_AFTER_CREATION,
    )
}

fn validate_sealed_secret(v: &SecretView) -> Result<()> {
    let Some(s) = v.redacted().sealed() else {
        return Err(Error::Law(&law::SECRET_PROTECTION));
    };
    if s.key_id() == 0 {
        return Err(Error::Invalid("sealed secret names no custodial key"));
    }
    positive(s.sealed_dek_wrap().guard_key_version())?;
    hold(
        !s.encrypted_value().is_empty()
            && !s.sealed_dek_wrap().ciphertext().is_empty()
            && !s.sealed_dek_wrap().nonce().is_empty(),
        &law::NON_EMPTY_BYTES_NOT_EMPTY,
    )
}

pub(crate) fn validate_file_change<S: PartialEq>(
    name: &str,
    space: S,
    previous: Option<S>,
    fixed: &'static Law,
) -> Result<()> {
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

fn validate_instance_change(i: &InstanceView, before: Option<&InstanceView>) -> Result<()> {
    use InstanceTarget::*;
    hold(
        (i.state() == Pending) == i.pending_resource().is_some(),
        &law::INSTANCE_PENDING_STATES_ITS_RESOURCE,
    )?;
    hold(
        (i.state() == Finalized) == i.ending().is_some(),
        &law::INSTANCE_FINAL_STATES_ITS_ENDING,
    )?;
    let valid = if let Some(old) = before {
        hold(
            (old.node_id(), old.instance_ordinal(), old.deployment())
                == (i.node_id(), i.instance_ordinal(), i.deployment()),
            &law::INSTANCE_FIXED_AFTER_CREATION,
        )?;
        matches!(
            (old.state(), i.state()),
            // A pending instance can start waiting on a different resource.
            (Pending, Pending | RunServing | RunStandby | Finalized)
                | (RunStandby, RunServing | Terminate | Finalized)
                | (RunServing, RunDraining | Terminate | Finalized)
                | (RunDraining, Terminate | Finalized)
                | (Terminate, Finalized)
        )
    } else {
        matches!(i.state(), RunServing | RunStandby | Pending)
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
        AGENT_INVITE_KEY,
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
            match &item.before {
                Some(EntityView::CustodialKeyRecovery(copy)) => {
                    let current = ::control::custody_recipient(&view.open.verified().state).into();
                    validate_copy_delete(
                        names(&copy.unredacted().recipient(), &current),
                        view.referring_to(CUSTODIAL_KEY, copy.unredacted().key_id())
                            .filter(|(s, _)| *s == CUSTODIAL_KEY_RECOVERY)
                            .map(|(_, id)| {
                                let other = view.require_view::<CustodialKeyRecovery>(id)?;
                                Ok(names(&other.unredacted().recipient(), &current))
                            }),
                        &law::CUSTODIAL_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY,
                    )?
                }
                Some(EntityView::GuardKeyRecovery(copy)) => {
                    let current = ::control::guard_recipient(&view.open.verified().state).into();
                    validate_copy_delete(
                        names(&copy.unredacted().recipient(), &current),
                        view.referring_to(GUARD_KEY, copy.unredacted().guard_key_id())
                            .filter(|(s, _)| *s == GUARD_KEY_RECOVERY)
                            .map(|(_, id)| {
                                let other = view.require_view::<GuardKeyRecovery>(id)?;
                                Ok(names(&other.unredacted().recipient(), &current))
                            }),
                        &law::GUARD_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY,
                    )?
                }
                _ => {}
            }
            continue;
        };
        match value {
            EntityView::Ingress(i) => {
                ingress::validate(view, i, item.before.as_ref().map(Ingress::viewed))?
            }
            EntityView::Deployment(d) => deployment::validate_deployment(
                view,
                d,
                item.before.as_ref().map(Deployment::viewed),
            )?,
            EntityView::Instance(i) => validate_instance(view, i, item.before.is_none())?,
            EntityView::Node(n) => {
                validate_node_references(view, n, item.before.as_ref().map(Node::viewed))?
            }
            EntityView::ControlWrite(_) => validate_control_nodes(view)?,
            EntityView::CustodianPair(p) => {
                validate_references(view, value)?;
                validate_pair(view, p)?;
            }
            EntityView::CustodialKeyRecovery(copy) => {
                validate_references(view, value)?;
                hold(
                    names(
                        &copy.unredacted().recipient(),
                        &::control::custody_recipient(&view.open.verified().state).into(),
                    ),
                    &law::RECOVERY_COVERAGE_CURRENT_RECIPIENT,
                )?;
            }
            EntityView::GuardKeyRecovery(copy) => {
                validate_references(view, value)?;
                hold(
                    names(
                        &copy.unredacted().recipient(),
                        &::control::guard_recipient(&view.open.verified().state).into(),
                    ),
                    &law::RECOVERY_COVERAGE_CURRENT_RECIPIENT,
                )?;
            }
            EntityView::SystemConfig(c) => validate_settings(view, c)?,
            EntityView::Secret(v) => {
                if let Some(space) = v.unredacted().space_id() {
                    validate_directory(
                        view,
                        VAULT_DIRECTORY,
                        space,
                        v.unredacted().directory_id(),
                        &law::SECRET_DIRECTORY_IN_SPACE,
                    )?
                }
            }
            EntityView::PlainValue(v) => validate_directory(
                view,
                VAULT_DIRECTORY,
                v.unredacted().space_id(),
                v.unredacted().directory_id(),
                &law::PLAIN_VALUE_DIRECTORY_IN_SPACE,
            )?,
            EntityView::VaultDirectory(v) => validate_directory(
                view,
                VAULT_DIRECTORY,
                v.unredacted().space_id(),
                v.unredacted().parent_id(),
                &law::VAULT_DIRECTORY_PARENT_IN_SPACE,
            )?,
            EntityView::Asset(v) => {
                validate_directory(
                    view,
                    ASSET_DIRECTORY,
                    v.unredacted().space_id(),
                    v.unredacted().directory_id(),
                    &law::ASSET_DIRECTORY_IN_SPACE,
                )?;
                if matches!(
                    view.require_view::<AssetContent>(v.unredacted().content_id())?
                        .unredacted()
                        .state(),
                    AssetContentStateView::Deleting(_)
                ) {
                    return Err(Error::Denied);
                }
            }
            EntityView::AssetDirectory(v) => validate_directory(
                view,
                ASSET_DIRECTORY,
                v.unredacted().space_id(),
                v.unredacted().parent_id(),
                &law::ASSET_DIRECTORY_PARENT_IN_SPACE,
            )?,
            EntityView::AuthzGrantTemplate(t) => {
                validate_references(view, value)?;
                grants::check_dependants(view, t.id())?;
            }
            EntityView::UserInvite(i) => {
                let suggested = matches!(&item.before, Some(EntityView::UserInvite(old)) if old.unredacted().grants() == i.unredacted().grants());
                if !suggested {
                    validate_references(view, value)?;
                    grants::check_invite(view, i)?;
                }
            }
            EntityView::AuthzGrant(grant) => {
                grants::check_binding(view, grant)?;
                validate_references(view, value)?;
                if let AuthzGrantUsersView::AuthzExactUsers(exact) = grant.users() {
                    hold(
                        exact.users().all(|user| indexes.access.approved(user)),
                        &law::AUTHZ_EXACT_USERS_APPROVED,
                    )?;
                }
            }
            EntityView::NetworkPolicy(policy) => {
                validate_references(view, value)?;
                let space = |peer: &NetworkPolicyPeerView<&[u8]>| -> Result<SpaceNumber> {
                    match peer.target() {
                        NetworkPolicyPeerTargetView::SpacePeer(s) => Ok(s.space_id()),
                        NetworkPolicyPeerTargetView::DeploymentPeer(d) => Ok(view
                            .require_view::<Deployment>(d.deployment_id())?
                            .unredacted()
                            .space_id()),
                    }
                };
                hold(
                    space(&policy.source())? != space(&policy.destination())?,
                    &law::NETWORK_POLICY_PEERS_IN_DIFFERENT_SPACES,
                )?;
            }
            EntityView::NodeAccessPolicy(_)
            | EntityView::SpaceDomainPolicy(_)
            | EntityView::User(_)
            | EntityView::AgentSession(_)
            | EntityView::UserSession(_)
            | EntityView::UserKey(_)
            | EntityView::UserSigningKey(_)
            | EntityView::AgentSigningKey(_)
            | EntityView::UserInviteKey(_)
            | EntityView::NodeInviteKey(_)
            | EntityView::AgentSessionInviteKey(_)
            | EntityView::UserRecoveryKey(_)
            | EntityView::UserRecovery(_)
            | EntityView::AgentSessionInvite(_)
            | EntityView::InstanceStatus(_)
            | EntityView::NodeObservedStatus(_)
            | EntityView::NodeReportedStatus(_)
            | EntityView::CustodialKey(_)
            | EntityView::CustodianContribution(_)
            | EntityView::GuardKey(_)
            | EntityView::LogChunk(_)
            | EntityView::DeploymentMetricsChunk(_)
            | EntityView::NodeMetricsChunk(_)
            | EntityView::AcmeIssuanceAttempt(_) => validate_references(view, value)?,
            EntityView::NodeProfile(p) => {
                for (_, node) in view
                    .referring_to(NODE_PROFILE, p.unredacted().id())
                    .filter(|(s, _)| *s == NODE)
                {
                    let n = view.require_view::<Node>(node)?;
                    if let Some(visible::NodeProfileChoiceView::NodeProfileReference(r)) =
                        n.unredacted().profile()
                    {
                        hold(
                            r.profile_id() != p.unredacted().id()
                                || r.version().0 == item.header.version,
                            &law::NODE_PROFILE_REFERENCE_CURRENT,
                        )?;
                    }
                }
            }
            EntityView::Space(_)
            | EntityView::NixStoreGeneration(_)
            | EntityView::ServiceAccount(_)
            | EntityView::NodeInvite(_)
            | EntityView::AssetContent(_)
            | EntityView::InstanceSession(_) => {}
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

fn validate_references(view: &View<'_>, value: &EntityView) -> Result<()> {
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

fn names(recipient: &WrappingKeyRefView<&[u8]>, current: &WrappingKeyRef) -> bool {
    recipient.recipient_id() == current.recipient_id && recipient.version() == current.version
}

fn validate_copy_delete(
    current: bool,
    others: impl Iterator<Item = Result<bool>>,
    law: &'static Law,
) -> Result<()> {
    hold(!current, law)?;
    for other in others {
        if other? {
            return Ok(());
        }
    }
    Err(Error::Law(law))
}

pub(crate) fn validate_pair(view: &View<'_>, pair: &CustodianPairView) -> Result<()> {
    use datamodel::custody::Holder;
    let settings = view.require_view::<SystemConfig>(1)?;
    let control = view.open.verified();
    let proven = if view.operation.affects(&[CONTROL_WRITE]) {
        view.open.engine.verified()
    } else {
        control
    };
    crate::custody::check_pair(
        control,
        proven.control_head,
        settings.unredacted().custody_suite(),
        view.require::<CustodialKey>(pair.key_id())?,
        &pair.to_owned_record()?,
    )?;
    let holder = Holder::from(pair.holder());
    let written = view
        .operation
        .last
        .range((CUSTODIAN_PAIR, 0)..=(CUSTODIAN_PAIR, u64::MAX));
    let others: std::collections::BTreeSet<u64> = view
        .open
        .live_ids(CUSTODIAN_PAIR)
        .chain(written.map(|(&(_, id), _)| id))
        .filter(|&id| id != pair.id())
        .collect();
    for id in others {
        let Some(other) = view.latest_view::<CustodianPair>(id)? else {
            continue;
        };
        hold(
            other.key_id() != pair.key_id() || Holder::from(other.holder()) != holder,
            match holder {
                Holder::Entitlement(_) => &law::CUSTODIAN_PAIR_ONE_PER_ENTITLEMENT,
                Holder::LeaderAndStandbys => &law::CUSTODIAN_PAIR_ONE_LEADER_PAIR,
            },
        )?;
    }
    Ok(())
}

fn control_nodes<'a>(view: &'a View<'_>) -> impl Iterator<Item = Option<u64>> + 'a {
    let state = &view.open.verified().state;
    std::iter::once(::control::leader(state))
        .chain(::control::standbys(state))
        .map(|p| view.laws().names.principal(p.id))
}

fn control_node(view: &View<'_>, node: u64) -> bool {
    control_nodes(view).any(|bound| bound == Some(node))
}

fn validate_control_nodes(view: &View<'_>) -> Result<()> {
    for node in control_nodes(view) {
        let Some(id) = node else {
            return Err(Error::Law(&law::NODE_CONTROL_MEMBER_ACTIVE));
        };
        hold(
            view.require_view::<Node>(id)?.unredacted().status()
                == NodeLifecycleStatus::MemberActive,
            &law::NODE_CONTROL_MEMBER_ACTIVE,
        )?;
    }
    Ok(())
}

fn validate_node_references(
    view: &View<'_>,
    n: &NodeView,
    before: Option<&NodeView>,
) -> Result<()> {
    use NodeLifecycleStatus::*;
    let node = n.unredacted();
    let state = &view.open.verified().state;
    if node.status() == MemberEvicted
        && let Some(old) = before
        && old.unredacted().status() != MemberEvicted
    {
        hold(
            old.unredacted().principal_id().is_none_or(|p| {
                !::control::is_member(state, p) && ::control::entitlement(state, p).is_none()
            }),
            &law::NODE_EVICTION_NEEDS_NO_APPOINTMENT,
        )?;
    }
    let principal = node_principal(state, &node)?;
    hold(node.principal_id() == principal, &law::NODE_NODE_IDENTITY)?;
    let member = principal.is_some_and(|p| ::control::is_member(state, p));
    hold(
        !member || node.status() == MemberActive,
        &law::NODE_CONTROL_MEMBER_ACTIVE,
    )?;
    hold(
        node.worker() || node.status() != MemberActive || member,
        &law::NODE_MEMBERSHIP,
    )?;
    if matches!(
        n.unredacted().status(),
        NodeLifecycleStatus::EnrollmentRequested
            | NodeLifecycleStatus::MemberActive
            | NodeLifecycleStatus::MemberDraining
    ) && !view
        .laws()
        .underlay_fits(&n.unredacted().reported().underlay_address())
    {
        return Err(Error::Invalid(
            "node underlay address family differs from members",
        ));
    }
    if let Some(r) = n.unredacted().profile_reference() {
        require_live(view, NODE_PROFILE, r.profile_id())?;
        hold(
            view.current_version::<NodeProfile>(r.profile_id())? == Some(r.version().0),
            &law::NODE_PROFILE_REFERENCE_CURRENT,
        )?;
    }
    if let Some(id) = n.unredacted().invite() {
        require_live(view, NODE_INVITE, id)?;
    }
    if !matches!(n.unredacted().status(), MemberActive | MemberDraining)
        && let Some(by) = view
            .referring_to(NODE, n.unredacted().id())
            .find(|(s, _)| *s == DEPLOYMENT)
    {
        return Err(Error::Referenced {
            series: NODE,
            id: n.unredacted().id(),
            by,
        });
    }
    Ok(())
}

fn validate_instance(view: &View<'_>, i: &InstanceView, creating: bool) -> Result<()> {
    let r = i.deployment();
    require_live(view, NODE, i.node_id())?;
    // Existing instances can finish after their deployment was deleted.
    if creating {
        require_live(view, DEPLOYMENT, r.deployment_id())?;
    }
    let d = view.pinned_view::<Deployment>(r.deployment_id(), r.version().0)?;
    if deployments::node_view(&d) != i.node_id() {
        return Err(Error::Invalid("instance on wrong node"));
    }
    Ok(())
}

fn validate_settings(view: &View<'_>, c: &SystemConfigView) -> Result<()> {
    let s = c.unredacted().settings();
    if s.retention() != datamodel::views::of(&RetentionPolicy::forever()) {
        return Err(Error::Invalid("history retention must be forever"));
    }
    let mut refs = vec![];
    references::settings_view(c, |s, id, v| refs.push((s, id, v)));
    for (s, id, v) in refs {
        require_live(view, s, id)?;
        let space = pinned_space(view, s, id, v)?;
        hold(
            s != SECRET || space.is_none(),
            &law::SYSTEM_CONFIG_SYSTEM_CREDENTIALS,
        )?;
    }
    let visible::ClusterSettingsHostView::SelfHosted(host) = s.host() else {
        return Ok(());
    };
    let hidden::ClusterSettingsHostView::SelfHosted(hidden) = c.redacted().settings().host() else {
        return Err(Error::Malformed);
    };
    flag(view, &hidden.keep_local_copy())?;
    let held = [host.public().listen(), host.cluster().listen()];
    for address in &held {
        port(address.port())?;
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
        !host.public().listen().overlaps(&host.cluster().listen()),
        &law::SYSTEM_CONFIG_LISTENERS_DISJOINT,
    )?;
    for (node, _, id) in view.laws().deployments.placements() {
        if control_node(view, node) {
            let record = view.require_view::<Deployment>(id)?;
            let visible = record.unredacted();
            let datamodel::views::unredacted::DeploymentSpecView::ContainerSpec(spec) =
                visible.spec();
            deployment::validate_listeners(
                spec.networking()
                    .port_forwarding()
                    .map(|f| (f.protocol(), f.host_port())),
                &held,
            )?;
            for ingress in view.laws().ingresses_for(id) {
                ingress::stored_listeners(&view.require_view::<Ingress>(ingress)?, &held)?;
            }
        }
    }
    Ok(())
}

fn flag(view: &View<'_>, setting: &BoolSettingView<&[u8]>) -> Result<bool> {
    match setting.value() {
        BoolSettingValueView::Bool(v) => Ok(v),
        BoolSettingValueView::PlainValueRef(r) => view
            .pinned_view::<PlainValue>(r.plain_value_id(), r.version().0)?
            .redacted()
            .value()
            .parse()
            .map_err(|_| Error::Law(&law::BOOL_SETTING_REFERENCED_VALUE_IS_BOOL)),
    }
}

pub(crate) fn node_principal(
    state: &datamodel::control::ControlState,
    node: &visible::NodeView<&[u8]>,
) -> Result<Option<u32>> {
    if !matches!(
        node.status(),
        NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
    ) {
        return Ok(None);
    }
    let key = crate::control::principal_key(&node.signing_key().to_owned_record()?);
    Ok(::control::principal_by_key(state, &key).map(|p| p.id))
}

/// Placement checks need only the listener addresses. The remaining
/// configuration, including its protected partition, stays encoded.
fn stored_listeners(config: &SystemConfigView) -> Option<[ListenAddressView<&[u8]>; 2]> {
    let visible::ClusterSettingsHostView::SelfHosted(host) = config.unredacted().settings().host()
    else {
        return None;
    };
    Some([host.public().listen(), host.cluster().listen()])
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
            let record = view.pinned_view::<Secret>(id, v.0)?;
            let secret = record.unredacted();
            if crate::permissions::internal_key(secret.space_id(), secret.key()) {
                return Err(Error::Denied);
            }
            secret.space_id()
        }
        PLAIN_VALUE => Some(
            view.pinned_view::<PlainValue>(id, v.0)?
                .unredacted()
                .space_id(),
        ),
        ASSET => Some(view.pinned_view::<Asset>(id, v.0)?.unredacted().space_id()),
        _ => unreachable!(),
    })
}

// Running instances can still need files released by the current deployment.
fn validate_pinned_files(view: &View<'_>) -> Result<()> {
    let changes = view.operation;
    for (id, version) in view.pins() {
        let d = view.pinned_view::<Deployment>(id, version.0)?;
        let mut held = None;
        deployments::pins_view(d.unredacted().dependencies(), |s, i, _| {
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

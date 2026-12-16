//! The first pass uses only the mutation and its predecessor. The second
//! runs after every index has staged the complete proposed operation.
use crate::{
    Entity, EntityRecord, Error, Result, View, delta::Item, deployments, policies, references,
    series::*,
};
use datamodel::entities::core::*;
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
        return Err(Error::Invalid("unchanged entity"));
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
            if r.repo.0.is_empty() || r.repo.0.len() > 512 {
                return Err(Error::Invalid("repository must be 1 to 512 bytes"));
            }
            if before.is_some_and(|v| NixStoreGeneration::borrow(v).repo != r.repo) {
                return Err(Error::Invalid("reset repository is fixed"));
            }
        }
        Entity::ServiceAccount(a) => label(&a.name)?,
        Entity::SystemConfig(c) => validate_config_change(
            &c.unredacted,
            before.map(|b| &SystemConfig::borrow(b).unredacted),
        )?,
        Entity::Secret(v) => {
            validate_sealed_secret(v)?;
            if v.unredacted.space_id.is_none() && v.unredacted.directory_id.is_some() {
                return Err(Error::Invalid("a system secret has no directory"));
            }
            validate_file_change(
                &v.unredacted.key,
                v.unredacted.space_id,
                before.map(|v| Secret::borrow(v).unredacted.space_id),
            )?;
        }
        Entity::PlainValue(v) => validate_file_change(
            &v.redacted.key,
            v.unredacted.space_id,
            before.map(|v| PlainValue::borrow(v).unredacted.space_id),
        )?,
        Entity::AssetContent(v) => crate::assets::validate(v, before.map(AssetContent::borrow))?,
        Entity::Asset(v) => validate_file_change(
            &v.redacted.key,
            v.unredacted.space_id,
            before.map(|v| Asset::borrow(v).unredacted.space_id),
        )?,
        Entity::VaultDirectory(v) => validate_file_change(
            &v.redacted.key,
            v.unredacted.space_id,
            before.map(|v| VaultDirectory::borrow(v).unredacted.space_id),
        )?,
        Entity::AssetDirectory(v) => validate_file_change(
            &v.redacted.key,
            v.unredacted.space_id,
            before.map(|v| AssetDirectory::borrow(v).unredacted.space_id),
        )?,
        Entity::AuthzGrant(g) => grants::grant(g)?,
        Entity::AuthzGrantTemplate(t) => grants::template(t)?,
        Entity::NetworkPolicy(p) => {
            for m in &p.ports {
                port(m.range.start)?;
                port(m.range.end)?;
                if m.range.start > m.range.end {
                    return Err(Error::Invalid("port range is not ordered"));
                }
            }
        }
        Entity::InstanceStatus(s) => {
            if let Some(pid) = s.redacted.runner.as_ref().and_then(|r| r.running_pid) {
                positive(pid)?;
            }
        }
        Entity::User(u) => validate_user(u, before.map(User::borrow))?,
        Entity::UserKey(k) => {
            let valid = match &k.material {
                UserKeyMaterial::WebAuthnKey(w) => {
                    !w.credential_id.0.is_empty()
                        && w.public_key.0.len() == 65
                        && w.public_key.0[0] == 4
                }
                UserKeyMaterial::ExternalSigningKey(w) => w.public_key != [0; 32],
            };
            if !valid
                || !match before.map(UserKey::borrow) {
                    None => k.revoked_at.is_none(),
                    Some(old) => {
                        old.revoked_at.is_none()
                            && k.revoked_at.is_some()
                            && old.user_id == k.user_id
                            && old.material == k.material
                    }
                }
            {
                return Err(Error::Invalid("invalid user key transition"));
            }
        }
        Entity::UserSigningKey(k) => {
            if k.public_key == [0; 32]
                || k.session_id == 0
                || !match before.map(UserSigningKey::borrow) {
                    None => k.revoked_at.is_none(),
                    Some(old) => {
                        old.revoked_at.is_none()
                            && k.revoked_at.is_some()
                            && old.user_id == k.user_id
                            && old.user_key_id == k.user_key_id
                            && old.session_id == k.session_id
                            && old.expires_at == k.expires_at
                            && old.public_key == k.public_key
                    }
                }
            {
                return Err(Error::Invalid("invalid signing key transition"));
            }
        }
        Entity::NodeInviteKey(k) => {
            if before.is_some() || !crate::verifier::proof::valid_public(&k.public_key) {
                return Err(Error::Invalid("invalid node invitation key"));
            }
        }
        Entity::UserInviteKey(k) => {
            if before.is_some() || !crate::verifier::proof::valid_public(&k.public_key) {
                return Err(Error::Invalid("invalid invitation key"));
            }
        }
        Entity::UserRecoveryKey(k) => {
            if before.is_some() || !crate::verifier::proof::valid_public(&k.public_key) {
                return Err(Error::Invalid("invalid recovery key"));
            }
        }
        Entity::AgentSigningKey(k) => {
            if k.public_key == [0; 32]
                || k.agent_session_id == 0
                || k.user_id == 0
                || !match before.map(AgentSigningKey::borrow) {
                    None => k.activated_at.is_none() && k.revoked_at.is_none(),
                    Some(old) => {
                        let mut expected = old.clone();
                        if k.revoked_at.is_some() {
                            expected.revoked_at = k.revoked_at;
                        } else if old.activated_at.is_none() {
                            expected.activated_at = k.activated_at;
                        }
                        old.revoked_at.is_none() && old != k.as_ref() && &expected == k.as_ref()
                    }
                }
            {
                return Err(Error::Invalid("invalid agent signing key"));
            }
        }
        Entity::RootKey(k) => {
            if k.signing_public_key == [0; 32]
                || before
                    .is_some_and(|v| RootKey::borrow(v).signing_public_key != k.signing_public_key)
            {
                return Err(Error::Invalid("invalid administrative key"));
            }
            if k.kdf_salt.0.is_empty()
                || k.recovery_public_key.public_key.0.is_empty()
                || (k.smk_recovery == SmkRecovery::Asymmetric
                    && k.recovery_public_key.scheme != RecoveryScheme::MlKem768)
            {
                return Err(Error::Invalid("invalid root recovery key"));
            }
        }
        Entity::SecretKeyslot(k) => positive(k.unredacted.key_version)?,
        Entity::CustodialKey(k) => {
            if let Some(old) = before.map(CustodialKey::borrow) {
                if old.space_id != k.space_id
                    || old.epoch != k.epoch
                    || old.public_key().is_some()
                    || k.public_key().is_none()
                {
                    return Err(Error::Invalid("invalid custody establishment"));
                }
            } else if k.public_key().is_some() {
                return Err(Error::Invalid("expected pending epoch"));
            }
            if k.epoch.0 == 0 {
                return Err(Error::Invalid("invalid custody epoch"));
            }
        }
        Entity::CustodyAssignment(a) => {
            if let CustodyAssignmentSpaces::ExactSpaces(s) = &a.spaces
                && ((!a.system && s.ids.is_empty())
                    || s.ids.iter().collect::<HashSet<_>>().len() != s.ids.len())
            {
                return Err(Error::Invalid("invalid custody assignment"));
            }
        }
        Entity::CustodianPair(p) => {
            if p.primary_proof.second_response.is_none()
                || p.custodian_proof.second_response.is_none()
            {
                return Err(Error::Invalid("incomplete TDH2a proof"));
            }
        }
        Entity::ControlRecord(_)
        | Entity::CustodianContribution(_)
        | Entity::CustodialKeyRecovery(_) => {}
        Entity::UserSession(v) => {
            if v.unredacted.session_id.0.is_empty()
                || v.redacted
                    .token_hash
                    .as_ref()
                    .is_some_and(|h| h.0.is_empty())
            {
                return Err(Error::Invalid("empty user session field"));
            }
        }
        Entity::AgentSession(v) => {
            if v.unredacted.session_id.0.is_empty()
                || v.redacted
                    .approval_code
                    .as_ref()
                    .is_some_and(|c| c.0.is_empty())
                || v.unredacted
                    .token
                    .as_ref()
                    .is_some_and(|t| t.prefix.0.is_empty())
                || v.redacted
                    .token
                    .as_ref()
                    .is_some_and(|t| t.hash.as_ref().is_some_and(|h| h.0.is_empty()))
            {
                return Err(Error::Invalid("empty agent session field"));
            }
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
    if a.attempt.0 == 0
        || a.challenge
            .as_ref()
            .is_some_and(|c| c.token.0.is_empty() || c.key_authorization.0.is_empty())
        || !a.answering_nodes.contains(&a.initiator)
        || (matches!(a.state, ChallengePosted | ChallengeReady) && a.challenge.is_none())
        || (a.state == Issued) != a.certificate.is_some()
        || (a.state == Failed) != a.failure.is_some()
    {
        return Err(Error::Invalid("invalid issuance attempt"));
    }
    if let Some(old) = previous {
        if old.hostname != a.hostname
            || old.initiator != a.initiator
            || old.method != a.method
            || old.attempt != a.attempt
            || old.answering_nodes != a.answering_nodes
        {
            return Err(Error::Invalid("issuance assignment is fixed"));
        }
        if !matches!(
            (old.state, a.state),
            (Requested, ChallengePosted | Issued | Failed)
                | (ChallengePosted, ChallengePosted | ChallengeReady | Failed)
                | (ChallengeReady, Issued | Failed)
        ) {
            return Err(Error::Invalid("invalid issuance transition"));
        }
    } else if a.state != Requested {
        return Err(Error::Invalid("a new attempt must be requested"));
    }
    Ok(())
}

pub(crate) fn validate_delete(series: u32, id: u64, before: Option<&Entity>) -> Result<()> {
    match series {
        USER_KEY | USER_SIGNING_KEY | AGENT_SIGNING_KEY | USER_INVITE_KEY | NODE_INVITE_KEY
        | USER_RECOVERY_KEY => Err(Error::Invalid("signing key history is permanent")),
        SPACE if id == 1 => Err(Error::Invalid("built-in space is fixed")),
        SYSTEM_CONFIG => Err(Error::Invalid("system configuration is a singleton")),
        NIX_STORE_GENERATION => Err(Error::Invalid("repository resets cannot be deleted")),
        INSTANCE | NODE => Err(Error::Invalid(
            "instances are finalised and nodes are evicted",
        )),
        _ => match before {
            Some(Entity::Deployment(d)) if d.unredacted.scheduling.running => {
                Err(Error::Invalid("deployment must be stopped"))
            }
            Some(Entity::NodeAccessPolicy(p)) if p.builtin != NodeAccessBuiltin::None => {
                Err(Error::Invalid("built-in node access policy is fixed"))
            }
            _ => Ok(()),
        },
    }
}

fn label(name: &Label) -> Result<()> {
    if name.0.is_empty() || name.0.trim() != name.0 {
        return Err(Error::Invalid("invalid label"));
    }
    Ok(())
}

fn port(p: Port) -> Result<()> {
    if !(1..=65535).contains(&p.0) {
        return Err(Error::Invalid("port out of range"));
    }
    Ok(())
}

fn positive(v: PositiveU32) -> Result<()> {
    if v.0 == 0 {
        return Err(Error::Invalid("expected a positive number"));
    }
    Ok(())
}

fn positive_u64(v: PositiveU64) -> Result<()> {
    if v.0 == 0 {
        return Err(Error::Invalid("expected a positive number"));
    }
    Ok(())
}

fn distinct<T: PartialEq>(items: &[T]) -> bool {
    items
        .iter()
        .enumerate()
        .all(|(i, item)| !items[..i].contains(item))
}

fn account_names(users: &[NonEmptyString]) -> Result<()> {
    if users.iter().any(|user| {
        let name = user.0.as_bytes();
        name.is_empty()
            || name.len() > 32
            || !matches!(name[0], b'a'..=b'z' | b'_')
            || !name
                .iter()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
    }) || !distinct(users)
    {
        return Err(Error::Invalid("invalid or repeated account name"));
    }
    Ok(())
}

fn validate_profile(p: &NodeProfile) -> Result<()> {
    label(&p.redacted.name)?;
    if let Some(ssh) = &p.redacted.ssh {
        if ssh.mode == SshKeysMode::Exact && !ssh.password_authentication && ssh.access.is_empty() {
            return Err(Error::Invalid("exact SSH keys leave no way in"));
        }
        for access in &ssh.access {
            if access.users.is_empty() || access.authorized_keys.is_empty() {
                return Err(Error::Invalid("SSH access needs a user and a key"));
            }
            account_names(&access.users)?;
            let mut keys = vec![];
            for k in &access.authorized_keys {
                if k.key.0.is_empty()
                    || k.key
                        .0
                        .chars()
                        .chain(k.comment.chars())
                        .any(char::is_control)
                {
                    return Err(Error::Invalid("SSH key is empty or not one line"));
                }
                let mut fields = k.key.0.split([' ', '\t']).filter(|f| !f.is_empty());
                keys.push((fields.next(), fields.next()));
            }
            if !distinct(&keys) {
                return Err(Error::Invalid("SSH key listed twice"));
            }
        }
    }
    if let Some(sudo) = &p.redacted.sudo {
        account_names(&sudo.passwordless_users)?;
    }
    Ok(())
}

fn validate_user(u: &User, before: Option<&User>) -> Result<()> {
    if [
        &u.redacted.name,
        &u.redacted.email,
        &u.redacted.password_hash,
    ]
    .into_iter()
    .flatten()
    .any(|v| v.0.is_empty())
    {
        return Err(Error::Invalid("empty user field"));
    }
    let credentials = &u.redacted.authentication.credentials;
    if credentials
        .iter()
        .any(|c| c.id.0.is_empty() || c.data.0.is_empty())
    {
        return Err(Error::Invalid("empty credential"));
    }
    if let Some(old) = before
        && credentials.iter().any(|c| {
            old.redacted
                .authentication
                .credentials
                .iter()
                .any(|held| held.id == c.id && held.created_at != c.created_at)
        })
    {
        return Err(Error::Invalid("credential creation time is fixed"));
    }
    Ok(())
}

fn validate_space(space: &Space, update: bool) -> Result<()> {
    if update && space.id.0 < 2 {
        return Err(Error::Invalid("built-in space is fixed"));
    }
    if space.id.0 > 65535 {
        return Err(Error::Invalid("space number exceeds 16 bits"));
    }
    label(&space.name)
}

fn validate_node(n: &Node) -> Result<()> {
    if let Some(m) = &n.redacted.reported.key_material
        && (n.unredacted.status == NodeLifecycleStatus::EnrollmentRequested
            || [
                &m.machine_slots,
                &m.private_keys,
                &m.primary_shares,
                &m.custodian_shares,
            ]
            .iter()
            .any(|ids| ids.windows(2).any(|w| w[0] >= w[1])))
    {
        return Err(Error::Invalid("invalid key inventory"));
    }
    visible_node(&n.unredacted)
}

pub(crate) fn visible_node(n: &public::Node) -> Result<()> {
    if !n.operator.worker
        && (n.invite.is_some()
            || n.software.is_some()
            || n.profile.is_some()
            || !matches!(
                n.status,
                NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberEvicted
            ))
    {
        return Err(Error::Invalid("invalid control-only member"));
    }
    label(&n.operator.name)?;
    if n.reported
        .agent
        .as_ref()
        .is_some_and(|a| a.version.0.is_empty())
    {
        return Err(Error::Invalid("empty agent version"));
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
        if capacity
            .devices
            .iter()
            .any(|d| d.id.0.is_empty() || d.model.0.is_empty())
            || !capacity
                .devices
                .windows(2)
                .all(|pair| (pair[0].kind, &pair[0].id) < (pair[1].kind, &pair[1].id))
        {
            return Err(Error::Invalid("invalid node devices"));
        }
    }
    Ok(())
}

/// Machine reports can change the reported fields except the identifier.
pub(crate) fn report_update(old: &public::Node, new: &public::Node) -> bool {
    old.signing_public_key == new.signing_public_key
        && old.reported.identifier == new.reported.identifier
        && old.operator == new.operator
        && old.status == new.status
        && old.invite == new.invite
        && old.software == new.software
        && old.profile == new.profile
}

pub(crate) fn validate_operator_update(held: &Node, n: &Node) -> Result<()> {
    if n.redacted.reported != held.redacted.reported {
        return Err(Error::Invalid(
            "operator write changes fields owned by the node or primary",
        ));
    }
    operator_update(&held.unredacted, &n.unredacted)
}

pub(crate) fn operator_update(held: &public::Node, n: &public::Node) -> Result<()> {
    use NodeLifecycleStatus::*;
    let accepting = held.status == EnrollmentRequested && n.status == MemberActive;
    if held.status != n.status {
        match (held.status, n.status) {
            (EnrollmentRequested, MemberActive) if n.operator.enrolled_time.is_some() => {}
            (EnrollmentRequested, EnrollmentCancelled) => {}
            (MemberActive | MemberDraining, MemberActive | MemberDraining | MemberEvicted) => {}
            _ => return Err(Error::Invalid("invalid node status transition")),
        }
    }
    if n.software != held.software {
        if !matches!(held.status, MemberActive | MemberDraining)
            || !matches!(n.status, MemberActive | MemberDraining)
        {
            return Err(Error::Invalid("only members can change worker software"));
        }
        if let Some(pair) = &n.software {
            let version = &pair.agent.version.0;
            if pair.agent.version != pair.reconciler.version
                || pair.agent.sha256.is_none()
                || pair.reconciler.sha256.is_none()
                || !version.starts_with(|c: char| c.is_ascii_alphanumeric())
                || !version
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.' | b'_'))
            {
                return Err(Error::Invalid(
                    "expected one worker version and both binary hashes",
                ));
            }
        }
    }
    if n.reported != held.reported
        || n.invite != held.invite
        || n.operator.worker != held.operator.worker
        || n.signing_public_key != held.signing_public_key
        || (!accepting && n.operator.enrolled_time != held.operator.enrolled_time)
        || (!accepting
            && matches!(
                held.status,
                EnrollmentRequested | EnrollmentCancelled | MemberEvicted
            )
            && n.profile != held.profile)
    {
        return Err(Error::Invalid(
            "operator write changes fields owned by the node or primary",
        ));
    }
    Ok(())
}

pub(crate) fn validate_config_change(
    c: &public::SystemConfig,
    before: Option<&public::SystemConfig>,
) -> Result<()> {
    if c.id.0 != 1 {
        return Err(Error::Invalid("system configuration is a singleton"));
    }
    if before.is_some_and(|old| {
        std::mem::discriminant(&old.settings.host) != std::mem::discriminant(&c.settings.host)
    }) {
        return Err(Error::Invalid("host kind is fixed"));
    }
    if before.is_some_and(|old| old.custody_suite != c.custody_suite) {
        return Err(Error::Invalid("custody suite is fixed at genesis"));
    }
    if c.network_ula_prefix[0] != 253
        || before.is_some_and(|old| old.network_ula_prefix != c.network_ula_prefix)
    {
        return Err(Error::Invalid("invalid or changed ULA prefix"));
    }
    Ok(())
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
        Some(SecretSealed::PrimarySealed(s))
            if !custodial
                && s.master_key_version.0 > 0
                && !s.ciphertext.0.is_empty()
                && !s.nonce.0.is_empty() =>
        {
            Ok(())
        }
        Some(SecretSealed::CustodialSealed(s))
            if custodial
                && s.key_id > 0
                && !s.encrypted_value.0.is_empty()
                && s.sealed_dek_wrap.keeper_key_version.0 > 0
                && !s.sealed_dek_wrap.ciphertext.0.is_empty()
                && !s.sealed_dek_wrap.nonce.0.is_empty() =>
        {
            Ok(())
        }
        _ => Err(Error::Invalid("wrong secret protection for scope")),
    }
}

pub(crate) fn validate_file_change<S: PartialEq>(
    name: &FileName,
    space: S,
    previous: Option<S>,
) -> Result<()> {
    let name = &name.0;
    if name.is_empty()
        || name.len() > 255
        || name.trim() != name
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', '\0'])
    {
        return Err(Error::Invalid("invalid file name"));
    }
    if previous.is_some_and(|old| old != space) {
        return Err(Error::Invalid("file space is fixed"));
    }
    Ok(())
}

fn validate_instance_change(i: &Instance, before: Option<&Instance>) -> Result<()> {
    use InstanceTarget::*;
    if (i.state == Pending) != i.pending_resource.is_some()
        || (i.state == Finalized) != i.ending.is_some()
    {
        return Err(Error::Invalid("invalid pending resource or ending"));
    }
    let valid = if let Some(old) = before {
        if (old.node_id, old.instance_ordinal, &old.deployment)
            != (i.node_id, i.instance_ordinal, &i.deployment)
        {
            return Err(Error::Invalid("instance assignment is fixed"));
        }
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
    if !valid {
        return Err(Error::Invalid("invalid instance transition"));
    }
    Ok(())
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
            if view
                .referring_to(series, id)
                .any(|(source, _)| holds_reference(source, series))
            {
                return Err(Error::Referenced { series, id });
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
                    validate_directory(view, VAULT_DIRECTORY, space, v.unredacted.directory_id)?
                }
            }
            Entity::PlainValue(v) => validate_directory(
                view,
                VAULT_DIRECTORY,
                v.unredacted.space_id,
                v.unredacted.directory_id,
            )?,
            Entity::VaultDirectory(v) => validate_directory(
                view,
                VAULT_DIRECTORY,
                v.unredacted.space_id,
                v.unredacted.parent_id,
            )?,
            Entity::Asset(v) => {
                validate_directory(
                    view,
                    ASSET_DIRECTORY,
                    v.unredacted.space_id,
                    v.unredacted.directory_id,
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
                if let AuthzGrantUsers::AuthzExactUsers(exact) = &grant.users
                    && exact
                        .users
                        .iter()
                        .any(|&user| !indexes.access.approved(user))
                {
                    return Err(Error::Invalid("grant requires approved users"));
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
                if space(&policy.source)? == space(&policy.destination)? {
                    return Err(Error::Invalid(
                        "network policy peers must be in different spaces",
                    ));
                }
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
            Entity::Space(_)
            | Entity::NixStoreGeneration(_)
            | Entity::NodeProfile(_)
            | Entity::ServiceAccount(_)
            | Entity::RootKey(_)
            | Entity::NodeInvite(_)
            | Entity::AssetContent(_)
            | Entity::InstanceSession(_) => {}
        }
    }
    if protect_admin && !grants::has_admin(view)? {
        return Err(Error::Invalid(
            "cannot remove the last cluster administrator",
        ));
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
    if primary(view, n.unredacted.id)?
        && matches!(
            n.unredacted.status,
            NodeLifecycleStatus::MemberDraining | NodeLifecycleStatus::MemberEvicted
        )
    {
        return Err(Error::Invalid("primary node cannot drain or be evicted"));
    }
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
    if let Some(id) = n.unredacted.profile {
        require_live(view, NODE_PROFILE, id)?;
    }
    if let Some(id) = n.unredacted.invite {
        require_live(view, NODE_INVITE, id)?;
    }
    use NodeLifecycleStatus::*;
    if !matches!(n.unredacted.status, MemberActive | MemberDraining)
        && view
            .referring_to(NODE, n.unredacted.id)
            .any(|(s, _)| s == DEPLOYMENT)
    {
        return Err(Error::Referenced {
            series: NODE,
            id: n.unredacted.id,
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
        if s == SECRET && space.is_some() {
            return Err(Error::Invalid("cluster settings require a system secret"));
        }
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
        if let Some(IpAddr::V6(ip)) = address.ip()
            && (ip.to_ipv4_mapped().is_some() || ip.is_unicast_link_local())
        {
            return Err(Error::Invalid("invalid listen address"));
        }
    }
    if host.public.listen.overlaps(&host.cluster.listen) {
        return Err(Error::Invalid("public and cluster listeners overlap"));
    }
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
            .map_err(|_| Error::Invalid("setting names a value that is not true or false")),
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
) -> Result<()> {
    require_live(view, SPACE, space.0)?;
    let mut seen = HashSet::new();
    while let Some(p) = parent {
        if !seen.insert(p) {
            return Err(Error::Invalid("directory cycle"));
        }
        let (owner, next) = view.directory(directory, p).ok_or(Error::Missing {
            series: directory,
            id: p,
        })?;
        if owner != space {
            return Err(Error::Invalid("directory in another space"));
        }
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
        if let Some((series, id)) = held {
            return Err(Error::Referenced { series, id });
        }
    }
    Ok(())
}

//! Reverse references and exclusive claims are maintained as rows change.
//! Checking the final owners allows two records to exchange a name or port.
use super::change::internal;
use super::*;
use crate::permissions::grants;
use crate::{Rule, law};
use datamodel::custody::Holder;
use datamodel::laws::Law;
use deployments::host;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Claim {
    CopyKey([u8; 32]),
    Name(u32, String),
    TlsKey([u8; 32]),
    WgKey([u8; 32]),
    UnderlayV6(bool),
    DeploymentName(u64, String),
    Volume(u64),
    Forward(u64, PortForwardProtocol, Port),
    Listener(u64, Port),
    Serving(u64, u32),
    AgentKey([u8; 32]),
    Credential(Vec<u8>),
    PublicKey(u64, Vec<u8>),
    Secret(Option<SpaceNumber>, Option<u64>, String),
    Principal(u32),
    Copy(Key, u32, u32),
    Pair(u64, Holder),
}

pub(super) fn directory(v: &Value) -> (SpaceNumber, u32, Option<u64>) {
    match v {
        Value::VaultDirectory(d) => (d.space_id, VAULT_DIRECTORY, d.parent_id),
        Value::AssetDirectory(d) => (d.space_id, ASSET_DIRECTORY, d.parent_id),
        Value::PlainValue(p) => (p.space_id, VAULT_DIRECTORY, p.directory_id),
        Value::Asset(a) => (a.space_id, ASSET_DIRECTORY, a.directory_id),
        Value::Secret(s) => (s.space_id.unwrap(), VAULT_DIRECTORY, s.directory_id),
        _ => unreachable!(),
    }
}

impl Row {
    pub(super) fn index(&mut self) -> Result<()> {
        let v = self.value.as_ref().unwrap();
        let claim = &mut self.claims;
        let mut add = |s, id| {
            self.references.insert((s, id));
        };
        match v {
            Value::Whole(e) => match e {
                Entity::UserKey(k) => match &k.material {
                    UserKeyMaterial::WebAuthnKey(w) => {
                        claim.push(Claim::Credential(w.credential_id.0.clone()));
                        claim.push(Claim::PublicKey(k.user_id, w.public_key.0.clone()));
                    }
                    UserKeyMaterial::P256SigningKey(w) => {
                        claim.push(Claim::PublicKey(k.user_id, w.public_key.to_vec()))
                    }
                    UserKeyMaterial::ExternalSigningKey(w) => {
                        claim.push(Claim::PublicKey(k.user_id, w.public_key.to_vec()))
                    }
                },
                Entity::UserInviteKey(k) => claim.push(Claim::CopyKey(k.public_key)),
                Entity::NodeInviteKey(k) => claim.push(Claim::CopyKey(k.public_key)),
                Entity::AgentSessionInviteKey(k) => claim.push(Claim::CopyKey(k.public_key)),
                Entity::UserRecoveryKey(k) => claim.push(Claim::CopyKey(k.public_key)),
                Entity::AgentSigningKey(k) => claim.push(Claim::AgentKey(k.public_key)),
                Entity::Instance(i) if i.state == InstanceTarget::RunServing => claim.push(
                    Claim::Serving(i.deployment.deployment_id, i.instance_ordinal),
                ),
                Entity::Ingress(i) => claim.push(Claim::Name(INGRESS, i.hostname.0.clone())),
                Entity::AcmeIssuanceAttempt(a)
                    if matches!(
                        a.state,
                        AcmeIssuanceState::Requested
                            | AcmeIssuanceState::ChallengePosted
                            | AcmeIssuanceState::ChallengeReady
                    ) =>
                {
                    claim.push(Claim::Name(ACME_ISSUANCE, a.hostname.0.clone()))
                }
                Entity::NixStoreGeneration(g) => {
                    claim.push(Claim::Name(NIX_STORE_GENERATION, g.repo.0.clone()))
                }
                Entity::Space(s) => claim.push(Claim::Name(SPACE, s.name.0.clone())),
                Entity::ServiceAccount(s) => {
                    claim.push(Claim::Name(SERVICE_ACCOUNT, s.name.0.clone()))
                }
                Entity::AuthzGrantTemplate(t) => {
                    claim.push(Claim::Name(GRANT_TEMPLATE, t.name.0.clone()))
                }
                Entity::AuthzGrant(g) => {
                    if let Some(name) = &g.name {
                        claim.push(Claim::Name(GRANT, name.0.clone()));
                    }
                }
                Entity::SpaceDomainPolicy(p) => {
                    claim.push(Claim::Name(SPACE_DOMAIN_POLICY, p.name.0.clone()))
                }
                Entity::NodeAccessPolicy(p) => {
                    claim.push(Claim::Name(NODE_ACCESS_POLICY, p.name.0.clone()))
                }
                Entity::CustodianPair(p) => claim.push(Claim::Pair(p.key_id, p.holder())),
                _ => {}
            },
            Value::Deployment(d) => {
                let spec = d.spec.as_container();
                let node = host(d);
                claim.push(Claim::DeploymentName(d.space_id.0, d.name.dns_label()));
                claim.push(Claim::Volume(d.volume_id.unwrap_or(d.id)));
                let mut forwards = BTreeSet::new();
                for f in &spec.networking.port_forwarding {
                    if !forwards.insert((f.protocol, f.host_port)) {
                        return Err(Error::Law(&law::NETWORKING_CONFIG_PORT_FORWARDS_DISTINCT));
                    }
                    claim.push(Claim::Forward(node, f.protocol, f.host_port));
                }
                references::deployment(d, |(s, id)| add(s, id));
            }
            Value::Node(n) => {
                if matches!(
                    n.status,
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
                ) {
                    claim.push(Claim::UnderlayV6(matches!(
                        n.reported.underlay_address,
                        NodeReportedUnderlayAddress::IPv6Address(_)
                    )));
                    claim.push(Claim::WgKey(n.reported.wg_public_key));
                }
                claim.push(Claim::Name(NODE, n.operator.name.0.clone()));
                claim.push(Claim::TlsKey(n.reported.tls_key_fingerprint));
                if let Some(principal) = n.principal_id {
                    claim.push(Claim::Principal(principal));
                }
                if let Some(r) = n.profile_reference() {
                    add(NODE_PROFILE, r.profile_id);
                }
                if let Some(id) = n.invite {
                    add(NODE_INVITE, id);
                }
            }
            Value::SystemConfig(c) => references::visible_settings(c, |s, id, _| add(s, id)),
            Value::Secret(s) => {
                claim.push(Claim::Secret(s.space_id, s.directory_id, s.key.0.clone()))
            }
            Value::Asset(a) => add(ASSET_CONTENT, a.content_id),
            Value::User(u) => {
                if let Some(id) = u.invite {
                    add(USER_INVITE, id);
                }
            }
            Value::UserInvite(i) if self.version == 1 => {
                references::invite(i, |(s, id)| add(s, id))
            }
            Value::UserInvite(_) => {}
            Value::AgentSessionInvite(i) => add(USER, i.user_id),
            Value::GuardKeyRecovery(r) => {
                let to = &r.recipient;
                claim.push(Claim::Copy(
                    (GUARD_KEY, r.guard_key_id),
                    to.recipient_id,
                    to.version.0,
                ));
                add(GUARD_KEY, r.guard_key_id);
            }
            Value::CustodialKeyRecovery(r) => {
                let to = &r.recipient;
                claim.push(Claim::Copy(
                    (CUSTODIAL_KEY, r.key_id),
                    to.recipient_id,
                    to.version.0,
                ));
                add(CUSTODIAL_KEY, r.key_id);
            }
            Value::VaultDirectory(_)
            | Value::PlainValue(_)
            | Value::AssetDirectory(_)
            | Value::InstanceSession(_)
            | Value::AssetContent(_)
            | Value::NodeProfile(_)
            | Value::NodeInvite(_) => {}
        }
        if matches!(
            v,
            Value::PlainValue(_)
                | Value::Asset(_)
                | Value::VaultDirectory(_)
                | Value::AssetDirectory(_)
        ) || matches!(v,Value::Secret(s) if s.space_id.is_some())
        {
            let (space, parent, id) = directory(v);
            add(SPACE, space.0);
            if let Some(id) = id {
                add(parent, id);
            }
        }
        Ok(())
    }
}

const LOW: Key = (0, 0);
const HIGH: Key = (u32::MAX, u64::MAX);

impl CoreVerifier {
    pub(super) fn referring(&self, k: Key) -> impl Iterator<Item = Key> + '_ {
        self.incoming
            .range((k, LOW)..=(k, HIGH))
            .map(|(_, source)| *source)
    }

    pub(super) fn owner(&self, claim: Claim) -> Option<Key> {
        let (_, key) = self
            .claims
            .range((claim.clone(), LOW)..=(claim, HIGH))
            .next()?;
        Some(*key)
    }

    pub(super) fn bound(&self, principal: u32) -> Option<u64> {
        let (_, node) = self.owner(Claim::Principal(principal))?;
        Some(node)
    }

    fn check_retired(
        &self,
        copy: &WrappingKeyRef,
        current: &datamodel::control::RecipientEntry,
        material: Key,
        law: &'static Law,
    ) -> Result<()> {
        let current = WrappingKeyRef::from(current);
        let stays = self
            .referring(material)
            .any(|k| match self.rows[&k].value.as_ref() {
                Some(Value::CustodialKeyRecovery(c)) => c.recipient == current,
                Some(Value::GuardKeyRecovery(c)) => c.recipient == current,
                _ => false,
            });
        crate::hold(*copy != current && stays, law)
    }

    fn check_pin(
        &self,
        k: Key,
        version: PositiveU32,
        owner: Option<SpaceNumber>,
        in_reach: &'static Law,
    ) -> Result<()> {
        let v = self.get(k)?;
        // IDs are never reused, updates are contiguous, and a file cannot
        // change space. Its live version bounds all historical pins.
        crate::hold(
            version.0 != 0 && version.0 <= self.rows[&k].version,
            match k.0 {
                SECRET => &law::SECRET_REF_VERSION_EXISTS,
                PLAIN_VALUE => &law::PLAIN_VALUE_REF_VERSION_EXISTS,
                _ => &law::ASSET_REF_VERSION_EXISTS,
            },
        )?;
        let space = match v {
            Value::Secret(s) if !internal(s) => s.space_id,
            Value::Asset(a) => Some(a.space_id),
            Value::PlainValue(p) => Some(p.space_id),
            _ => return Err(Error::Denied),
        };
        let reachable = match owner {
            Some(id) => space == Some(id) || space == Some(SpaceNumber(1)),
            None => k.0 != SECRET || space.is_none(),
        };
        crate::hold(reachable, in_reach)
    }

    pub(super) fn check_row(
        &self,
        control: &::control::Verified,
        proof_head: [u8; 32],
        key: Key,
        previous: Option<&Value>,
        creates: &BTreeSet<Key>,
    ) -> Result<()> {
        let state = &control.state;
        let row = &self.rows[&key];
        let Some(v) = &row.value else {
            if let Some(by) = self
                .referring(key)
                .find(|(s, _)| validation::holds_reference(*s, key.0))
            {
                return Err(Error::Referenced {
                    series: key.0,
                    id: key.1,
                    by,
                });
            }
            return match previous {
                Some(Value::CustodialKeyRecovery(old)) => self.check_retired(
                    &old.recipient,
                    ::control::custody_recipient(state),
                    (CUSTODIAL_KEY, old.key_id),
                    &law::CUSTODIAL_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY,
                ),
                Some(Value::GuardKeyRecovery(old)) => self.check_retired(
                    &old.recipient,
                    ::control::guard_recipient(state),
                    (GUARD_KEY, old.guard_key_id),
                    &law::GUARD_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY,
                ),
                _ => Ok(()),
            };
        };
        for c in &row.claims {
            let owners = |claim: Claim| self.claims.range((claim.clone(), LOW)..=(claim, HIGH));
            match c {
                Claim::UnderlayV6(_) => {}
                Claim::Listener(node, port) => {
                    if owners(Claim::Forward(*node, PortForwardProtocol::Tcp, *port))
                        .next()
                        .is_some()
                    {
                        return Err(Error::Law(
                            &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
                        ));
                    }
                    let Value::Whole(Entity::Ingress(i)) = v else {
                        unreachable!()
                    };
                    let selected = validation::ingress::selectors(i);
                    for (_, peer) in owners(c.clone()) {
                        let Value::Whole(Entity::Ingress(other)) = self.get(*peer)? else {
                            unreachable!()
                        };
                        if key != *peer && validation::ingress::selectors(other) != selected {
                            return Err(Error::Law(&law::INGRESS_SHARED_PORT_SELECTORS));
                        }
                    }
                }
                Claim::Forward(node, PortForwardProtocol::Tcp, port)
                    if owners(Claim::Listener(*node, *port)).next().is_some() =>
                {
                    return Err(Error::Law(
                        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
                    ));
                }
                _ if owners(c.clone()).nth(1).is_some() => {
                    return Err(Error::Law(match c {
                        Claim::Name(INGRESS, _) => &law::INGRESS_HOSTNAME_UNIQUE,
                        Claim::Name(ACME_ISSUANCE, _) => {
                            &law::ACME_ISSUANCE_ATTEMPT_ONE_OPEN_ATTEMPT
                        }
                        Claim::Name(NIX_STORE_GENERATION, _) => {
                            &law::NIX_STORE_GENERATION_NIX_STORE_GENERATION_REPO
                        }
                        Claim::Name(SPACE, _) => &law::SPACE_SPACE_NAME,
                        Claim::Name(SERVICE_ACCOUNT, _) => {
                            &law::SERVICE_ACCOUNT_SERVICE_ACCOUNT_NAME
                        }
                        Claim::Name(GRANT_TEMPLATE, _) => {
                            &law::AUTHZ_GRANT_TEMPLATE_AUTHZ_TEMPLATE_NAME
                        }
                        Claim::Name(GRANT, _) => &law::AUTHZ_GRANT_AUTHZ_GRANT_NAME,
                        Claim::Name(SPACE_DOMAIN_POLICY, _) => {
                            &law::SPACE_DOMAIN_POLICY_DOMAIN_POLICY_NAME
                        }
                        Claim::Name(NODE_ACCESS_POLICY, _) => {
                            &law::NODE_ACCESS_POLICY_NODE_ACCESS_POLICY_NAME
                        }
                        Claim::Name(..) => &law::NODE_NODE_NAME,
                        Claim::TlsKey(_) => &law::NODE_TLS_KEY,
                        Claim::WgKey(_) => &law::NODE_MEMBER_WG_PUBLIC_KEY,
                        Claim::DeploymentName(..) => &law::DEPLOYMENT_DEPLOYMENT_IDENTITY,
                        Claim::Volume(_) => &law::DEPLOYMENT_VOLUME_HELD_ONCE,
                        Claim::Forward(..) | Claim::Listener(..) => {
                            &law::DEPLOYMENT_HOST_PORT_FORWARDED_ONCE
                        }
                        Claim::Serving(..) => &law::INSTANCE_SERVING_SLOT,
                        Claim::AgentKey(_) => &law::AGENT_SIGNING_KEY_ONE_KEY,
                        Claim::Secret(..) => &law::SECRET_SECRET_SIBLING_KEY,
                        Claim::Principal(_) => &law::NODE_ONE_NODE_PER_PRINCIPAL,
                        Claim::Copy((GUARD_KEY, _), ..) => &law::GUARD_KEY_RECOVERY_ONE_PER_KEY,
                        Claim::Copy(..) => &law::CUSTODIAL_KEY_RECOVERY_ONE_PER_KEY,
                        Claim::Pair(_, Holder::Entitlement(_)) => {
                            &law::CUSTODIAN_PAIR_ONE_PER_ENTITLEMENT
                        }
                        Claim::Pair(..) => &law::CUSTODIAN_PAIR_ONE_LEADER_PAIR,
                        // The three link keys state this law in the same words.
                        Claim::CopyKey(_) => &law::USER_INVITE_KEY_UNIQUE_COPY,
                        Claim::Credential(_) | Claim::PublicKey(..) | Claim::UnderlayV6(_) => {
                            return Err(Error::Invalid("conflicting core claims"));
                        }
                    }));
                }
                _ => {}
            }
        }
        for &target in &row.references {
            crate::hold(
                !creates.contains(&target),
                if key.0 == INGRESS && target.0 == DEPLOYMENT {
                    &law::INGRESS_EXISTING_TARGETS
                } else {
                    &law::REFERENCES_NAMED_EXISTS_WHEN_WRITTEN
                },
            )?;
            if key.0 == INSTANCE && target.0 == DEPLOYMENT {
                continue;
            }
            self.get(target)?;
        }
        match v {
            Value::Deployment(d) => {
                let Value::Node(n) = self.get((NODE, host(d)))? else {
                    unreachable!()
                };
                let prior = match previous {
                    Some(Value::Deployment(old)) => Some(old.as_ref()),
                    _ => None,
                };
                validation::deployment::placement(d, n.status)?;
                if let Some(request) = validation::deployment::changed_resources(d, prior) {
                    let host = n
                        .reported
                        .capacity
                        .as_ref()
                        .ok_or(Error::Law(&law::DEPLOYMENT_RESOURCES_WITHIN_NODE_CAPACITY))?;
                    validation::deployment::capacity(
                        request,
                        host.memory_bytes,
                        host.cpu_count,
                        |kind| host.devices.iter().filter(|dev| dev.kind == kind).count(),
                    )?;
                }
                self.dependencies(d)?;
                for k in self.referring(key) {
                    match self.get(k)? {
                        Value::Deployment(other) => self.dependencies(other)?,
                        Value::Whole(Entity::Ingress(i)) => self.ingress(i)?,
                        _ => {}
                    }
                }
            }
            Value::Node(n) => {
                let opposite = Claim::UnderlayV6(matches!(
                    n.reported.underlay_address,
                    NodeReportedUnderlayAddress::IPv4Address(_)
                ));
                if matches!(
                    n.status,
                    NodeLifecycleStatus::EnrollmentRequested
                        | NodeLifecycleStatus::MemberActive
                        | NodeLifecycleStatus::MemberDraining
                ) && self
                    .claims
                    .range((opposite.clone(), LOW)..=(opposite, HIGH))
                    .next()
                    .is_some()
                {
                    return Err(Error::Invalid(
                        "node underlay address family differs from members",
                    ));
                }
                if !matches!(
                    n.status,
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
                ) && self.referring(key).any(|(s, _)| s == DEPLOYMENT)
                {
                    return Err(Error::Rule(Rule::NodeHasDeployments));
                }
            }
            Value::Whole(Entity::Ingress(i)) => self.ingress(i)?,
            Value::Whole(Entity::NetworkPolicy(p)) => {
                let space = |peer: &NetworkPolicyPeer| -> Result<SpaceNumber> {
                    match &peer.target {
                        NetworkPolicyPeerTarget::SpacePeer(s) => Ok(s.space_id),
                        NetworkPolicyPeerTarget::DeploymentPeer(d) => {
                            Ok(self.deployment(d.deployment_id)?.space_id)
                        }
                    }
                };
                if space(&p.source)? == space(&p.destination)? {
                    return Err(Error::Law(&law::NETWORK_POLICY_PEERS_IN_DIFFERENT_SPACES));
                }
            }
            Value::UserInvite(i) if previous.is_none() => {
                for offer in &i.grants {
                    match offer {
                        UserInviteGrants::AuthzRules(r) => grants::rules(r)?,
                        UserInviteGrants::AuthzTemplateGrant(b) => self.template(b)?,
                    }
                }
            }
            Value::Whole(Entity::AuthzGrant(g)) => self.binding(g)?,
            Value::Whole(Entity::CustodianPair(p)) => {
                let Value::Whole(Entity::CustodialKey(k)) = self.get((CUSTODIAL_KEY, p.key_id))?
                else {
                    unreachable!()
                };
                let Value::SystemConfig(config) = self.get((SYSTEM_CONFIG, 1))? else {
                    unreachable!()
                };
                let suite = config.custody_suite;
                crate::custody::check_pair(control, proof_head, suite, (**k).clone(), p)?;
            }
            Value::CustodialKeyRecovery(r) if previous.is_none() => {
                let Value::Whole(Entity::CustodialKey(k)) = self.get((CUSTODIAL_KEY, r.key_id))?
                else {
                    unreachable!()
                };
                crate::hold(
                    k.public_key().is_some(),
                    &law::CUSTODIAL_KEY_RECOVERY_ACTIVE_RECIPIENT,
                )?;
                let Value::SystemConfig(config) = self.get((SYSTEM_CONFIG, 1))? else {
                    unreachable!()
                };
                crate::hold(
                    (config.custody_suite == CustodySuite::Standard)
                        == matches!(
                            r.material,
                            public::CustodialKeyRecoveryMaterial::Standard(_)
                        ),
                    &law::CUSTODIAL_KEY_RECOVERY_SUITE,
                )?;
                if let public::CustodialKeyRecoveryMaterial::Threshold(points) = &r.material {
                    crate::hold(
                        k.public_key().is_some_and(|public| {
                            crate::custody::sums(
                                points.custodian_point,
                                points.leader_point,
                                public,
                            )
                        }),
                        &law::CUSTODIAL_KEY_RECOVERY_BINDING,
                    )?;
                }
                crate::hold(
                    r.recipient == ::control::custody_recipient(state).into(),
                    &law::RECOVERY_COVERAGE_CURRENT_RECIPIENT,
                )?;
            }
            Value::GuardKeyRecovery(r) if previous.is_none() => {
                let Value::Whole(Entity::GuardKey(k)) = self.get((GUARD_KEY, r.guard_key_id))?
                else {
                    unreachable!()
                };
                crate::hold(
                    k.commitment.is_some(),
                    &law::GUARD_KEY_RECOVERY_ESTABLISHED_VERSION,
                )?;
                crate::hold(
                    r.recipient == ::control::guard_recipient(state).into(),
                    &law::RECOVERY_COVERAGE_CURRENT_RECIPIENT,
                )?;
            }
            Value::Whole(Entity::AuthzGrantTemplate(_)) => {
                for k in self.referring(key) {
                    if let Value::Whole(Entity::AuthzGrant(g)) = self.get(k)? {
                        self.binding(g)?;
                    }
                }
            }
            Value::SystemConfig(c) => {
                let mut result = Ok(());
                references::visible_settings(c, |s, id, version| {
                    if result.is_ok() {
                        result = self.check_pin(
                            (s, id),
                            version,
                            None,
                            &law::SYSTEM_CONFIG_SYSTEM_CREDENTIALS,
                        );
                    }
                });
                result?;
                if let public::ClusterSettingsHost::SelfHosted(h) = &c.settings.host
                    && h.public.listen.overlaps(&h.cluster.listen)
                {
                    return Err(Error::Law(&law::SYSTEM_CONFIG_LISTENERS_DISJOINT));
                }
            }
            Value::PlainValue(_)
            | Value::Asset(_)
            | Value::VaultDirectory(_)
            | Value::AssetDirectory(_)
            | Value::Secret(_) => {
                if matches!(v,Value::Secret(s) if s.space_id.is_none()) {
                    return Ok(());
                }
                let (space, series, mut parent) = directory(v);
                let (cycle, above) = match series {
                    VAULT_DIRECTORY => (
                        &law::VAULT_DIRECTORY_NO_PARENT_CYCLE,
                        &law::VAULT_DIRECTORY_PARENT_IN_SPACE,
                    ),
                    _ => (
                        &law::ASSET_DIRECTORY_NO_PARENT_CYCLE,
                        &law::ASSET_DIRECTORY_PARENT_IN_SPACE,
                    ),
                };
                let mut in_space = match v {
                    Value::PlainValue(_) => &law::PLAIN_VALUE_DIRECTORY_IN_SPACE,
                    Value::Secret(_) => &law::SECRET_DIRECTORY_IN_SPACE,
                    Value::Asset(_) => &law::ASSET_DIRECTORY_IN_SPACE,
                    _ => above,
                };
                let mut seen = BTreeSet::new();
                while let Some(id) = parent {
                    crate::hold(seen.insert(id), cycle)?;
                    let (owner, _, next) = directory(self.get((series, id))?);
                    crate::hold(space == owner, in_space)?;
                    in_space = above;
                    parent = next;
                }
                if let Value::Asset(a) = v
                    && let Value::AssetContent(c) = self.get((ASSET_CONTENT, a.content_id))?
                    && matches!(c.state, AssetContentState::Deleting(_))
                {
                    return Err(Error::Denied);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn binding(&self, g: &AuthzGrant) -> Result<()> {
        if let AuthzGrantGrant::AuthzTemplateGrant(b) = &g.grant {
            self.template(b)?;
        }
        if let AuthzGrantUsers::AuthzExactUsers(users) = &g.users {
            for &id in &users.users {
                let Value::User(u) = self.get((USER, id))? else {
                    unreachable!()
                };
                if !matches!(u.status, UserStatus::Active | UserStatus::RecoveringLocked) {
                    return Err(Error::Law(&law::AUTHZ_EXACT_USERS_APPROVED));
                }
            }
        }
        Ok(())
    }

    fn template(&self, b: &AuthzTemplateGrant) -> Result<()> {
        let Value::Whole(Entity::AuthzGrantTemplate(t)) =
            self.get((GRANT_TEMPLATE, b.template_id))?
        else {
            unreachable!()
        };
        grants::expand(t, b)?;
        Ok(())
    }

    fn dependencies(&self, d: &public::Deployment) -> Result<()> {
        let node = host(d);
        let Value::Node(n) = self.get((NODE, node))? else {
            unreachable!()
        };
        if !n.worker()
            || !matches!(
                n.status,
                NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
            )
        {
            return Err(Error::Law(&law::DEPLOYMENT_PLACEMENT_NODES_ARE_MEMBERS));
        }
        for a in &d.dependencies.addresses {
            let other = self.deployment(a.deployment_id)?;
            validation::deployment::address(
                d,
                a,
                other.space_id,
                other.spec.as_container().networking.mode,
            )?;
        }
        for m in &d.dependencies.volumes {
            let other = self.deployment(m.deployment_id)?;
            let has_volume = !matches!(
                other.spec.as_container().container.runtime.default_volume,
                public::ContainerRuntimeDefaultVolume::NoVolume(_)
            );
            validation::deployment::mount(d, other.id, other.space_id, host(other), has_volume)?;
        }
        let mut result = Ok(());
        deployments::pins(&d.dependencies, |s, id, v| {
            if result.is_ok() {
                result = self.check_pin(
                    (s, id),
                    v,
                    Some(d.space_id),
                    &law::DEPLOYMENT_PINNED_VALUES_IN_REACH,
                );
            }
        });
        result
    }

    fn ingress(&self, i: &Ingress) -> Result<()> {
        let d = self.deployment(i.deployment_id().ok_or(Error::Malformed)?)?;
        if d.spec.as_container().networking.mode != NetworkingMode::Virtual {
            return Err(Error::Law(&law::INGRESS_TARGET_VIRTUAL_TARGET));
        }
        if let Some(s) = i.certificate_secret() {
            self.check_pin(
                (SECRET, s.secret_id),
                s.version,
                Some(d.space_id),
                &law::INGRESS_CERTIFICATE_IN_REACH,
            )?;
        }
        validation::ingress::placement(i, host(d))
    }
}

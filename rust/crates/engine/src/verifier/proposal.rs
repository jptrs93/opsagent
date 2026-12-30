//! Reverse references and exclusive claims are maintained as rows change.
//! Checking the final owners allows two records to exchange a name or port.
use super::*;
use crate::permissions::grants;
use crate::{Rule, law};
use datamodel::custody::Holder;
use datamodel::laws::Law;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Claim {
    CopyKey([u8; 32]),
    Name(u32, String),
    ScopedName(u32, Option<SpaceNumber>, String),
    Sibling(u32, Option<SpaceNumber>, Option<u64>, [u8; 32]),
    Connectivity(u32),
    Inventory(u32),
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
    Secret(SystemSecretPurpose, Option<String>),
    MemberKey(Vec<u8>),
    Copy(Key, u32, u32),
    Pair(u64, Holder),
    PairPoint(u64, [u8; 32]),
}

pub(super) fn directory(v: &CoreView) -> (SpaceNumber, u32, Option<u64>) {
    match v {
        CoreView::VaultDirectory(d) => (d.space_id(), VAULT_DIRECTORY, d.parent_id()),
        CoreView::AssetDirectory(d) => (d.space_id(), ASSET_DIRECTORY, d.parent_id()),
        CoreView::PlainValuePlacement(p) => (p.space_id(), VAULT_DIRECTORY, p.directory_id()),
        CoreView::AssetPlacement(a) => (a.space_id(), ASSET_DIRECTORY, a.directory_id()),
        CoreView::SecretPlacement(s) => (s.space_id().unwrap(), VAULT_DIRECTORY, s.directory_id()),
        _ => unreachable!(),
    }
}

fn holds_underlay_v6(n: &visible::NodeView<&[u8]>) -> bool {
    matches!(
        n.reported().underlay_address(),
        NodeReportedUnderlayAddressView::IPv6Address(_)
    )
}

impl Row {
    pub(super) fn index(&mut self) -> Result<()> {
        let v = self.value.as_ref().unwrap();
        let claim = &mut self.claims;
        let mut add = |s, id| {
            self.references.insert((s, id));
        };
        let name = |series, name: &str| Claim::Name(series, name.to_owned());
        match v {
            CoreView::Whole(e) => match e {
                EntityView::ParticipantConnectivity(v) => {
                    claim.push(Claim::Connectivity(v.principal_id()))
                }
                EntityView::UserKey(k) => {
                    let public_key = match k.material() {
                        UserKeyMaterialView::WebAuthnKey(w) => {
                            claim.push(Claim::Credential(w.credential_id().to_vec()));
                            w.public_key().to_vec()
                        }
                        UserKeyMaterialView::P256SigningKey(w) => w.public_key().to_vec(),
                        UserKeyMaterialView::ExternalSigningKey(w) => w.public_key().to_vec(),
                    };
                    claim.push(Claim::PublicKey(k.user_id(), public_key));
                }
                EntityView::UserInviteKey(k) => claim.push(Claim::CopyKey(k.public_key())),
                EntityView::NodeInviteKey(k) => claim.push(Claim::CopyKey(k.public_key())),
                EntityView::AgentSessionInviteKey(k) => claim.push(Claim::CopyKey(k.public_key())),
                EntityView::UserRecoveryKey(k) => claim.push(Claim::CopyKey(k.public_key())),
                EntityView::AgentSigningKey(k) => claim.push(Claim::AgentKey(k.public_key())),
                EntityView::Instance(i) if i.state() == InstanceTarget::RunServing => claim.push(
                    Claim::Serving(i.deployment().deployment_id(), i.instance_ordinal()),
                ),
                EntityView::Ingress(i) => claim.push(name(INGRESS, i.hostname())),
                EntityView::AcmeIssuanceAttempt(a)
                    if matches!(
                        a.state(),
                        AcmeIssuanceState::Requested
                            | AcmeIssuanceState::ChallengePosted
                            | AcmeIssuanceState::ChallengeReady
                    ) =>
                {
                    claim.push(name(ACME_ISSUANCE, a.hostname()))
                }
                EntityView::NixStoreGeneration(g) => {
                    claim.push(name(NIX_STORE_GENERATION, g.repo()))
                }
                EntityView::Space(s) => claim.push(name(SPACE, s.name())),
                EntityView::Source(s) => {
                    claim.push(Claim::ScopedName(SOURCE, s.space_id(), s.name().to_owned()))
                }
                EntityView::ClusterServiceAccount(s) => {
                    claim.push(name(CLUSTER_SERVICE_ACCOUNT, s.name()))
                }
                EntityView::SpaceServiceAccount(s) => claim.push(Claim::ScopedName(
                    SPACE_SERVICE_ACCOUNT,
                    Some(s.space_id()),
                    s.name().to_owned(),
                )),
                EntityView::ClusterGrantTemplate(t) => {
                    claim.push(name(CLUSTER_GRANT_TEMPLATE, t.name()))
                }
                EntityView::SpaceGrantTemplate(t) => claim.push(Claim::ScopedName(
                    SPACE_GRANT_TEMPLATE,
                    t.space_id(),
                    t.name().to_owned(),
                )),
                EntityView::ClusterGrant(g) => {
                    claim.extend(g.name().map(|n| name(CLUSTER_GRANT, n)))
                }
                EntityView::SpaceGrant(g) => claim.extend(
                    g.name()
                        .map(|n| Claim::ScopedName(SPACE_GRANT, Some(g.space_id()), n.to_owned())),
                ),
                EntityView::NodeAccessPolicy(p) => claim.push(name(NODE_ACCESS_POLICY, p.name())),
                EntityView::CustodianPair(p) => {
                    claim.push(Claim::Pair(p.key_id(), p.holder().into()));
                    claim.push(Claim::PairPoint(p.key_id(), p.custodian_point()));
                }
                _ => {}
            },
            CoreView::Deployment(d) => {
                let d = d.as_ref();
                let node = deployments::node(&d);
                claim.push(Claim::DeploymentName(
                    d.space_id().0,
                    DeploymentName(d.name().to_owned()).dns_label(),
                ));
                claim.push(Claim::Volume(d.volume_id().unwrap_or(d.id())));
                let mut forwards = BTreeSet::new();
                for f in d.spec().as_container().networking().port_forwarding() {
                    if !forwards.insert((f.protocol(), f.host_port())) {
                        return Err(Error::Law(&law::NETWORKING_CONFIG_PORT_FORWARDS_DISTINCT));
                    }
                    if let Some(node) = node {
                        claim.push(Claim::Forward(node, f.protocol(), f.host_port()));
                    }
                }
                references::deployment(&d, |(s, id)| add(s, id));
            }
            CoreView::Node(n) => {
                let n = n.as_ref();
                let reported = n.reported();
                if matches!(
                    n.status(),
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
                ) {
                    claim.push(Claim::UnderlayV6(holds_underlay_v6(&n)));
                    claim.push(Claim::MemberKey(n.signing_key().public_key().to_vec()));
                    claim.push(Claim::WgKey(reported.wg_public_key()));
                }
                claim.push(name(NODE, n.operator().name()));
                claim.push(Claim::TlsKey(reported.tls_key_fingerprint()));
                if let Some(r) = n.profile_reference() {
                    add(NODE_PROFILE, r.profile_id());
                }
                if let Some(id) = n.invite() {
                    add(NODE_INVITE, id);
                }
            }
            CoreView::SystemConfig(c) => {
                references::visible_settings(&c.as_ref(), |s, id, _| add(s, id))
            }
            CoreView::Secret(s) => {
                if let Some(space) = s.space_id() {
                    add(SPACE, space.0);
                }
                if let Some(purpose) = s.purpose().filter(|p| p.is_internal()) {
                    claim.push(Claim::Secret(
                        purpose,
                        s.ingress_hostname().map(str::to_owned),
                    ));
                }
            }
            CoreView::PlainValue(p) => add(SPACE, p.space_id().0),
            CoreView::UserProfile(p) => add(USER, p.user_id()),
            CoreView::User(u) => {
                if let Some(id) = u.invite() {
                    add(USER_INVITE, id);
                }
            }
            CoreView::UserInvite(i) if self.version == 1 => {
                references::invite(&i.as_ref(), |(s, id)| add(s, id))
            }
            CoreView::UserInvite(_) => {}
            CoreView::AgentSessionInvite(i) => add(USER, i.user_id()),
            CoreView::PrincipalInventory(v) => claim.push(Claim::Inventory(v.principal_id())),
            CoreView::GuardKeyRecovery(r) => {
                let (to, key) = (r.recipient(), (GUARD_KEY, r.guard_key_id()));
                claim.push(Claim::Copy(key, to.recipient_id(), to.version().0));
                add(key.0, key.1);
            }
            CoreView::CustodialKeyRecovery(r) => {
                let (to, key) = (r.recipient(), (CUSTODIAL_KEY, r.key_id()));
                claim.push(Claim::Copy(key, to.recipient_id(), to.version().0));
                add(key.0, key.1);
            }
            CoreView::VaultDirectory(_)
            | CoreView::PlainValuePlacement(_)
            | CoreView::AssetPlacement(_)
            | CoreView::SecretPlacement(_)
            | CoreView::AssetDirectory(_)
            | CoreView::InstanceSession(_)
            | CoreView::AssetContent(_)
            | CoreView::NodeProfile(_)
            | CoreView::NodeInvite(_) => {}
        }
        if matches!(
            v,
            CoreView::PlainValuePlacement(_)
                | CoreView::AssetPlacement(_)
                | CoreView::VaultDirectory(_)
                | CoreView::AssetDirectory(_)
        ) || matches!(v, CoreView::SecretPlacement(s) if s.space_id().is_some())
        {
            let (space, parent, id) = directory(v);
            // The only private field in each file or directory is key@3.
            claim.push(Claim::Sibling(parent, Some(space), id, self.parts[0]));
            add(SPACE, space.0);
            if let Some(id) = id {
                add(parent, id);
            }
        } else if matches!(v, CoreView::SecretPlacement(_)) {
            claim.push(Claim::Sibling(VAULT_DIRECTORY, None, None, self.parts[0]));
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

    /// A holder resumes reporting from its own verified history.
    pub fn inventory_position(&self, principal: u32) -> Option<InventoryPosition> {
        let key = self.owner(Claim::Inventory(principal))?;
        let row = self.rows.get(&key)?;
        let CoreView::PrincipalInventory(value) = row.value.as_ref()? else {
            return None;
        };
        let current = ::control::principal(&self.control()?.state, principal)?;
        let same_key =
            value.signing_key().public_key() == current.keys.signing_key.public_key.as_slice();
        Some(InventoryPosition {
            id: key.1,
            version: row.version,
            commitment: row.parts.first().copied().filter(|_| same_key),
        })
    }

    pub(super) fn bound(&self, principal: u32) -> Option<u64> {
        self.bound_in(&self.control()?.state, principal)
    }

    pub(super) fn bound_in(
        &self,
        state: &datamodel::control::ControlState,
        principal: u32,
    ) -> Option<u64> {
        let key = &::control::principal(state, principal)?.keys.signing_key;
        let (_, node) = self.owner(Claim::MemberKey(key.public_key.clone()))?;
        Some(node)
    }

    fn check_retired(
        &self,
        copy: WrappingKeyRefView<&[u8]>,
        current: &datamodel::control::RecipientEntry,
        material: Key,
        law: &'static Law,
    ) -> Result<()> {
        let current = WrappingKeyRef::from(current);
        let stays = self
            .referring(material)
            .any(|k| match self.rows[&k].value.as_ref() {
                Some(CoreView::CustodialKeyRecovery(c)) => {
                    validation::names(&c.recipient(), &current)
                }
                Some(CoreView::GuardKeyRecovery(c)) => validation::names(&c.recipient(), &current),
                _ => false,
            });
        crate::hold(!validation::names(&copy, &current) && stays, law)
    }

    fn check_pin(
        &self,
        k: Key,
        version: PositiveU32,
        owner: Option<SpaceNumber>,
        in_reach: &'static Law,
    ) -> Result<()> {
        let v = self.live(k)?;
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
            CoreView::Secret(s)
                if s.purpose()
                    .is_none_or(|p| p == SystemSecretPurpose::Administrator) =>
            {
                s.space_id()
            }
            CoreView::Whole(EntityView::Asset(a)) => Some(a.space_id()),
            CoreView::PlainValue(p) => Some(p.space_id()),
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
        previous: Option<&CoreView>,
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
                Some(CoreView::CustodialKeyRecovery(old)) => self.check_retired(
                    old.recipient(),
                    ::control::custody_recipient(state),
                    (CUSTODIAL_KEY, old.key_id()),
                    &law::CUSTODIAL_KEY_RECOVERY_DELETE_NEEDS_CURRENT_COPY,
                ),
                Some(CoreView::GuardKeyRecovery(old)) => self.check_retired(
                    old.recipient(),
                    ::control::guard_recipient(state),
                    (GUARD_KEY, old.guard_key_id()),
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
                    let i = Ingress::visible(v);
                    let selected = validation::ingress::selectors(&i);
                    for (_, peer) in owners(c.clone()) {
                        let other = self.get::<Ingress>(peer.1)?;
                        if key != *peer && validation::ingress::selectors(&other) != selected {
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
                Claim::Sibling(..) => {
                    if let Some((_, peer)) = owners(c.clone()).find(|(_, peer)| *peer != key) {
                        return Err(Error::Law(crate::laws::Files::sibling_conflict(
                            key.0, peer.0,
                        )));
                    }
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
                        Claim::ScopedName(SOURCE, ..) => &law::SOURCE_SOURCE_NAME,
                        Claim::Name(CLUSTER_SERVICE_ACCOUNT, _) => {
                            &law::CLUSTER_SERVICE_ACCOUNT_SERVICE_ACCOUNT_NAME
                        }
                        Claim::ScopedName(SPACE_SERVICE_ACCOUNT, ..) => {
                            &law::SPACE_SERVICE_ACCOUNT_SERVICE_ACCOUNT_NAME
                        }
                        Claim::ScopedName(SPACE_GRANT_TEMPLATE, ..) => {
                            &law::SPACE_GRANT_TEMPLATE_TEMPLATE_NAME
                        }
                        Claim::ScopedName(SPACE_GRANT, ..) => &law::SPACE_GRANT_GRANT_NAME,
                        Claim::ScopedName(..) | Claim::Sibling(..) => unreachable!(),
                        Claim::Name(CLUSTER_GRANT_TEMPLATE, _) => {
                            &law::CLUSTER_GRANT_TEMPLATE_TEMPLATE_NAME
                        }
                        Claim::Name(CLUSTER_GRANT, _) => &law::CLUSTER_GRANT_GRANT_NAME,
                        Claim::Name(NODE_ACCESS_POLICY, _) => {
                            &law::NODE_ACCESS_POLICY_NODE_ACCESS_POLICY_NAME
                        }
                        Claim::Name(..) => &law::NODE_NODE_NAME,
                        Claim::Connectivity(_) => &law::PARTICIPANT_CONNECTIVITY_ONE_PER_PRINCIPAL,
                        Claim::Inventory(_) => &law::PRINCIPAL_INVENTORY_ONE_PER_PRINCIPAL,
                        Claim::TlsKey(_) => &law::NODE_TLS_KEY,
                        Claim::WgKey(_) => &law::NODE_MEMBER_WG_PUBLIC_KEY,
                        Claim::DeploymentName(..) => &law::DEPLOYMENT_DEPLOYMENT_IDENTITY,
                        Claim::Volume(_) => &law::DEPLOYMENT_VOLUME_HELD_ONCE,
                        Claim::Forward(..) | Claim::Listener(..) => {
                            &law::DEPLOYMENT_HOST_PORT_FORWARDED_ONCE
                        }
                        Claim::Serving(..) => &law::INSTANCE_SERVING_SLOT,
                        Claim::AgentKey(_) => &law::AGENT_SIGNING_KEY_ONE_KEY,
                        Claim::Secret(..) => &law::SECRET_OWNER,
                        Claim::MemberKey(_) => &law::NODE_ONE_NODE_PER_PRINCIPAL,
                        Claim::Copy((GUARD_KEY, _), ..) => &law::GUARD_KEY_RECOVERY_ONE_PER_KEY,
                        Claim::Copy(..) => &law::CUSTODIAL_KEY_RECOVERY_ONE_PER_KEY,
                        Claim::Pair(_, Holder::Entitlement(_)) => {
                            &law::CUSTODIAN_PAIR_ONE_PER_ENTITLEMENT
                        }
                        Claim::PairPoint(..) => &law::CUSTODIAN_PAIR_VERIFIED_PAIR,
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
            self.live(target)?;
        }
        match v {
            CoreView::Whole(EntityView::Source(s)) => {
                if let Some(p) = s.credential() {
                    let pin = (p.secret_id(), p.version().0);
                    let secret = self.get::<Secret>(pin.0)?;
                    crate::hold(
                        pin.1 > 0
                            && pin.1 <= self.rows[&(SECRET, pin.0)].version
                            && secret.space_id() == s.space_id()
                            && (s.space_id().is_some()
                                || self.system_source_credentials.contains(&pin)),
                        &law::SOURCE_CREDENTIAL_SCOPE,
                    )?;
                    if s.space_id().is_none() {
                        crate::hold(
                            self.all::<Source>().all(|other| {
                                other.credential().is_none_or(|r| r.secret_id() != pin.0)
                                    || other.origin() == s.origin()
                            }),
                            &law::SOURCE_DEDICATED_CREDENTIAL,
                        )?;
                    }
                }
            }
            CoreView::Deployment(d) => {
                let d = d.as_ref();
                let spec = d.spec().as_container();
                let source = spec.source_ref();
                let pin = (source.source_id(), source.version().0);
                let prior = previous.map(Deployment::visible);
                let changed =
                    crate::sources::input_changed(spec, prior.map(|d| d.spec().as_container()));
                if changed || d.scheduling().running() {
                    let current = self.get::<Source>(pin.0)?.to_owned_record()?;
                    crate::hold(
                        crate::sources::available(&current, d.space_id())
                            && (!changed || self.rows[&(SOURCE, pin.0)].version == pin.1),
                        &law::DEPLOYMENT_AUTHORISED_ORIGIN,
                    )?;
                }
                let definition = self
                    .source_definitions
                    .get(&pin)
                    .ok_or(Error::Law(&law::SOURCE_REF_VERSION_EXISTS))?
                    .to_owned_record()?;
                crate::sources::verify_evidence(
                    control.cluster_id,
                    &definition,
                    &spec.to_owned_record()?,
                    d.scheduling().running(),
                )?;
                if let Some(node) = deployments::node(&d) {
                    let n = self.get::<Node>(node)?;
                    let prior = previous.map(Deployment::visible);
                    validation::deployment::placement(&d, n.status())?;
                    if !spec.networking().port_forwarding().is_empty() {
                        self.dynamic_listeners(node, None)?;
                    }
                    if let Some(request) =
                        validation::deployment::changed_resources(&d, prior.as_ref())
                    {
                        let host = n
                            .reported()
                            .capacity()
                            .ok_or(Error::Law(&law::DEPLOYMENT_RESOURCES_WITHIN_NODE_CAPACITY))?;
                        validation::deployment::capacity(
                            &request,
                            host.memory_bytes(),
                            host.cpu_count(),
                            |kind| host.devices().filter(|dev| dev.kind() == kind).count(),
                        )?;
                    }
                }
                self.dependencies(&d, previous.map(Deployment::visible).as_ref())?;
                for (series, id) in self.referring(key) {
                    match series {
                        DEPLOYMENT => {
                            let d = self.get::<Deployment>(id)?;
                            self.dependencies(&d, Some(&d))?
                        }
                        INGRESS => self.ingress(&self.get::<Ingress>(id)?)?,
                        _ => {}
                    }
                }
            }
            CoreView::Node(n) => {
                let n = n.as_ref();
                let opposite = Claim::UnderlayV6(!holds_underlay_v6(&n));
                if matches!(
                    n.status(),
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
                    n.status(),
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
                ) && self.referring(key).any(|(s, _)| s == DEPLOYMENT)
                {
                    return Err(Error::Rule(Rule::NodeHasDeployments));
                }
            }
            CoreView::Whole(EntityView::Instance(i))
                if i.state() == InstanceTarget::RunServing
                    || previous.is_none()
                        && matches!(
                            i.state(),
                            InstanceTarget::Pending | InstanceTarget::RunStandby
                        ) =>
            {
                if row
                    .assignment
                    .as_ref()
                    .is_some_and(|d| deployments::node(&d.as_ref()).is_none())
                {
                    self.dynamic_listeners(i.node_id(), Some(i.id()))?;
                }
            }
            CoreView::Whole(EntityView::Ingress(i)) => self.ingress(&i.as_ref())?,
            CoreView::Whole(EntityView::NetworkPolicy(p)) => {
                crate::policies::network_peers(p, |id| Ok(self.get::<Deployment>(id)?.space_id()))?;
            }
            CoreView::UserInvite(i) if previous.is_none() => {
                grants::check_invite(self, &i.as_ref())?;
            }
            CoreView::Whole(EntityView::ClusterGrantTemplate(_)) => {
                for (_, id) in self.referring(key).filter(|(s, _)| *s == CLUSTER_GRANT) {
                    let g = self.get::<ClusterGrant>(id)?;
                    grants::cluster(
                        self,
                        g.terms(),
                        matches!(
                            g.subjects(),
                            ClusterGrantSubjectsView::AuthzExactClusterServiceAccounts(_)
                        ),
                    )?;
                }
            }
            CoreView::Whole(
                v @ (EntityView::ClusterGrant(_)
                | EntityView::SpaceGrant(_)
                | EntityView::SpaceGrantTemplate(_)),
            ) => {
                let before = match previous {
                    Some(CoreView::Whole(old)) => Some(old),
                    _ => None,
                };
                grants::check(self, v, before)?;
                if matches!(v, EntityView::SpaceGrantTemplate(_)) {
                    for (_, id) in self.referring(key).filter(|(s, _)| *s == SPACE_GRANT) {
                        let g = self.get::<SpaceGrant>(id)?;
                        grants::space(
                            self,
                            g.space_id(),
                            g.terms(),
                            matches!(
                                g.subjects(),
                                SpaceGrantSubjectsView::AuthzExactServiceAccounts(_)
                                    | SpaceGrantSubjectsView::AuthzExactClusterServiceAccounts(_)
                            ),
                        )?;
                    }
                }
            }
            CoreView::Whole(EntityView::CustodianPair(p)) => crate::custody::check_pair(
                control,
                proof_head,
                self.get::<SystemConfig>(1)?.custody_suite(),
                self.get::<CustodialKey>(p.key_id())?.to_owned_record()?,
                &p.to_owned_record()?,
            )?,
            CoreView::CustodialKeyRecovery(r) if previous.is_none() => {
                let public_key = self
                    .get::<CustodialKey>(r.key_id())?
                    .public_key()
                    .ok_or(Error::Law(&law::CUSTODIAL_KEY_RECOVERY_ACTIVE_RECIPIENT))?;
                let suite = self.get::<SystemConfig>(1)?.custody_suite();
                let points = match r.material() {
                    visible::CustodialKeyRecoveryMaterialView::Standard(_) => None,
                    visible::CustodialKeyRecoveryMaterialView::Threshold(points) => Some(points),
                };
                crate::hold(
                    (suite == CustodySuite::Standard) == points.is_none(),
                    &law::CUSTODIAL_KEY_RECOVERY_SUITE,
                )?;
                if let Some(points) = points {
                    crate::hold(
                        crate::custody::sums(
                            points.custodian_point(),
                            points.leader_point(),
                            public_key,
                        ),
                        &law::CUSTODIAL_KEY_RECOVERY_BINDING,
                    )?;
                }
                current_recipient(r.recipient(), ::control::custody_recipient(state))?;
            }
            CoreView::GuardKeyRecovery(r) if previous.is_none() => {
                crate::hold(
                    self.get::<GuardKey>(r.guard_key_id())?
                        .commitment()
                        .is_some(),
                    &law::GUARD_KEY_RECOVERY_ESTABLISHED_VERSION,
                )?;
                current_recipient(r.recipient(), ::control::guard_recipient(state))?;
            }
            CoreView::SystemConfig(c) => {
                let mut result = Ok(());
                references::visible_settings(&c.as_ref(), |s, id, version| {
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
                if let visible::ClusterSettingsHostView::SelfHosted(h) = c.settings().host()
                    && h.public().listen().overlaps(&h.cluster().listen())
                {
                    return Err(Error::Law(&law::SYSTEM_CONFIG_LISTENERS_DISJOINT));
                }
            }
            CoreView::Whole(EntityView::Asset(a)) => {
                if matches!(
                    self.get::<AssetContent>(a.content_id())?.state(),
                    AssetContentStateView::Deleting(_)
                ) {
                    return Err(Error::Denied);
                }
            }
            CoreView::PlainValuePlacement(_)
            | CoreView::AssetPlacement(_)
            | CoreView::VaultDirectory(_)
            | CoreView::AssetDirectory(_)
            | CoreView::SecretPlacement(_) => {
                if matches!(v, CoreView::SecretPlacement(s) if s.space_id().is_none()) {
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
                    CoreView::PlainValuePlacement(_) => {
                        &law::PLAIN_VALUE_PLACEMENT_DIRECTORY_IN_SPACE
                    }
                    CoreView::SecretPlacement(_) => &law::SECRET_PLACEMENT_DIRECTORY_IN_SPACE,
                    CoreView::AssetPlacement(_) => &law::ASSET_PLACEMENT_DIRECTORY_IN_SPACE,
                    _ => above,
                };
                let mut seen = BTreeSet::new();
                while let Some(id) = parent {
                    crate::hold(seen.insert(id), cycle)?;
                    let (owner, _, next) = directory(self.live((series, id))?);
                    crate::hold(space == owner, in_space)?;
                    in_space = above;
                    parent = next;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn dependencies(
        &self,
        d: &visible::DeploymentView<&[u8]>,
        previous: Option<&visible::DeploymentView<&[u8]>>,
    ) -> Result<()> {
        if let Some(account) = d.spec().as_container().service_account()
            && let ServiceAccountRefAccountView::SpaceServiceAccountId(id) = account.account()
        {
            crate::hold(
                self.get::<SpaceServiceAccount>(id)?.space_id() == d.space_id(),
                &law::DEPLOYMENT_LOCAL_ACCOUNT,
            )?;
        }
        if let Some(node) = deployments::node(d) {
            let n = self.get::<Node>(node)?;
            if !n.worker()
                || !matches!(
                    n.status(),
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
                )
            {
                return Err(Error::Law(&law::DEPLOYMENT_PLACEMENT_NODES_ARE_MEMBERS));
            }
        }
        validation::deployment::declared_peers(d, previous, |id| {
            Ok(self
                .get::<Deployment>(id)?
                .spec()
                .as_container()
                .networking()
                .mode())
        })?;
        for a in d.dependencies().addresses() {
            let other = match self.get::<Deployment>(a.deployment_id()) {
                Err(Error::Missing { .. })
                    if previous
                        .is_some_and(|old| old.dependencies().addresses().any(|b| b == a)) =>
                {
                    validation::deployment::address(d, &a, a.space_id(), NetworkingMode::Virtual)?;
                    continue;
                }
                other => other?,
            };
            validation::deployment::address(
                d,
                &a,
                other.space_id(),
                other.spec().as_container().networking().mode(),
            )?;
        }
        for m in d.dependencies().volumes() {
            let other = self.get::<Deployment>(m.deployment_id())?;
            let volume = other.spec().as_container().container().runtime();
            let has_volume = !matches!(
                volume.default_volume(),
                visible::ContainerRuntimeDefaultVolumeView::NoVolume(_)
            );
            validation::deployment::mount(
                d,
                other.id(),
                other.space_id(),
                deployments::node(&other),
                has_volume,
            )?;
        }
        let mut result = Ok(());
        deployments::pins(d.dependencies(), |s, id, v| {
            if result.is_ok() {
                result = self.check_pin(
                    (s, id),
                    v,
                    Some(d.space_id()),
                    &law::DEPLOYMENT_PINNED_VALUES_IN_REACH,
                );
            }
        });
        result
    }

    fn ingress(&self, i: &IngressView<&[u8]>) -> Result<()> {
        let d = self.get::<Deployment>(i.deployment_id().ok_or(Error::Malformed)?)?;
        if d.spec().as_container().networking().mode() != NetworkingMode::Virtual {
            return Err(Error::Law(&law::INGRESS_TARGET_VIRTUAL_TARGET));
        }
        if let Some(s) = i.certificate_secret() {
            self.check_pin(
                (SECRET, s.secret_id()),
                s.version(),
                Some(d.space_id()),
                &law::INGRESS_CERTIFICATE_IN_REACH,
            )?;
        }
        let placement = deployments::node(&d);
        validation::ingress::placement(i, placement)?;
        if let Some(node) = placement {
            self.dynamic_listeners(node, None)?;
        } else {
            for (_, id) in self
                .referring((DEPLOYMENT, d.id()))
                .filter(|(s, _)| *s == INSTANCE)
            {
                let instance = self.get::<Instance>(id)?;
                if instance.state() == InstanceTarget::RunServing {
                    self.dynamic_listeners(instance.node_id(), None)?;
                }
            }
        }
        Ok(())
    }

    // Dedicated listeners use the normal claim index. Dynamic listeners
    // join instance pins to the current ingress records for this host.
    fn dynamic_listeners(&self, node: u64, candidate: Option<u64>) -> Result<()> {
        use InstanceTarget::*;
        let mut forwards = BTreeMap::new();
        let mut publishers = BTreeSet::new();
        for key in self.referring((NODE, node)).filter(|(s, _)| *s == INSTANCE) {
            let i = self.get::<Instance>(key.1)?;
            if i.state() == Finalized || i.state() == Pending && candidate != Some(i.id()) {
                continue;
            }
            let d = self.rows[&key]
                .assignment
                .as_ref()
                .ok_or(Error::Malformed)?;
            if deployments::node(&d.as_ref()).is_some() {
                continue;
            }
            if i.state() == RunServing || candidate == Some(i.id()) {
                publishers.insert(d.id());
            }
            for f in d.spec().as_container().networking().port_forwarding() {
                let port = f.host_port();
                let protocol = f.protocol();
                crate::hold(
                    self.owner(Claim::Forward(node, protocol, port)).is_none()
                        && forwards
                            .insert((protocol, port), d.id())
                            .is_none_or(|prior| prior == d.id()),
                    &law::DEPLOYMENT_HOST_PORT_FORWARDED_ONCE,
                )?;
                crate::hold(
                    protocol != PortForwardProtocol::Tcp
                        || self.owner(Claim::Listener(node, port)).is_none(),
                    &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
                )?;
            }
        }
        let mut selectors = BTreeMap::new();
        for deployment in publishers {
            for (_, id) in self
                .referring((DEPLOYMENT, deployment))
                .filter(|(s, _)| *s == INGRESS)
            {
                let i = self.get::<Ingress>(id)?;
                for port in i.host_ports() {
                    let tcp = PortForwardProtocol::Tcp;
                    crate::hold(
                        !forwards.contains_key(&(tcp, port))
                            && self.owner(Claim::Forward(node, tcp, port)).is_none(),
                        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
                    )?;
                    let peer = selectors
                        .insert(port, id)
                        .or_else(|| self.owner(Claim::Listener(node, port)).map(|k| k.1));
                    if let Some(peer) = peer {
                        crate::hold(
                            validation::ingress::selectors(&i)
                                == validation::ingress::selectors(&self.get::<Ingress>(peer)?),
                            &law::INGRESS_SHARED_PORT_SELECTORS,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn current_recipient(
    copy: WrappingKeyRefView<&[u8]>,
    current: &datamodel::control::RecipientEntry,
) -> Result<()> {
    crate::hold(
        validation::names(&copy, &current.into()),
        &law::RECOVERY_COVERAGE_CURRENT_RECIPIENT,
    )
}

impl grants::State for CoreVerifier {
    fn approved(&self, id: u64) -> Result<bool> {
        Ok(matches!(
            self.get::<User>(id)?.status(),
            UserStatus::Active | UserStatus::RecoveringLocked
        ))
    }
    fn target(&self, kind: u32, id: u64, space: SpaceNumber, added: bool) -> Result<bool> {
        Ok(match kind {
            DEPLOYMENT => self.get::<Deployment>(id)?.space_id() == space,
            SPACE_SERVICE_ACCOUNT => self.get::<SpaceServiceAccount>(id)?.space_id() == space,
            SOURCE => {
                let src = self.get::<Source>(id)?;
                src.space_id().map_or_else(
                    || !added || src.available_to().contains(&space),
                    |s| s == space,
                )
            }
            _ => unreachable!(),
        })
    }
    fn cluster_template(&self, id: u64) -> Result<ClusterGrantTemplate> {
        self.get::<ClusterGrantTemplate>(id)?
            .to_owned_record()
            .map_err(Into::into)
    }
    fn template(&self, id: u64) -> Result<SpaceGrantTemplate> {
        Ok(self.get::<SpaceGrantTemplate>(id)?.to_owned_record()?)
    }
}

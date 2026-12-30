//! What a control decision changes outside control. The leader, full replay
//! and the redacted verifier derive the same list from the public parts of
//! the state before the decision, so none of them takes an effect on the
//! word of another.
use crate::{
    Engine, Entity, EntityType, Error, Mutation, Result,
    control::{LeaderMaterial, matches_node_key, node_key},
    custody, hold, law,
    series::*,
    writer::first_id,
};
use ::control::{Transition, effects_commitment, is_member, leader, principal, standbys};
use datamodel::{
    block::{MutationHeader, MutationKind},
    control::{ControlChanges, ControlState},
    custody::{Holder, Scope},
    entities::core::*,
    laws::Law,
    operations::{CoreRecord, CoreValue, CoreView},
    partitions::unredacted as public,
    views::{core::CustodianPairView, unredacted::NodeView},
    wire::CoreMutation,
};
use std::{
    borrow::Borrow,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Debug, Clone)]
pub(crate) struct Effect {
    /// The law of `control_effects` that calls for it.
    pub law: &'static Law,
    pub header: MutationHeader,
    /// The unredacted value written. Absent on a delete.
    pub public: Option<CoreValue>,
    pub hidden: Hidden,
}

/// The redacted partition of a written value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hidden {
    /// That of the version before, where the entity has one.
    Kept,
    /// What the host supplied: of an admitted node, the seal of a secret.
    Supplied,
}

/// The public facts of the state before a decision that an effect reads.
/// Every list is in increasing order of ID.
#[derive(Debug, Default, Clone)]
pub(crate) struct Inventory {
    pub(crate) bindings: BTreeMap<u32, u64>,
    /// Absent before the settings exist.
    pub suite: Option<CustodySuite>,
    /// Every node, with its version.
    pub nodes: BTreeMap<u64, (u32, public::Node)>,
    /// The next ID of `NODE`, `GUARD_KEY`, `CUSTODIAL_KEY` and `CUSTODIAN_PAIR`.
    pub next: BTreeMap<u32, u64>,
    pub spaces: BTreeSet<u32>,
    pub guard_keys: Vec<GuardKey>,
    pub keys: Vec<CustodialKey>,
    pub pairs: Vec<CustodianPair>,
    /// The keys that are not revoked, each with its version. Filled for a
    /// trust upgrade, like the next two.
    pub user_keys: Vec<(u32, UserSigningKey)>,
    pub agent_keys: Vec<(u32, AgentSigningKey)>,
    /// Each live instance session and its version.
    pub sessions: Vec<(u64, u32)>,
}

impl Inventory {
    /// Read live IDs and versions in order. Only load bodies the decision
    /// needs, and copy just the public records used to derive its effects.
    pub(crate) fn read<I, V>(
        before: Option<&ControlState>,
        t: Option<&Transition>,
        versions: impl Fn(u32) -> I,
        get: impl Fn(u32, u64) -> Result<V>,
        next: impl Fn(u32) -> u64,
    ) -> Result<Self>
    where
        I: Iterator<Item = (u64, u32)>,
        V: Borrow<CoreView>,
    {
        let mut inventory = Self {
            next: [NODE, GUARD_KEY, CUSTODIAL_KEY, CUSTODIAN_PAIR]
                .into_iter()
                .map(|s| (s, next(s)))
                .collect(),
            spaces: versions(SPACE)
                .map(|(id, _)| u32::try_from(id).expect("a space number"))
                .collect(),
            ..Default::default()
        };
        if let Some((id, _)) = versions(SYSTEM_CONFIG).next() {
            inventory.suite =
                Some(SystemConfig::visible(get(SYSTEM_CONFIG, id)?.borrow()).custody_suite());
        }
        for (id, version) in versions(NODE) {
            let node = Node::visible(get(NODE, id)?.borrow()).to_owned_record()?;
            inventory.nodes.insert(id, (version, node));
        }
        if let Some(before) = before {
            inventory.index_bindings(before);
        }
        for (id, _) in versions(GUARD_KEY) {
            inventory
                .guard_keys
                .push(GuardKey::visible(get(GUARD_KEY, id)?.borrow()).to_owned_record()?);
        }
        for (id, _) in versions(CUSTODIAL_KEY) {
            inventory
                .keys
                .push(CustodialKey::visible(get(CUSTODIAL_KEY, id)?.borrow()).to_owned_record()?);
        }
        for (id, _) in versions(CUSTODIAN_PAIR) {
            inventory
                .pairs
                .push(CustodianPair::visible(get(CUSTODIAN_PAIR, id)?.borrow()).to_owned_record()?);
        }
        if t.is_some_and(|t| t.trust_upgraded) {
            for (id, version) in versions(USER_SIGNING_KEY) {
                let record = get(USER_SIGNING_KEY, id)?;
                let key = UserSigningKey::visible(record.borrow());
                if key.status() == UserSigningKeyStatus::Active {
                    inventory.user_keys.push((version, key.to_owned_record()?));
                }
            }
            for (id, version) in versions(AGENT_SIGNING_KEY) {
                let record = get(AGENT_SIGNING_KEY, id)?;
                let key = AgentSigningKey::visible(record.borrow());
                if key.status() != AgentSigningKeyStatus::Revoked {
                    inventory.agent_keys.push((version, key.to_owned_record()?));
                }
            }
            inventory.sessions = versions(INSTANCE_SESSION).collect();
        }
        Ok(inventory)
    }

    pub(crate) fn index_bindings(&mut self, state: &ControlState) {
        self.bindings.clear();
        for (_, node) in self.nodes.values().filter(|(_, n)| member(n)) {
            if let Some(p) =
                ::control::principal_by_key(state, &node.participant_keys().signing_key)
            {
                self.bindings.insert(p.id, node.id);
            }
        }
    }

    pub(crate) fn bound(&self, principal: u32) -> Option<u64> {
        self.bindings.get(&principal).copied()
    }
}

/// What the host supplies, in public parts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Supplied<'a> {
    pub nodes: &'a [public::Node],
    pub leader: Option<&'a LeaderMaterial>,
}

fn header(series: u32, kind: MutationKind, id: u64, version: u32) -> MutationHeader {
    MutationHeader {
        entity_type: series,
        kind,
        entity_id: id,
        version,
        source_id: 0,
    }
}

fn following(version: u32) -> Result<u32> {
    version
        .checked_add(1)
        .ok_or(Error::Exhausted("version exhausted"))
}

fn has_signing_key(node: &public::Node, key: &datamodel::control::SigningKey) -> bool {
    matches_node_key(key, node.signing_key.scheme, &node.signing_key.public_key.0)
}

fn member(node: &public::Node) -> bool {
    matches!(
        node.status,
        NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
    )
}

struct Plan<'a> {
    inventory: &'a Inventory,
    next: BTreeMap<u32, u64>,
    effects: Vec<Effect>,
    /// The place of the one update of each node written so far.
    nodes: BTreeMap<u64, usize>,
    deleted_pairs: BTreeSet<u64>,
}

impl Plan<'_> {
    fn node(&self, id: u64) -> &public::Node {
        let Some(&place) = self.nodes.get(&id) else {
            return &self.inventory.nodes[&id].1;
        };
        let Some(CoreValue::Node(node)) = &self.effects[place].public else {
            unreachable!("the update of a node holds a node")
        };
        node
    }

    fn binds(&self, key: &datamodel::control::SigningKey) -> bool {
        self.inventory
            .nodes
            .keys()
            .any(|&id| member(self.node(id)) && has_signing_key(self.node(id), key))
    }

    fn edit(
        &mut self,
        law: &'static Law,
        id: u64,
        change: impl FnOnce(&mut public::Node),
    ) -> Result<()> {
        let place = match self.nodes.get(&id) {
            Some(&place) => place,
            None => {
                let (version, node) = &self.inventory.nodes[&id];
                self.effects.push(Effect {
                    law,
                    header: header(NODE, MutationKind::Update, id, following(*version)?),
                    public: Some(CoreValue::Node(Box::new(node.clone()))),
                    hidden: Hidden::Kept,
                });
                self.nodes.insert(id, self.effects.len() - 1);
                self.effects.len() - 1
            }
        };
        let effect = &mut self.effects[place];
        let Some(CoreValue::Node(node)) = &mut effect.public else {
            unreachable!("the update of a node holds a node")
        };
        change(node);
        Ok(())
    }

    fn create(&mut self, law: &'static Law, series: u32, id: u64, value: CoreValue) -> Result<()> {
        let next = id
            .checked_add(1)
            .ok_or(Error::Exhausted("ID space exhausted"))?;
        self.next.insert(series, next);
        self.effects.push(Effect {
            law,
            header: header(series, MutationKind::Create, id, 1),
            public: Some(value),
            hidden: if series == NODE {
                Hidden::Supplied
            } else {
                Hidden::Kept
            },
        });
        Ok(())
    }

    // A pair is never updated, so a delete is its second version.
    fn delete_pair(&mut self, law: &'static Law, id: u64) {
        if self.deleted_pairs.insert(id) {
            self.effects.push(Effect {
                law,
                header: header(CUSTODIAN_PAIR, MutationKind::Delete, id, 2),
                public: None,
                hidden: Hidden::Kept,
            });
        }
    }

    fn rekey(&mut self, t: &Transition, after: &ControlState, replacement: bool) -> Result<()> {
        let inventory = self.inventory;
        let leader = leader(after).id;
        let mut rekeyed = Vec::new();
        for &id in &t.principals_rekeyed {
            let key = &principal(after, id)
                .expect("a principal with a new key is live")
                .keys
                .signing_key;
            let bound = inventory.bound(id);
            hold(
                !inventory.nodes.values().any(|(_, node)| {
                    member(node) && Some(node.id) != bound && has_signing_key(node, key)
                }),
                &law::NODE_NODE_IDENTITY,
            )?;
            if replacement && id == leader {
                continue;
            }
            if let Some(node) = bound {
                let key = node_key(key).ok_or(Error::Law(&law::CONTROL_EFFECTS_REKEY_NODE))?;
                let pin = principal(after, id).unwrap().keys.tls_key_fingerprint;
                rekeyed.push((node, (key, pin)));
            }
        }
        rekeyed.sort_unstable_by_key(|(node, _)| *node);
        for (node, (key, pin)) in rekeyed {
            self.edit(&law::CONTROL_EFFECTS_REKEY_NODE, node, |node| {
                node.signing_key = key;
                if let Some(pin) = pin {
                    node.reported.tls_key_fingerprint = pin;
                }
            })?;
        }
        Ok(())
    }

    fn replace_leader(&mut self, after: &ControlState, material: &LeaderMaterial) -> Result<()> {
        let law = &law::CONTROL_EFFECTS_LEADER_REPLACEMENT;
        let inventory = self.inventory;
        let leader = leader(after);
        let node = inventory.bound(leader.id);
        hold(
            leader
                .keys
                .tls_key_fingerprint
                .is_none_or(|pin| pin == material.tls_key_fingerprint),
            &law::NODE_TLS_KEY,
        )?;
        if let Some(node) = node {
            let key = node_key(&leader.keys.signing_key).ok_or(Error::Law(law))?;
            hold(
                inventory.nodes[&node].1.reported.wg_public_key != material.wg_public_key,
                law,
            )?;
            hold(
                !inventory.nodes.values().any(|(_, node)| {
                    node.reported.tls_key_fingerprint == material.tls_key_fingerprint
                }),
                &law::NODE_TLS_KEY,
            )?;
            self.edit(law, node, |node| {
                node.signing_key = key;
                node.reported.tls_key_fingerprint = material.tls_key_fingerprint;
                node.reported.wg_public_key = material.wg_public_key;
            })?;
        }
        if material.lost {
            hold(material.pairs.is_none(), law)?;
            for pair in &inventory.pairs {
                self.delete_pair(law, pair.id);
            }
            return Ok(());
        }
        let Some(pairs) = &material.pairs else {
            return Ok(());
        };
        hold(inventory.suite == Some(CustodySuite::Tdh2a), law)?;
        custody::replacement_pairs(&inventory.pairs, pairs)?;
        for pair in &inventory.pairs {
            self.delete_pair(law, pair.id);
        }
        let mut pairs = pairs.clone();
        pairs.sort_by_key(|pair| (pair.key_id, Holder::from(&pair.holder)));
        for mut pair in pairs {
            pair.id = self.next[&CUSTODIAN_PAIR];
            self.create(
                law,
                CUSTODIAN_PAIR,
                pair.id,
                CoreValue::Whole(Entity::from(pair)),
            )?;
        }
        Ok(())
    }

    /// The leader comes first, so the node of a founding leader is node 1.
    fn admit(
        &mut self,
        founding: bool,
        after: &ControlState,
        supplied: &[public::Node],
    ) -> Result<()> {
        let law = &law::CONTROL_EFFECTS_ADMIT_NODE;
        let leader = leader(after);
        let mut others: Vec<_> = standbys(after).collect();
        others.sort_unstable_by_key(|principal| principal.id);
        let mut supplied: Vec<&public::Node> = supplied.iter().collect();
        for principal in std::iter::once(leader).chain(others) {
            if self.binds(&principal.keys.signing_key) {
                continue;
            }
            let Some(at) = supplied
                .iter()
                .position(|node| has_signing_key(node, &principal.keys.signing_key))
            else {
                continue;
            };
            let mut node = supplied.remove(at).clone();
            hold(
                node.status == NodeLifecycleStatus::MemberActive
                    && node.invite.is_none()
                    && node.enrollment_signature.is_none()
                    && node.release.is_none()
                    && node.profile.is_none()
                    && (node.capabilities.containers.is_none()
                        || founding && principal.id == leader.id),
                law,
            )?;
            hold(
                principal
                    .keys
                    .tls_key_fingerprint
                    .is_none_or(|pin| pin == node.reported.tls_key_fingerprint),
                &law::NODE_TLS_KEY,
            )?;
            node.id = self.next[&NODE];
            self.create(law, NODE, node.id, CoreValue::Node(Box::new(node)))?;
        }
        hold(supplied.is_empty(), law)
    }

    fn rotate_departed(&mut self, t: &Transition, lost: bool) -> Result<()> {
        if t.members_left.is_empty() && !lost {
            return Ok(());
        }
        let law = &law::CONTROL_EFFECTS_DEPARTURE_ROTATION;
        let inventory = self.inventory;
        if let Some(key) =
            custody::guard::next_pending(&inventory.guard_keys, self.next[&GUARD_KEY])
        {
            self.create(law, GUARD_KEY, key.id, CoreValue::Whole(key.into()))?;
        }
        if let Some(key) =
            custody::epochs::next_pending(&inventory.keys, Scope::Leader, self.next[&CUSTODIAL_KEY])
        {
            self.create(law, CUSTODIAL_KEY, key.id, CoreValue::Whole(key.into()))?;
        }
        Ok(())
    }

    fn evict_departed(&mut self, t: &Transition, after: &ControlState) -> Result<()> {
        let inventory = self.inventory;
        let mut departed: Vec<u64> = t
            .members_left
            .iter()
            .filter_map(|&id| inventory.bound(id))
            .filter(|&node| {
                // The decision may have bound the node to a new principal
                // with its key that is a leader or standby.
                inventory.nodes[&node].1.capabilities.containers.is_none()
                    && !::control::principal_by_key(
                        after,
                        &self.node(node).participant_keys().signing_key,
                    )
                    .is_some_and(|p| is_member(after, p.id))
            })
            .collect();
        departed.sort_unstable();
        for node in departed {
            self.edit(&law::CONTROL_EFFECTS_DEPARTURE_EVICTION, node, |node| {
                node.status = NodeLifecycleStatus::MemberEvicted;
            })?;
        }
        Ok(())
    }

    fn lose_scopes(&mut self, t: &Transition, after: &ControlState, lost: bool) -> Result<()> {
        let inventory = self.inventory;
        match inventory.suite {
            Some(suite) if lost || suite == CustodySuite::Standard => {
                let law = if lost {
                    &law::CONTROL_EFFECTS_LEADER_REPLACEMENT
                } else {
                    &law::CONTROL_EFFECTS_LOST_SCOPE_STANDARD
                };
                let spaces = inventory
                    .spaces
                    .iter()
                    .map(|&id| Scope::Space(SpaceNumber(id.into())));
                for scope in spaces.chain([Scope::Ingress]) {
                    let kind = scope.into();
                    let exposed = lost
                        && (suite == CustodySuite::Tdh2a
                            || ::control::may_hold(after, leader(after).id, &kind));
                    if (exposed || t.entitlement_losses.iter().any(|loss| loss.lost(&kind)))
                        && let Some(key) = custody::epochs::next_pending(
                            &inventory.keys,
                            scope,
                            self.next[&CUSTODIAL_KEY],
                        )
                    {
                        self.create(law, CUSTODIAL_KEY, key.id, CoreValue::Whole(key.into()))?;
                    }
                }
            }
            Some(_) => {
                let law = &law::CONTROL_EFFECTS_LOST_SCOPE_TDH2A;
                let lost =
                    custody::lost_pairs(&t.entitlement_losses, &inventory.keys, &inventory.pairs);
                for pair in lost {
                    self.delete_pair(law, pair.id);
                }
            }
            None => {}
        }
        Ok(())
    }

    fn upgrade_trust(&mut self) -> Result<()> {
        let law = &law::CONTROL_EFFECTS_TRUST_UPGRADE;
        let inventory = self.inventory;
        for (version, key) in &inventory.user_keys {
            let mut key = key.clone();
            key.status = UserSigningKeyStatus::Revoked;
            self.effects.push(Effect {
                law,
                header: header(
                    USER_SIGNING_KEY,
                    MutationKind::Update,
                    key.id,
                    following(*version)?,
                ),
                public: Some(CoreValue::Whole(key.into())),
                hidden: Hidden::Kept,
            });
        }
        for (version, key) in &inventory.agent_keys {
            let mut key = key.clone();
            key.status = AgentSigningKeyStatus::Revoked;
            self.effects.push(Effect {
                law,
                header: header(
                    AGENT_SIGNING_KEY,
                    MutationKind::Update,
                    key.id,
                    following(*version)?,
                ),
                public: Some(CoreValue::Whole(key.into())),
                hidden: Hidden::Kept,
            });
        }
        for &(id, version) in &inventory.sessions {
            self.effects.push(Effect {
                law,
                header: header(
                    INSTANCE_SESSION,
                    MutationKind::Delete,
                    id,
                    following(version)?,
                ),
                public: None,
                hidden: Hidden::Kept,
            });
        }
        Ok(())
    }
}

/// The effects of a decision, in the order of the `control_effects` laws
/// and within one law by increasing ID of the entity written. A node that
/// several laws update is written once, at the place of the first. `t` is
/// absent at genesis. Admissions are optional even in that first decision.
pub(crate) fn derive(
    t: Option<&Transition>,
    after: &ControlState,
    replacement: bool,
    inventory: &Inventory,
    supplied: &Supplied<'_>,
) -> Result<Vec<Effect>> {
    hold(
        replacement == supplied.leader.is_some(),
        &law::CONTROL_EFFECTS_LEADER_REPLACEMENT,
    )?;
    let mut plan = Plan {
        inventory,
        next: inventory.next.clone(),
        effects: Vec::new(),
        nodes: BTreeMap::new(),
        deleted_pairs: BTreeSet::new(),
    };
    if let Some(t) = t {
        plan.rekey(t, after, replacement)?;
        if let Some(material) = supplied.leader {
            plan.replace_leader(after, material)?;
        }
    }
    // A principal can link an existing node without a node mutation.
    for &id in inventory.nodes.keys() {
        let node = plan.node(id);
        if let Some(owner) = after
            .principals
            .iter()
            .find(|p| p.value.keys.tls_key_fingerprint == Some(node.reported.tls_key_fingerprint))
        {
            hold(
                has_signing_key(node, &owner.value.keys.signing_key)
                    && !(node.status == NodeLifecycleStatus::MemberEvicted
                        && ::control::has_participant_role(after, owner.value.id)),
                &law::NODE_TLS_KEY,
            )?;
        }
        if member(node)
            && let Some(p) =
                ::control::principal_by_key(after, &node.participant_keys().signing_key)
            && let Some(pin) = p.keys.tls_key_fingerprint
        {
            hold(pin == node.reported.tls_key_fingerprint, &law::NODE_TLS_KEY)?;
        }
    }
    plan.admit(t.is_none(), after, supplied.nodes)?;
    if let Some(t) = t {
        let lost = supplied.leader.is_some_and(|m| m.lost);
        if lost {
            hold(
                !t.leader_changed && t.members_left.is_empty() && t.entitlement_losses.is_empty(),
                &law::CONTROL_EFFECTS_LEADER_REPLACEMENT,
            )?;
        }
        plan.rotate_departed(t, lost)?;
        plan.evict_departed(t, after)?;
        plan.lose_scopes(t, after, lost)?;
        if t.trust_upgraded {
            plan.upgrade_trust()?;
        }
    }
    Ok(plan.effects)
}

/// Reconstruct the public effects before each reader checks the hidden
/// parts available to it.
pub(crate) fn replay(
    t: Option<&Transition>,
    after: &ControlState,
    replacement: bool,
    inventory: &Inventory,
    written: &[CoreMutation],
) -> Result<Vec<Effect>> {
    let (nodes, mut leader) = supplied(after, replacement, inventory, written)?;
    // Only the lost-machine variant can reserve keys or discard pairs
    // without a departure, an entitlement loss or fresh replacement pairs.
    if let (Some(material), Some(t)) = (&mut leader, t) {
        material.lost = t.members_left.is_empty()
            && t.entitlement_losses.is_empty()
            && material.pairs.is_none()
            && written.iter().any(|m| {
                matches!(
                    m.header.entity_type,
                    GUARD_KEY | CUSTODIAL_KEY | CUSTODIAN_PAIR
                )
            });
    }
    let expected = derive(
        t,
        after,
        replacement,
        inventory,
        &Supplied {
            nodes: &nodes,
            leader: leader.as_ref(),
        },
    )?;
    let law = &law::CONTROL_EFFECTS_COMPLETE;
    hold(expected.len() == written.len(), law)?;
    for (effect, mutation) in expected.iter().zip(written) {
        let public = effect.public.as_ref().map(CoreValue::encoded);
        hold(
            effect.header == mutation.header && public == mutation.unredacted,
            law,
        )?;
    }
    Ok(expected)
}

/// What the host supplied to a decision, read back from the public parts
/// of the mutations that follow the `ControlWrite` mutation in its write.
fn supplied(
    after: &ControlState,
    replacement: bool,
    inventory: &Inventory,
    written: &[CoreMutation],
) -> Result<(Vec<public::Node>, Option<LeaderMaterial>)> {
    let node = inventory.bound(leader(after).id).filter(|_| replacement);
    let mut nodes = Vec::new();
    let mut pairs = Vec::new();
    let mut keys = None;
    for mutation in written {
        let h = &mutation.header;
        let Some(bytes) = &mutation.unredacted else {
            continue;
        };
        match (h.entity_type, h.kind) {
            (NODE, MutationKind::Create) => {
                nodes.push(NodeView::validate(bytes)?.to_owned_record()?)
            }
            (NODE, MutationKind::Update) if Some(h.entity_id) == node => {
                let reported = NodeView::validate(bytes)?.reported();
                keys = Some((reported.tls_key_fingerprint(), reported.wg_public_key()));
            }
            (CUSTODIAN_PAIR, MutationKind::Create) => {
                pairs.push(CustodianPairView::validate(bytes)?.to_owned_record()?)
            }
            _ => {}
        }
    }
    if replacement && node.is_none() {
        keys = Some((
            leader(after)
                .keys
                .tls_key_fingerprint
                .ok_or(Error::Denied)?,
            [0; 32],
        ));
    }
    let leader = keys.map(|(tls_key_fingerprint, wg_public_key)| LeaderMaterial {
        lost: false,
        tls_key_fingerprint,
        wg_public_key,
        pairs: (!pairs.is_empty()).then_some(pairs),
    });
    Ok((nodes, leader))
}

/// The node bound to the leader once the effects are applied.
pub(crate) fn leader_node(
    after: &ControlState,
    inventory: &Inventory,
    effects: &[Effect],
) -> Option<u64> {
    let leader = leader(after);
    effects
        .iter()
        .find_map(|effect| match &effect.public {
            Some(CoreValue::Node(node))
                if member(node) && has_signing_key(node, &leader.keys.signing_key) =>
            {
                Some(node.id)
            }
            _ => None,
        })
        .or_else(|| {
            inventory
                .nodes
                .values()
                .find(|(_, n)| member(n) && has_signing_key(n, &leader.keys.signing_key))
                .map(|(_, n)| n.id)
        })
}

/// A present `changes.effects` commits to the accepted hash of each
/// mutation that follows the `ControlWrite` mutation, in order.
pub(crate) fn check_commitment(
    changes: &ControlChanges,
    hashes: impl Iterator<Item = [u8; 32]>,
) -> Result<()> {
    if let Some(stated) = changes.effects {
        let hashes: Vec<_> = hashes.collect();
        hold(
            stated == effects_commitment(&hashes),
            &law::CONTROL_WRITE_EFFECTS,
        )?;
    }
    Ok(())
}

impl Engine {
    pub(crate) fn control_inventory(&self, t: Option<&Transition>) -> Result<Inventory> {
        let entities = &self.indexes().entities;
        Inventory::read(
            self.control().map(|c| &c.state),
            t,
            |s| {
                entities
                    .versions
                    .range((s, 0)..=(s, u64::MAX))
                    .filter_map(|(&key, &version)| {
                        (!entities.deleted.contains(&key)).then_some((key.1, version))
                    })
            },
            |s, id| {
                Ok(self
                    .previous(s, id)?
                    .core()
                    .expect("a core inventory record"))
            },
            |s| {
                self.series_facts(s)
                    .next_entity_id
                    .map_or(first_id(s), |next| next.0)
            },
        )
    }

    /// The whole mutation of each effect. `nodes` holds the admitted
    /// records.
    pub(crate) fn fill(&self, effects: Vec<Effect>, nodes: &[Node]) -> Result<Vec<Mutation>> {
        let mut changes = Vec::with_capacity(effects.len());
        for Effect {
            law,
            header,
            public,
            hidden,
        } in effects
        {
            let MutationHeader {
                entity_type: series,
                kind,
                entity_id: id,
                version,
                ..
            } = header;
            let entity = match public {
                None => {
                    changes.push(Mutation::Delete {
                        entity_type: EntityType::from_tag(series).expect("the type of an effect"),
                        id,
                        version,
                    });
                    continue;
                }
                Some(CoreValue::Whole(entity)) => entity,
                Some(CoreValue::Node(unredacted)) if hidden == Hidden::Supplied => {
                    let admitted = nodes
                        .iter()
                        .find(|node| node.unredacted.signing_key == unredacted.signing_key)
                        .ok_or(Error::Law(law))?;
                    Node {
                        redacted: admitted.redacted.clone(),
                        unredacted: *unredacted,
                    }
                    .into()
                }
                Some(CoreValue::Node(unredacted)) => {
                    let stored = self.latest::<Node>(id)?.and_then(|v| v.value);
                    let redacted = stored.expect("an effect updates a live node").redacted;
                    Node {
                        redacted,
                        unredacted: *unredacted,
                    }
                    .into()
                }
                Some(_) => unreachable!("no effect writes another split entity"),
            };
            changes.push(match kind {
                MutationKind::Create => Mutation::Create(entity),
                _ => Mutation::Update { entity, version },
            });
        }
        Ok(changes)
    }
}

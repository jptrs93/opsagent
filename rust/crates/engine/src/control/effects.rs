//! What a control decision changes outside control. The leader, full replay
//! and the redacted verifier derive the same list from the public parts of
//! the state before the decision, so none of them takes an effect on the
//! word of another.
use crate::{
    Engine, Entity, EntityType, Error, Mutation, Result,
    cluster::{CLUSTER_CA_SLOTS, Slot},
    control::{LeaderMaterial, node_key, principal_key},
    custody, hold, law,
    series::*,
    writer::first_id,
};
use ::control::{Transition, effects_commitment, is_member, leader, principal, standbys};
use datamodel::{
    Record,
    block::{MutationHeader, MutationKind},
    control::{ControlChanges, ControlState},
    custody::{Holder, Scope},
    entities::core::*,
    laws::Law,
    operations::CoreValue,
    partitions::unredacted as public,
    wire::CoreMutation,
};
use std::collections::{BTreeMap, BTreeSet};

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
    /// That of the node before, without the reported key material.
    NoKeyMaterial,
    /// What the host supplied: of an admitted node, the seal of a secret.
    Supplied,
}

/// The public facts of the state before a decision that an effect reads.
/// Every list is in increasing order of ID.
#[derive(Debug, Default)]
pub(crate) struct Inventory {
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
    /// The internal TLS secrets that exist, each with its version. Filled
    /// for a change of the cluster CA.
    pub ca: Vec<(u32, public::Secret)>,
}

impl Inventory {
    /// The node bound to a principal before the decision.
    pub(crate) fn bound(&self, principal: u32) -> Option<u64> {
        self.nodes
            .values()
            .find(|(_, node)| node.principal_id == Some(principal))
            .map(|(_, node)| node.id)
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

    fn binds(&self, principal: u32) -> bool {
        self.inventory
            .nodes
            .keys()
            .any(|&id| self.node(id).principal_id == Some(principal))
    }

    fn edit(
        &mut self,
        law: &'static Law,
        id: u64,
        hidden: Hidden,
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
        if hidden == Hidden::NoKeyMaterial {
            effect.hidden = hidden;
        }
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

    fn bind(&mut self, t: &Transition, after: &ControlState) -> Result<()> {
        let inventory = self.inventory;
        let mut bound = Vec::new();
        for &id in &t.principals_created {
            let key = &principal(after, id)
                .expect("a created principal is live")
                .signing_key;
            let mut nodes = inventory.nodes.values().filter(|(_, node)| {
                member(node)
                    && principal_key(&node.signing_key) == *key
                    && node
                        .principal_id
                        .is_none_or(|held| t.principals_deleted.contains(&held))
            });
            let Some((_, node)) = nodes.next() else {
                continue;
            };
            hold(nodes.next().is_none(), &law::NODE_ONE_NODE_PER_PRINCIPAL)?;
            bound.push((node.id, id));
        }
        bound.sort_unstable();
        for (node, principal) in bound {
            self.edit(
                &law::CONTROL_EFFECTS_BIND_NODE,
                node,
                Hidden::Kept,
                |node| node.principal_id = Some(principal),
            )?;
        }
        Ok(())
    }

    fn unbind(&mut self, t: &Transition) -> Result<()> {
        let mut unbound: Vec<(u64, u32)> = t
            .principals_deleted
            .iter()
            .filter_map(|&id| Some((self.inventory.bound(id)?, id)))
            .collect();
        unbound.sort_unstable();
        for (node, principal) in unbound {
            self.edit(
                &law::CONTROL_EFFECTS_UNBIND_NODE,
                node,
                Hidden::Kept,
                |node| {
                    // The same decision may have bound the node to a new
                    // principal with its key.
                    if node.principal_id == Some(principal) {
                        node.principal_id = None;
                    }
                },
            )?;
        }
        Ok(())
    }

    fn rekey(&mut self, t: &Transition, after: &ControlState, replacement: bool) -> Result<()> {
        let inventory = self.inventory;
        let leader = leader(after).id;
        let mut rekeyed = Vec::new();
        for &id in &t.principals_rekeyed {
            let key = &principal(after, id)
                .expect("a principal with a new key is live")
                .signing_key;
            let bound = inventory.bound(id);
            hold(
                !inventory.nodes.values().any(|(_, node)| {
                    member(node)
                        && Some(node.id) != bound
                        && principal_key(&node.signing_key) == *key
                }),
                &law::NODE_NODE_IDENTITY,
            )?;
            if replacement && id == leader {
                continue;
            }
            if let Some(node) = bound {
                let key = node_key(key).ok_or(Error::Law(&law::CONTROL_EFFECTS_REKEY_NODE))?;
                rekeyed.push((node, key));
            }
        }
        rekeyed.sort_unstable_by_key(|(node, _)| *node);
        for (node, key) in rekeyed {
            self.edit(
                &law::CONTROL_EFFECTS_REKEY_NODE,
                node,
                Hidden::Kept,
                |node| node.signing_key = key,
            )?;
        }
        Ok(())
    }

    fn replace_leader(&mut self, after: &ControlState, material: &LeaderMaterial) -> Result<()> {
        let law = &law::CONTROL_EFFECTS_LEADER_REPLACEMENT;
        let inventory = self.inventory;
        let leader = leader(after);
        let node = inventory.bound(leader.id).ok_or(Error::Law(law))?;
        let key = node_key(&leader.signing_key).ok_or(Error::Law(law))?;
        hold(
            inventory.nodes[&node].1.reported.wg_public_key != material.wg_public_key,
            law,
        )?;
        hold(
            !inventory
                .nodes
                .values()
                .any(|(_, node)| node.reported.tls_key_fingerprint == material.tls_key_fingerprint),
            &law::NODE_TLS_KEY,
        )?;
        self.edit(law, node, Hidden::NoKeyMaterial, |node| {
            node.signing_key = key;
            node.reported.tls_key_fingerprint = material.tls_key_fingerprint;
            node.reported.wg_public_key = material.wg_public_key;
        })?;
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
            if self.binds(principal.id) {
                continue;
            }
            let at = supplied
                .iter()
                .position(|node| principal_key(&node.signing_key) == principal.signing_key)
                .ok_or(Error::Law(law))?;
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
            node.id = self.next[&NODE];
            node.principal_id = Some(principal.id);
            self.create(law, NODE, node.id, CoreValue::Node(Box::new(node)))?;
        }
        hold(supplied.is_empty(), law)
    }

    fn rotate_departed(&mut self, t: &Transition) -> Result<()> {
        if t.members_left.is_empty() {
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
                    && !self
                        .node(node)
                        .principal_id
                        .is_some_and(|bound| is_member(after, bound))
            })
            .collect();
        departed.sort_unstable();
        for node in departed {
            self.edit(
                &law::CONTROL_EFFECTS_DEPARTURE_EVICTION,
                node,
                Hidden::NoKeyMaterial,
                |node| {
                    node.status = NodeLifecycleStatus::MemberEvicted;
                    node.principal_id = None;
                },
            )?;
        }
        Ok(())
    }

    fn lose_scopes(&mut self, t: &Transition) -> Result<()> {
        let inventory = self.inventory;
        match inventory.suite {
            Some(CustodySuite::Standard) => {
                let law = &law::CONTROL_EFFECTS_LOST_SCOPE_STANDARD;
                let spaces = inventory
                    .spaces
                    .iter()
                    .map(|&id| Scope::Space(SpaceNumber(id.into())));
                for scope in spaces.chain([Scope::Ingress]) {
                    let kind = scope.into();
                    if t.entitlement_losses.iter().any(|loss| loss.lost(&kind))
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
            Some(CustodySuite::Tdh2a) => {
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

    fn change_ca(&mut self) -> Result<()> {
        let law = &law::CONTROL_EFFECTS_CLUSTER_CA;
        let inventory = self.inventory;
        hold(inventory.ca.len() == CLUSTER_CA_SLOTS.len(), law)?;
        let mut secrets: Vec<_> = inventory.ca.iter().collect();
        secrets.sort_unstable_by_key(|(_, secret)| secret.id);
        for (version, secret) in secrets {
            self.effects.push(Effect {
                law,
                header: header(
                    SECRET,
                    MutationKind::Update,
                    secret.id,
                    following(*version)?,
                ),
                public: Some(CoreValue::Secret(Box::new(secret.clone()))),
                hidden: Hidden::Supplied,
            });
        }
        Ok(())
    }
}

/// The effects of a decision, in the order of the `control_effects` laws
/// and within one law by increasing ID of the entity written. A node that
/// several laws update is written once, at the place of the first. `t` is
/// absent at genesis, where each leader and standby principal needs its node.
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
        plan.bind(t, after)?;
        plan.unbind(t)?;
        plan.rekey(t, after, replacement)?;
        if let Some(material) = supplied.leader {
            plan.replace_leader(after, material)?;
        }
    }
    plan.admit(t.is_none(), after, supplied.nodes)?;
    if let Some(t) = t {
        plan.rotate_departed(t)?;
        plan.evict_departed(t, after)?;
        plan.lose_scopes(t)?;
        if t.trust_upgraded {
            plan.upgrade_trust()?;
        }
        if t.ca_changed {
            plan.change_ca()?;
        }
    }
    Ok(plan.effects)
}

/// The header and the public value of each written mutation equal the
/// effect at its place.
pub(crate) fn check(expected: &[Effect], written: &[CoreMutation]) -> Result<()> {
    let law = &law::CONTROL_EFFECTS_COMPLETE;
    hold(expected.len() == written.len(), law)?;
    for (effect, mutation) in expected.iter().zip(written) {
        let public = mutation
            .unredacted
            .as_deref()
            .map(|bytes| CoreValue::decode(mutation.header.entity_type, bytes))
            .transpose()?;
        hold(
            effect.header == mutation.header && effect.public == public,
            law,
        )?;
    }
    Ok(())
}

/// What the host supplied to a decision, read back from the public parts
/// of the mutations that follow the `ControlWrite` mutation in its write.
pub(crate) fn supplied(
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
            (NODE, MutationKind::Create) => nodes.push(public::Node::decode(bytes)?),
            (NODE, MutationKind::Update) if Some(h.entity_id) == node => {
                let reported = public::Node::decode(bytes)?.reported;
                keys = Some((reported.tls_key_fingerprint, reported.wg_public_key));
            }
            (CUSTODIAN_PAIR, MutationKind::Create) => pairs.push(CustodianPair::decode(bytes)?),
            _ => {}
        }
    }
    let leader = keys.map(|(tls_key_fingerprint, wg_public_key)| LeaderMaterial {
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
    let leader = leader(after).id;
    effects
        .iter()
        .find_map(|effect| match &effect.public {
            Some(CoreValue::Node(node)) if node.principal_id == Some(leader) => Some(node.id),
            _ => None,
        })
        .or_else(|| inventory.bound(leader))
}

/// A present `changes.effects` commits to the accepted hash of each
/// mutation that follows the `ControlWrite` mutation, in order.
pub(crate) fn check_commitment(
    changes: &ControlChanges,
    hashes: impl Iterator<Item = [u8; 32]>,
) -> Result<()> {
    let hashes: Vec<_> = hashes.collect();
    hold(
        changes
            .effects
            .is_none_or(|stated| stated == effects_commitment(&hashes)),
        &law::CONTROL_WRITE_EFFECTS,
    )
}

impl Engine {
    pub(crate) fn control_inventory(&self, t: Option<&Transition>) -> Result<Inventory> {
        let versions = &self.indexes().entities.versions;
        let next = |series| {
            let next = self.series_facts(series).next_entity_id;
            (series, next.map_or(first_id(series), |next| next.0))
        };
        let mut inventory = Inventory {
            suite: self
                .latest_view::<SystemConfig>(1)?
                .and_then(|v| v.value)
                .map(|config| config.unredacted().custody_suite()),
            next: [NODE, GUARD_KEY, CUSTODIAL_KEY, CUSTODIAN_PAIR]
                .into_iter()
                .map(next)
                .collect(),
            spaces: self.live(SPACE).map(|id| id as u32).collect(),
            guard_keys: self.records()?,
            keys: self.records()?,
            pairs: self.records()?,
            ..Default::default()
        };
        for node in self.records::<Node>()? {
            let node = node.unredacted;
            inventory
                .nodes
                .insert(node.id, (versions[&(NODE, node.id)], node));
        }
        if t.is_some_and(|t| t.trust_upgraded) {
            for key in self.records::<UserSigningKey>()? {
                if key.status == UserSigningKeyStatus::Active {
                    inventory
                        .user_keys
                        .push((versions[&(USER_SIGNING_KEY, key.id)], key));
                }
            }
            for key in self.records::<AgentSigningKey>()? {
                if key.status != AgentSigningKeyStatus::Revoked {
                    inventory
                        .agent_keys
                        .push((versions[&(AGENT_SIGNING_KEY, key.id)], key));
                }
            }
            inventory.sessions = self
                .live(INSTANCE_SESSION)
                .map(|id| (id, versions[&(INSTANCE_SESSION, id)]))
                .collect();
        }
        if t.is_some_and(|t| t.ca_changed) {
            for slot in CLUSTER_CA_SLOTS {
                let secret = match self.cluster_slot(slot) {
                    Ok(secret) => secret.unredacted,
                    Err(Error::Unavailable) => continue,
                    Err(other) => return Err(other),
                };
                inventory.ca.push((versions[&(SECRET, secret.id)], secret));
            }
        }
        Ok(inventory)
    }

    /// The whole mutation of each effect. `nodes` holds the admitted
    /// records and `seal` gives the new seal of an internal TLS secret.
    pub(crate) fn fill(
        &self,
        effects: Vec<Effect>,
        nodes: &[Node],
        mut seal: Option<&mut dyn FnMut(Slot, u64) -> Result<CustodialSealed>>,
    ) -> Result<Vec<Mutation>> {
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
                    hold(admitted.redacted.reported.key_material.is_none(), law)?;
                    Node {
                        redacted: admitted.redacted.clone(),
                        unredacted: *unredacted,
                    }
                    .into()
                }
                Some(CoreValue::Node(unredacted)) => {
                    let stored = self.latest::<Node>(id)?.and_then(|v| v.value);
                    let mut redacted = stored.expect("an effect updates a live node").redacted;
                    if hidden == Hidden::NoKeyMaterial {
                        redacted.reported.key_material = None;
                    }
                    Node {
                        redacted,
                        unredacted: *unredacted,
                    }
                    .into()
                }
                Some(CoreValue::Secret(unredacted)) => {
                    let slot = CLUSTER_CA_SLOTS
                        .into_iter()
                        .find(|slot| slot.name() == unredacted.key)
                        .expect("the slot of an internal TLS secret");
                    let seal = seal.as_mut().ok_or(Error::Law(law))?;
                    let sealed = seal(slot, id)?;
                    let stored = self.latest::<Secret>(id)?.and_then(|v| v.value);
                    let mut secret = stored.expect("an effect updates a live secret");
                    hold(secret.redacted.sealed.as_ref() != Some(&sealed), law)?;
                    secret.redacted.sealed = Some(sealed);
                    secret.into()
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

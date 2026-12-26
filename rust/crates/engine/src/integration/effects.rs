//! The effects of a decision as `effects::derive` lists them, on control
//! states and inventories built by hand.
use super::*;
use crate::control::{
    LeaderMaterial,
    effects::{Effect, Hidden, Inventory, Supplied, derive},
};
use ::control::{Decision, Verified, transition};
use curve25519_dalek::{constants::RISTRETTO_BASEPOINT_POINT, scalar::Scalar};
use datamodel::{
    block::MutationKind::{self, Create, Delete, Update},
    control::{BlockReference, CustodyEntitlementSelectors as Selector, ExactScope, WriteTrust},
    custody::{Holder, Scope},
    operations::CoreValue,
    partitions::unredacted as public,
};

/// Signer 1 is `pair(200)`, the leader is principal 2 with `pair(1)` and
/// the one standby is principal 3 with `pair(2)`.
fn founded() -> Verified {
    let mut founding = cluster::default_founding(WriteTrust::TrustedLeader);
    founding.standbys = vec![cluster::signing_key(&cluster::pair(2))];
    ::control::genesis(&founding.changes(), &[]).unwrap()
}

/// The position after a decision that nothing signs.
fn decided(before: &Verified, edit: impl FnOnce(&mut Decision<'_>)) -> Verified {
    let mut decision = Decision::new(&before.state);
    edit(&mut decision);
    let candidate = ::control::prepare(before, &decision.finish()).unwrap();
    Verified {
        cluster_id: before.cluster_id,
        control_seq: candidate.control_seq,
        control_head: candidate.control_head,
        state: candidate.state,
        history: candidate.history,
    }
}

/// A member node whose keys follow `seed`.
fn node(id: u64, seed: u8, worker: bool, principal: Option<u32>) -> public::Node {
    let mut node = cluster::member_node(&cluster::pair(seed), seed, worker).unredacted;
    node.id = id;
    node.principal_id = principal;
    node
}

/// Node 1 of the leader, the control-only node 2 of the standby and the
/// workers 3, 4 and 5 with the keys `pair(3)`, `pair(4)` and `pair(5)`.
/// Every node is at version 1.
fn inventory() -> Inventory {
    let nodes = [
        node(1, 1, true, Some(2)),
        node(2, 2, false, Some(3)),
        node(3, 3, true, None),
        node(4, 4, true, None),
        node(5, 5, true, None),
    ];
    Inventory {
        nodes: nodes.into_iter().map(|n| (n.id, (1, n))).collect(),
        next: [
            (NODE, 6),
            (GUARD_KEY, 2),
            (CUSTODIAL_KEY, 5),
            (CUSTODIAN_PAIR, 4),
        ]
        .into(),
        guard_keys: vec![GuardKey {
            id: 1,
            version: PositiveU32(1),
            commitment: Some([6; 32]),
        }],
        ..Default::default()
    }
}

fn point(scalar: u64) -> [u8; 32] {
    (Scalar::from(scalar) * RISTRETTO_BASEPOINT_POINT)
        .compress()
        .to_bytes()
}

/// An established key of a scope. Its public key is `point(7)`.
fn key(id: u64, scope: Scope) -> CustodialKey {
    CustodialKey {
        id,
        scope: scope.into(),
        epoch: PositiveU64(1),
        state: CustodialKeyState::Established(Established {
            public_key: point(7),
        }),
    }
}

/// A pair whose two points are `point(custodian)` and `point(leader)`.
fn held(id: u64, key_id: u64, holder: Holder, custodian: u64, leader: u64) -> CustodianPair {
    let proof = ShareProof {
        challenge: [1; 32],
        response: [2; 32],
        second_response: Some([3; 32]),
    };
    CustodianPair {
        id,
        key_id,
        holder: holder.into(),
        custodian_point: point(custodian),
        leader_point: point(leader),
        custodian_proof: proof.clone(),
        leader_proof: proof,
    }
}

fn exact(scope: Scope) -> Selector {
    Selector::ExactScope(ExactScope {
        scope: scope.into(),
    })
}

fn nothing<'a>() -> Supplied<'a> {
    Supplied {
        nodes: &[],
        leader: None,
    }
}

/// The effects of the decision between two positions.
fn effects(
    before: &Verified,
    after: &Verified,
    inventory: &Inventory,
    supplied: &Supplied<'_>,
) -> Result<Vec<Effect>> {
    let t = transition(&before.state, &after.state);
    derive(
        Some(&t),
        &after.state,
        supplied.leader.is_some(),
        inventory,
        supplied,
    )
}

type Line = (&'static Law, u32, MutationKind, u64, u32);

/// The law, the series, the kind, the ID and the version of each effect.
fn outline(effects: &[Effect]) -> Vec<Line> {
    effects
        .iter()
        .map(|e| {
            let h = &e.header;
            (e.law, h.entity_type, h.kind, h.entity_id, h.version)
        })
        .collect()
}

fn written(effect: &Effect) -> &public::Node {
    let Some(CoreValue::Node(node)) = &effect.public else {
        panic!("the effect writes no node");
    };
    node
}

fn reserved(effect: &Effect) -> &CustodialKey {
    let Some(CoreValue::Whole(Entity::CustodialKey(key))) = &effect.public else {
        panic!("the effect writes no custodial key");
    };
    key
}

fn refuses(result: Result<Vec<Effect>>, law: &'static Law) {
    assert!(
        matches!(&result, Err(Error::Law(refused)) if *refused == law),
        "{result:?} is not {}",
        law.name
    );
}

#[test]
fn effects_follow_the_order_of_the_laws() -> Result<()> {
    let founded = founded();
    let inventory = inventory();

    // Genesis admits the node of the leader first, so that it is node 1,
    // in whatever order the host supplies the records.
    let fresh = Inventory {
        next: [
            (NODE, 1),
            (GUARD_KEY, 1),
            (CUSTODIAL_KEY, 1),
            (CUSTODIAN_PAIR, 1),
        ]
        .into(),
        ..Default::default()
    };
    let supplied = [node(0, 2, false, None), node(0, 1, true, None)];
    let admitted = derive(
        None,
        &founded.state,
        false,
        &fresh,
        &Supplied {
            nodes: &supplied,
            leader: None,
        },
    )?;
    let law = &law::CONTROL_EFFECTS_ADMIT_NODE;
    assert_eq!(
        outline(&admitted),
        [(law, NODE, Create, 1, 1), (law, NODE, Create, 2, 1)]
    );
    assert_eq!(written(&admitted[0]).principal_id, Some(2));
    assert_eq!(written(&admitted[1]).principal_id, Some(3));
    assert_eq!(admitted[0].hidden, Hidden::Supplied);
    refuses(derive(None, &founded.state, false, &fresh, &nothing()), law);

    // BIND_NODE: a new principal with the key of a member node.
    let bound = decided(&founded, |d| {
        d.create_principal(cluster::signing_key(&cluster::pair(3)));
    });
    let got = effects(&founded, &bound, &inventory, &nothing())?;
    assert_eq!(
        outline(&got),
        [(&law::CONTROL_EFFECTS_BIND_NODE, NODE, Update, 3, 2)]
    );
    assert_eq!(written(&got[0]).principal_id, Some(4));
    assert_eq!(got[0].hidden, Hidden::Kept);
    // A decision that changes nothing outside control has no effect.
    let granted = decided(&bound, |d| {
        d.create_grant(4, vec![datamodel::control::ControlPermission::Promote]);
    });
    assert!(effects(&bound, &granted, &inventory, &nothing())?.is_empty());

    // The same inventory once node 3 states principal 4.
    let mut bound_inventory = self::inventory();
    bound_inventory.nodes.get_mut(&3).unwrap().1.principal_id = Some(4);
    bound_inventory.nodes.get_mut(&3).unwrap().0 = 2;

    // UNBIND_NODE: the principal of a node is deleted.
    let unbound = decided(&bound, |d| d.delete_principal(4));
    let got = effects(&bound, &unbound, &bound_inventory, &nothing())?;
    assert_eq!(
        outline(&got),
        [(&law::CONTROL_EFFECTS_UNBIND_NODE, NODE, Update, 3, 3)]
    );
    assert_eq!(written(&got[0]).principal_id, None);
    assert_eq!(
        written(&got[0]).status,
        NodeLifecycleStatus::MemberActive,
        "a worker stays a member without its principal"
    );

    // REKEY_NODE: the principal of a node takes another key.
    let rekeyed = decided(&bound, |d| {
        d.replace_principal_key(4, cluster::signing_key(&cluster::pair(33)));
    });
    let got = effects(&bound, &rekeyed, &bound_inventory, &nothing())?;
    assert_eq!(
        outline(&got),
        [(&law::CONTROL_EFFECTS_REKEY_NODE, NODE, Update, 3, 3)]
    );
    assert_eq!(
        written(&got[0]).signing_key,
        cluster::node_key(&cluster::pair(33))
    );
    assert_eq!(written(&got[0]).principal_id, Some(4));
    // The key of another member node is not free.
    let taken = decided(&bound, |d| {
        d.replace_principal_key(4, cluster::signing_key(&cluster::pair(5)));
    });
    refuses(
        effects(&bound, &taken, &bound_inventory, &nothing()),
        &law::NODE_NODE_IDENTITY,
    );

    // LEADER_REPLACEMENT: the node of the leader takes the keys of the
    // incoming machine and loses its reported key material.
    let head = BlockReference {
        block_seq: 1,
        write_seq: 2,
        core_head_hash: [1; 32],
        reported_head_hash: [2; 32],
    };
    let replaced = decided(&founded, |d| {
        d.replace_principal_key(2, cluster::signing_key(&cluster::pair(9)));
        d.set_leader(2, head.clone());
        d.set_effects([0; 32]);
    });
    let material = |pairs| LeaderMaterial {
        tls_key_fingerprint: [55; 32],
        wg_public_key: [56; 32],
        pairs,
    };
    let law = &law::CONTROL_EFFECTS_LEADER_REPLACEMENT;
    let incoming = material(None);
    let supplied = Supplied {
        nodes: &[],
        leader: Some(&incoming),
    };
    let got = effects(&founded, &replaced, &inventory, &supplied)?;
    assert_eq!(outline(&got), [(law, NODE, Update, 1, 2)]);
    let leader = written(&got[0]);
    assert_eq!(leader.signing_key, cluster::node_key(&cluster::pair(9)));
    assert_eq!(leader.reported.tls_key_fingerprint, [55; 32]);
    assert_eq!(leader.reported.wg_public_key, [56; 32]);
    assert_eq!(leader.principal_id, Some(2));
    assert_eq!(got[0].hidden, Hidden::NoKeyMaterial);
    let t = transition(&founded.state, &replaced.state);
    refuses(
        derive(Some(&t), &replaced.state, true, &inventory, &nothing()),
        law,
    );
    refuses(
        derive(Some(&t), &replaced.state, false, &inventory, &supplied),
        law,
    );
    // The TLS key of another node is not free.
    let mut used = material(None);
    used.tls_key_fingerprint = [3; 32];
    let supplied = Supplied {
        nodes: &[],
        leader: Some(&used),
    };
    refuses(
        effects(&founded, &replaced, &inventory, &supplied),
        &law::NODE_TLS_KEY,
    );

    // Under Tdh2a the incoming machine may bring a fresh sharing of every
    // pair: each live pair is deleted and each fresh one takes the next ID,
    // by key and holder.
    let mut shared = self::inventory();
    shared.suite = Some(CustodySuite::Tdh2a);
    shared.keys = vec![key(1, Scope::Ingress), key(2, Scope::Leader)];
    shared.pairs = vec![
        held(1, 2, Holder::LeaderAndStandbys, 3, 4),
        held(3, 1, Holder::Entitlement(1), 5, 2),
    ];
    let fresh = material(Some(vec![
        held(0, 2, Holder::LeaderAndStandbys, 1, 6),
        held(0, 1, Holder::Entitlement(1), 4, 3),
    ]));
    let supplied = Supplied {
        nodes: &[],
        leader: Some(&fresh),
    };
    let got = effects(&founded, &replaced, &shared, &supplied)?;
    assert_eq!(
        outline(&got),
        [
            (law, NODE, Update, 1, 2),
            (law, CUSTODIAN_PAIR, Delete, 1, 2),
            (law, CUSTODIAN_PAIR, Delete, 3, 2),
            (law, CUSTODIAN_PAIR, Create, 4, 1),
            (law, CUSTODIAN_PAIR, Create, 5, 1),
        ]
    );
    let Some(CoreValue::Whole(Entity::CustodianPair(first))) = &got[3].public else {
        panic!("the effect writes no pair");
    };
    assert_eq!((first.id, first.key_id), (4, 1));
    // A pair that no live pair holds and a sharing under the standard suite
    // are refused.
    let unheld = material(Some(vec![held(0, 1, Holder::LeaderAndStandbys, 1, 6)]));
    let supplied = Supplied {
        nodes: &[],
        leader: Some(&unheld),
    };
    refuses(effects(&founded, &replaced, &shared, &supplied), law);
    let supplied = Supplied {
        nodes: &[],
        leader: Some(&fresh),
    };
    shared.suite = Some(CustodySuite::Standard);
    refuses(effects(&founded, &replaced, &shared, &supplied), law);

    // ADMIT_NODE: a new standby whose key no member node has needs a
    // control-only node from the host.
    let joined = decided(&founded, |d| {
        let principal = d.create_principal(cluster::signing_key(&cluster::pair(6)));
        d.create_standby(principal);
    });
    let law = &law::CONTROL_EFFECTS_ADMIT_NODE;
    let supplied = [node(0, 6, false, None)];
    let got = effects(
        &founded,
        &joined,
        &inventory,
        &Supplied {
            nodes: &supplied,
            leader: None,
        },
    )?;
    assert_eq!(outline(&got), [(law, NODE, Create, 6, 1)]);
    assert_eq!(written(&got[0]).principal_id, Some(4));
    refuses(effects(&founded, &joined, &inventory, &nothing()), law);
    for refused in [
        vec![node(0, 6, true, None)],
        vec![node(0, 6, false, None), node(0, 7, false, None)],
    ] {
        let supplied = Supplied {
            nodes: &refused,
            leader: None,
        };
        refuses(effects(&founded, &joined, &inventory, &supplied), law);
    }
    // A standby with the key of a member node is bound to that node, and
    // the host supplies nothing.
    let appointed = decided(&founded, |d| {
        let principal = d.create_principal(cluster::signing_key(&cluster::pair(3)));
        d.create_standby(principal);
    });
    let got = effects(&founded, &appointed, &inventory, &nothing())?;
    assert_eq!(
        outline(&got),
        [(&law::CONTROL_EFFECTS_BIND_NODE, NODE, Update, 3, 2)]
    );

    // DEPARTURE_ROTATION and DEPARTURE_EVICTION: a standby leaves. The next
    // guard version comes before the next epoch of the leader scope, and
    // its control-only node is evicted after both.
    let mut keyed = self::inventory();
    keyed.keys = vec![key(1, Scope::Ingress), key(2, Scope::Leader)];
    let rotation = &law::CONTROL_EFFECTS_DEPARTURE_ROTATION;
    let eviction = &law::CONTROL_EFFECTS_DEPARTURE_EVICTION;
    let left = decided(&founded, |d| d.delete_standby(3));
    let got = effects(&founded, &left, &keyed, &nothing())?;
    assert_eq!(
        outline(&got),
        [
            (rotation, GUARD_KEY, Create, 2, 1),
            (rotation, CUSTODIAL_KEY, Create, 5, 1),
            (eviction, NODE, Update, 2, 2),
        ]
    );
    let Some(CoreValue::Whole(Entity::GuardKey(guard))) = &got[0].public else {
        panic!("the effect writes no guard key");
    };
    assert_eq!((guard.version, guard.commitment), (PositiveU32(2), None));
    let next = reserved(&got[1]);
    assert_eq!((next.scope(), next.epoch), (Scope::Leader, PositiveU64(2)));
    assert!(next.public_key().is_none());
    let evicted = written(&got[2]);
    assert_eq!(evicted.status, NodeLifecycleStatus::MemberEvicted);
    assert_eq!(evicted.principal_id, None);
    assert_eq!(got[2].hidden, Hidden::NoKeyMaterial);
    // Before the leader scope has a key only the guard version follows. A
    // guard version that is still pending is not followed by another.
    let got = effects(&founded, &left, &inventory, &nothing())?;
    assert_eq!(
        outline(&got),
        [
            (rotation, GUARD_KEY, Create, 2, 1),
            (eviction, NODE, Update, 2, 2),
        ]
    );
    let mut pending = self::inventory();
    pending.guard_keys.push(GuardKey {
        id: 2,
        version: PositiveU32(2),
        commitment: None,
    });
    pending.next.insert(GUARD_KEY, 3);
    let got = effects(&founded, &left, &pending, &nothing())?;
    assert_eq!(outline(&got), [(eviction, NODE, Update, 2, 2)]);

    // Two laws on one node: the standby leaves and its principal is deleted.
    // The node is written once, at the place of the first law.
    let gone = decided(&founded, |d| {
        d.delete_standby(3);
        d.delete_principal(3);
    });
    let got = effects(&founded, &gone, &keyed, &nothing())?;
    assert_eq!(
        outline(&got),
        [
            (&law::CONTROL_EFFECTS_UNBIND_NODE, NODE, Update, 2, 2),
            (rotation, GUARD_KEY, Create, 2, 1),
            (rotation, CUSTODIAL_KEY, Create, 5, 1),
        ]
    );
    let evicted = written(&got[0]);
    assert_eq!(evicted.status, NodeLifecycleStatus::MemberEvicted);
    assert_eq!(evicted.principal_id, None);
    assert_eq!(got[0].hidden, Hidden::NoKeyMaterial);
    // A worker that was a standby stays a member.
    let mut worker = self::inventory();
    worker.nodes.get_mut(&2).unwrap().1 = node(2, 2, true, Some(3));
    let got = effects(&founded, &left, &worker, &nothing())?;
    assert_eq!(outline(&got), [(rotation, GUARD_KEY, Create, 2, 1)]);

    // LOST_SCOPE_STANDARD: each scope that an entitlement covers no longer
    // reserves its next epoch, the spaces in order and then ingress.
    let entitled = decided(&bound, |d| {
        d.create_entitlement(
            4,
            vec![
                exact(Scope::Ingress),
                exact(Scope::Space(SpaceNumber(1))),
                exact(Scope::Space(SpaceNumber(2))),
            ],
        );
    });
    let mut standard = self::inventory();
    standard.nodes = bound_inventory.nodes.clone();
    standard.suite = Some(CustodySuite::Standard);
    standard.spaces = [1, 2].into();
    standard.keys = vec![
        key(1, Scope::Ingress),
        key(2, Scope::Leader),
        key(3, Scope::Space(SpaceNumber(1))),
        key(4, Scope::Space(SpaceNumber(2))),
    ];
    let law = &law::CONTROL_EFFECTS_LOST_SCOPE_STANDARD;
    let narrowed = decided(&entitled, |d| {
        d.update_entitlement(4, vec![exact(Scope::Space(SpaceNumber(1)))]);
    });
    let got = effects(&entitled, &narrowed, &standard, &nothing())?;
    assert_eq!(
        outline(&got),
        [
            (law, CUSTODIAL_KEY, Create, 5, 1),
            (law, CUSTODIAL_KEY, Create, 6, 1),
        ]
    );
    assert_eq!(
        (reserved(&got[0]).scope(), reserved(&got[0]).epoch),
        (Scope::Space(SpaceNumber(2)), PositiveU64(2))
    );
    assert_eq!(reserved(&got[1]).scope(), Scope::Ingress);
    // Before the settings exist no key is sealed to, and nothing follows.
    standard.suite = None;
    assert!(effects(&entitled, &narrowed, &standard, &nothing())?.is_empty());

    // LOST_SCOPE_TDH2A: the pairs of the entitlement for the lost scopes
    // are deleted, and no epoch is reserved.
    let mut threshold = self::inventory();
    threshold.nodes = bound_inventory.nodes.clone();
    threshold.suite = Some(CustodySuite::Tdh2a);
    threshold.spaces = [1, 2].into();
    threshold.keys = standard.keys.clone();
    threshold.pairs = vec![
        held(1, 2, Holder::LeaderAndStandbys, 3, 4),
        held(2, 4, Holder::Entitlement(1), 3, 4),
        held(3, 3, Holder::Entitlement(1), 3, 4),
        held(4, 1, Holder::Entitlement(1), 3, 4),
    ];
    threshold.next.insert(CUSTODIAN_PAIR, 5);
    let law = &law::CONTROL_EFFECTS_LOST_SCOPE_TDH2A;
    let got = effects(&entitled, &narrowed, &threshold, &nothing())?;
    assert_eq!(
        outline(&got),
        [
            (law, CUSTODIAN_PAIR, Delete, 2, 2),
            (law, CUSTODIAN_PAIR, Delete, 4, 2),
        ]
    );
    let revoked = decided(&entitled, |d| d.delete_entitlement(4));
    let got = effects(&entitled, &revoked, &threshold, &nothing())?;
    assert_eq!(
        outline(&got),
        [
            (law, CUSTODIAN_PAIR, Delete, 2, 2),
            (law, CUSTODIAN_PAIR, Delete, 3, 2),
            (law, CUSTODIAN_PAIR, Delete, 4, 2),
        ]
    );

    // TRUST_UPGRADE: the user keys, the agent keys and then the instance
    // sessions, each at its next version.
    let verified = decided(&founded, |d| {
        d.set_verification_policy(cluster::policy(WriteTrust::VerifiedWrites));
    });
    let user_key = |id| UserSigningKey {
        id,
        user_id: 1,
        user_key_id: 1,
        public_key: [id as u8; 32],
        lifetime: 976,
        status: UserSigningKeyStatus::Active,
    };
    let agent_key = AgentSigningKey {
        id: 1,
        user_id: 1,
        user_key_id: None,
        public_key: [9; 32],
        lifetime: 976,
        status: AgentSigningKeyStatus::AwaitingCollection,
    };
    let mut temporary = self::inventory();
    temporary.user_keys = vec![(3, user_key(1)), (1, user_key(2))];
    temporary.agent_keys = vec![(2, agent_key)];
    temporary.sessions = vec![(7, 1)];
    let law = &law::CONTROL_EFFECTS_TRUST_UPGRADE;
    let got = effects(&founded, &verified, &temporary, &nothing())?;
    assert_eq!(
        outline(&got),
        [
            (law, USER_SIGNING_KEY, Update, 1, 4),
            (law, USER_SIGNING_KEY, Update, 2, 2),
            (law, AGENT_SIGNING_KEY, Update, 1, 3),
            (law, INSTANCE_SESSION, Delete, 7, 2),
        ]
    );
    let Some(CoreValue::Whole(Entity::UserSigningKey(revoked))) = &got[0].public else {
        panic!("the effect writes no user signing key");
    };
    assert_eq!(revoked.status, UserSigningKeyStatus::Revoked);
    let Some(CoreValue::Whole(Entity::AgentSigningKey(revoked))) = &got[2].public else {
        panic!("the effect writes no agent signing key");
    };
    assert_eq!(revoked.status, AgentSigningKeyStatus::Revoked);
    // The way back to a trusted leader revokes nothing.
    let trusted = decided(&verified, |d| {
        d.set_verification_policy(cluster::policy(WriteTrust::TrustedLeader));
    });
    assert!(effects(&verified, &trusted, &temporary, &nothing())?.is_empty());

    // CLUSTER_CA: the four internal TLS secrets in the order of their IDs,
    // each with a seal that the host supplies.
    let certified = decided(&founded, |d| d.set_ca_fingerprint([10; 32]));
    let secret = |id: u64, slot: crate::cluster::Slot| {
        let secret = Secret::from(LogicalSecret {
            id,
            space_id: None,
            key: slot.name(),
            directory_id: None,
            sealed: Some(crate::tests::content(None)),
        });
        (1, secret.unredacted)
    };
    let mut internal = self::inventory();
    let slots = crate::cluster::CLUSTER_CA_SLOTS;
    internal.ca = (11..)
        .zip(slots)
        .map(|(id, slot)| secret(id, slot))
        .collect();
    let law = &law::CONTROL_EFFECTS_CLUSTER_CA;
    let got = effects(&founded, &certified, &internal, &nothing())?;
    assert_eq!(
        outline(&got),
        [
            (law, SECRET, Update, 11, 2),
            (law, SECRET, Update, 12, 2),
            (law, SECRET, Update, 13, 2),
            (law, SECRET, Update, 14, 2),
        ]
    );
    assert!(got.iter().all(|e| e.hidden == Hidden::Supplied));
    internal.ca.pop();
    refuses(effects(&founded, &certified, &internal, &nothing()), law);

    // The order is by law and then by ID: both bindings, by node, come
    // before the new key of a node with a lower ID than one of them, and
    // the laws that write other entities follow in their order.
    let mut mixed = self::inventory();
    mixed.nodes.get_mut(&4).unwrap().1.principal_id = Some(4);
    mixed.keys = vec![key(1, Scope::Ingress), key(2, Scope::Leader)];
    mixed.user_keys = vec![(1, user_key(1))];
    mixed.ca = (11..)
        .zip(slots)
        .map(|(id, slot)| secret(id, slot))
        .collect();
    let holder = decided(&founded, |d| {
        d.create_principal(cluster::signing_key(&cluster::pair(4)));
    });
    let everything = decided(&holder, |d| {
        d.create_principal(cluster::signing_key(&cluster::pair(5)));
        d.create_principal(cluster::signing_key(&cluster::pair(3)));
        d.replace_principal_key(4, cluster::signing_key(&cluster::pair(44)));
        d.delete_standby(3);
        d.set_verification_policy(cluster::policy(WriteTrust::VerifiedWrites));
        d.set_ca_fingerprint([10; 32]);
    });
    let got = effects(&holder, &everything, &mixed, &nothing())?;
    let ca = &law::CONTROL_EFFECTS_CLUSTER_CA;
    assert_eq!(
        outline(&got),
        [
            (&law::CONTROL_EFFECTS_BIND_NODE, NODE, Update, 3, 2),
            (&law::CONTROL_EFFECTS_BIND_NODE, NODE, Update, 5, 2),
            (&law::CONTROL_EFFECTS_REKEY_NODE, NODE, Update, 4, 2),
            (rotation, GUARD_KEY, Create, 2, 1),
            (rotation, CUSTODIAL_KEY, Create, 5, 1),
            (eviction, NODE, Update, 2, 2),
            (
                &law::CONTROL_EFFECTS_TRUST_UPGRADE,
                USER_SIGNING_KEY,
                Update,
                1,
                2
            ),
            (ca, SECRET, Update, 11, 2),
            (ca, SECRET, Update, 12, 2),
            (ca, SECRET, Update, 13, 2),
            (ca, SECRET, Update, 14, 2),
        ]
    );
    assert_eq!(written(&got[0]).principal_id, Some(6));
    assert_eq!(written(&got[1]).principal_id, Some(5));
    Ok(())
}

/// The decision that replaces the machine of the leader, principal 2.
fn replaced(before: &Verified) -> Verified {
    let head = BlockReference {
        block_seq: 1,
        write_seq: 2,
        core_head_hash: [1; 32],
        reported_head_hash: [2; 32],
    };
    decided(before, |d| {
        d.replace_principal_key(2, cluster::signing_key(&cluster::pair(9)));
        d.set_leader(2, head);
        d.set_effects([0; 32]);
    })
}

#[test]
fn a_leader_replacement_takes_a_new_wireguard_key_and_every_live_pair() -> Result<()> {
    let founded = founded();
    let replaced = replaced(&founded);
    let law = &law::CONTROL_EFFECTS_LEADER_REPLACEMENT;
    let material = |wg_public_key, pairs| LeaderMaterial {
        tls_key_fingerprint: [55; 32],
        wg_public_key,
        pairs,
    };
    let derived = |inventory: &Inventory, material: &LeaderMaterial| {
        let supplied = Supplied {
            nodes: &[],
            leader: Some(material),
        };
        effects(&founded, &replaced, inventory, &supplied)
    };

    // The key that the node of the leader has is not a new one.
    let inventory = inventory();
    let kept = inventory.nodes[&1].1.reported.wg_public_key;
    refuses(derived(&inventory, &material(kept, None)), law);

    // A sharing replaces every live pair: none of them and one of the two
    // are refused.
    let mut shared = self::inventory();
    shared.suite = Some(CustodySuite::Tdh2a);
    shared.keys = vec![key(1, Scope::Ingress), key(2, Scope::Leader)];
    shared.pairs = vec![
        held(1, 2, Holder::LeaderAndStandbys, 3, 4),
        held(3, 1, Holder::Entitlement(1), 5, 2),
    ];
    let of_leader = held(0, 2, Holder::LeaderAndStandbys, 1, 6);
    let of_entitlement = held(0, 1, Holder::Entitlement(1), 4, 3);
    for partial in [
        vec![],
        vec![of_leader.clone()],
        vec![of_entitlement.clone()],
    ] {
        refuses(derived(&shared, &material([56; 32], Some(partial))), law);
    }
    let all = material([56; 32], Some(vec![of_leader, of_entitlement]));
    assert_eq!(derived(&shared, &all)?.len(), 5);
    // With no live pair an empty sharing states what no sharing states.
    shared.pairs.clear();
    let empty = derived(&shared, &material([56; 32], Some(vec![])))?;
    assert_eq!(outline(&empty), [(law, NODE, Update, 1, 2)]);
    Ok(())
}

#[test]
fn the_secrets_of_a_ca_change_follow_their_ids() -> Result<()> {
    let founded = founded();
    let certified = decided(&founded, |d| d.set_ca_fingerprint([10; 32]));
    let mut internal = inventory();
    let ids = [14, 11, 13, 12];
    for (id, slot) in ids.into_iter().zip(crate::cluster::CLUSTER_CA_SLOTS) {
        let secret = Secret::from(LogicalSecret {
            id,
            space_id: None,
            key: slot.name(),
            directory_id: None,
            sealed: Some(crate::tests::content(None)),
        });
        internal.ca.push((id as u32, secret.unredacted));
    }
    let law = &law::CONTROL_EFFECTS_CLUSTER_CA;
    let got = effects(&founded, &certified, &internal, &nothing())?;
    assert_eq!(
        outline(&got),
        [
            (law, SECRET, Update, 11, 12),
            (law, SECRET, Update, 12, 13),
            (law, SECRET, Update, 13, 14),
            (law, SECRET, Update, 14, 15),
        ]
    );
    Ok(())
}

#[test]
fn a_node_stays_with_the_principal_that_a_decision_keeps() -> Result<()> {
    let founded = founded();
    let bound = decided(&founded, |d| {
        d.create_principal(cluster::signing_key(&cluster::pair(3)));
    });
    let mut inventory = inventory();
    inventory.nodes.get_mut(&3).unwrap().1.principal_id = Some(4);

    // Principal 4 takes another key and a new principal takes the key that
    // its node 3 has: the node follows principal 4.
    let both = decided(&bound, |d| {
        d.replace_principal_key(4, cluster::signing_key(&cluster::pair(33)));
        d.create_principal(cluster::signing_key(&cluster::pair(3)));
    });
    let got = effects(&bound, &both, &inventory, &nothing())?;
    assert_eq!(
        outline(&got),
        [(&law::CONTROL_EFFECTS_REKEY_NODE, NODE, Update, 3, 2)]
    );
    assert_eq!(written(&got[0]).principal_id, Some(4));
    assert_eq!(
        written(&got[0]).signing_key,
        cluster::node_key(&cluster::pair(33))
    );

    // A node whose principal the decision deletes is bound to the new
    // principal with its key.
    let moved = decided(&bound, |d| {
        d.delete_principal(4);
        d.create_principal(cluster::signing_key(&cluster::pair(3)));
    });
    let got = effects(&bound, &moved, &inventory, &nothing())?;
    assert_eq!(
        outline(&got),
        [(&law::CONTROL_EFFECTS_BIND_NODE, NODE, Update, 3, 2)]
    );
    assert_eq!(written(&got[0]).principal_id, Some(5));
    Ok(())
}

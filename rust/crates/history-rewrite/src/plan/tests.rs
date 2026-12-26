use super::*;
use crate::steps::STEPS;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use datamodel::{
    block::{EventHeader, MutationBody, MutationHeader},
    entities::core::*,
    operation_id::client::ENTITY_WRITES,
};

fn write(operation_id: u32, entity_type: u32, payload: Vec<u8>) -> WriteEvent {
    WriteEvent {
        header: EventHeader {
            author_kind: AuthorKind::Root,
            author: 0,
            session: None,
            author_time: 1,
            nonce: None,
            operation_id,
        },
        mutations: vec![Mutation {
            header: MutationHeader {
                entity_type,
                kind: MutationKind::Create,
                entity_id: 1,
                version: 1,
                source_id: 0,
            },
            body: MutationBody {
                payload: Some(payload),
            },
        }],
        signature: None,
    }
}

fn node(key: [u8; 32]) -> Vec<u8> {
    Entity::from(Node::from(LogicalNode {
        id: 1,
        status: NodeLifecycleStatus::MemberActive,
        operator: NodeOperator {
            name: Label("node-1".into()),
            enrolled_time: Some(1),
        },
        reported: NodeReported {
            tls_key_fingerprint: [2; 32],
            underlay_address: NodeReportedUnderlayAddress::IPv4Address(IPv4Address {
                octets: [10, 0, 0, 1],
            }),
            wg_public_key: key,
            host_addresses: vec![],
            architecture: None,
            capacity: None,
            release: None,
            key_material: None,
        },
        invite: None,
        release: None,
        profile: None,
        signing_key: NodeSigningKey {
            scheme: NodeSignatureScheme::Ed25519,
            public_key: NonEmptyBytes(vec![3; 32]),
        },
        capabilities: NodeCapabilities {
            containers: Some(ContainerCapability { proxy: None }),
        },
        enrollment_signature: None,
        principal_id: None,
    }))
    .encoded()
}

#[test]
fn a_control_record_of_the_earlier_form_stops_the_scan() {
    let mut pass = Pass::new([0; 32], STEPS, PREVIOUS, None);
    let mut writes = [write(
        system::APPLY_CONTROL,
        legacy::CONTROL_RECORD,
        vec![8, 1],
    )];
    let stopped = pass.inspect(1, &[], &mut writes).unwrap_err();
    assert_eq!(
        stopped.to_string(),
        format!("block 1: {}", legacy::NOT_WRITTEN)
    );
}

#[test]
fn the_wireguard_key_of_a_node_becomes_the_bytes_the_current_release_writes() {
    let new = node([7; 32]);
    let text = |key: &[u8]| Ok(Some(STANDARD.encode(key).into_bytes()));
    let old = field::replace(&new, &[3, 4, 3], &text).unwrap();
    assert_ne!(old, new);

    let node = EntityType::Node as u32;
    let mut pass = Pass::new([0; 32], STEPS, PREVIOUS, None);
    let mut writes = [write(ENTITY_WRITES, node, old)];
    pass.inspect(1, &[], &mut writes).unwrap();
    assert_eq!(writes[0].mutations[0].body.payload, Some(new.clone()));
    let plan = pass.finish();
    assert_eq!((plan.steps[0].old, plan.steps[0].new), (1, 0));
    assert_eq!(plan.pending(), ["node-wg-public-key-bytes"]);
    assert_eq!(plan.refusals(), Vec::<String>::new());

    let mut pass = Pass::new([0; 32], STEPS, engine::BLOCK_VERSION, None);
    let mut writes = [write(ENTITY_WRITES, node, new.clone())];
    pass.inspect(1, &[], &mut writes).unwrap();
    assert_eq!(writes[0].mutations[0].body.payload, Some(new));
    let plan = pass.finish();
    assert_eq!((plan.steps[0].old, plan.steps[0].new), (0, 1));
    assert!(plan.pending().is_empty() && plan.refusals().is_empty());
}

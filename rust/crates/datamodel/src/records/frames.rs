use super::*;
use crate::{projections::Wrapper, wire::ProjectionNode};

union!(block::EventHeaderSession, UserSessionId: 1, AgentSessionId: 2, InstanceSessionId: 3);

impl Record for block::Block {
    fn encode(&self, out: &mut Vec<u8>) {
        crate::block_codec::encode_block(self, out)
    }
    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        crate::block_codec::decode_block(bytes)
    }
}

impl Record for materialised::BlockMeta {
    fn encode(&self, out: &mut Vec<u8>) {
        self.encode(out);
    }
    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        Self::decode(bytes)
    }
}

impl<T: Value> Record for Wrapper<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.metadata.put(Field(1), out);
        self.value.put(Field(2), out);
    }

    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        let mut r = Reader::new(bytes);
        let metadata = Value::get(Field(1), &mut r)?;
        let value = Value::get(Field(2), &mut r)?;
        r.finish()?;
        Ok(Self { metadata, value })
    }
}

impl Record for ProjectionNode {
    fn encode(&self, out: &mut Vec<u8>) {
        self.key.put(Field(1), out);
        self.kind.put(Field(2), out);
        self.leaf.put(Field(3), out);
        self.children.put(Field(4), out);
    }

    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        // The wire type is recursive. Bound the stack used for an untrusted tree.
        fn read(bytes: &[u8], levels: usize) -> Result<ProjectionNode, Malformed> {
            if levels == 0 {
                return Err(Malformed);
            }
            let mut r = Reader::new(bytes);
            let key = Value::get(Field(1), &mut r)?;
            let kind = Value::get(Field(2), &mut r)?;
            let leaf = Value::get(Field(3), &mut r)?;
            let mut list = Reader::new(Field(4).bytes(&mut r)?);
            r.finish()?;
            let mut children = Vec::new();
            while !list.is_empty() {
                children.push(read(list.len_prefixed()?, levels - 1)?);
            }
            Ok(ProjectionNode {
                key,
                kind,
                leaf,
                children,
            })
        }
        read(bytes, 64)
    }
}

// Projection paths supply the key for a list element. Only the remaining
// fields appear in the leaf, with their original model tags.
mod nodes {
    use super::*;
    use crate::projections::*;

    record!(ClusterULA, ula_prefix: 1);
    record!(LiveDeployment, deployment_id: 1, volume_id: 2);
    record!(SelfNode, peer_node: 1, ingress_publish: 2);
    record!(IngressPublish, address: 1, port: 2);
    union!(IngressPublishAddress, IPv4Address: 1, IPv6Address: 2);
    record!(NodeEntityLeaf, node: 1, version: 2);
    record!(NodeProfileLeaf, profile: 1, version: 2);
    record!(NodeIngress, ingress: 1, version: 2);
    record!(PeerNode, underlay_address: 1, wg_public_key: 2, wg_listen_port: 3);
    union!(PeerNodeUnderlayAddress, IPv4Address: 1, IPv6Address: 2);
    record!(RulePeer, space_id: 1, deployment_id: 2);
    record!(Rule, source: 1, destination: 2, ports: 3);
    record!(NodeAcmeAttempt, attempt: 1, version: 2);

    macro_rules! keyed {
        ($ty:ty, $key:ident, $($field:ident: $tag:literal),+) => {
            impl $ty {
                pub fn encode_leaf(&self) -> Vec<u8> {
                    let mut out = Vec::new();
                    $(self.$field.put(Field($tag), &mut out);)+
                    out
                }
                pub fn decode_leaf(key: u64, bytes: &[u8]) -> Result<Self, Malformed> {
                    let mut r = Reader::new(bytes);
                    let value = Self { $key: key, $($field: Value::get(Field($tag), &mut r)?),+ };
                    r.finish()?;
                    Ok(value)
                }
            }
        }
    }
    keyed!(Assignment, instance_id, instance: 2, config: 3);
    keyed!(Peer, node_id, peer_node: 2);
    record!(PermittedDestination, space_id: 1, deployment_id: 2, ports: 3);
    keyed!(AssignedSource, instance_id, definition: 2, version: 3, available: 4, current_credential: 5);
    keyed!(Placement, instance_id, hosting_node_id: 2, ordinal: 3, deployment_version: 4, state: 5, destinations: 6);
    keyed!(DnsService, deployment_id, name: 2, ordinals: 3);
    keyed!(PolicyRule, policy_id, rule: 2);
}

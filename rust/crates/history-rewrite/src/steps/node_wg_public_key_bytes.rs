//! `Node.reported.wg_public_key` held the base64 text of the key. It holds
//! the 32 bytes of the key. The empty text and the key of 32 zero bytes are
//! both an absent field, so a payload without the field is in both forms.
use super::{Leaf, Step};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use datamodel::{
    entities::core::NodeLifecycleStatus::{MemberActive, MemberDraining},
    operations::{Entity, EntityType},
};

pub(super) const STEP: Step = Step {
    name: "node-wg-public-key-bytes",
    entity_type: EntityType::Node as u32,
    path: &[3, 4, 3],
    leaf,
    unknown: None,
    names_absent: true,
    unique: Some(member_key),
};

fn leaf(text: &[u8]) -> Leaf {
    let key = STANDARD
        .decode(text)
        .ok()
        .filter(|key| key.len() == 32)
        .ok_or("not the base64 text of 32 bytes")?;
    Ok(key.iter().any(|&byte| byte != 0).then_some(key))
}

fn member_key(entity: &Entity) -> Option<Vec<u8>> {
    let Entity::Node(node) = entity else {
        return None;
    };
    matches!(node.unredacted.status, MemberActive | MemberDraining)
        .then(|| node.unredacted.reported.wg_public_key.to_vec())
}

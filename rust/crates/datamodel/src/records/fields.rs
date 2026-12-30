//! Field numbers from datamodel/model.root. Keep these in tag order.
use super::*;
record!(materialised::WriteMetadata, acceptance: 1, authorship: 2);
record!(materialised::Acceptance, block_seq: 1, write_seq: 2, time: 3);
union!(materialised::AuthorshipSession, UserSessionId: 1, AgentSessionId: 2, InstanceSessionId: 3);
record!(materialised::Authorship, author_kind: 1, author: 2, session: 3, version: 4, time: 5);
enumeration!(
    block::AuthorKind,
    User,
    Node,
    Root,
    UserInvite,
    UserRecovery,
    NodeInvite,
    SpaceServiceAccount,
    AgentSessionInvite,
    Agent,
    ControlPrincipal,
    ClusterServiceAccount
);
record!(block::EventHeader,author_kind:1,author:2,session:3,author_time:4,operation_id:5,nonce:6);
record!(block::StreamHead,hash:2,state_root:3);

impl crate::protocols::ProposedWrite {
    /// The node-write/v1 signing input is stable across the change to
    /// nested proposal headers. The operation precedes these fields.
    pub(crate) fn node_write_v1(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        self.header.author_kind.put(Field(1), &mut bytes);
        self.header.author.put(Field(2), &mut bytes);
        self.header.session.put(Field(3), &mut bytes);
        self.header.author_time.put(Field(4), &mut bytes);
        self.mutations.put(Field(5), &mut bytes);
        self.header.nonce.put(Field(7), &mut bytes);
        bytes
    }
}

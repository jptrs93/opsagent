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
    RootKey,
    UserInvite,
    UserRecovery,
    NodeInvite,
    ServiceAccount,
    AgentSessionInvite
);
record!(block::EventHeader,author_kind:1,author:2,session:3,author_time:4,operation_id:5);
record!(block::StreamHead,write_seq:1,hash:2,state_root:3);

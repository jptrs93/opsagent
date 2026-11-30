import "core"

// Proposed. Not built. See docs/future-work/entity-state-trees.md.
//
// The state tree of the sessions stream: a direct translation of the session
// entities of the core module. A session is under the user it names. The
// conventions are those of core_state_tree.dm, and each session is held in a
// wrapper with the WriteMetadata defined there.

type AgentSessionWrapper {
    metadata@1: WriteMetadata
    session@2: core.AgentSession
}

type UserSessionWrapper {
    metadata@1: WriteMetadata
    session@2: core.UserSession
}

type SessionStateTree mat {
    users@1: []type UserSessions {
        user_id@1: leaf core.User.id
        agent_sessions@2: []leaf AgentSessionWrapper
        user_sessions@3: []leaf UserSessionWrapper
    }
    // the sessions that name no user: the sessions of the master password
    unowned@2: []leaf UserSessionWrapper
}

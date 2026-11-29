import "core"

// Proposed. Not built. See docs/future-work/entity-state-trees.md.
//
// The state tree of the sessions stream: a direct translation of the session
// entities of the core module. A session is under the user it names. The
// conventions are those of core_state_tree.dm, which also defines
// WriteMetadata.
//       [2, 12, 4, 7]           users, user 12, agent_sessions, session 7
//       [2, 12, 5, 9]           users, user 12, user_sessions, session 9

type UserSessionWrapper {
    metadata@1: WriteMetadata
    entity@2: core.UserSession
}

type AgentSessionWrapper {
    metadata@1: WriteMetadata
    entity@2: core.AgentSession
}

type UserSessionLeaf {
    session_id@1: core.UserSession.id
    hash@2: [32]u8
    session@4: UserSessionWrapper
}

type SessionStateTree mat {
    // the state root of the sessions stream
    hash@1: [32]u8
    users@2: type SessionUsersBranch {
        hash@2: [32]u8
        users@4: []type SessionsOfUserBranch {
            user_id@1: core.User.id
            hash@2: [32]u8
            agent_sessions@4: type AgentSessionsBranch {
                hash@2: [32]u8
                sessions@4: []type AgentSessionLeaf {
                    session_id@1: core.AgentSession.id
                    hash@2: [32]u8
                    session@4: AgentSessionWrapper
                }
            }
            user_sessions@5: type UserSessionsBranch {
                hash@2: [32]u8
                sessions@4: []UserSessionLeaf
            }
        }
    }
    // the sessions that name no user: the sessions of the master password
    unowned@3: type UnownedSessionsBranch {
        hash@2: [32]u8
        sessions@4: []UserSessionLeaf
    }
}

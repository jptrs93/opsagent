import "entities/core"

/// Project the accepted prefix in global write order. One write may
/// change several scopes. Publish their results together or none.
/// Entries carry their entity versions. These records define logical
/// state. Section 10 and Appendix F.9 define the field selection,
/// history and commitments derived from these records.
decorator AuthorityEntry<T> {
    version@1: core.PositiveU32
    value@2: T
}

/// C. Include approved users and the facts required to check their
/// credentials, including revocations. Delegated proofs and their
/// lifecycle evidence are checked separately for each use.
type ClusterAuthorisation@M {
    users@1: []type ApprovedIdentity {
        id@1: core.User.id
        status@2: core.User.UserStatus
    }
    credentials@2: []AuthorityEntry<core.UserKey>
    grants@3: []AuthorityEntry<core.ClusterGrant>
    templates@4: []AuthorityEntry<core.ClusterGrantTemplate>
    shared_templates@5: []AuthorityEntry<core.SpaceGrantTemplate>
    members@6: []type MemberIdentity {
        id@1: core.Node.id
        signing_key@2: core.NodeSigningKey
        wg_public_key@3: [32]u8
        tls_key_fingerprint@4: [32]u8
        status@5: core.Node.NodeLifecycleStatus
    }
    public_origin@7: ?string
    accounts@8: []AuthorityEntry<core.ClusterServiceAccount>
}

/// S for one live space. Shared definitions remain in C. A grant
/// binding one of them belongs only to the space named by the grant.
type SpaceAuthorisation@M {
    space_id@1: core.Space.id
    grants@2: []AuthorityEntry<core.SpaceGrant>
    templates@3: []AuthorityEntry<core.SpaceGrantTemplate>
    accounts@4: []AuthorityEntry<core.SpaceServiceAccount>
}

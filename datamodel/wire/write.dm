import "entities/core"

/// What the one write answers with when it refuses a write.
///
/// Built: the messages of api-contract/model_write_operations.proto. No
/// endpoint answers with them yet.
///
/// An error is of one class: the first of the order below that has anything.
///
/// 1. Malformed: the request is not an operation.
/// 2. RuleRejection, for a rule that reads the request alone.
/// 3. LawViolations of the value level. The three so far are found before
/// the operation is queued.
/// 4. AccessRejection, the first check inside the operation.
/// 5. Stale.
/// 6. RuleRejection, for a rule that reads the state.
/// 7. LawViolations: the instance laws, then the entity and global laws.
type OperationError {
    rejection@1: oneof {
        Malformed@1
        RuleRejection@2
        AccessRejection@3
        Stale@4
        LawViolations@5
    }
}

enum LawLevel {
    Value@1
    Instance@2
    Entity@3
    Global@4
}

/// The kind of what declares a law: the letter of its tag.
enum LawOwnerKind {
    Root@1
    Child@2
    Mat@3
    Scalar@4
    Enum@5
    Group@6
}

enum LawKind {
    Written@1
    Key@2
    Exists@3
    Transitions@4
}

/// The identity of a law as numbers. n is the tag of a written law, the tag
/// of the field for an exists law, and 0 for a key or a transitions law.
type LawIdentity {
    module@1: u32
    level@2: LawLevel
    owner@3: LawOwnerKind
    owner_n@4: u32
    kind@5: LawKind
    n@6: u32
}

/// Where a value sits in the entity of a mutation. It names nothing in
/// stored state.
type Path {
    steps@1: []type PathStep {
        kind@1: enum PathStepKind {
            Field@1
            Index@2
            MapKey@3
            Alternative@4
        }
        /// The tag of a field or of an alternative, the position in a list,
        /// or an integer key of a map.
        n@2: u64
        /// Any other key of a map.
        key@3: bytes
    }
}

/// A law that the write breaks, with the paths to the values that break it.
/// A law that failed because of a mutation it does not bind has no path.
type Violation {
    law@1: LawIdentity
    paths@2: []Path
}

/// A mutation of the write by its position, and paths into its entity.
type MutationPaths {
    mutation@1: u32
    paths@2: []Path
}

type Malformed {
    reason@1: enum MalformedReason {
        OperationUnknown@1
        NoMutations@2
        /// A delete with a body, a create with an id or a version other
        /// than 1, any other kind with no id or no version.
        Header@3
        /// A body that does not decode, or is of another type or id than
        /// its header.
        Body@4
        EntityTwice@5
        /// A value that is not of its type: a union with no alternative, an
        /// enum value that is not a case.
        ValueType@6
    }
    at@2: []MutationPaths
}

/// The write violates a rule specific to its operation. These rules apply
/// in addition to state laws. entities lists the stored
/// entities that stand in the way, which no other class names. Rule 25 was
/// the move of a system deployment, which storage format 7 removed.
type RuleRejection {
    /// The same ID as in the proposed event header.
    operation_id@1: u32
    rule@2: enum OperationRule {
        reserve @25
        /// The operation for entity writes.
        NotWritable@1
        BuiltinStated@2
        VolumeIdStated@3
        Unchanged@4
        AssetContentNotStored@5
        NodeFieldsFixed@6
        NodeStatusChange@7
        DeploymentNotStopped@8
        /// The create of a node invite states the hash of its token, no
        /// use and no revocation.
        NodeInviteForm@9
        /// A node is evicted once no deployment is placed on it. entities is
        /// those deployments.
        NodeHasDeployments@10
        /// An admin may pin a member to a worker and reconciler pair
        /// with one version and a checksum for each executable.
        NodeSoftware@11
        /// The create of an agent session invite states the hash of its
        /// token, no use and no revocation.
        AgentSessionInviteForm@12
        /// Move operations.
        MoveShape@20
        MoveSameSpace@21
        MoveReferrersDiffer@22
        MoveMutationsDiffer@23
        /// No secret becomes a system secret.
        MoveToSystemSecret@24
        MoveNotStopped@26
        MoveReferrerPinsOldVersion@27
        MoveNamedBySettings@28
        MoveContentNotLocal@29
        /// A system secret does not move.
        MoveOfSystemSecret@30
        /// Rules of a write of the cluster settings that read what is
        /// outside the state, which the caller of the engine checks before
        /// the write is queued. The operation for the certificate of an ACME
        /// attempt, the operation for secret values and the move of a secret
        /// have SecretsLocked too, checked inside the operation.
        SettingsLargeAssetsNotLocal@42
        SecretsLocked@43
        SettingsWebCertificate@44
        SettingsListeners@45
        /// The operation for instance statuses.
        StatusVersionsNotInOrder@60
        /// The operation for the failure of an ACME attempt.
        AcmeFailureShape@70
        AcmeFailureChangesMore@71
        /// The operation for the reports a node states of an ACME attempt.
        AcmeReportShape@80
        AcmeReportChangesMore@81
        AcmeReportRetryTooLate@82
        /// The operation for the certificate a node states of an ACME attempt.
        AcmeCertificateShape@90
        AcmeCertificateChangesMore@91
        AcmeCertificateInvalid@92
        /// The operation for the request of a node for enrolment.
        NodeEnrollmentShape@100
        NodeEnrollmentForm@101
        NodeEnrollmentInviteClosed@102
        NodeEnrollmentUnderlayFamily@103
        /// The operation for secret values: one secret that states its value,
        /// and the deployments updated with it.
        SecretValueShape@110
        /// The operation for secret placement: updates of secrets that state no
        /// value.
        SecretPlacementShape@120
        /// The operation for viewed updates: updates of entities that hold
        /// fields no viewer receives, each stated without them and each the
        /// one change its type takes.
        ViewedUpdatesShape@130
        ViewedUpdateChangesMore@131
        ViewedUpdateForm@132
        AgentSessionRequestExpired@133
        /// The operation for user approval: a locked user made active, and the
        /// grants given with the approval.
        UserApprovalShape@140
        UserApprovalChangesMore@141
        /// The operation for the report of a node: one update of the node of the
        /// author that changes what the node reads of itself alone.
        NodeReportShape@150
        NodeReportChangesMore@151
        NodeReportForm@152
        NodeReportUnderlayFamily@153
        /// The operation for the status of a node: one version of the status the
        /// node of the author states of its reconciliation, in its normal
        /// form: its failures in the order of their parts with no part
        /// twice, and the accounts its profile misses in order with none
        /// twice. A status that is the one the state holds is Unchanged.
        NodeStatusShape@160
        NodeStatusForm@161
        /// The operation for the session of an instance: one create of an
        /// instance session that states the node of its author and the
        /// service account that the version of the deployment its instance
        /// runs names.
        InstanceSessionShape@170
        InstanceSessionAccount@171
        /// The operation for the request of an agent for a session: one create
        /// of a pending agent session that names the invite which authors
        /// the write and the user of that invite, while the invite is open
        /// and the user has no other request that has not expired.
        AgentSessionRequestShape@180
        AgentSessionRequestForm@181
        AgentSessionRequestInviteClosed@182
        AgentSessionRequestPending@183
    }
    mutations@3: []u32
    entities@4: []type EntityRef {
        entity_type@1: u32
        entity_id@2: u64
    }
}

/// The author does not hold a permission, or an entity that the write names
/// or adds a reference to does not exist. It does not say which of the two.
type AccessRejection {
    items@1: []type AccessRejectionItem {
        reserve @3, @4
        mutation@1: u32
        paths@2: []Path
        permission@5: oneof {
            core.AuthzDeploymentPermission@1
            core.AuthzSecretPermission@2
            core.AuthzPlainValuePermission@3
            core.AuthzAssetPermission@4
            core.AuthzNetworkPolicyPermission@5
            core.AuthzServiceAccountPermission@6
            core.AuthzNodePermission@7
            core.AuthzSpacePermission@8
            core.AuthzNodeAccessPolicyPermission@9
            core.AuthzSpaceDomainPolicyPermission@10
            core.AuthzClusterPermission@11
            core.AuthzUserPermission@12
            core.AuthzAccessPermission@13
        }
    }
}

/// An entity is not at the version before the one stated.
type Stale {
    mutations@1: []u32
}

/// A list of violations for each mutation, in the order of the write.
/// truncated says the check stopped before every law was checked: the entity
/// and global laws are checked only when no value and no instance law is
/// broken.
type LawViolations {
    mutations@1: []type MutationViolations {
        violations@1: []Violation
    }
    truncated@2: bool
}

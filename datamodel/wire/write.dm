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
/// 4. Busy: the primary did not queue the operation, or did not run it.
/// 5. AccessRejection, the first check inside the operation.
/// 6. Stale.
/// 7. RuleRejection, for a rule that reads the state.
/// 8. LawViolations: the instance laws, then the entity and global laws.
type OperationError {
    rejection@1: oneof {
        Malformed@1
        RuleRejection@2
        AccessRejection@3
        Stale@4
        LawViolations@5
        Busy@6
    }
}

/// The primary has no room for the write, or its author is over a limit.
/// The refusal judges nothing of the write and none of it was applied. The
/// same write can be sent again later. The limits are those of the running
/// primary. They are no law of the state, and a replay never applies them.
type Busy {
}

enum LawLevel { Value@1 | Instance@2 | Entity@3 | Global@4 }

/// The kind of what declares a law: the letter of its tag.
enum LawOwnerKind { Root@1 | Child@2 | Mat@3 | Scalar@4 | Enum@5 | Group@6 }

enum LawKind { Written@1 | Key@2 | Exists@3 | Transitions@4 }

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
        kind@1: enum PathStepKind { Field@1 | Index@2 | MapKey@3 | Alternative@4 }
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
        /// More mutations than the primary admits in one write. The limit is
        /// one of the running primary and no law of the state.
        TooManyMutations@7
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
        /// The operation for entity writes.
        NotWritable@1
        BuiltinStated@2
        VolumeIdStated@3
        Unchanged@4
        AssetContentNotStored@5
        NodeFieldsFixed@6
        NodeStatusChange@7
        DeploymentNotStopped@8
        /// A new node invite states no use or revocation. Each copy
        /// registers a NodeInviteKey before sharing.
        NodeInviteForm@9
        /// A node is evicted once no deployment is placed on it. entities is
        /// those deployments.
        NodeHasDeployments@10
        /// An admin may pin a member to an agent and reconciler pair
        /// with one version and a checksum for each executable.
        NodeRelease@11
        /// The create of an agent session invite states the hash of its
        /// token, no use and no revocation.
        AgentSessionInviteForm@12
        /// Move operations.
        MoveShape@13
        MoveSameSpace@14
        MoveReferrersDiffer@15
        MoveMutationsDiffer@16
        /// No secret becomes a system secret.
        MoveToSystemSecret@17
        MoveNotStopped@18
        MoveReferrerPinsOldVersion@19
        MoveNamedBySettings@20
        MoveContentNotLocal@21
        /// A system secret does not move.
        MoveOfSystemSecret@22
        /// Rules of a write of the cluster settings that read what is
        /// outside the state, which the caller of the engine checks before
        /// the write is queued. The operation for the certificate of an ACME
        /// attempt, the operation for secret values and the move of a secret
        /// have SecretsLocked too, checked inside the operation.
        SettingsLargeAssetsNotLocal@23
        SecretsLocked@24
        SettingsWebCertificate@25
        /// The machine of the primary cannot bind a listen address.
        SettingsListeners@26
        /// The operation for instance statuses. A status that states what
        /// the state holds of its instance, or what the status before it in
        /// the write states, is Unchanged.
        StatusVersionsNotInOrder@27
        /// The operation for the failure of an ACME attempt.
        AcmeFailureShape@28
        AcmeFailureChangesMore@29
        /// The operation for the reports a node states of an ACME attempt.
        AcmeReportShape@30
        AcmeReportChangesMore@31
        AcmeReportRetryTooLate@32
        /// The operation for the certificate a node states of an ACME attempt.
        AcmeCertificateShape@33
        AcmeCertificateChangesMore@34
        AcmeCertificateInvalid@35
        /// The operation for the request of a node for enrolment.
        NodeEnrollmentShape@36
        NodeEnrollmentForm@37
        NodeEnrollmentInviteClosed@38
        NodeEnrollmentUnderlayFamily@39
        /// The operation for secret values: one secret that states its value,
        /// and the deployments and ingress certificate pins updated with it.
        SecretValueShape@40
        /// The operation for secret placement: updates of secrets that state no
        /// value.
        SecretPlacementShape@41
        /// Historical ViewedUpdates shape. Live renames use EntityWrites.
        ViewedUpdatesShape@42
        ViewedUpdateChangesMore@43
        ViewedUpdateForm@44
        AgentSessionRequestExpired@45
        /// The operation for user approval: a locked user made active, and the
        /// grants given with the approval.
        UserApprovalShape@46
        UserApprovalChangesMore@47
        /// The operation for the report of a node: one update of the node of the
        /// author that changes what the node reads of itself alone.
        NodeReportShape@48
        NodeReportChangesMore@49
        NodeReportForm@50
        NodeReportUnderlayFamily@51
        /// The operation for the status of a node: one version of the status the
        /// node of the author states of its reconciliation. A status that is
        /// the one the state holds is Unchanged. Tag 53 used to carry the
        /// normal form of a status, which its value laws hold.
        NodeStatusShape@52
        /// The operation for the session of an instance: one create of an
        /// instance session that states the node of its author and the
        /// service account that the version of the deployment its instance
        /// runs names.
        InstanceSessionShape@54
        InstanceSessionAccount@55
        /// The operation for the request of an agent for a session: one create
        /// of a pending agent session that names the invite which authors
        /// the write and the user of that invite, while the invite is open
        /// and the user has no other request that has not expired.
        AgentSessionRequestShape@56
        AgentSessionRequestForm@57
        AgentSessionRequestInviteClosed@58
        AgentSessionRequestPending@59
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
        mutation@1: u32
        paths@2: []Path
        permission@3: oneof {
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
            core.AuthzCustodyPermission@14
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

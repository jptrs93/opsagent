import "control"
import "entities/core"
import "wire"

/// What a signer of the root needs to prepare a request. It holds no key
/// material. The signer verifies the control sequence from its pin and
/// takes the control state, the root signers and the current recovery
/// recipients from it.
type RecoveryInventory {
    control@1: wire.ControlSequence
    head@2: control.BlockReference
    /// The seal signature of the head block. Its digest takes the current
    /// leadership epoch.
    seal_signature@3: bytes
    suite@4: core.CustodySuite
    keys@5: []core.CustodialKey
    guard_keys@6: []core.GuardKey
    coverage@7: RecoveryCoverage
    work@8: []KeyWork
}

/// One signer of the root answers a challenge.
type RootSignerAnswer {
    signer_id@1: control.ControlPrincipal.id
    signature@2: [64]u8
    /// The control checkpoint the signer starts from in place of genesis.
    checkpoint@3: ?wire.CheckpointPin
}

type RootAdmin {
    user_id@1: u64
    name@2: string
    status@3: core.User.UserStatus
    user@4: core.User
    user_version@5: u32
    credentials@6: []core.UserKey
}

/// The recovery copies that exist, against the recipients that
/// RecoveryPolicy selects now. Coverage of the current recipients is the
/// target of the key reconciler and no law of the state.
type RecoveryCoverage {
    /// The custody recipient of RecoveryPolicy at its current version.
    custody@1: core.WrappingKeyRef
    /// The guard recipient of RecoveryPolicy at its current version.
    guard@2: core.WrappingKeyRef
    /// One entry for each Established CustodialKey, in ascending ID.
    keys@3: []type KeyCoverage {
        key_id@1: core.CustodialKey.id
        /// The recipient reference of each CustodialKeyRecovery of the key,
        /// in ascending recipient ID and then version.
        copies@2: []core.WrappingKeyRef
        /// A copy names the current custody reference.
        current@3: bool
    }
    /// One entry for each GuardKey with a commitment, in ascending ID.
    guard_keys@4: []type GuardCoverage {
        guard_key_id@1: core.GuardKey.id
        /// The recipient reference of each GuardKeyRecovery of the version,
        /// in ascending recipient ID and then version.
        copies@2: []core.WrappingKeyRef
        /// A copy names the current guard reference.
        current@3: bool
    }
}

/// One item of pending work of the key reconciler: what the control state
/// and the retained keys call for and the reported holdings and the stored
/// copies do not show yet. It is derived at the block of the answer and
/// held nowhere as state. A report of a node can prompt work. It cannot
/// authorise it.
type KeyWork {
    kind@1: enum KeyWorkKind {
        /// A principal with an entitlement lacks a key or a share of a
        /// scope it covers.
        Acquire@1
        /// A standby lacks a guard version, a leader share or a key of the
        /// leader scope.
        ProvisionStandby@2
        /// An Established key has no copy for the current custody recipient.
        RewrapCustody@3
        /// An established guard version has no copy for the current guard
        /// recipient.
        RewrapGuard@4
        /// No principal with a node may mint a pending key, or no principal
        /// has reported the material. An operator grants an entitlement or
        /// restores the material from a recovery copy.
        NeedsOperator@5
    }
    /// The principal that lacks the material, for Acquire and
    /// ProvisionStandby.
    principal_id@2: ?control.ControlPrincipal.id
    /// A pair names its leader share.
    material@3: oneof {
        core.CustodialKey.id@1
        core.GuardKey.id@2
        core.CustodianPair.id@3
    }
}

/// What a read session sees of control and custody.
type ControlStatusReport {
    control_seq@1: control.EntityVersion
    control_head@2: [32]u8
    state@3: control.ControlState
    coverage@4: RecoveryCoverage
    work@5: []KeyWork
}

/// A signer of the root signs SHA-256 of "OpenDeploy/cluster-ca-request/v2",
/// the cluster ID, the control head, the nonce and the big-endian u32
/// signer ID.
type ClusterCaRequest {
    control_head@1: [32]u8
    nonce@2: [32]u8
    signer_id@3: control.ControlPrincipal.id
    signature@4: [64]u8
}

type ClusterCaOffer {
    fingerprint@1: [32]u8
    signature@2: [64]u8
}

/// A control decision as a caller relays it: what signers pass around as a
/// file while they add their signatures. Relaying it confers no authority.
/// The leader verifies the decision against its control state and applies
/// it through System.ApplyControl.
type ControlSubmission {
    /// The sequence number the decision takes: one above the control head
    /// it was prepared on. Any other number is refused as stale, and the
    /// proposer prepares the decision again.
    control_seq@1: control.EntityVersion
    write@2: core.ControlWrite
    /// The Node of each principal that the decision makes the leader or a
    /// standby and that no node is bound to: a MemberActive node with no
    /// capability and the signing key of the principal, with zero ID.
    nodes@3: []core.Node
}

/// The root answers only for keys that it opened from its own copies. A
/// signer of the root signs SHA-256 of "OpenDeploy/custody-restore/v2", the
/// cluster ID and this record with a signature of zeros.
type CustodyRestoreRequest {
    control_head@1: [32]u8
    /// The principal whose requests the root answers.
    principal_id@2: control.ControlPrincipal.id
    transfers@3: []type CustodyAnswer {
        /// The join_id of a waiting TransferRequest.
        join_id@1: [32]u8
        transfer@2: CustodyTransfer
    }
    nonce@4: [32]u8
    signer_id@5: control.ControlPrincipal.id
    signature@6: [64]u8
}

type CustodyRestoreStatus {
    /// Requests of the custodian that no other holder can serve.
    waiting@1: []TransferRequest
    /// The established keys of its entitlement that it does not hold yet.
    missing@2: []core.CustodialKey.id
}

/// What one signer of the root asks for: the copies of the named material
/// that are sealed to one recipient reference, whose private key the
/// recovery client holds.
type RecoveryCopiesRequest {
    proof@1: RootSignerAnswer
    recipient@2: core.WrappingKeyRef
    keys@3: []core.CustodialKey.id
    guard_keys@4: []core.GuardKey.id
}

/// The stored copies, whole. A material with no copy for the recipient
/// reference has no entry.
type RecoveryCopyList {
    keys@1: []core.CustodialKeyRecovery
    guard_keys@2: []core.GuardKeyRecovery
}

protocol Client@1 {
    /// Any one signer of the root reads the administrator list.
    operation RootAdmins@15 {
        messages {
            Begin@1: Empty
            Challenge@2: KeyChallenge
            Proof@3: RootSignerAnswer
            Result@4: []RootAdmin
            Refused@5: Failure
        }

        transitions {
            start on client.Begin -> Starting
            Starting on server.Challenge -> AwaitingProof
            Starting on server.Refused -> end
            AwaitingProof on client.Proof -> Verifying
            Verifying on server.Result -> end
            Verifying on server.Refused -> end
        }

        laws access {
            signer@1 {
                prose "One signer of RootSigning of the current control state signs the one-use challenge."
            }
        }
    }

    /// The root signs a complete replacement of the sign-in methods of an
    /// administrator. Sign in separately with the new credential after commit.
    operation RecoverRootAdmin@17 {
        messages {
            Request@1: ProposedWrite
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            root@1 {
                prose "The author is the root: the write carries a RootWriteProof of the threshold of RootSigning of the current control state, and its author ID is the current control_seq. The user to recover is an approved user who is a cluster admin."
            }
        }
    }

    /// Read the control sequence, the key inventory, the recovery coverage
    /// and the pending work of the key reconciler. It supplies no recovery
    /// copy. The numbers 18, 74 and 75 belonged to operations of the
    /// earlier key design. None is used again.
    operation RootRecovery@73 {
        messages {
            Begin@1: Empty
            Challenge@2: KeyChallenge
            Proof@3: RootSignerAnswer
            Result@4: RecoveryInventory
            Refused@5: Failure
        }

        transitions {
            start on client.Begin -> Starting
            Starting on server.Challenge -> AwaitingProof
            Starting on server.Refused -> end
            AwaitingProof on client.Proof -> Verifying
            Verifying on server.Result -> end
            Verifying on server.Refused -> end
        }

        laws access {
            current@1 {
                prose "One signer of RootSigning of the current control state signs the one-use challenge."
            }
        }
    }

    /// What a read session sees of control: the control sequence number,
    /// head and state, the recovery coverage and the pending work of the
    /// key reconciler. The caller trusts the leader for it. A reader that
    /// verifies takes the control sequence itself.
    operation ControlStatus@85 {
        messages {
            Request@1: Empty
            Result@2: ControlStatusReport
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            view@1 {
                prose "The author holds a read session with cluster.view."
            }
        }
    }
}

protocol Client@1 {
    /// Replace the internal member CA and leader TLS key pair. The leader
    /// generates both keys locally and signs the proposed CA fingerprint.
    /// The root signs a control decision constructed on a signer's device,
    /// which updates ClusterIdentity to that fingerprint. Only the committed
    /// decision changes the trust anchor for mTLS.
    operation RotateClusterCa@77 {
        messages {
            Begin@1: ClusterCaRequest
            Offer@2: ClusterCaOffer
            Request@3: ControlSubmission
            Result@4: Empty
            Refused@5: Failure
        }

        transitions {
            start on client.Begin -> Offering
            Offering on server.Offer -> Signing
            Offering on server.Refused -> end
            Signing on client.Request -> Committing
            Committing on server.Result -> end
            Committing on server.Refused -> end
        }

        laws access {
            root@1 {
                prose "One signer of RootSigning of the current control state begins the exchange. Only the root threshold authorises the decision. The cluster CA fingerprint of the decision is the fingerprint of the offer of this exchange. A grantee cannot rotate the cluster CA."
            }
        }
    }
}

protocol Client@1 {
    /// Any caller relays a signed control decision. The leader verifies it
    /// and applies it through System.ApplyControl at the start of its next
    /// block.
    operation SubmitControl@80 {
        messages {
            Request@1: ControlSubmission
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            relay@1 {
                prose "Any caller relays a decision. The signatures of the decision authorise it under the access laws of ControlWrite, and the caller adds nothing to them."
            }
            admitted_nodes@2 {
                prose "The submission states exactly one Node for each principal that the decision makes the leader or a standby and that no node is bound to. A decision that replaces the signing key of the leader or changes the cluster CA fingerprint is not submitted here."
            }
        }
    }

    /// A holder of a recovery key takes the part of a donor for one entitled
    /// principal. Repeat the request while missing is not empty. A request of
    /// the principal waits for the root for ten seconds after each call.
    /// Nothing is recorded under this operation. AcquireCustody records the
    /// pair of a join under Tdh2a. The number 78 is not used: a control
    /// decision grants custody.
    operation RestoreCustody@79 {
        messages {
            Request@1: CustodyRestoreRequest
            Result@2: CustodyRestoreStatus
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            root@1 {
                prose "One signer of RootSigning of the current control state signs the request, which names the current control head. The principal holds a live entitlement and a node is bound to it. An answer reaches only the request that it names, and the receiver checks the material against the public key or point."
            }
        }
    }

    /// One signer of the root reads stored recovery copies, to open them
    /// with a recovery key it holds. Writes nothing.
    operation RecoveryCopies@82 {
        messages {
            Begin@1: Empty
            Challenge@2: KeyChallenge
            Proof@3: RecoveryCopiesRequest
            Result@4: RecoveryCopyList
            Refused@5: Failure
        }

        transitions {
            start on client.Begin -> Starting
            Starting on server.Challenge -> AwaitingProof
            Starting on server.Refused -> end
            AwaitingProof on client.Proof -> Verifying
            Verifying on server.Result -> end
            Verifying on server.Refused -> end
        }

        laws access {
            signer@1 {
                prose "One signer of RootSigning of the current control state signs the one-use challenge."
            }
        }
    }

    /// The root creates recovery copies for the current recipients from
    /// material that the recovery client opened locally with an older
    /// recovery key.
    operation RewrapRecovery@83 {
        messages {
            Request@1: ProposedWrite
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            root@1 {
                prose "The author is the root: the write carries a RootWriteProof of the threshold of RootSigning of the current control state, and its author ID is the current control_seq. Each mutation is a create of a CustodialKeyRecovery or of a GuardKeyRecovery with zero ID."
            }
        }
    }

    /// The root deletes recovery copies of earlier recipient references
    /// once copies for the current ones exist.
    operation RetireRecoveryCopies@84 {
        messages {
            Request@1: ProposedWrite
            Result@2: Empty
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            root@1 {
                prose "The author is the root: the write carries a RootWriteProof of the threshold of RootSigning of the current control state, and its author ID is the current control_seq. Each mutation is a delete of a CustodialKeyRecovery or of a GuardKeyRecovery."
            }
        }
    }
}

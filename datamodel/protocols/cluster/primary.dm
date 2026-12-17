import "entities/core"

/// The prospective leader supplies the statement and the former leader's
/// seal signature for statement.parent.resume_from in VerifiedWrites.
/// In TrustedPrimary approvers must obtain the accepted head independently.
/// Only successors have a proposal.
/// The signatures returned by approvers cover the statement hash alone.
type ControlProposal {
    statement@1: core.ControlStatement
    /// Empty when the preceding epoch trusted its primary.
    resume_signature@2: bytes
}

/// A standby asks the current leader for one missing item. Sign the
/// tenant, both node IDs, current statement hash, exact item and fresh
/// recipient including its request ID. Use the node signing key.
type PrimaryMaterialRequest {
    control_hash@1: [32]u8
    material@2: oneof {
        type MasterVersion {
            purpose@1: core.SecretKeyslot.KeyPurpose
            key_version@2: core.PositiveU32
        }@1
        core.CustodianPair.id@2
    }
    recipient@3: ReleaseRecipient
    signature@4: ?core.NonEmptyBytes
}

/// One recipient-encrypted copy over the authenticated member channel.
/// Bind the ciphertext to the signed request digest. The leader signs the
/// digest, ephemeral key and ciphertext. Signatures may be absent only
/// during development. Neither the request nor the reply enters core.
type PrimaryMaterialTransfer {
    request_hash@1: [32]u8
    ephemeral@2: [32]u8
    ciphertext@3: core.NonEmptyBytes
    signature@4: ?core.NonEmptyBytes
}

protocol Cluster@2 {
    /// A full replica derives its required inventory from accepted history.
    /// RetryAfter is in milliseconds. A new attempt uses a fresh recipient.
    /// Persist each item before reporting it through Cluster.NodeReport.
    /// InstallSlot signs one machine slot create using the node write
    /// digest from AcquireCustody with this operation's ID.
    operation AcquirePrimaryMaterial@26 {
        messages {
            Request@1: PrimaryMaterialRequest
            MasterKey@2: PrimaryMaterialTransfer
            PrimaryShare@3: PrimaryMaterialTransfer
            InstallSlot@4: AuthoredWrite
            Installed@5: NodeReceipt
            RetryAfter@6: u32
            Refused@7: Failure
        }

        transitions {
            start on client.Request -> Checking
            Checking on server.MasterKey -> Wrapping
            Checking on server.PrimaryShare -> end
            Checking on server.RetryAfter -> end
            Checking on server.Refused -> end
            Wrapping on client.InstallSlot -> Installing
            Installing on server.Installed -> end
            Installing on server.Refused -> end
        }

        laws access {
            replica@1 {
                prose "Authenticate both nodes against the current ControlStatement. Only its leader may supply material and only a named standby may receive it. Verify the request signature and control hash before sending. Both sides recheck control and the item before use or installation. A control authority, voter or custodian alone has no access."
            }
            master@2 {
                prose "For MasterVersion supply only an existing retained PrimaryMaster or Keeper key. The standby wraps it under its own local machine key, which never leaves the machine. Its signed InstallSlot may create only its own exact machine slot, replacing that slot if necessary. Acknowledge after commit. On a lost receipt check the replicated slot before retrying. Keep the existing root recovery slots."
            }
            share@3 {
                prose "For a live TDH2a pair supply only its existing primary share. Verify it against primary_point and persist it locally by pair ID. Never create a slot, pair or recovery copy for this transfer. Standard has no primary shares. Never transfer custodian material on this operation."
            }
            retirement@4 {
                prose "Stop serving a removed member or retired item immediately on accepting the change. Discard outstanding transfers and erase obsolete local material. Loss of connectivity alone changes no authority."
            }
        }
    }
}

import "control"

/// The first holder's public evidence for a mint, in either suite.
/// Its event signature authenticates the holder. The possession proof
/// establishes control of the private material behind custodian_point.
/// The recovery ciphertext travels separately and is stored only once.
type CustodianContribution@R41 {
    id@1: u64 [key]
    offer@2: MintOffer
    /// Standard uses the scope public key. TDH2a uses the holder's point.
    custodian_point@3: [32]u8
    proof@4: CustodianPair.ShareProof
    /// SHA-256 of the canonical SealedCopy supplied with confirmation.
    recovery_hash@5: [32]u8
    laws value {
        suite@1 {
            assert (offer.terms.suite == Tdh2a) == (offer.terms.leader_point is present)
            assert (offer.terms.suite == Tdh2a) == (proof.second_response is present)
        }
    }
    laws instance {
        immutable_evidence@2 on update {
            forbid true
        }
    }
    laws entity {
        one_mint@3 {
            unique (offer.terms.key_id)
        }
    }
    laws global {
        pending_epoch@4 on create {
            assert after.offer.terms.key_id->state is Pending
            assert after.offer.terms.key_id->epoch == after.offer.terms.key_epoch
            assert after.offer.terms.key_id->scope == after.offer.terms.scope
        }
        establishment@5 on create {
            prose "Accept the contribution and the immediately following establishment by the leader together in one core block. Verify possession against the offer. Standard establishes the custodian point as the public key. TDH2a establishes the sum of both points and records the matching proofs in the first pair. The holder's recovery wrap must match recovery_hash."
        }
        historical_evidence@6 {
            prose "Retain the contribution with its key. Check the leader, the entitlement and the custody recovery recipient against the control state at the mint. A later change of leader, entitlement or recovery recipient or the retirement of a pair leaves the original evidence intact. It grants no current authority."
        }
        current_offer@7 on create {
            prose "Creating a CustodianContribution requires offer.terms to state this cluster, the principal of the LeaderAssignment, the leadership epoch and the custody suite of the cluster."
        }
        offer_holder@8 on create {
            prose "Creating a CustodianContribution requires offer.terms.holder to be LeaderAndStandbys for a key of the leader scope, and for any other key a live CustodyEntitlement that covers offer.terms.scope."
        }
        recovery_recipient@9 on create {
            prose "Creating a CustodianContribution requires offer.terms.recovery_recipient to name the custody recipient of RecoveryPolicy at its current version, and recovery_key_hash to be the SHA-256 of the public key of that recipient."
        }
    }
    laws access {
        mint@1 on create {
            prose "Creating a CustodianContribution requires Cluster.AcquireCustody. The author is the node bound to the principal of the entitlement that the offer names, and for a key of the leader scope the node of the leader. The offer verifies under the signing key of the leader principal and the write under the signing key of the author. Both checks apply when the leader is also the custodian."
        }
    }
}

/// Sign SHA-256 over the UTF-8 domain OpenDeploy/custody-mint/v2
/// followed by the canonical MintTerms in tag order. The signer is the
/// principal that terms.leader names, with its Ed25519 key at the
/// leadership epoch stated.
type MintOffer {
    terms@1: type MintTerms {
        cluster@1: [32]u8
        leader@2: control.ControlPrincipal.id
        /// The version of LeaderAssignment at the offer.
        leadership_epoch@3: control.EntityVersion
        holder@4: oneof { control.CustodyEntitlement.id@1 | LeaderAndStandbys@2 }
        suite@5: CustodySuite
        key_id@6: CustodialKey.id
        scope@7: control.CustodyScopeId
        key_epoch@8: PositiveU64
        /// The custody recipient of RecoveryPolicy at the mint.
        recovery_recipient@9: WrappingKeyRef
        /// SHA-256 of the public key of that recipient.
        recovery_key_hash@10: [32]u8
        leader_point@11: ?[32]u8
        /// Fresh random challenge for this single reservation.
        attempt@12: [32]u8
    }
    signature@2: [64]u8
}

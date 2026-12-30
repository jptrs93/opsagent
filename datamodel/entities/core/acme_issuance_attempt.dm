/// From the discussion of 2026-11-30 and 2026-12-01. Built; the behaviour is
/// in docs/engineering/networking.md (ACME certificates).
///
/// One attempt to obtain a certificate for one hostname from an ACME CA. The
/// primary opens no order and holds no ACME account.
///
/// - The primary creates an attempt when a hostname needs a certificate or a
/// renewal. It names the initiator, the answering nodes and the method, and
/// none of them changes afterwards. A retry or a change of initiator is a
/// new attempt, so a late report from an old initiator names an attempt
/// that is already closed.
/// - The answering nodes are the nodes that publish the hostname when the
/// attempt is created. The initiator is one of them.
/// - The initiator opens the order, asks the CA to validate, generates the
/// certificate key, finalises the order and registers the certificate.
/// - The ACME account key of a node is generated on the node and never leaves
/// it. No field refers to it. The key authorisation ends with the
/// thumbprint of the account, so a posted challenge names its account.
/// - For a renewal the primary names the initiator of the last issued attempt
/// while that node still publishes the hostname, so the renewal is made
/// under the account that holds the certificate. A renewal takes the same
/// states as a first certificate.
/// - The current Ingress for the hostname selects the method once for
/// all HTTPS routes. An omitted certificate source selects HTTP-01.
/// A retry uses the same method. No attempt tries another.
/// - The answer of both methods is derived from the key authorisation: the
/// body of the HTTP-01 response, or the self-signed certificate of the
/// TLS-ALPN-01 handshake.
/// - The issued attempt carries the public certificate chain. Each
/// issuance pins an internal system secret with the private key. No deployment can bind it and
/// no user can reveal it.
/// The primary releases it to a node that publishes the hostname and to
/// nothing else. It is found by the reference in the issued attempt and
/// never by a name.
/// - Requested: written by the primary.
/// - ChallengePosted: written by the initiator, once it has opened the order,
/// with the challenge.
/// - ChallengeReady: written by the primary once every connected answering
/// node has an entry in ready_reports. The initiator asks the CA to validate
/// only in this state.
/// - ready_reports: an answering node that serves the answer writes the
/// attempt with an entry of its own, which holds the node and the time the
/// node states. An entry names an answering node, a node has one entry, and
/// an entry is added in ChallengePosted alone. When an entry completes the
/// set, the primary writes ChallengeReady in an event of its own in the
/// same block.
/// - Issued: the initiator has registered the certificate.
/// - Failed: written by the initiator, or by the primary when the initiator
/// is lost, the attempt has run past its deadline, or the hostname has
/// no current Ingress using this method. The primary creates no attempt
/// for the hostname before retry_after. The initiator states retry_after,
/// and it is not later than the deadline of the attempt and the delay of
/// its number.
/// - Since 2026-12-06 a node writes the attempt itself: the challenge, its
/// ready entry and the failure are each an update of the whole attempt at
/// the version after the one the node read, in an operation of their
/// own (wire, OperationRule 80 to 82). The certificate is an operation
/// of its own (wire, OperationRule 90 to 92): the secret of the hostname, which
/// supplies encrypted private-key parts, and the attempt as Issued.
/// The secret guard seals the inner wrap.
/// - Requested goes straight to Issued when the CA still holds a valid
/// authorisation for the account and sets no challenge.
/// - attempt is 1 for a hostname with no failure since its last certificate
/// and one more after each failure. The delay before the next attempt and
/// the choice of the next initiator are functions of it.
/// - Kept for a hostname: its last issued attempt, which is the binding of
/// the hostname to its certificate, and its last attempt. Older ones are
/// deleted. They are kept when no route claims the hostname, and an open
/// attempt of such a hostname is closed as failed.
/// - A node reads the attempts of a hostname from its projection, under acme
/// in the node projection tree of the projections module. It stores the
/// projection and reads it at agent start. What a node does for a hostname is a function of that
/// projection and of the certificate secrets it holds, and it starts
/// nothing of its own:
/// no attempt                            nothing
/// Requested, the node is the initiator  open the order, report the challenge
/// ChallengePosted or ChallengeReady     serve the answer
/// ChallengePosted, answering node       report that it serves the answer
/// ChallengeReady, initiator             validate, finalise, register
/// Issued                                stop serving the answer, serve the certificate
/// once the node holds its secret
/// Failed                                stop serving the answer
/// A node that finds itself the initiator of an open attempt it holds no
/// order for reports the attempt failed.
///
/// The initiator encrypts the private key with a fresh DEK and wraps
/// the DEK using the system custodial public key.
/// A publisher obtains the pinned version and checks the key against
/// the public chain before installing it. Signatures remain future work.
/// A change in spaces or domain policies requires no new wrap.
///
/// Open questions concern who sees attempts, whether initiator reports
/// need their own record, and whether a Domain entity should hold the
/// attempt references and retry_after.
type AcmeIssuanceAttempt@R26 {
    id@1: u64 [key]
    hostname@2: Hostname
    attempt@3: PositiveU32
    method@4: Ingress.HttpsConfig.AcmeCertSource.AcmeChallenge
    initiator@5: Node.id
    answering_nodes@6: []Node.id
    state@7: enum AcmeIssuanceState@E1 {
        Requested@1
        ChallengePosted@2
        ChallengeReady@3
        Issued@4
        Failed@5
        transitions {
            start -> Requested
            Requested -> ChallengePosted | Issued | Failed
            ChallengePosted -> ChallengeReady | Failed
            ChallengeReady -> Issued | Failed
        }
    }
    challenge@8: ?type AcmeChallengeAnswer {
        token@1: AcmeToken
        key_authorization@2: AcmeKeyAuthorization
    }
    certificate@9: ?type AcmeIssuedCertificate@C69 {
        secret@1: SecretRef
        not_after@2: i64
        not_before@3: i64
        certificate_chain@4: bytes
        laws value {
            certificate_chain_max@1 {
                assert certificate_chain.len() <= 65536
            }
        }
    }
    failure@10: ?type AcmeIssuanceFailure {
        reason@1: enum AcmeFailureReason {
            /// Every other failure. The log of the agent of the node that
            /// ran the order holds its error.
            Unknown@1
            /// no current Ingress claims the hostname with this method
            HostnameUnclaimed@2
            /// the method of the hostname changed, or the initiator no
            /// longer publishes it
            PublisherChanged@3
            /// the attempt ran past its deadline
            DeadlineExceeded@4
            /// the initiator lost its connection to the primary
            InitiatorDisconnected@5
            /// the initiator holds no order for the attempt
            OrderLost@6
            /// the initiator could not reach the CA
            CaUnreachable@7
            /// the CA states that a rate limit is reached
            RateLimited@8
            /// the CA refused the order
            OrderRefused@9
            /// the CA offers no challenge of the method of the attempt
            ChallengeNotOffered@10
            /// the CA could not validate the challenge
            ValidationFailed@11
        }
        retry_after@2: i64
    }
    ready_reports@11: []type AcmeChallengeReadyReport@C1 {
        node@1: Node.id
        time@2: i64
    }
    laws value {
        initiator_answers@1 {
            assert answering_nodes.contains(initiator)
        }
        challenge_when_posted@2 {
            assert state not in [ChallengePosted, ChallengeReady] || challenge is present
        }
        certificate_when_issued@3 {
            assert state != Issued || certificate is present
            forbid state != Issued && certificate is present
        }
        failure_when_failed@4 {
            assert state != Failed || failure is present
            forbid state != Failed && failure is present
        }
        answering_nodes_not_empty@5 {
            assert answering_nodes.len() >= 1
        }
    }
    laws instance {
        fixed_after_creation@6 on update {
            immutable (hostname, attempt, method, initiator, answering_nodes)
        }
    }
    laws entity {
        one_open_attempt@7 where state in [Requested, ChallengePosted, ChallengeReady] {
            unique (hostname)
        }
    }
    laws global {
        internal_certificate@8 where certificate is present {
            prose "The certificate pins a system secret with purpose IngressCertificate and the same hostname."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing an AcmeIssuanceAttempt requires deployment.view on every target of the current Ingress claiming its hostname for ACME."
        }
    }
}

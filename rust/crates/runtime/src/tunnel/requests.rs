use super::*;
use crate::{Observation, archive, enrollment, git, registry};
use datamodel::{
    entities::core::NonEmptyBytes,
    views::{Buffer, protocols::ProposedWriteView},
};

pub(super) const TOO_MANY: Error = Error::Request("too many list items");

fn operation(
    operation_id: u32,
    frame: &Buffer,
    v: ProposedWriteView<&[u8]>,
) -> engine::Result<Operation> {
    if v.header().operation_id() != operation_id {
        return Err(Error::Form(wire::MalformedReason::Header));
    }
    proposal(frame, v)
}

/// The entity of each mutation keeps the bytes of the frame. The engine
/// checks the operation that the proposal names.
pub(super) fn proposal(frame: &Buffer, v: ProposedWriteView<&[u8]>) -> engine::Result<Operation> {
    Ok(Operation {
        header: v.header().owned().into(),
        signature: v.signature().map(|s| NonEmptyBytes(s.to_vec())),
        changes: v
            .mutations()
            .map(|m| {
                let payload = m.body().payload().map(|bytes| frame.part(bytes));
                Ok(engine::Change::validated(m.owned_header(), payload)?.0)
            })
            .collect::<Result<_, datamodel::codec::Malformed>>()?,
    })
}

fn chunk(v: p::ChunkRef) -> archive::ChunkRef {
    let kind = match v.kind {
        p::ChunkRefKind::Log => archive::Kind::Log,
        p::ChunkRefKind::DeploymentMetrics => archive::Kind::DeploymentMetrics,
        p::ChunkRefKind::NodeMetrics => archive::Kind::NodeMetrics,
    };
    archive::ChunkRef { kind, id: v.id }
}

pub(super) fn open(op: u32, frame: &Buffer, message: R<'_>) -> engine::Result<Exchange> {
    use Exchange as E;
    let most = limits::items_per_message(op);
    Ok(match message {
        R::Connect(ConnectView::Hello(hello)) => E::MemberHello(hello.owned()),
        R::NetworkStatus(NetworkStatusView::Request(progress)) => {
            E::NetworkStatus(progress.owned())
        }
        R::Head(_) => E::Head,
        R::Logout(_) => E::Logout,
        R::ResumeSession(ResumeSessionView::Request(v)) => {
            E::ResumeSession(Credential(v.owned().secret))
        }
        R::Subscribe(SubscribeView::Request(v)) => E::Subscribe { series: v.series() },
        R::StateSnapshot(_) => E::StateSnapshot,
        R::SubscribeState(_) => E::SubscribeState,
        R::CheckSignedLink(CheckSignedLinkView::Request(v)) => E::CheckSignedLink(v.owned()),
        R::CreateSignedLink(CreateSignedLinkView::Request(v)) => {
            // This exchange wraps one of two signed parent operations.
            let op = match v.mutations().next().map(|m| m.header().entity_type()) {
                Some(engine::series::USER_INVITE) => c::CREATE_INVITE,
                Some(engine::series::USER_RECOVERY) => c::CREATE_RECOVERY,
                _ => return Err(engine::Error::Denied),
            };
            E::CreateSignedLink(operation(op, frame, v)?)
        }
        R::RegisterLinkKey(RegisterLinkKeyView::Request(v)) => {
            E::RegisterLinkKey(proposal(frame, v)?)
        }
        R::SubmitSignedLink(SubmitSignedLinkView::Request(v)) => {
            E::SubmitSignedLink(proposal(frame, v)?)
        }
        R::AdmitAdmin(AdmitAdminView::Request(v)) => E::Write(operation(op, frame, v)?),
        R::AuthMethods(_) => E::AuthMethods,
        R::PasskeyLogin(_) => E::PasskeyLogin,
        R::KeyLogin(KeyLoginView::Begin(_)) => E::KeyLogin,
        R::RootAdmins(RootAdminsView::Begin(_)) => E::RootAdmins,
        R::RecoverRootAdmin(RecoverRootAdminView::Request(v)) => E::Write(operation(op, frame, v)?),
        R::Account(_) => E::Account,
        R::RotateClusterCa(RotateClusterCaView::Begin(v)) => E::RotateClusterCa(v.owned()),
        R::RestoreCustody(RestoreCustodyView::Request(v)) => {
            E::RestoreCustody(v.owned_within(most).ok_or(TOO_MANY)?)
        }
        R::RootRecovery(RootRecoveryView::Begin(_)) => E::RootRecovery,
        R::SubmitControl(SubmitControlView::Request(v)) => {
            E::SubmitControl(Box::new(v.owned_within(most).ok_or(TOO_MANY)?))
        }
        R::ControlStatus(_) => E::ControlStatus,
        R::RecoveryCopies(RecoveryCopiesView::Begin(_)) => E::RecoveryCopies,
        R::RewrapRecovery(RewrapRecoveryView::Request(v)) => {
            E::RewrapRecovery(v.owned_within(most).ok_or(TOO_MANY)?)
        }
        R::RetireRecoveryCopies(RetireRecoveryCopiesView::Request(v)) => {
            E::RetireRecoveryCopies(v.owned_within(most).ok_or(TOO_MANY)?)
        }
        R::RequestAgentSession(RequestAgentSessionView::Request(v)) => {
            E::RequestAgentSession(v.owned())
        }
        R::CollectAgentSession(CollectAgentSessionView::Request(v)) => E::CollectAgentSession(
            Credential(v.pickup_secret().to_vec()),
            v.activation()
                .map(|w| operation(op, frame, w))
                .transpose()?,
        ),
        R::EnableWrites(EnableWritesView::Request(v))
        | R::RevokeSession(RevokeSessionView::Request(v))
        | R::RevokeAgentSession(RevokeAgentSessionView::Request(v))
        | R::RevokeLink(RevokeLinkView::Request(v))
        | R::RevokeUserSigningKey(RevokeUserSigningKeyView::Request(v))
        | R::RevokeUserKey(RevokeUserKeyView::Request(v))
        | R::RegisterUserKey(RegisterUserKeyView::Request(v))
        | R::EntityWrites(EntityWritesView::Request(v))
        | R::DeploymentMove(DeploymentMoveView::Request(v))
        | R::PlainValueMove(PlainValueMoveView::Request(v))
        | R::AssetMove(AssetMoveView::Request(v))
        | R::SecretPlacement(SecretPlacementView::Request(v))
        | R::RotateCustodialKeys(RotateCustodialKeysView::Request(v))
        | R::RotateGuardKey(RotateGuardKeyView::Request(v))
        | R::ApproveAgentKey(ApproveAgentKeyView::Request(v))
        | R::RevokeAgentSigningKey(RevokeAgentSigningKeyView::Request(v))
        | R::UserApproval(UserApprovalView::Request(v)) => E::Write(operation(op, frame, v)?),
        R::DeploymentHistory(DeploymentHistoryView::Request(id)) => E::DeploymentHistory(id),
        R::RecentlyDeleted(RecentlyDeletedView::Request(v)) => {
            let v = v.owned();
            E::RecentlyDeleted(engine::DeletedFilter {
                limit: v.limit,
                space_id: v.space_id,
                offset: v.offset,
            })
        }
        R::ResetNixStore(ResetNixStoreView::Request(v)) => E::ResetNixStore(v.to_owned()),
        R::DeploymentVersions(DeploymentVersionsView::Request(v)) => E::DeploymentVersions {
            deployment_id: v.deployment_id(),
            selected_branch: v.selected_branch().map(str::to_owned),
        },
        R::Releases(ReleasesView::Request(v)) => E::Releases(v.to_owned()),
        R::ValidateRepository(ValidateRepositoryView::Request(v)) => match v.owned().source {
            p::SourceCheckSource::Repository(r) => E::ValidateRepository(git::Check {
                url: r.url,
                branch: r.branch,
                commit: r.commit,
                flake_path: r.flake_path,
                list_branches: r.list_branches,
                list_commits: r.list_commits,
            }),
            p::SourceCheckSource::Image(i) => E::ValidateImage(registry::Check {
                image: i.image,
                list_tags: i.list_tags,
            }),
        },
        R::UploadAsset(UploadAssetView::Begin(size)) => E::UploadAsset(size),
        R::DownloadAsset(DownloadAssetView::Request(v)) => E::DownloadAsset(v.owned()),
        R::SecretValue(SecretValueView::Request(v)) | R::SecretMove(SecretMoveView::Request(v)) => {
            let write = operation(op, frame, v.write())?;
            E::Protected(write, Box::new(v.parts().owned()))
        }
        R::CustodialKey(CustodialKeyView::Request(v)) => E::CustodialKey(v.scope().into()),
        R::RevealSecret(RevealSecretView::Request(v)) => E::RevealSecret(Box::new(v.owned())),
        R::CheckCertificate(CheckCertificateView::Request(v)) => {
            let v = v.owned();
            E::CheckCertificate {
                secret: v.secret,
                hostname: v.hostname,
            }
        }
        R::EnrollmentRequest(EnrollmentRequestView::Request(v)) => {
            E::EnrollmentRequest(Box::new(enrollment::Enrollment {
                write: operation(op, frame, v.write())?,
                certificate_request: v.certificate_request().to_vec(),
                cluster_protocol_version: v.cluster_protocol_version(),
            }))
        }
        R::EnrollmentStatus(EnrollmentStatusView::Request(v)) => {
            let v = v.owned();
            E::EnrollmentStatus(enrollment::CertificateRequest {
                certificate_request: v.certificate_request,
                cluster_protocol_version: v.cluster_protocol_version,
                software_version: v.software_version,
                checkpoint: v.checkpoint,
            })
        }
        R::RenewCertificate(_) => E::RenewCertificate,
        R::ArchiveStatus(_) => E::ArchiveStatus,
        R::RunReport(RunReportView::Request(v)) => E::Observe(Observation::RunReport {
            instance_id: v.instance_id(),
            run: v.run(),
        }),
        R::PrepareOutput(PrepareOutputView::Request(v)) => {
            E::Observe(Observation::PrepareOutput(observe::deployment(v.owned())))
        }
        R::DeploymentLogs(DeploymentLogsView::Request(v)) => E::Observe(
            Observation::DeploymentLogs(observe::logs(v.owned_within(most).ok_or(TOO_MANY)?)),
        ),
        R::Metrics(MetricsView::Request(v)) => E::Observe(Observation::Metrics(observe::metrics(
            v.owned_within(most).ok_or(TOO_MANY)?,
        ))),
        R::ChunksSync(ChunksSyncView::Request(v)) => {
            let v = v.owned_within(most).ok_or(TOO_MANY)?;
            E::Node(NodeRequest::ChunksSync(archive::Inventory {
                from_day: v.from_day,
                to_day: v.to_day,
                logs: v.logs,
                deployment_metrics: v.deployment_metrics,
                node_metrics: v.node_metrics,
            }))
        }
        R::ChunksUploaded(ChunksUploadedView::Request(v)) => {
            if v.clone().count() > most {
                return Err(TOO_MANY);
            }
            E::Node(NodeRequest::ChunksUploaded(
                v.map(|c| chunk(c.owned())).collect(),
            ))
        }
        R::ChunksUploadWork(ChunksUploadWorkView::Request(v)) => {
            let v = v.owned_within(most).ok_or(TOO_MANY)?;
            E::Node(NodeRequest::ChunksUploadWork(archive::WorkRequest {
                limit: v.limit,
                exclude: v.exclude.into_iter().map(chunk).collect(),
            }))
        }
        R::Asset(AssetView::Request(v)) => E::Node(NodeRequest::Asset(v.owned())),
        R::RuntimeInputs(RuntimeInputsView::Request(v)) => E::Node(NodeRequest::RuntimeInputs(
            v.owned_within(most).ok_or(TOO_MANY)?,
        )),
        R::AcquirePrimaryMaterial(AcquirePrimaryMaterialView::Request(v)) => {
            E::Node(NodeRequest::PrimaryMaterial(Box::new(v.owned())))
        }
        R::AcquireCustody(AcquireCustodyView::Request(v)) => {
            E::Node(NodeRequest::Acquire(v.owned()))
        }
        R::GithubCredentials(_) => E::Node(NodeRequest::GithubCredentials),
        R::IngressKey(_) => E::Node(NodeRequest::IngressKey),
        R::AcmeAttemptCertificate(AcmeAttemptCertificateView::Request(v)) => {
            E::Node(NodeRequest::Certificate(
                operation(op, frame, v.write())?,
                Box::new(v.parts().owned()),
            ))
        }
        R::InstanceStatuses(InstanceStatusesView::Request(v))
        | R::NodeReport(NodeReportView::Request(v))
        | R::NodeStatus(NodeStatusView::Request(v))
        | R::InstanceSession(InstanceSessionView::Request(v))
        | R::AcmeAttemptReport(AcmeAttemptReportView::Request(v))
        | R::AcmeAttemptFailure(AcmeAttemptFailureView::Request(v)) => {
            E::Node(NodeRequest::Write(operation(op, frame, v)?))
        }
        _ => return Err(Error::Unavailable),
    })
}

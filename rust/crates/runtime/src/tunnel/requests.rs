use super::*;
use crate::{Observation, access, archive, enrollment, git, registry};
use datamodel::entities::core::UserInviteGrants;

fn operation(operation_id: u32, v: p::AuthoredWrite) -> engine::Result<Operation> {
    Ok(Operation {
        header: EventHeader {
            operation_id,
            author_kind: v.author_kind,
            author: v.author,
            session: v.session,
            author_time: v.author_time,
        },
        signature: v.signature,
        changes: v
            .mutations
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<_, datamodel::codec::Malformed>>()?,
    })
}

fn secret(s: String) -> Credential {
    Credential(s.into_bytes())
}
fn credentials(v: p::NewCredentials) -> access::NewCredentials {
    access::NewCredentials {
        password: v.password.map(secret),
        register_passkey: v.register_passkey,
    }
}
fn chunk(v: p::ChunkRef) -> archive::ChunkRef {
    let kind = match v.kind {
        p::ChunkRefKind::Log => archive::Kind::Log,
        p::ChunkRefKind::DeploymentMetrics => archive::Kind::DeploymentMetrics,
        p::ChunkRefKind::NodeMetrics => archive::Kind::NodeMetrics,
    };
    archive::ChunkRef { kind, id: v.id }
}

pub(super) fn open(op: u32, message: M) -> engine::Result<Exchange> {
    use Exchange as E;
    Ok(match message {
        M::Connect(m::Connect::Hello(hello)) => E::MemberHello(hello),
        M::NetworkStatus(m::NetworkStatus::Request(progress)) => E::NetworkStatus(progress),
        M::Head(_) => E::Head,
        M::Logout(_) => E::Logout,
        M::ResumeSession(m::ResumeSession::Request(v)) => E::ResumeSession(Credential(v.secret)),
        M::Subscribe(m::Subscribe::Request(v)) => E::Subscribe { series: v.series },
        M::StateSnapshot(_) => E::StateSnapshot,
        M::SubscribeState(_) => E::SubscribeState,
        M::CheckSignedLink(m::CheckSignedLink::Request(v)) => E::CheckSignedLink(v),
        M::CreateSignedLink(m::CreateSignedLink::Request(v)) => {
            let op = match v.mutations.first().map(|m| m.header.entity_type) {
                Some(engine::series::USER_INVITE) => c::CREATE_INVITE,
                Some(engine::series::USER_RECOVERY) => c::CREATE_RECOVERY,
                _ => return Err(engine::Error::Denied),
            };
            E::CreateSignedLink(operation(op, v)?)
        }
        M::RegisterLinkKey(m::RegisterLinkKey::Request(v)) => E::RegisterLinkKey(v),
        M::SubmitSignedLink(m::SubmitSignedLink::Request(v)) => E::SubmitSignedLink(v),
        M::AdmitAdmin(m::AdmitAdmin::Request(v)) => E::Write(operation(op, v)?),
        M::AuthMethods(_) => E::AuthMethods,
        M::PasskeyLogin(_) => E::PasskeyLogin,
        M::PasskeyRegister(_) => E::PasskeyRegister,
        M::PasswordLogin(m::PasswordLogin::Request(v)) => E::PasswordLogin {
            username: v.username,
            password: secret(v.password),
        },
        M::Account(_) => E::Account,
        M::RevokeSession(m::RevokeSession::Request(id)) => E::RevokeSession(id),
        M::RenameAccount(m::RenameAccount::Request(s)) => E::RenameAccount(s),
        M::ChangePassword(m::ChangePassword::Request(v)) => E::ChangePassword {
            current: v.current.map(secret),
            next: secret(v.next),
        },
        M::DeletePasskey(m::DeletePasskey::Request(v)) => E::DeletePasskey(v),
        M::RootAdmins(m::RootAdmins::Request(v)) => E::RootAdmins(secret(v.root_key)),
        M::CreateRootAdmin(m::CreateRootAdmin::Request(v)) => E::CreateRootAdmin {
            proof: secret(v.proof.root_key),
            name: v.name,
            password: v.password.map(secret),
        },
        M::RecoverRootAdmin(m::RecoverRootAdmin::Request(v)) => E::RecoverRootAdmin {
            proof: secret(v.proof.root_key),
            user: v.user_id,
            password: v.password.map(secret),
        },
        M::RotateRootKey(_) => E::RotateRootKey,
        M::UnlockSecrets(m::UnlockSecrets::Request(v)) => E::UnlockSecrets(secret(v.root_key)),
        M::LinkInfo(m::LinkInfo::Request(v)) => E::LinkInfo(secret(v.token)),
        M::AcceptInvite(m::AcceptInvite::Begin(v)) => E::AcceptInvite {
            link: secret(v.link.token),
            name: v.name,
            credentials: credentials(v.credentials),
        },
        M::RedeemRecovery(m::RedeemRecovery::Begin(v)) => E::RedeemRecovery {
            link: secret(v.link.token),
            credentials: credentials(v.credentials),
        },
        M::CreateRecovery(m::CreateRecovery::Request(id)) => E::CreateRecovery(id),
        M::CreateInvite(m::CreateInvite::Request(v)) => E::CreateInvite(access::Invitation {
            label: v.label,
            max_uses: v.max_uses,
            expires_in_days: v.expires_in_days,
            grants: v
                .grants
                .into_iter()
                .map(|grant| match grant {
                    p::InvitationGrants::AuthzRules(rules) => UserInviteGrants::AuthzRules(rules),
                    p::InvitationGrants::AuthzTemplateGrant(t) => {
                        UserInviteGrants::AuthzTemplateGrant(t)
                    }
                })
                .collect(),
        }),
        M::RequestAgentSession(m::RequestAgentSession::Request(v)) => {
            E::RequestAgentSession(secret(v.link), v.signing_key)
        }
        M::CollectAgentSession(m::CollectAgentSession::Request(v)) => E::CollectAgentSession(
            Credential(v.pickup_secret),
            v.activation.map(|w| operation(op, w)).transpose()?,
        ),
        M::CreateAgentSession(_) => E::CreateAgentSession,
        M::RevokeAgentSession(m::RevokeAgentSession::Request(id)) => E::RevokeAgentSession(id),
        M::EnableWrites(m::EnableWrites::Request(v))
        | M::RevokeSigningSession(m::RevokeSigningSession::Request(v))
        | M::RevokeUserKey(m::RevokeUserKey::Request(v))
        | M::RegisterUserKey(m::RegisterUserKey::Request(v))
        | M::EntityWrites(m::EntityWrites::Request(v))
        | M::DeploymentMove(m::DeploymentMove::Request(v))
        | M::PlainValueMove(m::PlainValueMove::Request(v))
        | M::AssetMove(m::AssetMove::Request(v))
        | M::SecretPlacement(m::SecretPlacement::Request(v))
        | M::ViewedUpdates(m::ViewedUpdates::Request(v))
        | M::UserApproval(m::UserApproval::Request(v)) => E::Write(operation(op, v)?),
        M::DeploymentHistory(m::DeploymentHistory::Request(id)) => E::DeploymentHistory(id),
        M::RecentlyDeleted(m::RecentlyDeleted::Request(v)) => {
            E::RecentlyDeleted(engine::DeletedFilter {
                limit: v.limit,
                space_id: v.space_id,
                offset: v.offset,
            })
        }
        M::ResetNixStore(m::ResetNixStore::Request(v)) => E::ResetNixStore(v),
        M::DeploymentVersions(m::DeploymentVersions::Request(v)) => E::DeploymentVersions {
            deployment_id: v.deployment_id,
            selected_branch: v.selected_branch,
        },
        M::Releases(m::Releases::Request(v)) => E::Releases(v),
        M::ValidateRepository(m::ValidateRepository::Request(v)) => match v.source {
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
        M::UploadAsset(m::UploadAsset::Begin(size)) => E::UploadAsset(size),
        M::DownloadAsset(m::DownloadAsset::Request(v)) => E::DownloadAsset(v),
        M::SecretValue(m::SecretValue::Request(v)) | M::SecretMove(m::SecretMove::Request(v)) => {
            let write = operation(op, v.write)?;
            match v.parts {
                Some(parts) => E::Protected(write, Box::new(parts)),
                None => E::Write(write),
            }
        }
        M::CustodialKey(m::CustodialKey::Request(space)) => E::CustodialKey(space),
        M::PrepareReveal(m::PrepareReveal::Request(r)) => E::PrepareReveal(r),
        M::RevealSecret(m::RevealSecret::Request(v)) => E::RevealSecret(v),
        M::CheckCertificate(m::CheckCertificate::Request(v)) => E::CheckCertificate {
            secret: v.secret,
            hostname: v.hostname,
        },
        M::ClusterCaFingerprint(_) => E::ClusterCaFingerprint,
        M::EnrollmentRequest(m::EnrollmentRequest::Request(v)) => {
            E::EnrollmentRequest(Box::new(enrollment::Enrollment {
                invite: secret(v.invite),
                worker_signature: v.worker_signature,
                write: operation(op, v.write)?,
                certificate_request: v.certificate_request,
                cluster_protocol_version: v.cluster_protocol_version,
            }))
        }
        M::EnrollmentStatus(m::EnrollmentStatus::Request(v)) => {
            E::EnrollmentStatus(enrollment::CertificateRequest {
                certificate_request: v.certificate_request,
                cluster_protocol_version: v.cluster_protocol_version,
                software_version: v.software_version,
            })
        }
        M::RenewCertificate(_) => E::RenewCertificate,
        M::ArchiveStatus(_) => E::ArchiveStatus,
        M::RunReport(m::RunReport::Request(v)) => E::Observe(Observation::RunReport {
            instance_id: v.instance_id,
            run: v.run,
        }),
        M::PrepareOutput(m::PrepareOutput::Request(v)) => {
            E::Observe(Observation::PrepareOutput(observe::deployment(v)))
        }
        M::DeploymentLogs(m::DeploymentLogs::Request(v)) => {
            E::Observe(Observation::DeploymentLogs(observe::logs(v)))
        }
        M::Metrics(m::Metrics::Request(v)) => E::Observe(Observation::Metrics(observe::metrics(v))),
        M::ChunksSync(m::ChunksSync::Request(v)) => {
            E::Node(NodeRequest::ChunksSync(archive::Inventory {
                from_day: v.from_day,
                to_day: v.to_day,
                logs: v.logs,
                deployment_metrics: v.deployment_metrics,
                node_metrics: v.node_metrics,
            }))
        }
        M::ChunksUploaded(m::ChunksUploaded::Request(v)) => E::Node(NodeRequest::ChunksUploaded(
            v.into_iter().map(chunk).collect(),
        )),
        M::ChunksUploadWork(m::ChunksUploadWork::Request(v)) => {
            E::Node(NodeRequest::ChunksUploadWork(archive::WorkRequest {
                limit: v.limit,
                exclude: v.exclude.into_iter().map(chunk).collect(),
            }))
        }
        M::Asset(m::Asset::Request(v)) => E::Node(NodeRequest::Asset(v)),
        M::RuntimeInputs(m::RuntimeInputs::Request(v)) => E::Node(NodeRequest::RuntimeInputs(v)),
        M::AcquirePrimaryMaterial(m::AcquirePrimaryMaterial::Request(v)) => {
            E::Node(NodeRequest::PrimaryMaterial(Box::new(v)))
        }
        M::AcquireCustody(m::AcquireCustody::Request(v)) => E::Node(NodeRequest::Acquire(v)),
        M::GithubCredentials(_) => E::Node(NodeRequest::GithubCredentials),
        M::IngressKey(_) => E::Node(NodeRequest::IngressKey),
        M::AcmeAttemptCertificate(m::AcmeAttemptCertificate::Request(v)) => E::Node(
            NodeRequest::Certificate(operation(op, v.write)?, Box::new(v.parts)),
        ),
        M::InstanceStatuses(m::InstanceStatuses::Request(v))
        | M::NodeReport(m::NodeReport::Request(v))
        | M::NodeStatus(m::NodeStatus::Request(v))
        | M::InstanceSession(m::InstanceSession::Request(v))
        | M::AcmeAttemptReport(m::AcmeAttemptReport::Request(v))
        | M::AcmeAttemptFailure(m::AcmeAttemptFailure::Request(v)) => {
            E::Node(NodeRequest::Write(operation(op, v)?))
        }
        _ => return Err(Error::Unavailable),
    })
}

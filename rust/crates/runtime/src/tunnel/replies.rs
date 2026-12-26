use super::*;
use crate::{Versions, archive::Chunk, enrollment::Status};
use authentication::session;
use datamodel::operation_id::cluster as n;
use engine::archive as a;
use std::sync::Arc;

fn counts(v: a::Counts) -> p::ArchiveCounts {
    p::ArchiveCounts {
        chunks: v.chunks,
        size_bytes: v.size_bytes,
    }
}
fn totals(v: a::Totals) -> p::ArchiveKind {
    p::ArchiveKind {
        local: counts(v.local),
        archived: counts(v.archived),
        pending: counts(v.pending),
        last_archived_at: v.last_archived_at,
    }
}
fn version(v: crate::git::Version) -> p::Version {
    p::Version {
        id: v.id,
        label: v.label,
        author: v.author,
        time: v.time,
    }
}
fn text(v: Credential) -> io::Result<String> {
    String::from_utf8(v.0.clone()).map_err(|_| io::ErrorKind::InvalidData.into())
}

fn written(op: u32, v: wire::BlockFrame) -> M {
    match op {
        c::REVOKE_SESSION => m::RevokeSession::Written(v).into(),
        c::REVOKE_AGENT_SESSION => m::RevokeAgentSession::Written(v).into(),
        c::REVOKE_LINK => m::RevokeLink::Written(v).into(),
        c::REVOKE_USER_SIGNING_KEY => m::RevokeUserSigningKey::Written(v).into(),
        c::ENABLE_WRITES => m::EnableWrites::Written(v).into(),
        c::REVOKE_USER_KEY => m::RevokeUserKey::Written(v).into(),
        c::REGISTER_USER_KEY => m::RegisterUserKey::Written(v).into(),
        c::ENTITY_WRITES => m::EntityWrites::Written(v).into(),
        c::DEPLOYMENT_MOVE => m::DeploymentMove::Written(v).into(),
        c::PLAIN_VALUE_MOVE => m::PlainValueMove::Written(v).into(),
        c::ASSET_MOVE => m::AssetMove::Written(v).into(),
        c::SECRET_MOVE => m::SecretMove::Written(v).into(),
        c::SECRET_VALUE => m::SecretValue::Written(v).into(),
        c::SECRET_PLACEMENT => m::SecretPlacement::Written(v).into(),
        c::ROTATE_CUSTODIAL_KEYS => m::RotateCustodialKeys::Written(v).into(),
        c::ROTATE_GUARD_KEY => m::RotateGuardKey::Written(v).into(),
        c::USER_APPROVAL => m::UserApproval::Written(v).into(),
        c::APPROVE_AGENT_KEY => m::ApproveAgentKey::Written(v).into(),
        c::REVOKE_AGENT_SIGNING_KEY => m::RevokeAgentSigningKey::Written(v).into(),
        c::ENROLLMENT_REQUEST => m::EnrollmentRequest::Written(v).into(),
        c::RESET_NIX_STORE => m::ResetNixStore::Result(Box::new(v)).into(),
        _ => unreachable!(),
    }
}

fn node_receipt(op: u32, entity_ids: Vec<u64>) -> M {
    let v = p::NodeReceipt { entity_ids };
    match op {
        n::INSTANCE_STATUSES => m::InstanceStatuses::Written(v).into(),
        n::NODE_STATUS => m::NodeStatus::Written(v).into(),
        n::NODE_REPORT => m::NodeReport::Written(v).into(),
        n::INSTANCE_SESSION => m::InstanceSession::Written(v).into(),
        n::ACME_ATTEMPT_CERTIFICATE => m::AcmeAttemptCertificate::Written(v).into(),
        n::ACME_ATTEMPT_REPORT => m::AcmeAttemptReport::Written(v).into(),
        n::ACME_ATTEMPT_FAILURE => m::AcmeAttemptFailure::Written(v).into(),
        _ => unreachable!(),
    }
}

pub(super) enum Out {
    Message(M),
    Forwarded(u32, Buffer),
}

pub(super) fn reply(op: u32, r: Reply) -> io::Result<Out> {
    let empty = p::Empty {};
    let forwarded = |tag, value| Ok(Out::Forwarded(tag, value));
    Ok(Out::Message(match r {
        Reply::Rebase(sequence) => m::Connect::Rebase(*sequence).into(),
        Reply::Welcome(welcome) => m::Connect::Welcome(*welcome).into(),
        Reply::Resets(items) => m::Connect::Resets(items).into(),
        Reply::RedemptionContext(v) => m::CheckSignedLink::Result(*v).into(),
        Reply::SignedParent(id) => m::CreateSignedLink::Result(id).into(),
        Reply::LinkKey(id) => m::RegisterLinkKey::Result(id).into(),
        Reply::LockedUser(id) => m::SubmitSignedLink::Result(id).into(),
        Reply::Evicted => m::Connect::Evicted(empty).into(),
        Reply::Head(seq) => m::Head::Result(p::CommittedHead { seq }).into(),
        Reply::NodeData(v) => v.data.message().into(),
        Reply::State(v) => m::StateSnapshot::Result(Box::new(Arc::unwrap_or_clone(v))).into(),
        Reply::Subscribed(seq) => m::Subscribe::Subscribed(p::CommittedHead { seq }).into(),
        Reply::Following(frame) => m::SubscribeState::Snapshot(frame).into(),
        Reply::Written { frame: Some(f), .. } => written(op, Arc::unwrap_or_clone(f)),
        Reply::Written { frame: None, .. } => return Err(io::ErrorKind::ConnectionAborted.into()),
        Reply::NodeReceipt(ids) => node_receipt(op, ids),
        Reply::Authenticated(v) => m::ResumeSession::Authenticated(session(v)).into(),
        Reply::LoggedOut => m::Logout::LoggedOut(empty).into(),
        Reply::Methods {
            admin,
            local_ca_available,
            passkey_enabled,
        } => m::AuthMethods::Result(p::LoginMethods {
            admin,
            local_ca_available,
            passkey_enabled,
        })
        .into(),
        Reply::LoginChallenge(v) => {
            m::PasskeyLogin::Challenge(authentication::challenge(v.public_key)).into()
        }
        Reply::KeyChallenge(v) => match op {
            c::KEY_LOGIN => m::KeyLogin::Challenge(v).into(),
            c::ROOT_RECOVERY => m::RootRecovery::Challenge(v).into(),
            c::ROOT_ADMINS => m::RootAdmins::Challenge(v).into(),
            c::RECOVERY_COPIES => m::RecoveryCopies::Challenge(v).into(),
            _ => unreachable!(),
        },
        Reply::SignedIn {
            identity,
            credential,
        } => {
            let v = p::SignedIn {
                session: session(identity),
                credential: p::Credential {
                    secret: credential.0.clone(),
                },
            };
            match op {
                c::KEY_LOGIN => m::KeyLogin::Authenticated(v).into(),
                c::PASSKEY_LOGIN => m::PasskeyLogin::Authenticated(v).into(),
                _ => unreachable!(),
            }
        }
        Reply::Account(a) => {
            let v = p::AccountView {
                user_id: a.user_id,
                name: a.name,
                email: a.email,
                passkeys: a
                    .passkeys
                    .into_iter()
                    .map(|k| p::AccountPasskey {
                        id: k.id,
                        label: k.label,
                        created_at: k.created_at,
                        last_used_at: k.last_used_at,
                    })
                    .collect(),
                status: a.status,
                cluster_admin: a.cluster_admin,
                signing: a.signing,
            };
            m::Account::Result(v).into()
        }
        Reply::SelfRevoked(frame) => written(op, *frame),
        Reply::Done => match op {
            c::ROTATE_CLUSTER_CA => m::RotateClusterCa::Result(empty).into(),
            c::ADMIT_ADMIN => m::AdmitAdmin::Result(empty).into(),
            c::RECOVER_ROOT_ADMIN => m::RecoverRootAdmin::Result(empty).into(),
            c::SUBMIT_CONTROL => m::SubmitControl::Result(empty).into(),
            c::REWRAP_RECOVERY => m::RewrapRecovery::Result(empty).into(),
            c::RETIRE_RECOVERY_COPIES => m::RetireRecoveryCopies::Result(empty).into(),
            c::DOWNLOAD_ASSET => m::DownloadAsset::Finished(empty).into(),
            c::PREPARE_OUTPUT => m::PrepareOutput::Finished(empty).into(),
            n::NETWORK_STATUS => m::NetworkStatus::Result(empty).into(),
            n::ASSET => m::Asset::Finished(empty).into(),
            _ => unreachable!(),
        },
        Reply::RootAdmins(rows) => m::RootAdmins::Result(rows).into(),
        Reply::CaOffer(v) => m::RotateClusterCa::Offer(v).into(),
        Reply::CustodyRestore(v) => m::RestoreCustody::Result(*v).into(),
        Reply::RecoveryInventory(v) => m::RootRecovery::Result(v).into(),
        Reply::ControlStatus(v) => m::ControlStatus::Result(v).into(),
        Reply::RecoveryCopies(v) => m::RecoveryCopies::Result(*v).into(),
        Reply::AgentRequest {
            status,
            pickup_secret,
            credential,
            approval_code,
            expires_at,
        } => m::RequestAgentSession::Result(p::AgentRequest {
            status,
            pickup_secret: pickup_secret.0.clone(),
            credential: p::Credential {
                secret: credential.0.clone(),
            },
            approval_code,
            expires_at,
        })
        .into(),
        Reply::AgentPickup {
            status,
            cluster,
            pending_key,
            issued_at,
        } => m::CollectAgentSession::Result(p::AgentPickup {
            status,
            cluster,
            pending_key,
            issued_at,
        })
        .into(),
        Reply::DeploymentHistory(v) => m::DeploymentHistory::Result(p::DeploymentChanges {
            entries: v
                .entries
                .into_iter()
                .map(|x| match x {
                    engine::DeploymentChange::Version(v) => {
                        p::DeploymentChangesEntries::DeploymentWrapper(v)
                    }
                    engine::DeploymentChange::Status(v) => {
                        p::DeploymentChangesEntries::InstanceStatusWrapper(v)
                    }
                })
                .collect(),
            instances: v.instances,
        })
        .into(),
        Reply::RecentlyDeleted(v) => m::RecentlyDeleted::Result(p::DeletedPage {
            total: v.total,
            items: v
                .items
                .into_iter()
                .map(|x| p::DeletedDeployment {
                    last: x.last,
                    deleted: x.deleted,
                })
                .collect(),
        })
        .into(),
        Reply::Versions(v) => m::DeploymentVersions::Result(p::SourceVersions {
            source: match v {
                Versions::Repository {
                    branches,
                    selected_branch,
                    commits,
                } => p::SourceVersionsSource::RepositoryVersions(p::RepositoryVersions {
                    branches,
                    selected_branch,
                    commits: commits.into_iter().map(version).collect(),
                }),
                Versions::Image { tags } => {
                    p::SourceVersionsSource::ImageVersions(p::ImageVersions {
                        tags: tags.into_iter().map(version).collect(),
                    })
                }
            },
        })
        .into(),
        Reply::Repository(v) => m::ValidateRepository::Result(p::SourceFindings {
            checks: v
                .checks
                .into_iter()
                .map(|f| p::Finding {
                    field: f.field.into(),
                    ok: f.ok,
                    message: f.message.into(),
                })
                .collect(),
            branches: v.branches,
            versions: v
                .versions
                .map(|rows| rows.into_iter().map(version).collect()),
        })
        .into(),
        Reply::Releases(rows) => m::Releases::Result(
            rows.into_iter()
                .map(|r| p::Release {
                    version: version(r.version),
                    binaries: r
                        .binaries
                        .into_iter()
                        .map(|b| p::Binary {
                            architecture: b.architecture,
                            sha256: b.sha256,
                            reconciler_sha256: b.reconciler_sha256,
                        })
                        .collect(),
                })
                .collect(),
        )
        .into(),
        Reply::Transfer(ticket) => match op {
            c::UPLOAD_ASSET => m::UploadAsset::Ready(ticket).into(),
            c::DOWNLOAD_ASSET => m::DownloadAsset::Ready(ticket).into(),
            n::ASSET => m::Asset::Ready(ticket).into(),
            _ => unreachable!(),
        },
        Reply::Chunk(bytes) => match op {
            c::PREPARE_OUTPUT => return forwarded(tag::PrepareOutput::Chunk, bytes),
            _ => unreachable!(),
        },
        Reply::Stored(v) => m::UploadAsset::Stored(v).into(),
        Reply::CustodialKey(v) => m::CustodialKey::Result(v).into(),
        Reply::Secret(v) => m::RevealSecret::Result(v).into(),
        Reply::Certificate(v) => {
            use ::application::certificate::Status as S;
            use p::CertificateCheckResult as R;
            m::CheckCertificate::Result(p::CertificateCheck {
                result: match v.result {
                    S::Ok => R::Ok,
                    S::InvalidCertificateOrKey => R::InvalidCertificateOrKey,
                    S::HostnameNotCovered => R::HostnameNotCovered,
                    S::Expired => R::Expired,
                },
                not_after: v.not_after,
            })
            .into()
        }
        Reply::EnrollmentStatus(s) => match s {
            Status::Unknown => m::EnrollmentStatus::Unknown(empty).into(),
            Status::Pending => m::EnrollmentStatus::Pending(empty).into(),
            Status::Rejected => m::EnrollmentStatus::Rejected(empty).into(),
            Status::Accepted {
                node_id,
                node_name,
                certificate,
                control,
            } => m::EnrollmentStatus::Accepted(Box::new(p::EnrollmentAccepted {
                control,
                certificate: p::NodeCertificate {
                    node_id,
                    node_name,
                    ca_certificate: certificate.ca_pem,
                    node_certificate: certificate.certificate_pem,
                },
            }))
            .into(),
        },
        Reply::RenewedCertificate(v) => m::RenewCertificate::Result(p::RenewedCertificate {
            certificate_pem: v.certificate_pem,
            ca_pem: v.ca_pem,
            not_after: v.not_after,
        })
        .into(),
        Reply::DeploymentLogs(rows) => {
            return forwarded(tag::DeploymentLogs::Result, rows.into_buffer());
        }
        Reply::CompressedDeploymentLogs(payload) => {
            return forwarded(tag::DeploymentLogs::CompressedResult, payload.into_buffer());
        }
        Reply::Metrics(rows) => return forwarded(tag::Metrics::Result, rows.into_buffer()),
        Reply::RunReport(r) => m::RunReport::Result(observe::report(*r)).into(),
        Reply::RuntimeInputs(v) => m::RuntimeInputs::Result(v).into(),
        Reply::IngressKey(v) => m::IngressKey::Result(v).into(),
        Reply::JoinOffer(v) => m::AcquireCustody::Join(v).into(),
        Reply::PrimaryMaterial(v) => (*v).into(),
        Reply::MintOffer(v) => m::AcquireCustody::Mint(*v).into(),
        Reply::RetryCustody(ms) => m::AcquireCustody::RetryAfter(ms).into(),
        Reply::ConfirmedCustody(source) => m::AcquireCustody::Acquired(source).into(),
        Reply::GithubCredentials(v) => m::GithubCredentials::Result(
            v.map(|v| {
                Ok::<_, io::Error>(p::RepositoryCredential {
                    token: text(v.token)?,
                    changed_at: v.changed_at,
                })
            })
            .transpose()?,
        )
        .into(),
        Reply::ArchiveStatus(v) => m::ArchiveStatus::Result(p::ArchiveSummary {
            enabled: v.enabled,
            nodes: v
                .nodes
                .into_iter()
                .map(|(node_id, mut kinds)| {
                    let mut kind = |k| totals(kinds.remove(&k).unwrap_or_default());
                    p::NodeArchive {
                        node_id,
                        logs: kind(a::Kind::Log),
                        deployment_metrics: kind(a::Kind::DeploymentMetrics),
                        node_metrics: kind(a::Kind::NodeMetrics),
                    }
                })
                .collect(),
        })
        .into(),
        Reply::ChunksUploaded(v) => m::ChunksUploaded::Result(v).into(),
        Reply::ChunksSync(v) => m::ChunksSync::Result(p::SyncCounts {
            created: v.created,
            released: v.released,
            conflicts: v.conflicts,
        })
        .into(),
        Reply::ChunksUploadWork(v) => m::ChunksUploadWork::Result(p::UploadWork {
            archived: v.archived,
            uploads: v
                .uploads
                .into_iter()
                .map(|u| p::Upload {
                    url: u.destination.url,
                    headers: u.destination.headers,
                    chunk: match u.chunk {
                        Chunk::Log(v) => p::UploadChunk::LogChunk(v),
                        Chunk::Deployment(v) => p::UploadChunk::DeploymentMetricsChunk(v),
                        Chunk::Node(v) => p::UploadChunk::NodeMetricsChunk(v),
                    },
                })
                .collect(),
        })
        .into(),
        _ => return Err(io::ErrorKind::InvalidData.into()),
    }))
}

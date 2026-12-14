use crate::{
    Credential, Host, Message, Reply, Request,
    engine_thread::{Batch, Command, Queued, Tenant},
};
use blocklog::TenantId;
use datamodel::{
    block::{AuthorKind, EventHeader, EventHeaderSession},
    entities::core::*,
    operation_id::client,
};
use engine::{Caller, Engine, Error, Mutation, Operation, QueryReply, Result};

fn is_write(c: &Queued) -> bool {
    let Queued::Request(command) = c else {
        return !matches!(c, Queued::Disconnect(_));
    };
    match &command.request {
        Request::Access(op) => op.writes(),
        Request::Cluster(call) => call.writes(),
        Request::Node(call) => call.writes(),
        Request::Root(crate::root::Call::Rotate { .. } | crate::root::Call::Login { .. })
        | Request::RegisterAsset(..)
        | Request::Write(_)
        | Request::Issue { .. }
        | Request::Change(_)
        | Request::ResetNixStore(_)
        | Request::Generate(_) => true,
        _ => false,
    }
}

pub(super) fn batch(
    tenant_id: TenantId,
    tenant: &mut Tenant,
    engine: &mut Engine,
    now: i64,
    limit: usize,
    host: &impl Host,
) -> Result<Batch> {
    let mut replies = Batch::new();
    // Session changes and queries see a committed head. A following write
    // that fails to sign must not roll back session resumption or a subscription.
    let writing = engine.has_pending_writes() || tenant.pending.front().is_some_and(is_write);
    for _ in 0..limit {
        let Some(command) = tenant.pending.pop_front_if(|c| is_write(c) == writing) else {
            break;
        };
        let command = match command {
            Queued::Connected(node, source) => {
                engine.node_connected(
                    now,
                    node,
                    source.map(|ip| ip.to_string()).unwrap_or_default(),
                )?;
                continue;
            }
            Queued::Disconnected(node) => {
                engine.node_disconnected(now, node)?;
                continue;
            }
            Queued::Disconnect(connection) => {
                tenant.disconnect(connection);
                continue;
            }
            Queued::Request(command) => command,
        };
        let Command {
            connection,
            id,
            request,
        } = command;
        let Some(identity) = tenant.connections.get_mut(&connection) else {
            // Expiry or revocation invalidated this session.
            continue;
        };
        let token = |secret: Option<(u64, SealedSecret)>| {
            secret
                .map(|(id, sealed)| host.unseal(tenant_id, id, &sealed).map(Credential))
                .transpose()
        };
        let result = (|| match (*identity, request) {
            (_, Request::NetworkStatus(_)) => unreachable!("processed on receipt"),
            (_, Request::MemberHello(hello)) => {
                let welcome = tenant.nodes.welcome(engine, connection, id, hello)?;
                replies.push((
                    connection,
                    Message::Reply {
                        id,
                        result: Ok(welcome),
                    },
                ));
                Ok(Reply::Resets(tenant.forest.member_resets()))
            }
            (_, Request::FollowProjection) => tenant.nodes.follow(&tenant.forest, connection, id),
            (_, Request::Node(call)) => call.execute(engine, now, tenant_id, host),
            (binding, Request::Cluster(call)) => {
                call.execute(engine, now, binding, tenant_id, host)
            }
            (binding, Request::Root(call)) => call.execute(engine, now, binding, tenant_id, host),
            (binding, Request::Access(op)) => crate::access::execute(engine, now, binding, op),
            (_, Request::AuthMethods) => engine.auth_policy().map(|policy| Reply::Methods {
                password_enabled: policy.password_enabled,
                passkey_required: policy.passkey_required,
                passkey_enabled: false,
                local_ca_available: host.local_ca_available(tenant_id),
            }),
            (None, Request::PasswordRecord(name)) => {
                engine.password_record(name).map(Reply::Record)
            }
            (None, Request::StartPasskeyLogin) => Ok(Reply::Done),
            (None, Request::PasskeyRecord(key)) => {
                engine.passkey_record(key).map(|r| Reply::Record(Some(r)))
            }
            (
                None,
                Request::Issue {
                    revision,
                    handle,
                    hash,
                    key,
                },
            ) => engine
                .issue_session(now, revision, handle, hash, key)
                .map(Reply::Authenticated),
            (Some(s), Request::Observe(q)) => q.resolve(engine, s.caller, now),
            (Some(s), Request::ArchiveStatus) => engine
                .archive_status(s.caller, now)
                .map(Reply::ArchiveStatus),
            (Some(s), Request::Account) => engine.account(s.caller, now).map(Reply::Account),
            (Some(s), Request::OwnRecord) => engine
                .own_record(s.caller, now)
                .map(|r| Reply::Record(Some(r))),
            (Some(s), Request::Change(change)) => {
                let op = change.operation_id();
                let (account, mutations) = engine.change_account(now, s.caller, change)?;
                Ok(match op {
                    client::RENAME_ACCOUNT => Reply::Written {
                        frame: None,
                        seq: engine.head().unwrap().block_seq.0 + 1,
                        mutations,
                    },
                    client::PASSKEY_REGISTER => Reply::Account(account),
                    _ => Reply::Done,
                })
            }
            (Some(s), Request::DeploymentHistory(id)) => engine
                .deployment_history(s.caller, now, id)
                .map(Reply::DeploymentHistory),
            (Some(s), Request::RecentlyDeleted(filter)) => engine
                .recently_deleted(s.caller, now, filter)
                .map(Reply::RecentlyDeleted),
            (Some(s), Request::ResetNixStore(repo)) => {
                let mutations = engine.reset_nix_store(now, s.caller, &repo)?;
                Ok(Reply::Written {
                    frame: None,
                    seq: engine.head().unwrap().block_seq.0 + 1,
                    mutations,
                })
            }
            (Some(s), Request::DeploymentSource(id)) => {
                let source = engine.deployment_source(s.caller, now, id)?;
                let credential = match source {
                    ContainerSpecSource::NixImageBuild(_) => token(engine.github_token()?)?,
                    _ => None,
                };
                Ok(Reply::Source(source, credential))
            }
            (Some(s), Request::AuthorizeImage) => engine
                .authorize_repository(s.caller, now)
                .map(|_| Reply::Done),
            (Some(s), Request::AuthorizeReleases) => {
                engine.session_expiry(s.caller, now).map(|_| Reply::Done)
            }
            (Some(s), Request::AuthorizeUpload) => {
                engine.authorize_upload(s.caller, now).map(|_| Reply::Ready)
            }
            (Some(s), Request::PrepareUpload) => {
                let (upload, target) = engine.prepare_upload(s.caller, now)?;
                let bucket = asset_bucket(host, tenant_id, target)?;
                Ok(Reply::UploadTarget(Box::new((upload, bucket))))
            }
            (Some(s), Request::RegisterAsset(upload, stored)) => engine
                .register_asset_content(
                    s.caller,
                    now,
                    upload,
                    stored.storage_key,
                    stored.sha256,
                    stored.size_bytes,
                )
                .map(Reply::Stored),
            (Some(s), Request::Download(r)) => {
                let asset = engine.download_asset(s.caller, now, r)?;
                download(engine, host, tenant_id, asset)
            }
            (Some(s), Request::CertificateData(r)) => {
                let id = r.secret_id;
                let sealed = engine.reveal_secret(s.caller, now, r)?;
                host.unseal(tenant_id, id, &sealed)
                    .map(|data| Reply::CertificateData(Credential(data), now))
            }
            (Some(s), Request::Reveal(r)) => {
                let id = r.secret_id;
                let sealed = engine.reveal_secret(s.caller, now, r)?;
                host.unseal(tenant_id, id, &sealed)
                    .map(|v| Reply::Secret(Credential(v)))
            }
            (Some(s), Request::Generate(g)) => {
                let session = match s.caller {
                    Caller::UserSession(id) => EventHeaderSession::UserSessionId(id),
                    Caller::AgentSession(id) => EventHeaderSession::AgentSessionId(id),
                    _ => return Err(Error::Denied),
                };
                if !(16..=4096).contains(&g.length) {
                    return Err(Error::Invalid("invalid password length"));
                }
                let mut password = auth::password::generate(g.length, g.include_symbols)
                    .map_err(|_| Error::Unavailable)?;
                let secret = Secret {
                    id: 0,
                    space_id: SpaceNumber(g.space),
                    fs: SecretFs {
                        key: FileName(g.key),
                        directory_id: g.directory_id,
                    },
                    sealed: None,
                    value: Some(NonEmptyBytes(std::mem::take(&mut password.0))),
                };
                let op = Operation {
                    header: EventHeader {
                        author_kind: AuthorKind::User,
                        author: s.principal_id,
                        session: Some(session),
                        author_time: now,
                        operation_id: client::GENERATE_SECRET,
                    },
                    changes: vec![Mutation::Create(secret.into())],
                    signature: None,
                };
                let mutations = engine.submit_secret(now, s.caller, op, |id, bytes| {
                    host.seal(tenant_id, id, bytes)
                })?;
                Ok(Reply::Written {
                    frame: None,
                    seq: engine.head().unwrap().block_seq.0 + 1,
                    mutations,
                })
            }

            (None, Request::ResumeSession(credential)) => host
                .authenticate(tenant_id, engine, now, &credential.0)
                .and_then(|caller| {
                    let session = engine.session_identity(caller, now)?;
                    tenant.expiries.insert((session.expires_at, connection));
                    *identity = Some(session);
                    Ok(Reply::Authenticated(session))
                }),
            // Logout can end the registration while its stop is in flight.
            (_, Request::Unsubscribe { subscription }) => {
                tenant
                    .subscriptions
                    .stop(connection, subscription, &mut replies);
                Ok(Reply::Unsubscribed)
            }
            (None, _)
            | (
                Some(_),
                Request::ResumeSession(_)
                | Request::PasswordRecord(_)
                | Request::PasskeyRecord(_)
                | Request::StartPasskeyLogin
                | Request::Issue { .. },
            ) => Err(Error::Denied),
            (Some(session), Request::Logout) => {
                tenant.expiries.remove(&(session.expires_at, connection));
                tenant.subscriptions.remove_all(connection, |id| {
                    replies.push((connection, Message::End { id }));
                });
                *identity = None;
                Ok(Reply::LoggedOut)
            }
            (Some(session), request @ (Request::StateSnapshot | Request::SubscribeState)) => {
                let scope = tenant.forest.scope(engine, session, now)?;
                let mut state =
                    tenant
                        .forest
                        .snapshot(engine.head().unwrap(), &scope, tenant.log_size);
                if scope.cluster_admin() {
                    state.backup_status = tenant.backup_status.clone();
                }
                state.secrets_status = Some(crate::root::status(engine, host, tenant_id)?);
                if matches!(request, Request::StateSnapshot) {
                    return Ok(Reply::State(state.into()));
                }
                let snapshot = state.block.take().unwrap();
                replies.push((
                    connection,
                    Message::Sidecars {
                        id,
                        state: state.into(),
                    },
                ));
                tenant.subscriptions.follow(connection, id, session, scope);
                Ok(Reply::Following(snapshot.into()))
            }
            (Some(_), Request::Subscribe { series }) => {
                tenant.subscriptions.subscribe(connection, id, series);
                Ok(Reply::Subscribed(
                    engine.head().map(|head| head.block_seq.0),
                ))
            }
            (Some(session), Request::Query(query)) => engine
                .query(now, session.caller, query)
                .and_then(|reply| match reply {
                    QueryReply::Head(seq) => Ok(Reply::Head(seq)),
                    QueryReply::GithubToken(secret) => token(secret).map(Reply::GithubToken),
                }),
            (Some(session), Request::Write(operation)) => {
                if host.managed(tenant_id) {
                    crate::settings::admit(engine, &operation)?;
                }
                let caller = session.caller;
                let mutations = match operation.header.operation_id {
                    client::SECRET_VALUE => {
                        engine.submit_secret(now, caller, operation, |id, bytes| {
                            host.seal(tenant_id, id, bytes)
                        })
                    }
                    client::SECRET_MOVE => {
                        engine.submit_secret_move(now, caller, operation, |source, id, sealed| {
                            let value = Credential(host.unseal(tenant_id, source, sealed)?);
                            host.seal(tenant_id, id, &value.0)
                        })
                    }
                    _ => engine.submit(now, caller, operation),
                }?;
                Ok(Reply::Written {
                    frame: None,
                    seq: engine.head().map_or(1, |h| h.block_seq.0 + 1),
                    mutations,
                })
            }
        })();
        match result {
            Ok(_)
            | Err(
                Error::Denied
                | Error::Unavailable
                | Error::Version { .. }
                | Error::Invalid(_)
                | Error::Referenced { .. }
                | Error::Missing { .. },
            ) => {
                replies.push((connection, Message::Reply { id, result }));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(replies)
}

fn asset_bucket(
    host: &impl Host,
    tenant: TenantId,
    target: Option<engine::assets::Bucket>,
) -> Result<Option<crate::assets::Bucket>> {
    target
        .map(|b| {
            Ok(crate::assets::Bucket {
                endpoint: b.endpoint,
                region: b.region,
                name: b.name,
                prefix: b.prefix,
                access_key: b.access_key,
                secret: Credential(host.unseal(tenant, b.secret.0, &b.secret.1)?),
            })
        })
        .transpose()
}

pub(super) fn download(
    engine: &Engine,
    host: &impl Host,
    tenant: TenantId,
    asset: Asset,
) -> Result<Reply> {
    let (content, target) = engine.asset_content(asset)?;
    let bucket = asset_bucket(host, tenant, target)?;
    Ok(Reply::Asset(Box::new((content, bucket))))
}

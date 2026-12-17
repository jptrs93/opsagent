use crate::{
    Credential, Host, Message, Reply, Request,
    engine_thread::{Batch, Command, Queued, Tenant},
    limiter::Principal,
};
use blocklog::TenantId;
use datamodel::{entities::core::*, operation_id::client};
use engine::{Engine, Entity, Error, Mutation, QueryReply, Result};
use engine::{Rule, law};

fn is_write(c: &Queued) -> bool {
    let Queued::Request(command) = c else {
        return !matches!(c, Queued::Disconnect(_));
    };
    writes(&command.request)
}

fn writes(request: &Request) -> bool {
    match request {
        Request::Access(op) => op.writes(),
        Request::Cluster(call) => call.writes(),
        Request::Node(call) => call.writes(),
        Request::Root(crate::root::Call::Rotate { .. } | crate::root::Call::Login { .. })
        | Request::RegisterAsset(..)
        | Request::Write(_)
        | Request::Issue { .. }
        | Request::Change(_)
        | Request::ResetNixStore(_)
        | Request::Protected(..) => true,
        _ => false,
    }
}

/// Host services and the tenant clock for one batch of operations.
pub(super) struct Context<'a, H> {
    pub tenant: TenantId,
    pub now: i64,
    pub host: &'a H,
}

pub(super) fn batch(
    tenant_id: TenantId,
    tenant: &mut Tenant,
    engine: &mut Engine,
    now: i64,
    limit: usize,
    host: &impl Host,
) -> Result<Batch> {
    let context = Context {
        tenant: tenant_id,
        now,
        host,
    };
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
            charge,
        } = command;
        let Some(identity) = tenant.connections.get_mut(&connection) else {
            // Expiry or revocation invalidated this session.
            continue;
        };
        // An internal step of an exchange has no charge. Members keep to
        // their queue allowance alone.
        if let Some(charge) = &charge
            && !tenant.nodes.sessions.contains_key(&connection)
        {
            let principal = Principal::of(connection, *identity);
            let write_bytes = writes(&request).then(|| charge.bytes());
            if !tenant
                .limiter
                .admit(charge.limits(), principal, write_bytes, now)
            {
                let result = Err(Error::Busy);
                replies.push((connection, Message::Reply { id, result }));
                continue;
            }
        }
        let token = |secret: Option<(u64, SecretSealed)>| {
            secret
                .map(|(id, sealed)| host.unseal(tenant_id, id, &sealed).map(Credential))
                .transpose()
        };
        // Finish the block before a later write can use an epoch whose
        // holder has just been evicted. Reads already wait for publication.
        let eviction = match &request {
            Request::Write(op) => op.changes.iter().any(|change| match change {
                Mutation::Update {
                    entity: Entity::Node(node),
                    ..
                } => node.unredacted.status == NodeLifecycleStatus::MemberEvicted,
                _ => false,
            }),
            _ => false,
        };
        let stated = writes(&request).then(|| Stated::of(&request));
        let author = *identity;
        let result = (|| match (*identity, request) {
            (_, Request::NetworkStatus(_)) => unreachable!("processed on receipt"),
            (_, Request::MemberHello(hello)) => {
                let welcome = tenant.nodes.welcome(engine, connection, id, hello)?;
                if matches!(welcome, Reply::Rebase(_)) {
                    return Ok(welcome);
                }
                replies.push((
                    connection,
                    Message::Reply {
                        id,
                        result: Ok(welcome),
                    },
                ));
                Ok(Reply::Resets(tenant.forest.member_resets()))
            }
            (_, Request::Node(call)) => call.execute(
                engine,
                &context,
                crate::secrets::Session::Member(connection, id),
                &tenant.nodes.members,
                &mut tenant.acquisitions,
            ),
            (binding, Request::Cluster(call)) => {
                call.execute(engine, now, binding, tenant_id, host)
            }
            (binding, Request::Root(call)) => call.execute(engine, now, binding, tenant_id, host),
            (binding, Request::Access(op)) => {
                crate::access::execute(engine, now, binding, host.signing_origin(tenant_id), op)
            }
            (None, Request::Write(op)) if op.header.operation_id == client::ADMIT_ADMIN => {
                host.signing_origin(tenant_id).ok_or(Error::Denied)?;
                engine.admit_admin(now, tenant_id, op)?;
                Ok(Reply::Done)
            }
            (_, Request::AuthMethods) => {
                let admin = if let Some((rp, _)) = host.signing_origin(tenant_id) {
                    engine
                        .latest::<RootKey>(1)?
                        .and_then(|r| r.value)
                        .filter(|k| k.revoked_at.is_none())
                        .map(|k| datamodel::protocols::AdminContext {
                            tenant: tenant_id,
                            salt: k.kdf_salt.0,
                            public_key: k.signing_public_key,
                            relying_party_id: rp.into(),
                            issued_at: now,
                        })
                } else {
                    None
                };
                engine.auth_policy().map(|policy| Reply::Methods {
                    admin,
                    passkey_required: policy.passkey_required,
                    passkey_enabled: false,
                    local_ca_available: host.local_ca_available(tenant_id),
                })
            }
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
            (Some(s), Request::Account) => {
                let mut account = engine.account(s.caller, now)?;
                if let Some((rp, _)) = host.signing_origin(tenant_id) {
                    let nonce = auth::passkey::challenge().map_err(|_| Error::Unavailable)?;
                    account.signing = engine.signing_context(account.user_id, now, rp, nonce)?;
                    if let Some(ctx) = &mut account.signing {
                        if account.cluster_admin {
                            ctx.pending_keys = engine.pending_credentials(s.caller, now)?;
                        }
                        tenant.challenges.insert(connection, (s.caller, now, nonce));
                    }
                }
                Ok(Reply::Account(account))
            }
            (Some(s), Request::OwnRecord) => engine
                .own_record(s.caller, now)
                .map(|r| Reply::Record(Some(r))),
            (Some(s), Request::Change(change)) => {
                let closing = matches!((&change,s.caller),(engine::account::Change::Revoke(id),engine::Caller::UserSession(current)) if *id==current);
                let op = change.operation_id();
                let (account, mutations) = engine.change_account(now, s.caller, change)?;
                Ok(match op {
                    client::RENAME_ACCOUNT => Reply::Written {
                        frame: None,
                        seq: engine.head().unwrap().block_seq.0 + 1,
                        mutations,
                    },
                    client::PASSKEY_REGISTER => Reply::Account(account),
                    _ if closing => Reply::SelfRevoked,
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
                    ContainerSource::NixImageBuild(_) => token(engine.github_token()?)?,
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
            (Some(_), Request::CustodialKey(space)) => {
                let master = crate::secrets::master(host, tenant_id)?;
                crate::secrets::current(engine, tenant_id, Some(SpaceNumber(space)), &master)
                    .map(Reply::CustodialKey)
            }
            (Some(s), Request::PrepareReveal(r)) => {
                let sealed = engine.reveal_secret(s.caller, now, r.clone())?;
                Ok(Reply::PreparedRelease(crate::secrets::context(
                    engine, tenant_id, now, s.caller, r, &sealed,
                )?))
            }
            (Some(s), Request::Reveal(request, reply)) => tenant.acquisitions.reveal(
                &context,
                engine,
                &tenant.nodes.members,
                s.caller,
                *request,
                reply,
            ),
            (Some(session), Request::Protected(operation, parts)) => {
                let master = crate::secrets::master(host, tenant_id)?;
                let space = parts
                    .custody
                    .key
                    .space_id
                    .ok_or(Error::Law(&law::SECRET_PROTECTION))?;
                if operation.custody_origin() != Some(parts.wrap.origin) {
                    return Err(Error::Invalid("key wrap made for another write"));
                }
                if crate::secrets::current(engine, tenant_id, Some(space), &master)?
                    != parts.custody
                {
                    return Err(Error::Law(&law::SECRET_KEY_EPOCH));
                }
                let seal = |id| {
                    master
                        .protect(id, &parts)
                        .ok_or(Error::Invalid("invalid key wrap"))
                };
                let mutations = match operation.header.operation_id {
                    client::SECRET_VALUE => {
                        engine.submit_protected(now, session.caller, operation, space, seal)?
                    }
                    client::SECRET_MOVE => {
                        let Some(Mutation::Clone {
                            entity: Entity::Secret(v),
                            ..
                        }) = operation.changes.first()
                        else {
                            return Err(Error::Rule(Rule::MoveShape));
                        };
                        match v.unredacted.space_id {
                            None => return Err(Error::Rule(Rule::MoveToSystemSecret)),
                            Some(to) if to != space => {
                                return Err(Error::Law(&law::SECRET_PROTECTION));
                            }
                            Some(_) => {}
                        }
                        engine.submit_secret_move(now, session.caller, operation, |_, id, _| {
                            seal(id)
                        })?
                    }
                    _ => unreachable!(),
                };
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
                tenant.challenges.remove(&connection);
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
                if scope.cluster_view() {
                    state.backup_status = tenant.backup_status.clone();
                    state.secrets_status = Some(crate::root::status(engine, host, tenant_id)?);
                }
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
                    client::REVOKE_SIGNING_SESSION => {
                        // A session that closes itself no longer has a viewer scope.
                        let closing = matches!((operation.changes.first(),caller),
                            (Some(Mutation::Update{entity:Entity::UserSigningKey(k),..}),engine::Caller::UserSession(id)) if k.session_id==id);
                        engine.submit(now, caller, operation)?;
                        return Ok(if closing {
                            Reply::SelfRevoked
                        } else {
                            Reply::Done
                        });
                    }
                    client::ENABLE_WRITES | client::REGISTER_USER_KEY | client::REVOKE_USER_KEY => {
                        let (who, issued, nonce) =
                            tenant.challenges.remove(&connection).ok_or(Error::Denied)?;
                        if who != caller || !(0..=300_000).contains(&now.saturating_sub(issued)) {
                            return Err(Error::Denied);
                        }
                        let (rp, origin) = host.signing_origin(tenant_id).ok_or(Error::Denied)?;
                        let policy = engine::verifier::AuthorityPolicy {
                            tenant: tenant_id,
                            rp_id: rp.to_owned(),
                            origin: origin.to_owned(),
                            allow_external_keys: false,
                            verify_invites: true,
                        };
                        engine.credential_write(now, caller, &policy, nonce, operation)
                    }
                    client::SECRET_VALUE => {
                        let Some(
                            Mutation::Create(Entity::Secret(s))
                            | Mutation::Update {
                                entity: Entity::Secret(s),
                                ..
                            },
                        ) = operation.changes.first()
                        else {
                            return Err(Error::Rule(Rule::SecretValueShape));
                        };
                        if s.unredacted.space_id.is_some() {
                            return Err(Error::Law(&law::SECRET_PROTECTION));
                        }
                        engine.submit_secret(now, caller, operation, |id, bytes| {
                            host.seal(tenant_id, id, bytes)
                        })
                    }
                    client::SECRET_MOVE => Err(Error::Law(&law::SECRET_PROTECTION)),
                    _ => engine.submit(now, caller, operation),
                }?;
                Ok(Reply::Written {
                    frame: None,
                    seq: engine.head().map_or(1, |h| h.block_seq.0 + 1),
                    mutations,
                })
            }
        })();
        let seal = eviction && result.is_ok();
        if let (Err(error), Some(stated)) = (&result, stated)
            && !matches!(error, Error::Busy)
        {
            log::warn!(target: "opendeploy",
                "Refused write: tenant {}, {}, {stated}: {error}",
                hex::encode(tenant_id),
                match author {
                    Some(session) => format!("{:?}", session.caller),
                    None => "no session".into(),
                }
            );
        }
        match result {
            Ok(_)
            | Err(
                Error::Denied
                | Error::Unavailable
                | Error::Version { .. }
                | Error::Invalid(_)
                | Error::Request(_)
                | Error::Exhausted(_)
                | Error::Stale
                | Error::Form(_)
                | Error::Law(_)
                | Error::Rule(_)
                | Error::Referenced { .. }
                | Error::Missing { .. },
            ) => {
                replies.push((connection, Message::Reply { id, result }));
            }
            Err(error) => return Err(error),
        }
        if seal {
            break;
        }
    }
    Ok(replies)
}

/// What a write stated, for the log of its refusal: the operation and the
/// header of each mutation. It holds no value of an entity.
struct Stated {
    operation: u32,
    mutations: Vec<Header>,
}

enum Header {
    Create(engine::EntityType),
    Clone(engine::EntityType, u64),
    Update(engine::EntityType, u64, u32),
    Delete(engine::EntityType, u64, u32),
}

impl Stated {
    fn of(request: &Request) -> Self {
        let (operation, changes) = match request {
            Request::Write(op) | Request::Protected(op, _) => {
                (op.header.operation_id, op.changes.as_slice())
            }
            Request::Node(call) => (
                call.operation_id(),
                call.written().map_or([].as_slice(), |op| &op.changes),
            ),
            // The step that writes at the end of an upload.
            Request::RegisterAsset(..) => (client::UPLOAD_ASSET, [].as_slice()),
            other => (other.operation_id(), [].as_slice()),
        };
        let mutations = changes
            .iter()
            .map(|change| match change {
                Mutation::Create(e) => Header::Create(e.entity_type()),
                Mutation::Clone { entity, source_id } => {
                    Header::Clone(entity.entity_type(), *source_id)
                }
                Mutation::Update { entity, version } => {
                    Header::Update(entity.entity_type(), entity.id(), *version)
                }
                Mutation::Delete {
                    entity_type,
                    id,
                    version,
                } => Header::Delete(*entity_type, *id, *version),
            })
            .collect();
        Self {
            operation,
            mutations,
        }
    }
}

impl std::fmt::Display for Stated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match datamodel::operation_id::name(self.operation) {
            Some(name) => f.write_str(name)?,
            None => write!(f, "internal step {:#x}", self.operation)?,
        }
        for header in &self.mutations {
            match header {
                Header::Create(entity) => write!(f, ", create {entity:?}")?,
                Header::Clone(entity, source) => write!(f, ", clone {entity:?} {source}")?,
                Header::Update(entity, id, version) => {
                    write!(f, ", update {entity:?} {id} to v{version}")?
                }
                Header::Delete(entity, id, version) => {
                    write!(f, ", delete {entity:?} {id} at v{version}")?
                }
            }
        }
        Ok(())
    }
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

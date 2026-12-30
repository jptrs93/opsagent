use crate::{
    Credential, Host, Message, Reply, Request,
    engine_thread::{Batch, Command, Queued, Tenant},
    limiter::{Principal, Traffic},
    secrets::Purpose,
};
use blocklog::TenantId;
use datamodel::{entities::core::*, operation_id::client};
use engine::{Change, Engine, EntityView, Error, QueryReply, Result};
use engine::{Rule, law};

fn is_write(c: &Queued) -> bool {
    let Queued::Request(command) = c else {
        return !matches!(c, Queued::Disconnect(_) | Queued::Rebase(..));
    };
    writes(&command.request)
}

fn writes(request: &Request) -> bool {
    match request {
        Request::Access(op) => op.writes(),
        Request::Cluster(call) => call.writes(),
        Request::Node(call) => call.writes(),
        Request::Root(call) => call.writes(),
        Request::RegisterAsset(..)
        | Request::Write(_)
        | Request::Issue { .. }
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

/// An error that answers one write and leaves the turn standing.
pub(crate) fn refusal(error: &Error) -> bool {
    matches!(
        error,
        Error::Denied
            | Error::Unavailable
            | Error::Version { .. }
            | Error::Invalid(_)
            | Error::Request(_)
            | Error::Exhausted(_)
            | Error::Stale
            | Error::Form(_)
            | Error::Law(_)
            | Error::Access(_)
            | Error::Rule(_)
            | Error::Referenced { .. }
            | Error::Missing { .. }
    )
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
        // A control successor or key rotation starts at a committed boundary.
        let Some(command) = tenant.pending.pop_front_if(|c| {
            if let Queued::Request(cmd) = c
                && matches!(&cmd.request, Request::Root(call) if call.writes())
            {
                return writing && !engine.has_pending_writes();
            }
            is_write(c) == writing
        }) else {
            break;
        };
        let command = match command {
            Queued::Connected(node, _) | Queued::Disconnected(node)
                if engine::hosting::standalone(node) =>
            {
                continue;
            }
            Queued::Connected(node, source) => {
                engine.node_connected(
                    now,
                    node,
                    source.map(|ip| ip.to_string()).unwrap_or_default(),
                )?;
                tenant.wake();
                continue;
            }
            Queued::Disconnected(node) => {
                engine.node_disconnected(now, node)?;
                tenant.wake();
                continue;
            }
            Queued::Disconnect(connection) => {
                tenant.disconnect(connection);
                continue;
            }
            Queued::Rebase(connection, id, pin) => {
                let result = Ok(tenant.nodes.rebase(engine, pin.as_ref())?);
                replies.push((connection, Message::Reply { id, result }));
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
        if let Request::Node(call) = &request
            && let Some((holder, join)) = call.relayed()
            && let Some(&member) = tenant.nodes.members.get(&holder)
        {
            tenant.answered(member, Purpose::Relay(join));
        }
        let Some(identity) = tenant.connections.get_mut(&connection) else {
            // Expiry or revocation invalidated this session.
            continue;
        };
        // An internal step of an exchange has no charge.
        if let Some(charge) = &charge {
            let (principal, write_bytes) = match tenant.nodes.sessions.get(&connection) {
                Some(&node) => {
                    let (traffic, writes) = match &request {
                        Request::Node(call) => (call.traffic(), call.carries_write()),
                        _ => (Traffic::Other, false),
                    };
                    let write_bytes = writes.then(|| charge.length());
                    (Principal::Member(node, traffic), write_bytes)
                }
                None => (
                    Principal::of(connection, charge.block(), *identity),
                    writes(&request).then(|| charge.bytes()),
                ),
            };
            if !tenant
                .limiter
                .admit(charge.limits(), principal, write_bytes, now)
            {
                let result = Err(Error::Busy);
                replies.push((connection, Message::Reply { id, result }));
                continue;
            }
        }
        let token = |engine: &Engine, secret: Option<(u64, CustodialSealed)>| {
            secret
                .map(|(id, sealed)| {
                    crate::secrets::leader::open(engine, tenant_id, host, id, &sealed)
                        .map(Credential)
                })
                .transpose()
        };
        // Publish before another operation can use an evicted holder or
        // complete a registration against the previous browser origin.
        let finish_block = match &request {
            Request::Root(call) => call.writes(),
            Request::Write(op) => op.changes.iter().any(|change| match change {
                Change::Update {
                    entity: EntityView::Node(node),
                    ..
                } => node.unredacted().status() == NodeLifecycleStatus::MemberEvicted,
                Change::Update {
                    entity: EntityView::SystemConfig(c),
                    ..
                } => {
                    c.unredacted().settings().auth().public_origin()
                        != host.signing_origin(tenant_id).map(|(_, origin)| origin)
                }
                _ => false,
            }),
            _ => false,
        };
        // The host rebinds after a committed origin change. A WebAuthn
        // ceremony started before publication may still be in flight.
        let signing_origin = |engine: &Engine| {
            let bound = host.signing_origin(tenant_id);
            if let Some(c) = engine.latest::<SystemConfig>(1)?.and_then(|v| v.value)
                && c.unredacted.settings.auth.public_origin.as_deref()
                    != bound.map(|(_, origin)| origin)
            {
                return Err(Error::Unavailable);
            }
            Ok(bound)
        };
        let author = *identity;
        let stated = writes(&request).then(|| Stated::of(&request, author.is_some()));
        let result = (|| match (*identity, request) {
            (_, Request::NetworkStatus(_)) => unreachable!("processed on receipt"),
            (_, Request::Connect(hello)) => {
                if hello.cluster_protocol_version != crate::enrollment::PROTOCOL_VERSION {
                    return Err(engine::Error::Denied);
                }
                let node = *tenant
                    .nodes
                    .sessions
                    .get(&connection)
                    .ok_or(engine::Error::Denied)?;
                let page = tenant
                    .nodes
                    .decisions
                    .bootstrap(engine, &hello.control, Some(node))?;
                if !page.more {
                    let seq = engine.control().ok_or(engine::Error::Denied)?.control_seq;
                    tenant
                        .nodes
                        .greeted
                        .insert(connection, (seq, page.connectivity.clone()));
                }
                Ok(Reply::ClusterBootstrap(Box::new(page)))
            }
            (_, Request::MemberSubscribe(hello)) => {
                let welcome = tenant.nodes.welcome(engine, connection, id, hello)?;
                if matches!(welcome, Reply::Rebase(_))
                    || engine::hosting::standalone(tenant.nodes.sessions[&connection])
                {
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
                call.execute(engine, now, binding, &tenant.nodes.decisions)
            }
            (Some(_), Request::Root(crate::root::Call::List(..))) => Err(Error::Denied),
            (_, Request::Root(crate::root::Call::RestoreCustody(input))) => tenant
                .acquisitions
                .restore(engine, &context, &mut tenant.local, input, &mut replies)
                .map(|status| Reply::CustodyRestore(Box::new(status))),
            (binding, Request::Root(call)) => call.execute(
                engine,
                now,
                tenant_id,
                host,
                binding.as_ref(),
                &tenant.nodes.decisions,
            ),
            (binding, Request::Access(op)) => {
                crate::access::execute(engine, tenant_id, now, binding, signing_origin(engine)?, op)
            }
            (None, Request::Write(op)) if op.header.operation_id == client::ADMIT_ADMIN => {
                engine.admit_admin(now, op)?;
                Ok(Reply::Done)
            }
            (None, Request::Write(op)) if op.header.operation_id == client::RECOVER_ROOT_ADMIN => {
                engine.recover_admin(now, op)?;
                Ok(Reply::Done)
            }
            (_, Request::AuthMethods) => {
                let rp = signing_origin(engine)?.map_or("", |(rp, _)| rp);
                let admin = engine
                    .control()
                    .map(|control| datamodel::protocols::AdminContext {
                        tenant: tenant_id,
                        signing: control.state.root_signing.value.clone(),
                        relying_party_id: rp.into(),
                        issued_at: now,
                        control_seq: datamodel::control::EntityVersion(control.control_seq),
                        control_head: control.control_head,
                        signers: control::root_signers(&control.state).cloned().collect(),
                    });
                Ok(Reply::Methods {
                    admin,
                    passkey_enabled: false,
                    local_ca_available: host.local_ca_available(tenant_id),
                })
            }
            (None, Request::KeyRecord(name, public)) => {
                engine.key_record(&name, &public).map(Reply::LoginRecord)
            }
            (None, Request::StartLogin) => Ok(Reply::Done),
            (None, Request::PasskeyRecord(key)) => {
                engine.passkey_record(key).map(Reply::LoginRecord)
            }
            (
                None,
                Request::Issue {
                    revision,
                    handle,
                    hash,
                    key,
                    ..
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
                // Native signing credentials work without a browser origin.
                let rp = signing_origin(engine)?.map(|(rp, _)| rp);
                let nonce = auth::passkey::write_prefix().map_err(|_| Error::Unavailable)?;
                account.signing =
                    engine.signing_context(account.user_id, now, rp.unwrap_or_default(), nonce)?;
                if let Some(ctx) = &mut account.signing {
                    if account.cluster_admin {
                        ctx.pending_keys = engine.pending_credentials(s.caller, now)?;
                    }
                    if rp.is_some() {
                        tenant.challenges.insert(connection, (s.caller, now, nonce));
                    }
                }
                Ok(Reply::Account(account))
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
                let (source, secret) = engine.deployment_source(s.caller, now, id)?;
                Ok(Reply::Source(source, token(engine, secret)?))
            }
            (Some(s), Request::AuthorizeSource(check)) => {
                let secret = engine.authorize_repository(s.caller, now, &check)?;
                token(engine, secret).map(Reply::DiscoveryCredential)
            }
            (Some(s), Request::AuthorizeReleases) => {
                engine.session_expiry(s.caller, now).map(|_| Reply::Done)
            }
            (Some(s), Request::AuthorizeUpload) => {
                engine.authorize_upload(s.caller, now).map(|_| Reply::Ready)
            }
            (Some(s), Request::PrepareUpload) => {
                let (upload, target) = engine.prepare_upload(s.caller, now)?;
                let bucket = asset_bucket(engine, host, tenant_id, target)?;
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
                crate::secrets::leader::open(engine, tenant_id, host, id, &sealed)
                    .map(|data| Reply::CertificateData(Credential(data), now))
            }
            (Some(_), Request::CustodialKey(scope)) => {
                let node_keys = crate::secrets::node_keys(host, tenant_id)?;
                crate::secrets::current(engine, tenant_id, scope, &node_keys)
                    .map(Reply::CustodialKey)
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
                let node_keys = crate::secrets::node_keys(host, tenant_id)?;
                let scope = parts.custody.key.scope();
                if operation.custody_origin() != Some(parts.wrap.origin) {
                    return Err(Error::Invalid("key wrap made for another write"));
                }
                if crate::secrets::current(engine, tenant_id, scope, &node_keys)? != parts.custody {
                    return Err(Error::Law(&law::SECRET_KEY_EPOCH));
                }
                let guard = engine.guard_key()?.version;
                let seal = |id| {
                    node_keys
                        .protect(id, guard, &parts)
                        .ok_or(Error::Invalid("invalid key wrap"))
                };
                let mutations = match operation.header.operation_id {
                    client::SECRET_VALUE => {
                        engine.submit_protected(now, session.caller, operation, scope, seal)?
                    }
                    client::SECRET_MOVE => {
                        let Some(Change::Clone {
                            entity: EntityView::Secret(v),
                            ..
                        }) = operation.changes.first()
                        else {
                            return Err(Error::Rule(Rule::MoveShape));
                        };
                        match v.unredacted().space_id() {
                            None => return Err(Error::Rule(Rule::MoveToSystemSecret)),
                            Some(to) if datamodel::custody::Scope::Space(to) != scope => {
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
                | Request::KeyRecord(..)
                | Request::PasskeyRecord(_)
                | Request::StartLogin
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
                .map(|QueryReply::Head(seq)| Reply::Head(seq)),
            (Some(session), Request::Write(operation)) => {
                let caller = session.caller;
                // Consume the assertion's prefix before any admission check
                // can reject the write. A native signature has no ceremony.
                let prefix = if operation.needs_challenge() {
                    let (who, issued, prefix) =
                        tenant.challenges.remove(&connection).ok_or(Error::Denied)?;
                    if who != caller || !(0..=300_000).contains(&now.saturating_sub(issued)) {
                        return Err(Error::Denied);
                    }
                    Some(prefix)
                } else {
                    None
                };
                if host.managed(tenant_id) {
                    crate::settings::admit(engine, &operation)?;
                }
                let mutations = match operation.header.operation_id {
                    _ if operation.signature.is_some() && operation.supports_user_key() => {
                        // The engine derives the RP and origin from the state immediately
                        // before the operation, including earlier writes in this block.
                        let policy = engine::verifier::AuthorityPolicy {
                            tenant: tenant_id,
                            rp_id: String::new(),
                            origin: String::new(),
                        };
                        engine.credential_write(now, caller, &policy, prefix, operation)
                    }
                    client::SECRET_VALUE | client::SECRET_MOVE => {
                        Err(Error::Law(&law::SECRET_PROTECTION))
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
        let seal = finish_block && result.is_ok();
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
            Err(error) if !refusal(&error) => return Err(error),
            Ok(Reply::Parked(_)) => {}
            result => replies.push((connection, Message::Reply { id, result })),
        }
        if seal {
            break;
        }
    }
    Ok(replies)
}

/// What a write stated, for the log of its refusal: the operation, the
/// number of its mutations and the header of the first few. A write with
/// no session states no header. It holds no value of an entity.
struct Stated {
    operation: u32,
    count: usize,
    mutations: Vec<Header>,
}

const STATED_MUTATIONS: usize = 8;

enum Header {
    Create(engine::EntityType),
    Clone(engine::EntityType, u64),
    Update(engine::EntityType, u64, u32),
    Delete(engine::EntityType, u64, u32),
}

impl Stated {
    fn of(request: &Request, session: bool) -> Self {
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
            .take(if session { STATED_MUTATIONS } else { 0 })
            .map(|change| match change {
                Change::Create(e) => Header::Create(e.entity_type()),
                Change::Clone { entity, source_id } => {
                    Header::Clone(entity.entity_type(), *source_id)
                }
                Change::Update { entity, version } => {
                    Header::Update(entity.entity_type(), entity.id(), *version)
                }
                Change::Delete {
                    entity_type,
                    id,
                    version,
                } => Header::Delete(*entity_type, *id, *version),
            })
            .collect();
        Self {
            operation,
            count: changes.len(),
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
        match (self.mutations.len(), self.count - self.mutations.len()) {
            (_, 0) => Ok(()),
            (0, 1) => f.write_str(", 1 mutation"),
            (0, count) => write!(f, ", {count} mutations"),
            (_, more) => write!(f, ", and {more} more"),
        }
    }
}

fn asset_bucket(
    engine: &Engine,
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
                secret: Credential(crate::secrets::leader::open(
                    engine,
                    tenant,
                    host,
                    b.secret.0,
                    &b.secret.1,
                )?),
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
    let bucket = asset_bucket(engine, host, tenant, target)?;
    Ok(Reply::Asset(Box::new((content, bucket))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::block::{AuthorKind, EventHeader};

    fn deletes(count: u64) -> Request {
        Request::Write(engine::Operation {
            signing_context_hint: None,
            header: EventHeader {
                author_kind: AuthorKind::User,
                author: 9,
                session: None,
                author_time: 1,
                nonce: None,
                operation_id: client::ENTITY_WRITES,
            },
            changes: (1..=count)
                .map(|id| Change::Delete {
                    entity_type: engine::EntityType::Deployment,
                    id,
                    version: 2,
                })
                .collect(),
            signature: None,
        })
    }

    #[test]
    fn a_refused_write_states_at_most_eight_mutations_and_none_without_a_session() {
        let guest = Stated::of(&deletes(5900), false);
        assert!(guest.mutations.is_empty());
        assert_eq!(guest.to_string(), "Client.EntityWrites, 5900 mutations");
        assert_eq!(
            Stated::of(&deletes(1), false).to_string(),
            "Client.EntityWrites, 1 mutation"
        );

        let session = Stated::of(&deletes(5900), true).to_string();
        assert_eq!(session.matches("delete Deployment").count(), 8);
        assert!(session.starts_with("Client.EntityWrites, delete Deployment 1 at v2, "));
        assert!(session.ends_with(", delete Deployment 8 at v2, and 5892 more"));
        assert_eq!(
            Stated::of(&deletes(2), true).to_string(),
            "Client.EntityWrites, delete Deployment 1 at v2, delete Deployment 2 at v2"
        );
        assert_eq!(
            Stated::of(&Request::Logout, false).to_string(),
            "Client.Logout"
        );
    }
}

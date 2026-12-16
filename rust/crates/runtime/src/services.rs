//! Exchange steps. Business decisions resume here on the application thread.
//! A worker receives only the values needed by this step and a return route.
use crate::{
    ConnectionId, Credential, Reply, Request, RequestId, Services, Versions, application::Event,
    git, passkey, registry, session,
};
use ::application::{
    certificate,
    discovery::{Found, Lookup, Response},
    remote,
    work::{Completion, Executor},
};
use blocklog::TenantId;
use datamodel::entities::core::ContainerSource;
use engine::{
    Error, Result,
    account::{Change, Revision},
};
use std::sync::{Arc, mpsc::Sender};

/// What the application keeps while an engine call is in flight.
#[derive(Debug)]
pub(super) enum Task {
    Archive(crate::archive::Action),
    Node(crate::node::Action),
    Cluster(crate::enrollment::Action),
    Root(crate::root::Action),
    Rotated(Credential),
    Enroll(Option<String>, crate::access::NewCredentials),
    Git(git::Check),
    Image(registry::Check),
    Versions(Option<String>),
    Releases(String),
    Password(Credential),
    ChangePassword(Option<Credential>, Credential),
    Methods,
    Login,
    Register,
    Verify(Box<(passkey::Login, passkey::PublicKeyCredential)>),
    Issue(Credential),
    Download(datamodel::entities::core::AssetRef, Option<u64>),
    Upload(u64),
    Certificate(String),
}

/// Only these phases accept a continuation from the client.
#[derive(Debug)]
pub(super) enum Waiting {
    Login(passkey::Login),
    Register(Revision, passkey::Register),
    Enroll(Box<crate::access::Enrollment>, passkey::Register),
}

#[derive(Debug)]
pub(super) enum Step {
    Reply(Reply),
    Call(Request, Option<Task>),
    Wait(Reply, Box<Waiting>),
    Transfer(Box<crate::application::transfer::Plan>),
    Submitted,
}

fn issue(revision: Revision, key: Option<engine::account::LoginKey>) -> Result<Step> {
    let (handle, credential) = session::mint()?;
    Ok(Step::Call(
        Request::Issue {
            revision,
            handle,
            hash: credential.digest(),
            key,
        },
        Some(Task::Issue(credential)),
    ))
}

fn found(result: Response, versions: bool) -> Result<Step> {
    let result = result.map_err(|e| match e {
        remote::Error::RateLimited => Error::Busy,
        remote::Error::Invalid => Error::Invalid("invalid source selection"),
        remote::Error::Missing | remote::Error::Unavailable => Error::Unavailable,
    })?;
    let reply = match result {
        Found::Releases(releases) => Reply::Releases(releases),
        Found::Source(f) if versions => {
            if f.checks.iter().any(|c| !c.ok) {
                return Err(Error::Unavailable);
            }
            let items = f.versions.unwrap();
            Reply::Versions(match f.selected_branch {
                Some(selected_branch) => Versions::Repository {
                    branches: f.branches.unwrap(),
                    selected_branch,
                    commits: items,
                },
                None => Versions::Image { tags: items },
            })
        }
        Found::Source(f) => Reply::Repository(f),
    };
    Ok(Step::Reply(reply))
}

pub(super) struct Dispatch<'a> {
    pub services: &'a Services,
    pub executor: &'a Executor,
    pub inbox: &'a Sender<Event>,
    pub connection: ConnectionId,
    pub tenant: TenantId,
    pub source: Option<std::net::IpAddr>,
    pub id: RequestId,
}

impl Dispatch<'_> {
    pub(crate) fn completion(&self) -> Completion<Result<Step>> {
        let inbox = self.inbox.clone();
        let (connection, id) = (self.connection, self.id);
        Completion::new(move |result| {
            // The application inbox can be gone by the time a service finishes.
            let _ = inbox.send(Event::Completed(connection, id, Box::new(result)));
        })
    }
    fn expensive(&self, job: impl FnOnce() -> Result<Step> + Send + 'static) -> Result<Step> {
        self.executor
            .expensive(self.completion(), job)
            .map_err(|_| Error::Busy)?;
        Ok(Step::Submitted)
    }
    fn discover(&self, lookup: Lookup, versions: bool) -> Result<Step> {
        let done = self.completion();
        let result = self
            .services
            .discover(
                self.executor,
                lookup,
                Completion::new(move |r| done.complete(found(r, versions))),
            )
            .map_err(|_| Error::Busy)?;
        match result {
            Some(response) => found(response, versions),
            None => Ok(Step::Submitted),
        }
    }
    fn rp(&self) -> Result<Arc<passkey::Webauthn>> {
        self.services
            .passkeys
            .get(&self.tenant)
            .cloned()
            .ok_or(Error::Unavailable)
    }

    pub(super) fn start(&self, task: Task, reply: Reply) -> Result<Step> {
        let tenant = self.tenant;
        match (task, reply) {
            (Task::Archive(action), reply) => action.start(self, reply),
            (Task::Node(action), reply) => action.start(reply),
            (Task::Cluster(action), reply) => action.start(reply, self.source, tenant),
            (Task::Root(action), Reply::RootRecords(keys)) => {
                self.expensive(move || crate::root::prove(action, keys))
            }
            (Task::Root(crate::root::Action::Rotate), Reply::Rotation(rotation)) => {
                self.expensive(move || crate::root::rotate(rotation))
            }
            (Task::Rotated(code), Reply::Done) => Ok(Step::Reply(Reply::RootKey(code))),
            (Task::Enroll(name, credentials), Reply::Enrollment(mut data)) => {
                let rp = credentials
                    .register_passkey
                    .then(|| self.rp())
                    .transpose()?;
                let hash_password = credentials.password.is_some();
                let prepare = move || {
                    if let Some(password) = credentials.password {
                        if password.0.len() < 8 {
                            return Err(Error::Invalid("password too short"));
                        }
                        data.hash = Some(Credential(
                            auth::password::hash(&password.0)
                                .map_err(|_| Error::Unavailable)?
                                .into_bytes(),
                        ));
                    }
                    if let Some(rp) = rp {
                        let display = name.as_ref().or(data.name.as_ref()).ok_or(Error::Denied)?;
                        let (options, state) =
                            passkey::register(&rp, &data.handle, display, vec![])
                                .ok_or(Error::Unavailable)?;
                        data.name = name;
                        Ok(Step::Wait(
                            Reply::RegistrationChallenge(Box::new(options)),
                            Box::new(Waiting::Enroll(data, state)),
                        ))
                    } else {
                        data.name = name;
                        Ok(Step::Call(
                            Request::Access(crate::access::Access::Enroll(*data)),
                            None,
                        ))
                    }
                };
                if hash_password {
                    self.expensive(prepare)
                } else {
                    prepare()
                }
            }
            (Task::Git(check), Reply::GithubToken(token)) => {
                self.discover(Lookup::Git(check, token), false)
            }
            (Task::Image(check), Reply::Done) => self.discover(Lookup::Image(check), false),
            (Task::Releases(tag), Reply::Done) => self.discover(Lookup::Releases(tag), false),
            (Task::Versions(branch), Reply::Source(source, token)) => {
                let lookup = match source {
                    ContainerSource::NixImageBuild(nix) => Lookup::Git(
                        git::Check {
                            url: nix.repo.0,
                            branch,
                            list_branches: true,
                            list_commits: true,
                            ..Default::default()
                        },
                        token,
                    ),
                    ContainerSource::RemoteImage(image) => Lookup::Image(registry::Check {
                        image: image.image.0,
                        list_tags: true,
                    }),
                };
                self.discover(lookup, true)
            }
            (
                Task::Methods,
                Reply::Methods {
                    admin,
                    passkey_required,
                    local_ca_available,
                    ..
                },
            ) => Ok(Step::Reply(Reply::Methods {
                admin,
                passkey_required,
                passkey_enabled: self.services.passkeys.contains_key(&tenant),
                local_ca_available,
            })),
            (Task::Password(password), Reply::Record(record)) => self.expensive(move || {
                // Unknown users pay the same Argon2 cost. A decoy match can
                // never issue a session.
                const DECOY: &str =
                    "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
                let hash = record.as_ref().and_then(|r| r.hash.as_deref());
                if !auth::password::verify(&password.0, hash.unwrap_or(DECOY)) || hash.is_none() {
                    return Err(Error::Denied);
                }
                issue(record.unwrap().revision, None)
            }),
            (Task::ChangePassword(current, next), Reply::Record(Some(record))) => {
                self.expensive(move || {
                    if let Some(hash) = record.hash
                        && !current.is_some_and(|p| auth::password::verify(&p.0, &hash))
                    {
                        return Err(Error::Denied);
                    }
                    let hash = if next.0.is_empty() {
                        None
                    } else {
                        if next.0.len() < 8 {
                            return Err(Error::Invalid("password too short"));
                        }
                        Some(auth::password::hash(&next.0).map_err(|_| Error::Unavailable)?)
                    };
                    Ok(Step::Call(
                        Request::Change(Change::Password(record.revision, hash)),
                        None,
                    ))
                })
            }
            (Task::Issue(credential), Reply::Authenticated(identity)) => {
                Ok(Step::Reply(Reply::SignedIn {
                    identity,
                    credential,
                }))
            }
            (Task::Login, Reply::Done) => {
                let rp = self.rp()?;
                let (options, state) = passkey::login(&rp).ok_or(Error::Unavailable)?;
                Ok(Step::Wait(
                    Reply::LoginChallenge(Box::new(options)),
                    Box::new(Waiting::Login(state)),
                ))
            }
            (Task::Register, Reply::Record(Some(record))) => {
                let rp = self.rp()?;
                let ids = record.keys.into_iter().map(|k| k.id.0).collect();
                let (options, state) = passkey::register(&rp, &record.handle, &record.name, ids)
                    .ok_or(Error::Unavailable)?;
                Ok(Step::Wait(
                    Reply::RegistrationChallenge(Box::new(options)),
                    Box::new(Waiting::Register(record.revision, state)),
                ))
            }
            (Task::Verify(pair), Reply::Record(Some(record))) => {
                let rp = self.rp()?;
                let (state, proof) = *pair;
                if let Some(key) = record.permanent {
                    let (challenge, rp_id) = state.into_challenge().ok_or(Error::Denied)?;
                    let origin = rp
                        .get_allowed_origins()
                        .first()
                        .ok_or(Error::Denied)?
                        .origin()
                        .ascii_serialization();
                    let policy = engine::verifier::AuthorityPolicy {
                        tenant: self.tenant,
                        rp_id,
                        origin,
                        verify_invites: true,
                        allow_external_keys: false,
                    };
                    policy.verify_login(
                        &key,
                        challenge,
                        proof.response.signature.to_vec(),
                        datamodel::authority::WebAuthnAssertion {
                            authenticator_data: proof.response.authenticator_data.to_vec(),
                            client_data_json: proof.response.client_data_json.to_vec(),
                        },
                    )?;
                    return issue(
                        record.revision,
                        Some(engine::account::LoginKey::Permanent(key.id)),
                    );
                }
                let key = record
                    .keys
                    .into_iter()
                    .find(|k| k.id.0 == proof.get_credential_id())
                    .ok_or(Error::Denied)?;
                let data = state
                    .verify(&rp, &proof, &record.handle, &key.data.0)
                    .ok_or(Error::Denied)?;
                issue(
                    record.revision,
                    Some(engine::account::LoginKey::Embedded(key.id.0, data)),
                )
            }
            (Task::Upload(size), Reply::Ready) => Ok(Step::Transfer(Box::new(
                crate::application::transfer::Plan::Upload(size),
            ))),
            (Task::Download(pin, node), Reply::Asset(asset)) => Ok(Step::Transfer(Box::new(
                crate::application::transfer::Plan::Download(
                    asset.0.unredacted.size_bytes,
                    pin,
                    node,
                ),
            ))),
            (Task::Certificate(hostname), Reply::CertificateData(data, now)) => Ok(Step::Reply(
                Reply::Certificate(certificate::check(&data.0, &hostname, now)),
            )),
            _ => unreachable!("private reply must match its exchange step"),
        }
    }

    pub(super) fn resume(&self, waiting: Waiting, message: crate::Continuation) -> Result<Step> {
        use crate::Continuation::*;
        match (waiting, message) {
            (Waiting::Enroll(mut data, state), Registration(proof)) => {
                let rp = self.rp()?;
                data.key = Some(state.verify(&rp, &proof).ok_or(Error::Denied)?);
                Ok(Step::Call(
                    Request::Access(crate::access::Access::Enroll(*data)),
                    None,
                ))
            }
            (Waiting::Login(state), Assertion(proof)) => Ok(Step::Call(
                Request::PasskeyRecord(proof.get_credential_id().to_vec()),
                Some(Task::Verify(Box::new((state, *proof)))),
            )),
            (Waiting::Register(revision, state), Registration(proof)) => {
                let rp = self.rp()?;
                let (key, data) = state.verify(&rp, &proof).ok_or(Error::Denied)?;
                Ok(Step::Call(
                    Request::Change(Change::Register(revision, key, data)),
                    None,
                ))
            }
            _ => Err(Error::Invalid("unexpected continuation")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_git_source_uses_the_requested_branch() -> Result<()> {
        let catalog = Arc::new(git::PublicCatalog::default());
        let url = "https://github.com/org/saved";
        catalog.publish(
            url.into(),
            git::Snapshot {
                default_branch: "main".into(),
                branches: [("main".into(), vec![]), ("preview".into(), vec![])].into(),
            },
        );
        let services = Services {
            git: catalog,
            ..Default::default()
        };
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        let executor = Executor::new(
            runtime.handle().clone(),
            services.expensive_limit,
            services.provider_limit,
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let dispatch = Dispatch {
            source: None,
            services: &services,
            executor: &executor,
            inbox: &tx,
            connection: ConnectionId {
                application: 0,
                id: 1,
            },
            tenant: [1; 32],
            id: RequestId(22),
        };
        let source = ContainerSource::NixImageBuild(datamodel::entities::core::NixImageBuild {
            repo: datamodel::entities::core::NonEmptyString(url.into()),
            flake: String::new(),
            target: Some(datamodel::entities::core::NixTarget("web".into())),
            version: None,
        });
        let step = dispatch.start(
            Task::Versions(Some("preview".into())),
            Reply::Source(source, None),
        )?;
        assert!(rx.try_recv().is_err());
        let Step::Reply(Reply::Versions(Versions::Repository {
            branches,
            selected_branch,
            ..
        })) = step
        else {
            panic!()
        };
        assert_eq!(branches, ["main", "preview"]);
        assert_eq!(selected_branch, "preview");
        Ok(())
    }
}

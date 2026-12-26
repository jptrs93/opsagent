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
use engine::{Error, Result, account::Revision};
use std::sync::{Arc, mpsc::Sender};

/// What the application keeps while an engine call is in flight.
#[derive(Debug)]
pub(super) enum Task {
    Archive(crate::archive::Action),
    Node(crate::node::Action),
    Cluster(crate::enrollment::Action),
    RootRecovery,
    RecoveryCopies,
    RotateClusterCa,
    Git(git::Check),
    Image(registry::Check),
    Versions(Option<String>),
    Releases(String),
    KeyLogin,
    RootAdmins,
    KeyVerified,
    Methods,
    Login,
    Verify(Box<(passkey::Login, passkey::PublicKeyCredential)>),
    Issue(Credential),
    Download(datamodel::entities::core::AssetRef, Option<u64>),
    Upload(u64),
    Certificate(String),
}

/// A challenge lives only on the connection and request that issued it.
/// Resuming consumes the waiting state even on refusal.
#[derive(Debug)]
pub(super) struct Challenge {
    public: datamodel::protocols::KeyChallenge,
    started: std::time::Instant,
}

impl Challenge {
    fn new(tenant: TenantId) -> Result<Self> {
        let mut challenge = [0; 32];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut challenge)
            .map_err(|_| Error::Unavailable)?;
        Ok(Self {
            public: datamodel::protocols::KeyChallenge { tenant, challenge },
            started: std::time::Instant::now(),
        })
    }
    fn consume(self) -> Result<datamodel::protocols::KeyChallenge> {
        if self.started.elapsed() >= std::time::Duration::from_secs(300) {
            return Err(Error::Denied);
        }
        Ok(self.public)
    }
}

fn verify_key_login(
    challenge: &datamodel::protocols::KeyChallenge,
    proof: &datamodel::protocols::KeyAssertion,
) -> Result<()> {
    use datamodel::authority::{login_digest, login_input};
    use ring::signature::{ECDSA_P256_SHA256_FIXED, ED25519, UnparsedPublicKey};
    let public = proof.public_key.as_slice();
    match public {
        key if key.len() == 32 => UnparsedPublicKey::new(&ED25519, key).verify(
            &login_digest(challenge, &proof.username, key),
            &proof.signature,
        ),
        // ring hashes the message internally for ES256.
        [4, ..] if public.len() == 65 => UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, public)
            .verify(
                &login_input(challenge, &proof.username, public),
                &proof.signature,
            ),
        _ => return Err(Error::Denied),
    }
    .map_err(|_| Error::Denied)
}

#[cfg(test)]
#[test]
fn native_p256_login_uses_the_same_digest_as_ed25519() {
    use ring::{
        rand::SystemRandom,
        signature::{ECDSA_P256_SHA256_FIXED_SIGNING as ALG, EcdsaKeyPair, KeyPair},
    };
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ALG, &rng).unwrap();
    let key = EcdsaKeyPair::from_pkcs8(&ALG, pkcs8.as_ref(), &rng).unwrap();
    let mut challenge = datamodel::protocols::KeyChallenge {
        tenant: [1; 32],
        challenge: [2; 32],
    };
    let public = key.public_key().as_ref();
    let input = datamodel::authority::login_input(&challenge, "alice", public);
    let proof = datamodel::protocols::KeyAssertion {
        username: "alice".into(),
        public_key: public.to_vec(),
        signature: key.sign(&rng, &input).unwrap().as_ref().to_vec(),
    };
    verify_key_login(&challenge, &proof).unwrap();
    challenge.tenant[0] ^= 1;
    assert!(verify_key_login(&challenge, &proof).is_err());
}

/// Only these phases accept a continuation from the client.
#[derive(Debug)]
pub(super) enum Waiting {
    Login(passkey::Login),
    KeyLogin(Challenge),
    RootAdmins(Challenge),
    RootRecovery(Challenge),
    RecoveryCopies(Challenge),
    Ca,
}

#[derive(Debug)]
pub(super) enum Step {
    Reply(Reply),
    Call(Request, Option<Task>),
    Wait(Reply, Box<Waiting>),
    Transfer(Box<crate::application::transfer::Plan>),
    Submitted,
}

fn issue(revision: Revision, key: u64, operation: u32) -> Result<Step> {
    let (handle, credential) = session::mint()?;
    Ok(Step::Call(
        Request::Issue {
            revision,
            handle,
            hash: credential.digest(),
            key,
            operation,
        },
        Some(Task::Issue(credential)),
    ))
}

fn found(result: Response, versions: bool) -> Result<Step> {
    let result = result.map_err(|e| match e {
        remote::Error::RateLimited => Error::Busy,
        remote::Error::Invalid => Error::Request("invalid source selection"),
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
            (Task::RotateClusterCa, Reply::CaStarted(offer)) => {
                Ok(Step::Wait(Reply::CaOffer(*offer), Box::new(Waiting::Ca)))
            }
            (Task::Archive(action), reply) => action.start(self, reply),
            (Task::Node(action), reply) => action.start(reply),
            (Task::Cluster(action), reply) => action.start(reply, self.source),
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
                    local_ca_available,
                    ..
                },
            ) => Ok(Step::Reply(Reply::Methods {
                admin,
                passkey_enabled: self.services.passkeys.contains_key(&tenant),
                local_ca_available,
            })),
            (
                task @ (Task::KeyLogin
                | Task::RootAdmins
                | Task::RootRecovery
                | Task::RecoveryCopies),
                Reply::Done,
            ) => {
                let challenge = Challenge::new(tenant)?;
                let reply = Reply::KeyChallenge(challenge.public.clone());
                let next = match task {
                    Task::KeyLogin => Waiting::KeyLogin(challenge),
                    Task::RootRecovery => Waiting::RootRecovery(challenge),
                    Task::RecoveryCopies => Waiting::RecoveryCopies(challenge),
                    _ => Waiting::RootAdmins(challenge),
                };
                Ok(Step::Wait(reply, Box::new(next)))
            }
            (Task::KeyVerified, Reply::LoginRecord(record)) => {
                let key = record.key;
                issue(
                    record.revision,
                    key.id,
                    datamodel::operation_id::client::KEY_LOGIN,
                )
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
            (Task::Verify(pair), Reply::LoginRecord(record)) => {
                let rp = self.rp()?;
                let (state, proof) = *pair;
                let key = record.key;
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
                };
                policy.verify_login(
                    &key,
                    challenge,
                    proof.response.signature.to_vec(),
                    datamodel::authority::WebAuthnAssertion {
                        authenticator_data: proof
                            .response
                            .authenticator_data
                            .as_slice()
                            .try_into()
                            .map_err(|_| Error::Denied)?,
                        client_data_json: proof.response.client_data_json.to_vec(),
                    },
                )?;
                issue(
                    record.revision,
                    key.id,
                    datamodel::operation_id::client::PASSKEY_LOGIN,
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
            (Waiting::Ca, CommitCa(submission)) => Ok(Step::Call(
                Request::Root(crate::root::Call::CommitCa(submission)),
                None,
            )),
            (Waiting::KeyLogin(challenge), KeyAssertion(proof)) => {
                verify_key_login(&challenge.consume()?, &proof)?;
                Ok(Step::Call(
                    Request::KeyRecord(proof.username, proof.public_key),
                    Some(Task::KeyVerified),
                ))
            }
            (Waiting::RootRecovery(challenge), RecoveryProof(proof)) => Ok(Step::Call(
                Request::Root(crate::root::Call::Inventory(challenge.consume()?, proof)),
                None,
            )),
            (Waiting::RootAdmins(challenge), RootSignature(proof)) => Ok(Step::Call(
                Request::Root(crate::root::Call::List(challenge.consume()?, proof)),
                None,
            )),
            (Waiting::RecoveryCopies(challenge), CopiesProof(request)) => Ok(Step::Call(
                Request::Root(crate::root::Call::Copies(challenge.consume()?, request)),
                None,
            )),
            (Waiting::Login(state), Assertion(proof)) => Ok(Step::Call(
                Request::PasskeyRecord(proof.get_credential_id().to_vec()),
                Some(Task::Verify(Box::new((state, *proof)))),
            )),
            _ => Err(Error::Request("unexpected continuation")),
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

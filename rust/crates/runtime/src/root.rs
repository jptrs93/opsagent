//! The blocking pool checks the code against the public root. The writer
//! rechecks revocation. Only offline restore opens recovery material.
use crate::{
    Credential, Host, Identity, Reply, Request,
    services::{Step, Task},
    session,
};
use auth::vault::Master;
use blocklog::TenantId;
use datamodel::{
    entities::core::*,
    operation_id::{INTERNAL, client},
    protocols::{CustodyKeyContext, PreparedRoot},
};
use engine::{Engine, Error, Result, root::Target};
use std::sync::Arc;

/// Publish the vault's availability and key policy without disclosing the
/// wrapped master, the passphrase verifier or any root record.
pub(super) fn status(
    engine: &Engine,
    host: &impl Host,
    tenant: TenantId,
) -> Result<datamodel::wire::SecretsStatus> {
    let keys = &engine.indexes().laws.access.root_keys;
    let mut rotation_due = false;
    for &id in keys {
        rotation_due |= engine.verify_root(id)?;
    }
    Ok(datamodel::wire::SecretsStatus {
        unlocked: host.vault(tenant).is_some_and(|v| v.current().is_some()),
        root_key_configured: !keys.is_empty(),
        root_key_rotation_due: rotation_due,
    })
}

#[derive(Debug)]
pub(super) enum Action {
    List(Credential),
    Unlock(Credential),
    Create {
        proof: Credential,
        name: String,
        password: Option<Credential>,
    },
    Recover {
        proof: Credential,
        user: u64,
        password: Option<Credential>,
    },
    Rotate,
}

#[derive(Debug)]
pub enum Call {
    Records,
    PrepareRotation,
    List(u64),
    Unlock(u64),
    Login {
        key: u64,
        target: Target,
        password: Option<Credential>,
        handle: String,
        hash: [u8; 32],
    },
    Rotate {
        expected: Vec<u64>,
        replacement: PreparedRoot,
    },
}

impl Call {
    pub fn operation_id(&self) -> u32 {
        match self {
            Self::Records => INTERNAL | 13,
            Self::PrepareRotation => INTERNAL | 14,
            Self::List(_) => client::ROOT_ADMINS,
            Self::Unlock(..) => client::UNLOCK_SECRETS,
            Self::Login {
                target: Target::Create { .. },
                ..
            } => client::CREATE_ROOT_ADMIN,
            Self::Login {
                target: Target::Recover(_),
                ..
            } => client::RECOVER_ROOT_ADMIN,
            Self::Rotate { .. } => client::ROTATE_ROOT_KEY,
        }
    }
    pub(super) fn execute(
        self,
        engine: &mut Engine,
        now: i64,
        binding: Option<Identity>,
        tenant: TenantId,
        host: &impl Host,
    ) -> Result<Reply> {
        match self {
            Self::Records => Ok(Reply::RootRecords(engine.root_records()?)),
            Self::PrepareRotation => {
                let session = binding.ok_or(Error::Denied)?;
                engine.authorize_rotation(session.caller, now)?;
                let ids = engine
                    .indexes()
                    .laws
                    .access
                    .root_keys
                    .iter()
                    .copied()
                    .collect();
                let master = host
                    .vault(tenant)
                    .and_then(|v| v.current())
                    .ok_or(Error::Unavailable)?;
                let keys = engine.records::<CustodialKey>()?;
                let mut epochs = vec![];
                let local = engine.assignment(engine.leader())?;
                for k in keys.into_iter().filter(|k| k.public_key().is_some()) {
                    let pair = match &local {
                        Some(a) => engine.custody_pair(k.id, a.id)?,
                        None => None,
                    };
                    epochs.push((
                        CustodyKeyContext {
                            cluster: tenant,
                            suite: master.suite,
                            key: k,
                        },
                        pair,
                    ));
                }
                Ok(Reply::Rotation(Rotation {
                    ids,
                    master,
                    tenant,
                    epochs,
                }))
            }
            Self::List(id) => engine.root_admins(id).map(Reply::RootAdmins),
            Self::Unlock(id) => {
                let rotation_due = engine.verify_root(id)?;
                // Self-hosted startup has already opened both machine slots.
                // A missing machine key needs an offline restore.
                host.vault(tenant)
                    .and_then(|v| v.current())
                    .ok_or(Error::Unavailable)?;
                Ok(Reply::Unlocked { rotation_due })
            }
            Self::Login {
                key,
                target,
                password,
                handle,
                hash,
            } => {
                if binding.is_some() {
                    return Err(Error::Denied);
                }
                let password = password.map(|v| String::from_utf8(v.0.clone()).unwrap());
                engine
                    .root_login(now, key, target, password, handle, hash)
                    .map(Reply::Authenticated)
            }
            Self::Rotate {
                expected,
                replacement,
            } => {
                let session = binding.ok_or(Error::Denied)?;
                engine.rotate_root(now, session.caller, &expected, replacement)?;
                Ok(Reply::Done)
            }
        }
    }
}

#[derive(Debug)]
pub struct Rotation {
    ids: Vec<u64>,
    master: Arc<Master>,
    tenant: TenantId,
    epochs: Vec<(CustodyKeyContext, Option<CustodianPair>)>,
}
fn verify(keys: &[RootKey], code: Credential) -> Result<u64> {
    keys.iter()
        .find(|r| Master::verifies(r, &code))
        .map(|r| r.id)
        .ok_or(Error::Denied)
}

fn login(key: u64, target: Target, password: Option<Credential>) -> Result<Step> {
    let password = password
        .map(|p| {
            if p.0.len() < 8 {
                return Err(Error::Request("password too short"));
            }
            auth::password::hash(&p.0)
                .map(|h| Credential(h.into_bytes()))
                .map_err(|_| Error::Unavailable)
        })
        .transpose()?;
    let (handle, credential) = session::mint()?;
    Ok(Step::Call(
        Request::Root(Call::Login {
            key,
            target,
            password,
            handle,
            hash: credential.digest(),
        }),
        Some(Task::Issue(credential)),
    ))
}

pub(super) fn prove(action: Action, keys: Vec<RootKey>) -> Result<Step> {
    let request = match action {
        Action::List(code) => Call::List(verify(&keys, code)?),
        Action::Unlock(code) => Call::Unlock(verify(&keys, code)?),
        Action::Create {
            proof,
            name,
            password,
        } => {
            let key = verify(&keys, proof)?;
            let handle = Credential::generate().map_err(|_| Error::Unavailable)?.0[..16].to_vec();
            return login(key, Target::Create { name, handle }, password);
        }
        Action::Recover {
            proof,
            user,
            password,
        } => return login(verify(&keys, proof)?, Target::Recover(user), password),
        Action::Rotate => unreachable!(),
    };
    Ok(Step::Call(Request::Root(request), None))
}

pub(super) fn rotate(rotation: Rotation) -> Result<Step> {
    let Rotation {
        ids: expected,
        master,
        tenant,
        epochs,
    } = rotation;
    let (mut replacement, code) = master
        .wrap(tenant, expected.last().copied().unwrap_or(0) + 1)
        .ok_or(Error::Unavailable)?;
    for (key, pair) in epochs {
        replacement.custody.push(
            master
                .recovery(&replacement.root, &key, pair.as_ref())
                .ok_or(Error::Unavailable)?,
        );
    }
    Ok(Step::Call(
        Request::Root(Call::Rotate {
            expected,
            replacement,
        }),
        Some(Task::Rotated(code)),
    ))
}

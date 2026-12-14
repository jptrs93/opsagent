//! Root proofs never bind a normal session directly. A worker opens the
//! wrapped key and the writer rechecks its identity before acting.
use crate::{
    Credential, Host, Identity, Reply, Request,
    services::{Step, Task},
    session,
};
use auth::vault::Master;
use blocklog::TenantId;
use datamodel::{
    entities::core::RootKey,
    operation_id::{INTERNAL, client},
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
    Unlock(u64, Master),
    Login {
        key: u64,
        target: Target,
        password: Option<Credential>,
        handle: String,
        hash: [u8; 32],
    },
    Rotate {
        expected: Vec<u64>,
        replacement: RootKey,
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
                Ok(Reply::Rotation(ids, master))
            }
            Self::List(id) => engine.root_admins(id).map(Reply::RootAdmins),
            Self::Unlock(id, master) => {
                let rotation_due = engine.verify_root(id)?;
                host.vault(tenant).ok_or(Error::Unavailable)?.unlock(master);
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

fn open(keys: &[RootKey], code: Credential) -> Result<(u64, Master)> {
    keys.iter()
        .find_map(|r| Master::recover(r, &code).map(|m| (r.id, m)))
        .ok_or(Error::Denied)
}

fn login(key: u64, target: Target, password: Option<Credential>) -> Result<Step> {
    let password = password
        .map(|p| {
            if p.0.len() < 8 {
                return Err(Error::Invalid("password too short"));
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
        Action::List(code) => Call::List(open(&keys, code)?.0),
        Action::Unlock(code) => {
            let (id, key) = open(&keys, code)?;
            Call::Unlock(id, key)
        }
        Action::Create {
            proof,
            name,
            password,
        } => {
            let key = open(&keys, proof)?.0;
            let handle = Credential::generate().map_err(|_| Error::Unavailable)?.0[..16].to_vec();
            return login(key, Target::Create { name, handle }, password);
        }
        Action::Recover {
            proof,
            user,
            password,
        } => return login(open(&keys, proof)?.0, Target::Recover(user), password),
        Action::Rotate => unreachable!(),
    };
    Ok(Step::Call(Request::Root(request), None))
}

pub(super) fn rotate(expected: Vec<u64>, master: Arc<Master>) -> Result<Step> {
    let (replacement, code) = master.wrap().ok_or(Error::Unavailable)?;
    Ok(Step::Call(
        Request::Root(Call::Rotate {
            expected,
            replacement,
        }),
        Some(Task::Rotated(code)),
    ))
}

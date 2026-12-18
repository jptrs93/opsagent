//! A single browser tunnel owns credentials, the live viewer and pending
//! exchanges. JS supplies rendering and the WebAuthn user interaction.
mod model;
mod signing;
mod transfer;
mod view;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use client::{Client, Error, msg, payload as p, viewer::Viewer};
use datamodel::{
    operations::{EntityType, Mutation},
    wire::BlockFrame,
};
use js_sys::{Array, Date, Function, Promise};
use model::{Model, bad, get, pair, read, set};
use std::{cell::RefCell, sync::Arc};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

type Result<T> = std::result::Result<T, JsValue>;

fn failure(e: Error) -> JsValue {
    let error = bad(&e.to_string());
    match e {
        Error::Refused(f) => {
            set(&error, "reason", (f.reason as u32).js());
            if !f.detail.is_empty() {
                set(&error, "message", f.detail.js());
            }
        }
        Error::Rejected(e) => set(&error, "refusal", e.js()),
        Error::Disconnected => set(&error, "disconnected", true.into()),
        _ => {}
    }
    error
}

// An opaque credential is sufficient for a fresh connection. Always
// obtain identity, privileges and expiry again from the primary.
const CREDENTIAL: &str = "opendeploy.session";
fn storage() -> Result<web_sys::Storage> {
    web_sys::window()
        .unwrap()
        .local_storage()?
        .ok_or_else(|| bad("Browser storage is unavailable"))
}

#[wasm_bindgen]
pub fn signed_out() -> Result<()> {
    signing::clear();
    storage()?.remove_item(CREDENTIAL)
}

#[wasm_bindgen]
pub fn has_session() -> Result<bool> {
    Ok(storage()?.get_item(CREDENTIAL)?.is_some())
}

#[wasm_bindgen]
pub struct Browser {
    client: Client,
    session: RefCell<Option<p::SessionInfo>>,
    keyed: RefCell<bool>,
    verified: RefCell<bool>,
    viewer: RefCell<Viewer>,
}

#[wasm_bindgen]
pub async fn connect(url: String, on_close: Function) -> Result<Browser> {
    let (client, pump) = client::websocket::connect(&url)
        .await
        .map_err(|_| bad("Could not connect to the primary"))?;
    spawn_local(async move {
        let _ = pump.await;
        let _ = on_close.call0(&JsValue::UNDEFINED);
    });
    Ok(Browser {
        client,
        session: RefCell::default(),
        keyed: RefCell::default(),
        verified: RefCell::default(),
        viewer: RefCell::default(),
    })
}

fn mutation(v: JsValue) -> Result<Mutation> {
    let header = get(&v, "header");
    let version = read(&get(&header, "version"))?;
    let entity = || read(&get(&get(&v, "body"), "payload"));
    Ok(match u32::read(&get(&header, "kind"))? {
        1 => Mutation::Create(entity()?),
        2 => Mutation::Update {
            entity: entity()?,
            version,
        },
        3 => Mutation::Delete {
            entity_type: read(&get(&header, "entityType"))?,
            id: read(&get(&header, "entityId"))?,
            version,
        },
        4 => Mutation::Clone {
            entity: entity()?,
            source_id: read(&get(&header, "sourceId"))?,
        },
        _ => return Err(bad("Invalid change")),
    })
}

fn change<T: Model>(path: &[u64], leaf: &T) -> JsValue {
    let item = pair("path", path.iter().map(Model::js).collect::<Array>().into());
    set(&item, "leaf", pair("value", leaf.js()));
    item
}

impl Browser {
    async fn signed_in(&self, result: p::SignedIn) -> Result<JsValue> {
        let account = self.client.account().await.map_err(failure)?;
        // A recovery revokes the passkeys of a user. With none active the
        // next one is registered by the session, as a first passkey is.
        let keyed = account.signing.as_ref().is_some_and(|c| {
            use datamodel::entities::core::UserKeyMaterial::WebAuthnKey;
            c.credentials
                .iter()
                .any(|k| k.revoked_at.is_none() && matches!(k.material, WebAuthnKey(_)))
        });
        self.keyed.replace(keyed);
        // A cluster that trusts its primary keeps the links the primary
        // makes and the password of a user who also holds a passkey.
        let verified = account.signing.as_ref().is_some_and(|c| {
            c.write_trust == datamodel::entities::core::WriteTrust::VerifiedWrites
        });
        self.verified.replace(verified);
        let info = account.js();
        set(&info, "signedWrites", verified.into());
        set(
            &info,
            "expiry",
            Date::new(&result.session.expires_at.js()).into(),
        );
        set(&info, "sessionId", result.session.session_id.js());
        storage()?.set_item(
            CREDENTIAL,
            &URL_SAFE_NO_PAD.encode(&result.credential.secret),
        )?;
        self.session.replace(Some(result.session));
        Ok(info)
    }

    fn received(&self, frame: BlockFrame) -> Result<JsValue> {
        let out = frame.js();
        self.viewer
            .borrow_mut()
            .receipt(frame)
            .map_err(|e| failure(e.into()))?;
        Ok(out)
    }

    async fn write(
        &self,
        operation: &str,
        changes: JsValue,
        assertion: &Function,
    ) -> Result<JsValue> {
        let mutations = Array::from(&changes)
            .iter()
            .map(mutation)
            .collect::<Result<Vec<_>>>()?;
        let write = self
            .session
            .borrow()
            .as_ref()
            .ok_or_else(|| bad("Please sign in"))?
            .write(Date::now() as i64, mutations);
        self.send(operation, write, assertion).await
    }
}

#[wasm_bindgen]
impl Browser {
    pub fn close(&self) {
        self.client.close();
        self.session.replace(None);
        self.viewer.replace(Viewer::default());
    }

    pub fn edit(&self, kind: u32, id: f64) -> Result<JsValue> {
        let kind = EntityType::read(&kind.js())?;
        let viewer = self.viewer.borrow();
        Ok(match viewer.edit_leaf(kind, id as u64) {
            Some((_, path, value)) => change(path, value),
            None => JsValue::UNDEFINED,
        })
    }

    pub async fn follow(&self, publish: Function) -> Result<()> {
        use msg::SubscribeState as State;
        let mut stream = self.client.subscribe_state().map_err(failure)?;
        loop {
            let event = stream.next().await.map_err(failure)?;
            let view = {
                let mut viewer = self.viewer.borrow_mut();
                let refresh = match event {
                    State::Sidecars(v) | State::Update(v) => {
                        let refresh = view::Refresh::update(&viewer, &v);
                        viewer
                            .apply(Arc::unwrap_or_clone(v))
                            .map_err(|e| failure(e.into()))?;
                        refresh
                    }
                    State::Snapshot(v) => {
                        viewer
                            .apply_block(Arc::unwrap_or_clone(v))
                            .map_err(|e| failure(e.into()))?;
                        view::Refresh::snapshot()
                    }
                    State::Stopped(_) => return Ok(()),
                    State::Refused(e) => return Err(failure(e.into())),
                    _ => unreachable!(),
                };
                refresh.render(&viewer)
            };
            publish.call1(&JsValue::UNDEFINED, &view)?;
        }
    }

    /// One operation per call, including all turns of a passkey exchange.
    pub async fn request(
        &self,
        operation: String,
        input: JsValue,
        interact: Function,
        assertion: Function,
    ) -> Result<JsValue> {
        let c = &self.client;
        macro_rules! query {
            ($method:ident) => {
                c.$method().await.map_err(failure)?.js()
            };
            ($method:ident, $arg:expr) => {
                c.$method($arg).await.map_err(failure)?.js()
            };
        }
        macro_rules! ceremony {
            ($exchange:expr,$kind:ident,$complete:ident) => {{
                use msg::$kind as Step;
                let mut exchange = $exchange.map_err(failure)?;
                loop {
                    match exchange.next().await.map_err(failure)? {
                        Step::$complete(value) => break value,
                        Step::Challenge(challenge) => {
                            let promise = interact.call1(&JsValue::UNDEFINED, &challenge.js())?;
                            let proof = JsFuture::from(Promise::resolve(&promise)).await?;
                            if operation == "passkeyLogin" {
                                signing::remember_passkey(&read::<Vec<u8>>(&get(
                                    &proof,
                                    "credentialId",
                                ))?)?;
                            }
                            exchange.send(Step::Proof(read(&proof)?)).map_err(failure)?;
                        }
                        Step::Refused(e) => return Err(failure(e.into())),
                        _ => unreachable!(),
                    }
                }
            }};
        }
        Ok(match operation.as_str() {
            "authMethods" => query!(auth_methods),
            "resumeSession" => {
                let credential = p::Credential {
                    secret: URL_SAFE_NO_PAD
                        .decode(
                            storage()?
                                .get_item(CREDENTIAL)?
                                .ok_or_else(|| bad("Session expired"))?,
                        )
                        .map_err(|_| bad("Invalid session"))?,
                };
                let session = c
                    .resume_session(credential.clone())
                    .await
                    .map_err(failure)?;
                self.signed_in(p::SignedIn {
                    session,
                    credential,
                })
                .await?
            }
            "passwordLogin" => {
                self.signed_in(c.password_login(read(&input)?).await.map_err(failure)?)
                    .await?
            }
            "admitAdmin" => {
                self.admit_admin(input, &interact).await?;
                JsValue::UNDEFINED
            }
            "rootAdmins" => query!(root_admins, read(&input)?),
            "createRootAdmin" => {
                self.signed_in(c.create_root_admin(read(&input)?).await.map_err(failure)?)
                    .await?
            }
            "recoverRootAdmin" => {
                self.signed_in(c.recover_root_admin(read(&input)?).await.map_err(failure)?)
                    .await?
            }
            "rotateRootKey" => query!(rotate_root_key),
            "passkeyLogin" => {
                self.signed_in(ceremony!(c.passkey_login(), PasskeyLogin, Authenticated))
                    .await?
            }
            "passkeyRegister" if *self.keyed.borrow() => {
                self.register(&interact, &assertion).await?;
                JsValue::UNDEFINED
            }
            "passkeyRegister" => ceremony!(c.passkey_register(), PasskeyRegister, Registered).js(),
            "acceptInvite" => ceremony!(
                c.accept_invite(read(&input)?),
                AcceptInvite,
                PendingApproval
            )
            .js(),
            "redeemRecovery" => ceremony!(
                c.redeem_recovery(read(&input)?),
                RedeemRecovery,
                PendingApproval
            )
            .js(),
            "account" => {
                let mut a = c.account().await.map_err(failure)?;
                if let Some(ctx) = a.signing.take() {
                    for k in ctx.credentials {
                        if k.revoked_at.is_none()
                            && let datamodel::entities::core::UserKeyMaterial::WebAuthnKey(m) =
                                k.material
                        {
                            a.passkeys.push(p::AccountPasskey {
                                id: m.credential_id.0,
                                label: format!("User key {}", k.id),
                                created_at: 0,
                                last_used_at: None,
                            });
                        }
                    }
                }
                a.js()
            }
            "renameAccount" if *self.keyed.borrow() => {
                self.rename(read(&input)?, &assertion).await?
            }
            "renameAccount" => {
                self.received(c.rename_account(read(&input)?).await.map_err(failure)?)?
            }
            "changePassword" => query!(change_password, read(&input)?),
            "deletePasskey" if *self.keyed.borrow() => {
                self.remove_key(read(&input)?, &assertion).await?;
                JsValue::UNDEFINED
            }
            "deletePasskey" => query!(delete_passkey, read(&input)?),
            "revokeSession" => {
                self.revoke(read(&input)?, &assertion).await?;
                JsValue::UNDEFINED
            }
            "revokeAgentSession" => {
                self.revoke_agent(read(&input)?, &assertion).await?;
                JsValue::UNDEFINED
            }
            "copyNodeLink" => self.copy_node_link(input, &assertion).await?,
            "copySignedLink" => self.copy_link(input, &assertion).await?,
            "signedLinkInfo" => self.signed_link(input, false, &interact).await?,
            "redeemSignedLink" => self.signed_link(input, true, &interact).await?,
            "createInvite" | "createRecovery" if *self.verified.borrow() => {
                self.issue_link(input, operation == "createRecovery", &assertion)
                    .await?
            }
            "createInvite" => query!(create_invite, read(&input)?),
            "createRecovery" => query!(create_recovery, read(&input)?),
            "linkInfo" => query!(link_info, read(&input)?),
            "deploymentHistory" => query!(deployment_history, read(&input)?),
            "recentlyDeleted" => query!(recently_deleted, read(&input)?),
            "deploymentVersions" => query!(deployment_versions, read(&input)?),
            "resetNixStore" => {
                self.received(c.reset_nix_store(read(&input)?).await.map_err(failure)?)?
            }
            "validateRepository" => query!(validate_repository, read(&input)?),
            "releases" => query!(releases, read(&input)?),
            "archiveStatus" => query!(archive_status),
            "deploymentLogs" => {
                let mut query: p::LogQuery = read(&input)?;
                query.accept_compression = Some(p::Compression::Gzip);
                query!(deployment_logs, query)
            }
            "runReport" => query!(run_report, read(&input)?),
            "metrics" => query!(metrics, read(&input)?),
            "overviewMetrics" => {
                let targets = self.viewer.borrow().metric_targets();
                query!(overview_metrics, targets)
            }
            "prepareOutput" => {
                use msg::PrepareOutput as Step;
                let mut exchange = c.prepare_output(read(&input)?).map_err(failure)?;
                loop {
                    match exchange.next().await.map_err(failure)? {
                        Step::Chunk(bytes) => {
                            interact.call1(
                                &JsValue::UNDEFINED,
                                &js_sys::Uint8Array::from(&bytes[..]),
                            )?;
                        }
                        Step::Finished(_) => break JsValue::UNDEFINED,
                        Step::Failed(e) => return Err(failure(e.into())),
                        _ => unreachable!(),
                    }
                }
            }
            "generateSecret" => {
                let session = self
                    .session
                    .borrow()
                    .clone()
                    .ok_or_else(|| bad("Please sign in"))?;
                let write = Client::generated_value(&session, Date::now() as i64, read(&input)?)
                    .map_err(failure)?;
                self.send("secretValue", write, &assertion).await?
            }
            "revealSecret" => query!(reveal_secret, read(&input)?),
            "checkCertificate" => query!(check_certificate, read(&input)?),
            "unlockSecrets" => query!(unlock_secrets, read(&input)?),
            "clusterCaFingerprint" => query!(cluster_ca_fingerprint),
            "uploadAsset" => transfer::upload(c, input).await?,
            "downloadAsset" => transfer::download(c, read(&input)?).await?,
            _ => self.write(&operation, input, &assertion).await?,
        })
    }
}

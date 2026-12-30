//! A single browser tunnel owns credentials, the live viewer and pending
//! exchanges. JS supplies rendering and the WebAuthn user interaction.
mod model;
mod signing;
mod transfer;
mod view;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use client::{Client, Error, msg, payload as p, viewer::Viewer};
use datamodel::{
    custody::Scope,
    operations::{EntityType, Mutation},
    wire::BlockFrame,
};
use js_sys::{Array, Date, Function, Promise};
use model::{Model, bad, get, pair, read, set};
use std::{cell::RefCell, sync::Arc};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use zeroize::Zeroizing;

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
pub fn node_fingerprint(signing_key: JsValue) -> Result<String> {
    Ok(read::<datamodel::entities::core::NodeSigningKey>(&signing_key)?.fingerprint())
}

#[wasm_bindgen]
pub struct Browser {
    client: Client,
    session: RefCell<Option<p::SessionInfo>>,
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
    fn space_secret(&self, pin: &datamodel::entities::core::SecretRef) -> Result<bool> {
        let viewer = self.viewer.borrow();
        let kind = EntityType::Secret;
        let value = viewer
            .version(kind, pin.secret_id, pin.version.0)
            .or_else(|| viewer.edit_base(kind, pin.secret_id).map(|(_, v)| v));
        match value {
            Some(datamodel::wire::CoreStateLeafValue::SecretWrapper(v)) => {
                Ok(v.value.unredacted.space_id.is_some())
            }
            _ => Err(bad("The secret is no longer visible")),
        }
    }

    async fn signed_in(&self, result: p::SignedIn) -> Result<JsValue> {
        let control = self
            .client
            .verified_control(result.session.cluster)
            .await
            .map_err(failure)?;
        if control.state.verification.value.write_trust != result.session.write_trust {
            return Err(bad(
                "The session trust mode differs from verified control history.",
            ));
        }
        let account = self.client.account().await.map_err(failure)?;
        if let Some(ctx) = &account.signing {
            if ctx.tenant != result.session.cluster || ctx.write_trust != result.session.write_trust
            {
                return Err(bad(
                    "Cluster identity or trust mode changed. Sign in again.",
                ));
            }
            let _ = signing::current(ctx, &result.session);
        } else {
            signing::clear();
        }
        let verified = result.session.write_trust == datamodel::control::WriteTrust::VerifiedWrites;
        let info = account.js();
        set(&info, "verifiedWrites", verified.into());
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
        value: Option<Zeroizing<Vec<u8>>>,
        assertion: &Function,
    ) -> Result<JsValue> {
        use datamodel::operation_id::client as op;
        let op = match operation {
            "entityWrites" => op::ENTITY_WRITES,
            "deploymentMove" => op::DEPLOYMENT_MOVE,
            "plainValueMove" => op::PLAIN_VALUE_MOVE,
            "assetMove" => op::ASSET_MOVE,
            "secretValue" => op::SECRET_VALUE,
            "secretMove" => op::SECRET_MOVE,
            "revokeLink" => op::REVOKE_LINK,
            "userApproval" => op::USER_APPROVAL,
            _ => return Err(bad("Unknown operation")),
        };
        let mutations = Array::from(&changes)
            .iter()
            .map(mutation)
            .collect::<Result<Vec<_>>>()?;
        let write = self
            .session
            .borrow()
            .as_ref()
            .ok_or_else(|| bad("Please sign in"))?
            .write(op, Date::now() as i64, mutations);
        self.send(write, value, assertion).await
    }
}

#[wasm_bindgen]
impl Browser {
    pub fn close(&self) {
        self.client.close();
        self.session.replace(None);
        self.viewer.replace(Viewer::default());
    }

    pub fn enrollment_signed(&self, node: JsValue) -> Result<bool> {
        let node: datamodel::entities::core::Node = read(&node)?;
        let session = self.session.borrow();
        let cluster = &session
            .as_ref()
            .ok_or_else(|| bad("Please sign in"))?
            .cluster;
        Ok(auth::node::verify_enrollment(cluster, &node.unredacted))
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
            "keyLogin" => self.signed_in(self.key_login(input).await?).await?,
            "rootAdmins" => self.root_admins(input).await?,
            "admitAdmin" | "recoverRootAdmin" => {
                self.admit_admin(input, &interact, operation == "recoverRootAdmin")
                    .await?
            }
            "controlStatus" => self.control_status().await?,
            "verifyControl" => self.verify_control(input).await?,
            "controlFileStatus" | "signControl" => {
                self.signer_file(input, operation == "signControl").await?
            }
            "submitControl" => self.submit_control(input).await?,
            "checkRecovery" => self.check_recovery(input).await?,
            "rotateRecipient" => self.rotate_recipient(input).await?,
            "rewrapRecovery" => self.rewrap_recovery(input).await?,
            "passkeyLogin" => {
                use msg::PasskeyLogin as Step;
                let mut exchange = c.passkey_login().map_err(failure)?;
                loop {
                    match exchange.next().await.map_err(failure)? {
                        Step::Authenticated(value) => break self.signed_in(value).await?,
                        Step::Challenge(challenge) => {
                            let promise = interact.call1(&JsValue::UNDEFINED, &challenge.js())?;
                            let proof = JsFuture::from(Promise::resolve(&promise)).await?;
                            exchange.send(Step::Proof(read(&proof)?)).map_err(failure)?;
                        }
                        Step::Refused(e) => return Err(failure(e.into())),
                        _ => unreachable!(),
                    }
                }
            }
            "registerKey" => {
                self.register(input, &interact, &assertion).await?;
                JsValue::UNDEFINED
            }
            "account" => signing::account_view(c.account().await.map_err(failure)?),
            "revokeUserKey" => {
                self.remove_key(read(&input)?, &assertion).await?;
                JsValue::UNDEFINED
            }
            "revokeSession" => self
                .revoke_session(p::SessionKind::User, read(&input)?)
                .await?
                .into(),
            "signingKeys" => self.signing_keys().await?,
            "revokeSigningKey" => {
                self.revoke_signing_key(
                    read(&get(&input, "id"))?,
                    read(&get(&input, "agent"))?,
                    &assertion,
                )
                .await?;
                JsValue::UNDEFINED
            }
            "copyAgentLink" => self.copy_agent_link(read(&input)?, &assertion).await?,
            "approveAgentSession" => self.approve_agent(read(&input)?, &assertion).await?,
            "revokeAgentSession" => self
                .revoke_session(p::SessionKind::Agent, read(&input)?)
                .await?
                .into(),
            "copyNodeLink" => self.copy_node_link(input, &assertion).await?,
            "copySignedLink" => self.copy_link(input, &assertion).await?,
            "signedLinkInfo" => self.signed_link(input, false, &interact).await?,
            "redeemSignedLink" => self.signed_link(input, true, &interact).await?,
            "createInvite" | "createRecovery" => {
                self.issue_link(input, operation == "createRecovery", &assertion)
                    .await?
            }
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
            "rotateCustodialKeys" => {
                use datamodel::operation_id::client::ROTATE_CUSTODIAL_KEYS;
                let session = self
                    .session
                    .borrow()
                    .clone()
                    .ok_or_else(|| bad("Please sign in"))?;
                let scope = match input.as_string().as_deref() {
                    Some("ingress") => Scope::Ingress,
                    Some("leader") => Scope::Leader,
                    _ => Scope::Space(read(&input)?),
                };
                let current = c.custodial_key(scope).await.map_err(failure)?;
                let next = current
                    .next_epoch()
                    .ok_or_else(|| bad("Cannot advance the custodial key epoch"))?;
                let write = session.write(
                    ROTATE_CUSTODIAL_KEYS,
                    Date::now() as i64,
                    vec![Mutation::Create(next.into())],
                );
                self.send(write, None, &assertion).await?
            }
            "generateSecret" => {
                let session = self
                    .session
                    .borrow()
                    .clone()
                    .ok_or_else(|| bad("Please sign in"))?;
                let (write, value) =
                    Client::generated_value(&session, Date::now() as i64, read(&input)?)
                        .map_err(failure)?;
                self.send(write, Some(value), &assertion).await?
            }
            "revealSecret" => {
                let signer = self.release_signer(&assertion).await?;
                c.reveal(read(&input)?, &signer, auth::custodian::signed_for_scope)
                    .await
                    .map_err(failure)?
                    .js()
            }
            "checkCertificate" => {
                let query: p::CertificateQuery = read(&input)?;
                if self.space_secret(&query.secret)? {
                    let signer = self.release_signer(&assertion).await?;
                    c.check_space_certificate(query, &signer, auth::custodian::signed_for_scope)
                        .await
                        .map_err(failure)?
                        .js()
                } else {
                    c.check_certificate_wire(query).await.map_err(failure)?.js()
                }
            }
            "uploadAsset" => transfer::upload(c, input).await?,
            "downloadAsset" => transfer::download(c, read(&input)?).await?,
            "secretValue" => {
                let value = Zeroizing::new(read(&get(&input, "value"))?);
                self.write(&operation, get(&input, "changes"), Some(value), &assertion)
                    .await?
            }
            _ => self.write(&operation, input, None, &assertion).await?,
        })
    }
}

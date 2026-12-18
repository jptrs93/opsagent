//! Only the read bearer and the id of the passkey of the last sign-in
//! are stored on disk. A reconnect in the same tab can reuse its private
//! signing key after checking the committed binding.
use super::*;
mod links;

async fn enrol_public_key(
    request: JsValue,
    interact: &Function,
) -> Result<datamodel::entities::core::WebAuthnKey> {
    set(&request, "exportPublicKey", JsValue::TRUE);
    let response = interact.call1(&JsValue::UNDEFINED, &request)?;
    let response = JsFuture::from(Promise::resolve(&response)).await?;
    Ok(datamodel::entities::core::WebAuthnKey {
        credential_id: NonEmptyBytes(read(&get(&response, "credentialId"))?),
        public_key: NonEmptyBytes(read(&get(&response, "publicKey"))?),
    })
}
use datamodel::{
    Record,
    authority::{WebAuthnAssertion, WriteProof},
    entities::core::{NonEmptyBytes, UserKeyMaterial, UserSigningKey},
    operation_id::client as op,
};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{Ed25519KeyPair, KeyPair},
};

enum Signer {
    UserKey,
    Session,
}

struct Key {
    tenant: [u8; 32],
    pair: Ed25519KeyPair,
}

thread_local! {
    static LOCAL: RefCell<Option<Key>>=const {RefCell::new(None)};
}

const PASSKEY: &str = "opendeploy.passkey";

pub fn remember_passkey(id: &[u8]) -> Result<()> {
    storage()?.set_item(PASSKEY, &URL_SAFE_NO_PAD.encode(id))
}
pub fn clear() {
    LOCAL.with(|v| v.take());
}

fn keyed_approval(operation: u32, w: &p::AuthoredWrite) -> Result<Option<(u64, [u8; 32])>> {
    use datamodel::entities::reported::{AgentSession, AgentSessionStatus};
    let [m] = w.mutations.as_slice() else {
        return Ok(None);
    };
    if operation != op::VIEWED_UPDATES || m.header.entity_type != EntityType::AgentSession as u32 {
        return Ok(None);
    }
    let row = AgentSession::decode(
        m.body
            .payload
            .as_deref()
            .ok_or_else(|| bad("Missing agent request"))?,
    )
    .map_err(|_| bad("Invalid agent request"))?
    .unredacted;
    Ok(row
        .requested_signing_key
        .filter(|_| row.status == AgentSessionStatus::Approved)
        .map(|key| (row.id, key)))
}

fn proof(key_id: u64, nonce: [u8; 32]) -> WriteProof {
    WriteProof {
        key_id,
        nonce,
        signature: vec![],
        assertion: None,
    }
}

fn current(ctx: &p::SigningContext, session: &p::SessionInfo) -> Option<UserSigningKey> {
    LOCAL.with_borrow(|v| {
        let k = v.as_ref()?;
        ctx.signing_keys
            .iter()
            .find(|s| {
                s.session_id == session.session_id
                    && s.user_id == session.principal_id
                    && s.public_key == k.pair.public_key().as_ref()
                    && k.tenant == ctx.tenant
                    && ctx
                        .credentials
                        .iter()
                        .any(|c| c.id == s.user_key_id && c.revoked_at.is_none())
            })
            .cloned()
    })
}

fn admission(
    ctx: &p::SigningContext,
    event: &datamodel::wire::CoreEvent,
) -> Result<Option<[u8; 32]>> {
    if event.header.operation_id != op::USER_APPROVAL {
        return Ok(None);
    }
    let user = event
        .mutations
        .first()
        .ok_or_else(|| bad("Missing user"))?
        .header
        .entity_id;
    let mut keys = ctx
        .pending_keys
        .iter()
        .filter(|k| k.user_id == user && k.revoked_at.is_none())
        .peekable();
    if keys.peek().is_none() {
        return Err(bad("No pending credential to approve"));
    }
    Ok(Some(datamodel::authority::admission(keys)))
}

fn sign(
    w: &mut p::AuthoredWrite,
    operation: u32,
    parts: Option<&p::CustodialWriteParts>,
    ctx: &p::SigningContext,
    s: &p::SessionInfo,
) -> Result<()> {
    let k = current(ctx, s).ok_or_else(|| bad("No live signing key in this tab"))?;
    let mut nonce = [0; 32];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| bad("No secure randomness"))?;
    let mut p = proof(k.id, nonce);
    let event = w
        .signing_event(operation, parts)
        .map_err(|_| bad("Invalid proposal"))?;
    let admitted = admission(ctx, &event)?;
    let digest = p
        .challenge(&ctx.tenant, &event, admitted)
        .map_err(|_| bad("Cannot sign this proposal"))?;
    p.signature =
        LOCAL.with_borrow(|key| key.as_ref().unwrap().pair.sign(&digest).as_ref().to_vec());
    w.signature = Some(NonEmptyBytes(p.encoded()));
    Ok(())
}

impl Browser {
    fn identity(&self) -> Result<p::SessionInfo> {
        self.session
            .borrow()
            .clone()
            .ok_or_else(|| bad("Please sign in"))
    }

    fn parent(ctx: &p::SigningContext) -> Result<(u64, &[u8])> {
        let held = storage()?
            .get_item(PASSKEY)?
            .and_then(|id| URL_SAFE_NO_PAD.decode(id).ok());
        ctx.credentials
            .iter()
            .filter_map(|c| match &c.material {
                UserKeyMaterial::WebAuthnKey(k) if c.revoked_at.is_none() => {
                    Some((c.id, k.credential_id.0.as_slice()))
                }
                _ => None,
            })
            .min_by_key(|(_, id)| held.as_deref() != Some(*id))
            .ok_or_else(|| bad("No active passkey for signing"))
    }

    async fn endorse(
        ctx: &p::SigningContext,
        assertion: &Function,
        op: u32,
        w: &mut p::AuthoredWrite,
    ) -> Result<()> {
        let (parent, credential) = Self::parent(ctx)?;
        let mut p = proof(parent, ctx.nonce);
        let event = w
            .signing_event(op, None)
            .map_err(|_| bad("Cannot encode proposal"))?;
        let challenge = p
            .challenge(&ctx.tenant, &event, admission(ctx, &event)?)
            .map_err(|_| bad("Invalid proposal"))?;
        let options = p::PasskeyOptions {
            challenge,
            relying_party_id: ctx.relying_party_id.clone(),
            require_user_verification: true,
        }
        .js();
        set(&options, "credentialId", credential.to_vec().js());
        let response = assertion.call1(&JsValue::UNDEFINED, &options)?;
        let verified: p::PasskeyAssertion =
            read(&JsFuture::from(Promise::resolve(&response)).await?)?;
        if verified.credential_id != credential {
            return Err(bad("Different passkey selected"));
        }
        p.signature = verified.signature;
        p.assertion = Some(WebAuthnAssertion {
            authenticator_data: verified.authenticator_data,
            client_data_json: verified.client_data_json,
        });
        w.signature = Some(NonEmptyBytes(p.encoded()));
        Ok(())
    }

    pub(super) async fn rename(&self, name: String, assertion: &Function) -> Result<JsValue> {
        use datamodel::entities::core::{LogicalUser, NonEmptyString, User};
        let s = self.identity()?;
        let account = self.client.account().await.map_err(failure)?;
        let ctx = account
            .signing
            .ok_or_else(|| bad("Missing signing context"))?;
        let user = LogicalUser {
            id: s.principal_id,
            name: Some(NonEmptyString(name)),
            email: account.email.map(NonEmptyString),
            password_hash: None,
            status: account.status,
            invite: ctx.invite,
            web_authn_id: ctx.user_handle,
        };
        let mut user = User::from(user);
        let update = |user: User| Mutation::Update {
            entity: user.into(),
            version: ctx.user_version + 1,
        };
        // Sign the resulting profile. The viewed update submits a placeholder
        // for the handle that the primary must restore from the predecessor.
        let ctx = self
            .context(&s, assertion)
            .await?
            .ok_or_else(|| bad("Missing signing context"))?;
        let mut w = s.write(ctx.issued_at, [update(user.clone())]);
        sign(&mut w, op::VIEWED_UPDATES, None, &ctx, &s)?;
        user.redacted.web_authn_id.clear();
        w.mutations = vec![update(user).into()];
        self.received(self.client.viewed_updates(w).await.map_err(failure)?)
    }

    pub(super) async fn register(&self, interact: &Function, assertion: &Function) -> Result<()> {
        use datamodel::entities::core::UserKey;
        let session = self.identity()?;
        let account = self.client.account().await.map_err(failure)?;
        let ctx = account
            .signing
            .ok_or_else(|| bad("Missing signing context"))?;
        let name = account
            .name
            .unwrap_or_else(|| format!("User {}", session.principal_id));
        let request = p::RegistrationOptions {
            options: p::PasskeyOptions {
                challenge: ctx.nonce,
                relying_party_id: ctx.relying_party_id.clone(),
                require_user_verification: true,
            },
            relying_party_name: "OpenDeploy".into(),
            user_handle: ctx.user_handle.clone(),
            user_name: name.clone(),
            display_name: name,
            algorithms: vec![-7],
            require_resident_key: true,
            excluded_credential_ids: ctx
                .credentials
                .iter()
                .filter_map(|k| match &k.material {
                    UserKeyMaterial::WebAuthnKey(w) => Some(w.credential_id.0.clone()),
                    _ => None,
                })
                .collect(),
        }
        .js();
        let key = UserKey {
            id: 0,
            user_id: session.principal_id,
            revoked_at: None,
            material: UserKeyMaterial::WebAuthnKey(enrol_public_key(request, interact).await?),
            label: String::new(),
        };
        let mut w = session.write(ctx.issued_at, [Mutation::Create(key.into())]);
        Self::endorse(&ctx, assertion, op::REGISTER_USER_KEY, &mut w).await?;
        self.client.register_user_key(w).await.map_err(failure)?;
        Ok(())
    }

    pub(super) async fn remove_key(&self, id: Vec<u8>, assertion: &Function) -> Result<()> {
        let session = self.identity()?;
        let ctx = self
            .client
            .account()
            .await
            .map_err(failure)?
            .signing
            .ok_or_else(|| bad("Missing signing context"))?;
        let mut key=ctx.credentials.iter().find(|k|k.revoked_at.is_none() && matches!(&k.material,UserKeyMaterial::WebAuthnKey(w) if w.credential_id.0==id))
            .cloned().ok_or_else(||bad("Passkey is no longer active"))?;
        if !ctx.credentials.iter().any(|k| {
            k.id != key.id
                && k.revoked_at.is_none()
                && matches!(k.material, UserKeyMaterial::WebAuthnKey(_))
        }) {
            return Err(bad("Add another passkey before removing the last one."));
        }
        key.revoked_at = Some(ctx.issued_at);
        let mut w = session.write(
            ctx.issued_at,
            [Mutation::Update {
                entity: key.into(),
                version: 2,
            }],
        );
        Self::endorse(&ctx, assertion, op::REVOKE_USER_KEY, &mut w).await?;
        self.client.revoke_user_key(w).await.map_err(failure)?;
        Ok(())
    }

    async fn activate(
        &self,
        session: &p::SessionInfo,
        ctx: &p::SigningContext,
        assertion: &Function,
    ) -> Result<()> {
        let (parent, _) = Self::parent(ctx)?;
        let rng = SystemRandom::new();
        let seed = Ed25519KeyPair::generate_pkcs8(&rng)
            .map_err(|_| bad("Cannot generate a signing key"))?;
        let pair = Ed25519KeyPair::from_pkcs8(seed.as_ref())
            .map_err(|_| bad("Cannot open signing key"))?;
        let key = UserSigningKey {
            id: 0,
            user_id: session.principal_id,
            user_key_id: parent,
            session_id: session.session_id,
            expires_at: session
                .expires_at
                .min(ctx.issued_at.saturating_add(43_200_000)),
            public_key: pair.public_key().as_ref().try_into().unwrap(),
            revoked_at: None,
        };
        let mut w = session.write(ctx.issued_at, [Mutation::Create(key.into())]);
        Self::endorse(ctx, assertion, op::ENABLE_WRITES, &mut w).await?;
        self.client.enable_writes(w).await.map_err(failure)?;
        LOCAL.with(|v| {
            v.replace(Some(Key {
                tenant: ctx.tenant,
                pair,
            }))
        });
        Ok(())
    }

    async fn context(
        &self,
        session: &p::SessionInfo,
        assertion: &Function,
    ) -> Result<Option<p::SigningContext>> {
        self.write_context(session, assertion, None)
            .await
            .map(|ctx| ctx.map(|(context, _)| context))
    }

    async fn write_context(
        &self,
        session: &p::SessionInfo,
        assertion: &Function,
        proposal: Option<(u32, &p::AuthoredWrite)>,
    ) -> Result<Option<(p::SigningContext, Signer)>> {
        if !*self.keyed.borrow() {
            return Ok(None);
        }
        let get = || async {
            self.client
                .account()
                .await
                .map_err(failure)?
                .signing
                .ok_or_else(|| bad("Missing signing context"))
        };
        let mut ctx = get().await?;
        if ctx.write_trust == datamodel::entities::core::WriteTrust::TrustedPrimary
            && let Some((operation, write)) = proposal
            && keyed_approval(operation, write)?.is_none()
        {
            return Ok(None);
        }
        // A permanent proof needs only the account challenge. Avoid enabling
        // a temporary key (and a second passkey prompt) just to sign it.
        if let Some((operation, write)) = proposal
            && matches!(
                operation,
                op::ENTITY_WRITES | op::USER_APPROVAL | op::DEPLOYMENT_MOVE
            )
        {
            use datamodel::{codec::Malformed, wire::CoreStateLeafValue::NodeWrapper};
            let event = write
                .signing_event(operation, None)
                .map_err(|_| bad("Invalid proposal"))?;
            let permanent = event
                .requires_user_key::<Malformed>(|id| {
                    let viewer = self.viewer.borrow();
                    match viewer.edit_leaf(EntityType::Node, id) {
                        Some((_, _, NodeWrapper(n))) => Ok(n.value.unredacted.status),
                        _ => Err(Malformed),
                    }
                })
                .map_err(|_| bad("Cannot determine the required signing key"))?;
            if permanent {
                return Ok(Some((ctx, Signer::UserKey)));
            }
        }
        if current(&ctx, session).is_none() {
            self.activate(session, &ctx, assertion).await?;
            ctx = get().await?;
        }
        Ok(Some((ctx, Signer::Session)))
    }

    pub(super) async fn revoke(&self, target: u64, assertion: &Function) -> Result<()> {
        let s = self.identity()?;
        let Some(mut ctx) = self.client.account().await.map_err(failure)?.signing else {
            return self
                .client
                .revoke_session(target)
                .await
                .map(|_| ())
                .map_err(failure);
        };
        if !ctx.signing_keys.iter().any(|k| k.session_id == target) {
            return self
                .client
                .revoke_session(target)
                .await
                .map(|_| ())
                .map_err(failure);
        }
        if current(&ctx, &s).is_none() {
            if s.session_id == target {
                return Err(bad(
                    "The local signing key is unavailable. Revoke this session from another login.",
                ));
            }
            ctx = self
                .context(&s, assertion)
                .await?
                .ok_or_else(|| bad("Missing signing context"))?;
        }
        let updates = ctx
            .signing_keys
            .iter()
            .filter(|k| k.session_id == target)
            .cloned()
            .map(|mut k| {
                k.revoked_at = Some(ctx.issued_at);
                Mutation::Update {
                    entity: k.into(),
                    version: 2,
                }
            });
        let mut w = s.write(ctx.issued_at, updates);
        sign(&mut w, op::REVOKE_SIGNING_SESSION, None, &ctx, &s)?;
        self.client
            .revoke_signing_session(w)
            .await
            .map_err(failure)?;
        if s.session_id == target {
            clear();
        }
        Ok(())
    }

    pub(super) async fn revoke_agent(&self, id: u64, assertion: &Function) -> Result<()> {
        let s = self.identity()?;
        let account = self.client.account().await.map_err(failure)?;
        let Some(mut k) = account.signing.and_then(|ctx| {
            ctx.agent_keys
                .into_iter()
                .find(|k| k.agent_session_id == id)
        }) else {
            return self
                .client
                .revoke_agent_session(id)
                .await
                .map(|_| ())
                .map_err(failure);
        };
        let ctx = self
            .context(&s, assertion)
            .await?
            .ok_or_else(|| bad("Missing signing context"))?;
        k.revoked_at = Some(ctx.issued_at);
        let version = if k.activated_at.is_some() { 3 } else { 2 };
        let mut w = s.write(
            ctx.issued_at,
            [Mutation::Update {
                entity: k.into(),
                version,
            }],
        );
        sign(&mut w, op::VIEWED_UPDATES, None, &ctx, &s)?;
        self.client.viewed_updates(w).await.map_err(failure)?;
        Ok(())
    }

    pub(super) async fn send(
        &self,
        operation: &str,
        mut w: p::AuthoredWrite,
        assertion: &Function,
    ) -> Result<JsValue> {
        let op = match operation {
            "entityWrites" => op::ENTITY_WRITES,
            "deploymentMove" => op::DEPLOYMENT_MOVE,
            "plainValueMove" => op::PLAIN_VALUE_MOVE,
            "assetMove" => op::ASSET_MOVE,
            "secretValue" => op::SECRET_VALUE,
            "secretPlacement" => op::SECRET_PLACEMENT,
            "secretMove" => op::SECRET_MOVE,
            "viewedUpdates" => op::VIEWED_UPDATES,
            "userApproval" => op::USER_APPROVAL,
            _ => return Err(bad("Unknown operation")),
        };
        let s = self.identity()?;
        let ctx = self.write_context(&s, assertion, Some((op, &w))).await?;
        if let Some((c, _)) = &ctx {
            w.author_time = c.issued_at;
            if let Some((id, public_key)) = keyed_approval(op, &w)? {
                let parent = current(c, &s).ok_or_else(|| bad("Missing signing key"))?;
                let key = datamodel::entities::core::AgentSigningKey {
                    id: 0,
                    user_id: s.principal_id,
                    user_key_id: parent.user_key_id,
                    agent_session_id: id,
                    public_key,
                    expires_at: c.issued_at.saturating_add(21_600_000),
                    activated_at: None,
                    revoked_at: None,
                };
                w = s.write(c.issued_at, [Mutation::Create(key.into())]);
            }
        }
        let c = &self.client;
        let result = if matches!(op, op::SECRET_MOVE | op::SECRET_VALUE) {
            let mut encrypted = if op == op::SECRET_MOVE {
                c.prepare_secret_move(w).await
            } else {
                c.prepare_secret_value(w).await
            }
            .map_err(failure)?;
            if let Some((ctx, _)) = &ctx {
                let parts = encrypted.parts.as_ref().ok_or_else(|| {
                    bad("Choose a workload space. Signed writes cannot create or edit a primary-owned _system secret.")
                })?;
                sign(&mut encrypted.write, op, Some(parts), ctx, &s)?;
            }
            if op == op::SECRET_MOVE {
                c.secret_move_wire(encrypted).await
            } else {
                c.secret_value_wire(encrypted).await
            }
        } else {
            if let Some((ctx, signer)) = &ctx
                && w.mutations
                    .iter()
                    .any(|m| !EntityType::is_reported(m.header.entity_type))
            {
                match signer {
                    Signer::UserKey => Self::endorse(ctx, assertion, op, &mut w).await?,
                    Signer::Session => sign(&mut w, op, None, ctx, &s)?,
                }
            }
            match op {
                op::ENTITY_WRITES => c.entity_writes(w).await,
                op::DEPLOYMENT_MOVE => c.deployment_move(w).await,
                op::PLAIN_VALUE_MOVE => c.plain_value_move(w).await,
                op::ASSET_MOVE => c.asset_move(w).await,
                op::SECRET_PLACEMENT => c.secret_placement(w).await,
                op::VIEWED_UPDATES => c.viewed_updates(w).await,
                op::USER_APPROVAL => c.user_approval(w).await,
                _ => unreachable!(),
            }
        };
        self.received(result.map_err(failure)?)
    }
}

impl Browser {
    pub(super) async fn admit_admin(&self, request: JsValue, enroll: &Function) -> Result<()> {
        let name: String = read(&get(&request, "name"))?;
        let code = zeroize::Zeroizing::new(read::<String>(&get(&request, "rootKey"))?);
        let ctx = self
            .client
            .auth_methods()
            .await
            .map_err(failure)?
            .admin
            .ok_or_else(|| bad("Signed administration is unavailable"))?;
        let secret = admin_key::root_secret(code.as_bytes(), &ctx.salt)
            .ok_or_else(|| bad("Invalid root key"))?;
        let key = admin_key::administrative_key(&secret);
        if key.public_key().as_ref() != ctx.public_key {
            return Err(bad("Incorrect root key"));
        }
        let rng = SystemRandom::new();
        let mut handle = vec![0u8; 32];
        let mut nonce = [0u8; 32];
        rng.fill(&mut handle)
            .and_then(|_| rng.fill(&mut nonce))
            .map_err(|_| bad("Cannot generate registration challenge"))?;
        let options = p::RegistrationOptions {
            options: p::PasskeyOptions {
                challenge: nonce,
                relying_party_id: ctx.relying_party_id,
                require_user_verification: true,
            },
            relying_party_name: "OpenDeploy".into(),
            user_handle: handle.clone(),
            user_name: name.clone(),
            display_name: name.clone(),
            algorithms: vec![-7],
            excluded_credential_ids: vec![],
            require_resident_key: true,
        }
        .js();
        let material = enrol_public_key(options, enroll).await?;
        let mut write = datamodel::authority::admin_proposal(ctx.issued_at, name, handle, material);
        let mut p = proof(1, nonce);
        let event = write
            .signing_event(op::ADMIT_ADMIN, None)
            .map_err(|_| bad("Invalid administrator proposal"))?;
        let digest = p
            .challenge(&ctx.tenant, &event, None)
            .map_err(|_| bad("Cannot sign this proposal"))?;
        p.signature = key.sign(&digest).as_ref().to_vec();
        write.signature = Some(NonEmptyBytes(p.encoded()));
        self.client.admit_admin(write).await.map_err(failure)?;
        Ok(())
    }
}
